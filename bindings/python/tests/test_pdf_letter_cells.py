"""Words whose letters are spread over cells of one width stay words.

The LaTeX package listings sets code in columns, also in a font whose letters
differ in width: a word of n letters gets a box of n cells, and the room that
its letters leave is shared out evenly between them. In a narrow word the gaps
are wider than a space. The gaps between the boxes tell how many cells are blank.

Lists of votes and answer sheets are the other way round: their letters are one
string that is set wide, but upright lines give each letter a column of its own.
"""

import doctwill
import pytest
from test_pdf_paint import rows as grid

WIDTHS = dict.fromkeys('abdeghnopqu0123456789"+=<>_', 556) | dict.fromkeys("cksvxyz", 500)
WIDTHS |= dict.fromkeys("il", 222) | dict.fromkeys("ft.,:;/", 278) | dict.fromkeys("r(){}-", 333)
WIDTHS |= {"m": 833, "w": 722, "S": 667, "A": 667, "B": 667, "N": 722, '"': 355, "+": 584, "=": 584}
WIDTHS |= {"<": 584, ">": 584, "j": 222, "*": 389, "I": 278, "T": 611, " ": 278}
CODE = [
    'name = flag.Bool("n", false, "still little")',
    "func main() {",
    "struct { width, height int }",
    "for i := 0; i < limit; i++ {",
    "return filter(list.Item(i))",
]
TEXT = "In the text a b c d e stay letters, and i j k l too."


def pdf(path, content, damaged=None):
    told = WIDTHS | (damaged or {})
    widths = " ".join(str(told.get(chr(code), 556)) for code in range(32, 127))
    font = f"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/FirstChar 32/LastChar 126/Widths[{widths}]"
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R/F2 5 0 R>>>>>>",
        f"<</Length {len(content)}>>\nstream\n{content}\nendstream",
        font + "/Encoding/WinAnsiEncoding>>",
    ]
    out, offsets = "%PDF-1.7\n", []
    for number, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += f"{number} 0 obj\n{body}\nendobj\n"
    start = len(out)
    table = "".join(f"{offset:010d} 00000 n \n" for offset in offsets)
    out += (
        f"xref\n0 6\n0000000000 65535 f \n{table}trailer\n<</Root 1 0 R/Size 6>>\nstartxref\n{start}\n%%EOF\n"
    )
    path.write_bytes(out.encode("latin-1"))
    return path


def words(line):
    """A line in the pieces that the package puts into boxes, None for a blank."""
    found = []
    for c in line:
        kind = "blank" if c == " " else "word" if c.isalnum() else c if c in '",' else "sign"
        if kind == "blank":
            found.append((kind, None))
        elif found and found[-1][0] == kind and kind != ",":
            found[-1] = (kind, found[-1][1] + c)
        else:
            found.append((kind, c))
    return [text for _, text in found]


def cells(line, cell, room):
    """The array that shows a line in cells, with the room around, after or before each word."""
    out, move = [], 0
    for word in words(line):
        if word is None:
            move += cell
            continue
        gaps = len(word) + (room == "around")
        gap = (len(word) * cell - sum(WIDTHS[c] for c in word)) / gaps
        move += 0 if room == "after" else gap
        for c in word:
            c = "\\" + c if c in "()" else c
            out.append(f"{-move:.0f}({c})" if out else f"({c})")
            move = gap
        move = 0 if room == "before" else gap
    return "[" + "".join(out) + "]TJ"


def usual(line):
    return "[(" + ")-278(".join(line.split()) + ")]TJ"


def lines(path):
    return " ".join(doctwill.load(path).content.replace("\\", "").split())


@pytest.mark.parametrize("room", ["around", "after", "before"])
@pytest.mark.parametrize("cell", [600, 700])
def test_words_spread_over_cells_are_read_as_words(tmp_path, room, cell):
    shown = [cells(line, cell, room) for line in CODE]
    content = "BT /F1 10 Tf 12 TL 72 700 Td " + " T* ".join([*shown, "T* T* " + usual(TEXT)]) + " ET"
    path = pdf(tmp_path / "code.pdf", content)
    text = lines(path)
    for line in [*CODE, TEXT]:
        assert line in text, text
    passages = " ".join(" ".join(p["text"] for p in next(iter(doctwill.ingest(path))).chunks).split())
    assert "struct { width, height int }" in passages


@pytest.mark.parametrize("far", ["-" + "9" * 44 + " " + "9" * 44, "-100"], ids=["endless", "narrow"])
def test_a_damaged_move_or_width_does_not_stop_the_reading(tmp_path, far):
    """Moves without an end, and letters that are narrower than nothing."""
    head = "BT /F1 10 Tf 12 TL 72 700 Td " + " T* ".join(cells(line, 600, "around") for line in CODE)
    content = f"{head} T* T* /F1 9 Tf [(z){far}(x)-100(z)-100(x)-100(z)]TJ ET"
    path = pdf(tmp_path / "damaged.pdf", content, {"x": -500, "z": -500})
    text = lines(path)
    for line in CODE:
        assert line in text, text


