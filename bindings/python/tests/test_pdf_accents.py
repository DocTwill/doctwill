"""Accents that a PDF draws as characters of their own."""

import time
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

# Helvetica in WinAnsiEncoding: widths of the characters used here.
WIDTHS = dict(
    zip(
        " ,.abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ",
        [278, 278, 278]
        + [556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833]
        + [556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500]
        + [667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833]
        + [722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611],
    )
)
ACCENTS = {"´": 0xB4, "¨": 0xA8, "¸": 0xB8, "ˆ": 0x88}
ACCENT = 333


def shown(line):
    """A TJ array. An accent drawn over the letter before it comes after that
    letter in the file. With "<" it comes after the next letter too, with ">"
    before the letter it stands on."""
    items, text, i = [], "", 0
    while i < len(line):
        c = line[i]
        if c not in ACCENTS:
            text += c
            i += 1
            continue
        mode = line[i + 1] if line[i + 1 : i + 2] in ("<", ">") else ""
        if text:
            items.append(b"(%s)" % text.encode())
        if mode == ">":
            back = -(WIDTHS[line[i + 2]] - ACCENT) / 2
        elif mode == "<":
            back = WIDTHS[text[-1]] + WIDTHS[text[-2]] / 2 + ACCENT / 2
        else:
            back = (WIDTHS[text[-1]] + ACCENT) / 2
        items += [b"%g <%02X> %g" % (back, ACCENTS[c], ACCENT - back)]
        text = ""
        i += 2 if mode else 1
    if text:
        items.append(b"(%s)" % text.encode())
    return b"[%s] TJ" % b" ".join(items)


def document(path, lines, step=16):
    content = [b"BT /F 11 Tf 72 %g Td %s ET" % (720 - n * step, shown(line)) for n, line in enumerate(lines)]
    codes = {ord(c): w for c, w in WIDTHS.items()} | dict.fromkeys(ACCENTS.values(), ACCENT)
    widths = b" ".join(b"%d" % codes.get(code, 556) for code in range(32, 256))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
        b"/FirstChar 32/LastChar 255/Widths[%s]>>" % widths,
    }
    return write(path, objects)


def read(path, *lines):
    return " ".join(doctwill.load(document(path / "a.pdf", lines)).content.split())


@pytest.mark.parametrize(
    ("line", "words"),
    [
        ("The authors thank Cerda´ and Lopez for the data", ["Cerdá"]),
        ("Ekstro¨m and Mordmu¨ller wrote the first report", ["Ekström", "Mordmüller"]),
        ("Flav´<ia Barros sent the samples to the clinic", ["Flávia Barros"]),
        ("We met ´>Ecole staff at the ´>etude of the delta", ["École", "étude"]),
        ("Gonc¸alves sent it to the Hoˆpital", ["Gonçalves", "Hôpital"]),
    ],
    ids=["after", "beside", "behind", "before", "below"],
)
def test_an_accent_returns_to_its_letter(tmp_path: Path, line, words):
    text = read(tmp_path, line)
    assert all(word in text for word in words), text
    assert not any(c in text for c in ACCENTS)


@pytest.mark.parametrize(
    "turn,matrix",
    [(90, "0 1 -1 0 150 120"), (180, "-1 0 0 -1 580 150"), (270, "0 -1 1 0 550 580")],
)
def test_accents_on_letters_upright_in_the_viewer(tmp_path, turn, matrix):
    def read_sign(move):
        # A 500-unit return places E under the accent even after a half turn.
        data = f"BT /F 14 Tf {matrix} Tm [<B4> {move} (Ecole)] TJ ET".encode()
        objects = {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 700 700]/Rotate %d/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>>>" % turn,
            4: stream(data),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
            b"/FirstChar 32/LastChar 255/Widths[%s]>>" % (b"500 " * 224),
        }
        return doctwill.load(write(tmp_path / "upright.pdf", objects)).content

    assert read_sign(500) == "École"
    assert read_sign(0) == "´Ecole"


def test_an_accent_between_words_stays_a_sign(tmp_path: Path):
    text = read(tmp_path, "The sign ´ stands for minutes in this table", "Cerda´ wrote")
    assert "The sign ´ stands for minutes" in text
    assert "Cerdá wrote" in text


def test_the_page_decides_only_where_it_is_clear(tmp_path: Path):
    # The same letters carry the accent on two places: the text stays as read.
    text = read(tmp_path, "Lo´pez came first", "Lope´z came second", "Cerda´ came last")
    assert "López" not in text and "Lopéz" not in text
    assert "Cerdá came last" in text


def test_a_repaired_line_keeps_its_place_on_the_page(tmp_path: Path):
    lines = ["Flav´<ia Barros sent the samples", "to the clinic in the north"]
    doc = doctwill.load(document(tmp_path / "a.pdf", lines, step=60))
    raw = doc.content.encode()
    blocks = [raw[b["start"] : b["end"]].decode() for b in doc.blocks]
    first = next(i for i, block in enumerate(blocks) if block.startswith("Flávia"))
    left, _, right, _ = doc.metadata["block_boxes"][str(first)]
    assert left == pytest.approx(72) and right > 200


def test_a_page_full_of_accents_does_not_stop_the_reader(tmp_path: Path):
    letters = str.maketrans("0123456789", "abcdefghij")
    lines = [" ".join(f"Cerda´ {n}{i}" for i in range(8)).translate(letters) for n in range(44)]
    start = time.monotonic()
    text = read(tmp_path, *lines)
    assert time.monotonic() - start < 20
    assert text.count("Cerdá") == 352
