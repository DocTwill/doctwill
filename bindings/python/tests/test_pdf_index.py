"""The index of a book whose pages stand in a field of their own is lines, and no table of two columns."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas
from test_pdf_characters import stream, write

LEFT, TOP, STEP, WIDE, SHEETS = 72, 720, 14, 190, 90
# The names of parts, and the entries with their pages.
PLACES = [
    "Genesis",
    ("1:1", "29"),
    ("1:2-5", "30"),
    ("3:5", "20, 31"),
    ("18", "44"),
    ("18:3", "9"),
    "Exodus",
    ("3:6", "57"),
    ("12:12", "26"),
    ("19:5", "20"),
    ("20:3", "15"),
    ("20:19", "6, 8"),
    ("34:9", "9"),
    ("34:23", "10"),
    "Joshua",
    ("3:11, 13", "10"),
    ("4:7", "61, 72"),
]
WORDS = [
    ("Barn", "4"),
    ("Bread", "17, 30-32"),
    ("Flood", "9"),
    ("Flour", "5, 41"),
    ("Ice", "12"),
    ("Miller, John", "3, 8, 60"),
    ("Oven", "21"),
    ("Price of the wheel", "17"),
    ("River", "3"),
    ("Second wheel", "12, 13"),
    ("Village", "26"),
    ("Water", "5"),
    ("Winter", "9, 11"),
    ("Yard", "44"),
]
SINGLE = [(words, pages.split(",")[0]) for words, pages in WORDS[:8]]


def fields(columns):
    """Each field with its place, column by column and row by row."""
    for n, rows in enumerate(columns):
        for i, row in enumerate(rows):
            x, y = LEFT + WIDE * n, TOP - STEP * i
            if isinstance(row, str):
                yield x, y, row, False
            else:
                yield x + 10, y, row[0], False
                yield x + 150, y, row[1], True


def printed(path, columns, name=None):
    canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
    if name:
        canvas.setFont("Times-Bold", 16)
        canvas.drawString(LEFT, TOP + 30, name)
    canvas.setFont("Times-Roman", 11)
    for x, y, text, right in fields(columns):
        (canvas.drawRightString if right else canvas.drawString)(x, y, text)
    for _ in range(SHEETS):
        canvas.showPage()
    canvas.save()


def tagged(path, columns):
    """The same with a tag for each field, as a text processor gives them to the cells of columns."""
    drawn = [
        f"/P<</MCID {i}>>BDC BT /F 11 Tf {x - 6 * len(text) * right} {y} Td ({text}) Tj ET EMC"
        for i, (x, y, text, right) in enumerate(fields(columns))
    ]
    kids = " ".join(f"{7 + i} 0 R" for i in range(len(drawn)))
    empty = range(1000, 1000 + SHEETS)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: f"<</Type/Pages/Count {SHEETS + 1}/Kids[3 0 R {' '.join(f'{i} 0 R' for i in empty)}]>>".encode(),
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F 5 0 R>>>>/StructParents 0>>"
        ),
        4: stream("\n".join(drawn).encode()),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Times-Roman>>",
        6: f"<</Type/StructTreeRoot/K[{kids}]>>".encode(),
        **{i: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]>>" for i in empty},
    }
    for i in range(len(drawn)):
        objects[7 + i] = f"<</Type/StructElem/S/P/P 6 0 R/Pg 3 0 R/K {i}>>".encode()
    write(path, objects)


def lines(rows):
    return [row if isinstance(row, str) else "\t".join(row) for row in rows]


def read(path):
    document = doctwill.load(path)
    assert not any(block["kind"].startswith("table") for block in document.blocks)
    return [line for line in document.content.split("\n") if line]


@pytest.mark.parametrize("draw", [printed, tagged])
@pytest.mark.parametrize("columns", [[PLACES], [WORDS], [PLACES, WORDS], [WORDS, PLACES]], ids=len)
def test_an_index_is_lines(tmp_path, draw, columns):
    draw(tmp_path / "book.pdf", columns)
    assert read(tmp_path / "book.pdf") == [line for rows in columns for line in lines(rows)]


@pytest.mark.parametrize("draw", [printed, tagged])
@pytest.mark.parametrize("whole", [True, False], ids=["wrap", "section"])
def test_the_number_of_an_index_entry_can_stand_beside_its_last_line(tmp_path, draw, whole):
    label = "Letters from the banks of the" if whole else "Lives of the villagers"
    text = "local river" if whole else "Local schools"
    rest = (text, "3, 18")
    rows = [*WORDS[:5], label, rest, *WORDS[5:]]
    draw(tmp_path / "book.pdf", [rows])
    expected = [*WORDS[:5], (f"{label} {text}", "3, 18"), *WORDS[5:]] if whole else rows
    assert read(tmp_path / "book.pdf") == lines(expected)


@pytest.mark.parametrize("draw", [printed, tagged])
def test_one_column_with_several_pages_speaks_for_the_others(tmp_path, draw):
    draw(tmp_path / "book.pdf", [SINGLE, WORDS])
    assert read(tmp_path / "book.pdf") == lines(SINGLE) + lines(WORDS)


@pytest.mark.parametrize("name", ["Index", "Index of Names", "Sachregister", "Índice alfabético"])
def test_the_name_of_an_index_shows_a_short_one(tmp_path, name):
    printed(tmp_path / "book.pdf", [SINGLE], name)
    assert read(tmp_path / "book.pdf") == [f"# {name}", *lines(SINGLE)]


@pytest.mark.parametrize(
    "rows",
    [
        # Shares of firms: "99,9" is one amount.
        [(words, share) for (words, _), share in zip(WORDS, ("100", "99,9", "75", "12,5") * 4)],
        # Prices in no order of their goods.
        [(words, pages) for (words, _), (_, pages) in zip(WORDS[::3] + WORDS[1::3] + WORDS[2::3], WORDS)],
        # Years with more pages than the book has.
        [(words, f"19{n}0, 19{n}1") for n, (words, _) in enumerate(WORDS, 10)],
    ],
    ids=["shares", "prices", "years"],
)
def test_other_tables_stay(tmp_path, rows):
    printed(tmp_path / "book.pdf", [rows])
    document = doctwill.load(tmp_path / "book.pdf")
    assert any(block["kind"].startswith("table") for block in document.blocks), document.content