def test_words_in_another_font_touch_what_follows_them(tmp_path):
    # `filter` in a second font, its left bracket in the first one again.
    head = "BT /F1 10 Tf 12 TL 72 700 Td " + " T* ".join(cells(line, 600, "around") for line in CODE)
    first, second = cells("filter", 600, "around"), cells("(list)", 600, "around")
    gap = (6 * 600 - sum(WIDTHS[c] for c in "filter")) / 7
    left = (600 - WIDTHS["("]) / 2
    content = f"{head} T* T* /F2 10 Tf {first} /F1 10 Tf [{-gap - left:.0f}{second[1:]} ET"
    text = lines(pdf(tmp_path / "fonts.pdf", content))
    assert "filter(list)" in text, text


def test_dots_that_lead_to_a_page_number_are_no_cells(tmp_path):
    entries = ["Introduction", "Methods", "Results", "Discussion", "Sources"]
    dots = "-445".join(["(.)"] * 30)
    shown = [f"[({entry})-445{dots}-445({number})]TJ" for number, entry in enumerate(entries, 3)]
    text = lines(pdf(tmp_path / "contents.pdf", "BT /F1 10 Tf 12 TL 72 700 Td " + " T* ".join(shown) + " ET"))
    assert "Introduction." not in text and ".3" not in text, text


def test_a_tracked_line_of_single_letters_may_end_with_a_sign(tmp_path):
    # As Chrome writes a heading with letter-spacing: each glyph at its own place, blanks drawn.
    line, out, x = "still open till ten p.m., later.", [], 0
    for c in line:
        out.append(f"{x:.3f} 0 Td ({c}) Tj")
        x = (WIDTHS[c] + (150 if c == "." else 350)) / 100
    text = lines(pdf(tmp_path / "tracked.pdf", f"BT /F1 10 Tf 72 700 Td {' '.join(out)} ET"))
    assert line in text, text


def answers(path, size, step, rows, merged=0):
    """A table with drawn lines and one letter in each narrow column. The letters of a row are one string that is
    set wide: `step` letter sizes from one to the next. In the first `merged` rows the narrow columns are one field."""
    left, high, top = 172, 2 * size, 700
    xs = [60, *(left + (k * step - (step - 0.667) / 2) * size for k in range(len(rows[-1][1]) + 1))]
    ys = [top - k * high for k in range(len(rows) + 1)]
    ops = ["0.5 w", *(f"60 {y:.2f} m {xs[-1]:.2f} {y:.2f} l S" for y in ys)]
    for k, x in enumerate(xs):
        start = ys[merged] if 1 < k < len(xs) - 1 else top
        ops.append(f"{x:.2f} {start:.2f} m {x:.2f} {ys[-1]:.2f} l S")
    for (name, letters), y in zip(rows, ys, strict=False):
        base = y - 1.3 * size
        ops.append(f"BT /F1 {size} Tf 1 0 0 1 64 {base:.2f} Tm ({name}) Tj ET")
        space = (step - WIDTHS[letters[0]] / 1000) * size
        wide = f"{space:.3f} Tc 1 0 0 1 {left} {base:.2f} Tm ({letters}) Tj 0 Tc"
        ops.append(f"BT /F1 {size} Tf {wide} ET")
    return pdf(path, "\n".join(ops))


VOTES = [
    ("Harbour Lane", "ABBASAB"),
    ("Mill Road", "BBSAABA"),
    ("Old Bridge", "SAABBSA"),
    ("Bell Tower", "AABSSBB"),
]


@pytest.mark.parametrize("size", [6, 9, 13])
@pytest.mark.parametrize("step", [1.0, 1.4, 2.6])
def test_letters_under_upright_lines_stand_in_a_cell_each(tmp_path, size, step):
    content = doctwill.load(answers(tmp_path / "votes.pdf", size, step, VOTES)).content
    assert grid(content) == [[name, *letters] for name, letters in VOTES], content


def test_a_word_in_a_merged_field_is_not_cut_by_the_lines_below_it(tmp_path):
    rows = [("Place", "BASSASA"), *VOTES]
    content = doctwill.load(answers(tmp_path / "merged.pdf", 9, 1.4, rows, merged=1)).content
    assert grid(content) == [["Place", "BASSASA"], *([name, *letters] for name, letters in VOTES)], content


def test_digits_in_a_cell_each_are_no_missing_number(tmp_path):
    rows = [("Night", "12345678"), *((name, letters + "A") for name, letters in VOTES)]
    doc = doctwill.load(answers(tmp_path / "nights.pdf", 9, 1.3, rows))
    assert grid(doc.content)[0] == ["Night", *"12345678"], doc.content
    assert not doc.warnings
