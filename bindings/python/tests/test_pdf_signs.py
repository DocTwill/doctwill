"""Signs that a PDF draws in a font of their own."""

import time
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

SIGNS = "±≥≤×−<=%$°◦☒☐•–—"
BEFORE = "The committee compared both groups once more"
AFTER = "All other results are listed in the appendix"


def document(path, lines, size=11, step=16, signs=SIGNS, moves=False):
    """One page. Signs come from the second font, all other text from the first.
    A space is a letter of the text, or only a move to the next word."""
    content = []
    for n, line in enumerate(lines):
        content.append(b"BT 72 %.1f Td" % (720 - n * step))
        runs = []
        for c in line:
            if runs and (c in signs) == (runs[-1][-1] in signs) and c not in signs:
                runs[-1] += c
            else:
                runs.append(c)
        for run in runs:
            sign = run in signs
            text = b"<%02X>" % (signs.index(run) + 1) if sign else b"(%s)" % run.encode()
            text = text.replace(b" ", b")-278(") if moves else text
            content.append(b"/%s %d Tf [%s] TJ" % (b"S" if sign else b"F", size, text))
        content.append(b"ET")
    pairs = b"".join(b"<%02X> <%04X>\n" % (n, ord(c)) for n, c in enumerate(signs, 1))
    cmap = (
        b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(signs), pairs)
    )
    widths = b" ".join([b"549"] * len(signs))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+Signs/FirstChar 1/LastChar %d"
        b"/Widths[%s]/ToUnicode 7 0 R>>" % (len(signs), widths),
        7: stream(cmap),
    }
    return write(path, objects)


def read(path, *lines):
    return doctwill.load(document(path / "a.pdf", [BEFORE, *lines, AFTER])).content


@pytest.mark.parametrize("sign", SIGNS[: SIGNS.index("$")])
def test_a_sign_stays_between_its_words(tmp_path: Path, sign):
    text = read(tmp_path, f"The mean thickness was 8.45 {sign} 0.05 mm in the first group")
    assert f"was 8.45 {sign} 0.05 mm in" in text


def test_every_sign_of_a_line_has_its_place(tmp_path: Path):
    line = "Yes ☒ No ☐ if 40 ≤ age < 65 and 7.3 × 108 cells at −20 °C"
    assert line in read(tmp_path, line)


@pytest.mark.parametrize(
    "lines",
    [
        (
            "The second group included all patients with a distance",
            "≥ 40 mm between both lines at the first visit",
        ),
        (
            "The second group included all patients with a distance ≥",
            "40 mm between both lines at the first visit",
        ),
    ],
    ids=["start", "end"],
)
def test_a_sign_stays_at_the_edge_of_a_line(tmp_path: Path, lines):
    text = read(tmp_path, *lines)
    assert " ".join(lines) in " ".join(text.split())


def test_a_bullet_inside_a_line_is_no_list(tmp_path: Path):
    text = read(tmp_path, "The samples were heated to 40 ◦C for 30 minutes each")
    assert "heated to 40 ◦C for 30 minutes" in text


def test_a_bullet_before_a_line_remains_a_list(tmp_path: Path):
    items = ["first sample from the north", "second sample from the south"]
    text = " ".join(read(tmp_path, *(f"• {item}" for item in items)).split())
    assert [text.count(f"- {item}") for item in items] == [1, 1]
    assert "•" not in text


def test_a_sign_in_the_font_of_the_text_is_not_repeated(tmp_path: Path):
    text = read(tmp_path, "The rate rose by 12 + 3 points and by 5 % in the second year")
    assert "rose by 12 + 3 points and by 5 % in" in text
    assert text.count("+") == text.count("%") == 1


def test_equal_words_with_different_signs_are_not_mixed_up(tmp_path: Path):
    words = "mg each day for all patients of the group"
    text = read(tmp_path, f"10 ± 20 {words}", f"10 – 20 {words}")
    assert text.count("±") <= 1
    assert text.count("–") <= 1
    assert "10 – 20" not in text[: text.index("10", text.index("10") + 1)]


BRACKETS = "{}()[]<>=*|—"


@pytest.mark.parametrize(
    "line",
    [
        "import (",
        "func main() {",
        "if limit > 0 { stop }",
        "struct { width int }",
        "} else {",
        "The word main { opens a block and the word last } closes it",
        "Stop as soon as count < limit or count > limit",
        "The sum a = b * c holds for all rows",
        "Either yes | no or left — right is the answer",
    ],
)
@pytest.mark.parametrize("moves", [False, True], ids=["spaces", "moves"])
def test_a_bracket_or_an_operator_beside_a_word_is_text(tmp_path: Path, line, moves):
    path = document(tmp_path / "a.pdf", [BEFORE, line, AFTER], signs=BRACKETS, moves=moves)
    assert line in " ".join(doctwill.load(path).content.replace("\\", "").split())


@pytest.mark.parametrize("line", ["— 3 —", "* 3 *"])
def test_signs_around_a_number_alone_are_ornaments(tmp_path: Path, line):
    path = document(tmp_path / "a.pdf", [BEFORE, AFTER, line], signs=BRACKETS)
    assert not set(line.split()) - {"3"} & set(doctwill.load(path).content.split())


def test_a_page_full_of_signs_does_not_stop_the_reader(tmp_path: Path):
    lines = [" ".join(f"{n * 40 + i} ±" for i in range(40)) for n in range(250)]
    start = time.monotonic()
    path = document(tmp_path / "a.pdf", lines, size=2, step=2.8)
    text = doctwill.load(path).content
    assert time.monotonic() - start < 20
    assert all(str(n) in text for n in range(10_000))
