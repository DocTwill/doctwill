"""The position of a linked word must survive composition of a preceding accent."""

import doctwill
import pytest
from test_pdf_accents import ACCENTS, WIDTHS, shown
from test_pdf_characters import stream, write

URL = "https://example.org/route"


def linked(path, before, link, after, *, size=12, split=False):
    def width(s):
        return sum(WIDTHS[c] for c in s if c not in ACCENTS and c not in "<>") * size / 1000

    left = 72 + width(before)
    right = left + width(link)
    parts = [before, link, after] if split else [before + link + after]
    display = b" ".join(shown(s) for s in parts if s)
    codes = {ord(c): w for c, w in WIDTHS.items()} | dict.fromkeys(ACCENTS.values(), 333)
    widths = b" ".join(b"%d" % codes.get(code, 556) for code in range(32, 256))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Annots[6 0 R]/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream(b"BT /F %d Tf 72 720 Td " % size + display + b" ET"),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 255/Widths[%s]>>"
        % widths,
        6: b"<</Type/Annot/Subtype/Link/Rect[%g 716 %g 736]/A<</S/URI/URI(%s)>>>>"
        % (left, right, URL.encode()),
    }
    return write(path, objects)


@pytest.mark.parametrize("size", [10, 12, 16])
@pytest.mark.parametrize("split", [False, True])
@pytest.mark.parametrize(
    "prefix,read,label,end",
    [
        ("´>Eli", "Éli", "II", "Washington"),
        ("´>elite", "élite", "ID", "Washington"),
        ("´>Etablissement", "Établissement", "ID", "will visit today"),
        ("´>Eli", "Éli", "at", "tomorrow"),
        ("Jose´", "José", "Example", "today"),
    ],
)
def test_short_link_after_a_composed_accent(tmp_path, size, split, prefix, read, label, end):
    path = linked(tmp_path / "short.pdf", prefix + " ", label, " " + end, size=size, split=split)
    expected = f"{read} [{label}]({URL}) {end}"
    assert doctwill.load(path).content.strip().lstrip("# ") == expected
    assert doctwill.convert(path, to="markdown").strip().lstrip("# ") == expected


@pytest.mark.parametrize("link,read", [("Jose´ Example", "José Example"), ("´>Ecole", "École")])
def test_accent_in_the_link_itself(tmp_path, link, read):
    path = linked(tmp_path / "inside.pdf", "Read ", link, " today")
    doc = doctwill.load(path)
    assert f"Read [{read}]({URL}) today" in doc.content
    assert [m["address"] for m in doc.metadata["links"]] == [URL]


def test_link_before_an_accent_stays_with_its_own_words(tmp_path):
    path = linked(tmp_path / "first.pdf", "Read ", "more", " by Jose´ Example")
    assert f"Read [more]({URL}) by José Example" in doctwill.load(path).content
