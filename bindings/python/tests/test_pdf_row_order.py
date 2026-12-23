"""Row association on generated multi-column reports without drawn borders."""

from __future__ import annotations

import re

import doctwill
import pytest
from test_pdf_order import t, width
from test_pdf_tagged_runs import tagged_page


def report(path, *, angle=0, order="row", heading=True, count=12):
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    if angle:
        page.translate(585, 100)
        page.rotate(angle)
    top = 490 if angle else 710
    page.setFont("Helvetica-Bold", 13)
    page.drawString(40, top + 28, "Table 2 Measured runtime at regional branches")
    labels = ["Branch", "City", "Warehouse", "Runs", "Share", "Price"]
    xs = [42, 122, 265, 361, 444, 515]
    values = [
        [f"Zone {i}", f"Port lane {i + 1}", f"W3-{i:02}", str(1200 + 3 * i), f"{10 + i}.25%", f"$19.{20 + i}"]
        for i in range(count)
    ]
    rows = ([labels] if heading else []) + values
    positions = [(i, j) for i in range(len(rows)) for j in range(len(xs))]
    if order == "column":
        positions.sort(key=lambda pair: pair[1])
    for i, j in positions:
        page.setFont("Helvetica-Bold" if heading and not i else "Helvetica", 8)
        page.drawString(xs[j], top - 15 * i, rows[i][j])
    page.setFont("Helvetica", 11)
    page.drawString(42, top - 15 * len(rows) - 23, "All figures reflect recorded observations.")
    page.save()
    return values


@pytest.mark.parametrize("angle", [0, 90])
@pytest.mark.parametrize("heading", [True, False])
def test_ordered_rows_preserve_fields_and_locations(tmp_path, angle, heading):
    path = tmp_path / "branches.pdf"
    values = report(path, angle=angle, heading=heading)
    doc = doctwill.load(path)
    graph = doctwill.read_layout(path)
    texts = [doc.content, "\n".join(b.text for b in graph.blocks)]
    for text in texts:
        assert "All figures reflect recorded observations." in text
        for value in values:
            assert text.count(value[-1]) == 1
            assert " ".join(value) in " ".join(text.replace("|", " ").split())
    nodes = [b for b in graph.blocks if b.kind == "table"]
    assert nodes and all(b.source["page"] == 1 for b in nodes)
    assert "Zone 0" in texts[1]


def tables(text):
    """The Markdown tables of a text, each a list of rows of cells."""
    found, last = [], ""
    for line in text.split("\n"):
        if line.startswith("|"):
            if not last.startswith("|"):
                found.append([])
            found[-1].append([cell.strip() for cell in line.strip().strip("|").split("|")])
        last = line
    for rows in found:
        assert set(rows[1]) == {"---"}
        assert len({len(row) for row in rows}) == 1
        del rows[1]
    return found


def statement(path, count, years, *, size=8, step=15, angle=0, right=True, first=0):
    """A statement whose rows are painted one by one. Its header has no name for the labels, a row can lack
    values, and one line is a title over the rows below it. The cells of a row are painted from the cell `first`
    on, and then those before it."""
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    if angle:
        page.translate(585, 100)
        page.rotate(angle)
    top = 490 if angle else 710
    xs = [40, *(570 - 40 * (len(years) - j) for j in range(len(years)))]
    rows = [["", *years]]
    for i in range(count):
        # A wide value and a narrow one do not reach over each other's column.
        values = [f"{(7 * i + 3 * j + 11) * 10 ** (i % 4):,}" for j in range(len(years))]
        rows.append(
            [f"Creditor group {i + 1}", *("" if (i + 2 * j) % 5 == 0 else v for j, v in enumerate(values))]
        )
    rows.insert(8, ["Memorandum items of the public and the private sector", *[""] * len(years)])
    page.setFont("Helvetica", size)
    for i, row in enumerate(rows):
        cells = list(zip(xs, row, strict=True))
        for x, value in cells[first:] + cells[:first]:
            if value and right and x > 40:
                page.drawRightString(x + 25, top - step * i, value)
            elif value:
                page.drawString(x, top - step * i, value)
    page.save()
    return rows


YEARS = ["1970", "1980", "1990", "1994", "1995", "1996", "1997", "1998", "1999", "2000"]


@pytest.mark.parametrize("right", [False, True])
@pytest.mark.parametrize("angle", [0, 90])
def test_a_row_without_a_value_keeps_the_others_in_their_columns(tmp_path, right, angle):
    path = tmp_path / "debt.pdf"
    rows = statement(path, 20 if angle else 40, YEARS, size=6, step=9, angle=angle, right=right)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    assert tables(doc.content) == [rows]


@pytest.mark.parametrize("right", [False, True])
@pytest.mark.parametrize("angle", [0, 90])
def test_a_header_without_a_name_for_the_labels_stays_with_its_rows(tmp_path, right, angle):
    path = tmp_path / "debt.pdf"
    rows = statement(path, 14, YEARS[:5], angle=angle, right=right)
    assert tables(doctwill.load(path).content) == [rows]


@pytest.mark.parametrize("linked", [False, True])
def test_the_second_half_of_a_balance_sheet_stays_in_its_table(tmp_path, linked):
    """It begins with its title, that of a group and an entry of the later year only."""
    path = tmp_path / "balance.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    rows = [
        ["Cash and equivalents", "$ 2,063.4", "$ 1,981.3"],
        ["Accounts and notes receivable", "931.2", "1,053.8"],
        ["Inventories, at cost", "111.5", "125.3"],
        ["Prepaid expenses", "411.5", "421.5"],
        ["Total assets", "$ 3,517.6", "$ 3,581.9"],
        ["Liabilities and equity", "", ""],
        ["Current liabilities", "", ""],
        ["Notes payable", "", "$ 1,126.6"],
        ["Accounts payable", "$ 620.4", "624.1"],
        ["Other taxes", "252.7", "248.0"],
        ["Accrued interest", "173.8", "148.4"],
        ["Total liabilities", "$ 1,046.9", "$ 2,147.1"],
    ]
    page.setFont("Helvetica", 9)
    for i, (name, *values) in enumerate(rows):
        y = 700 - 12.6 * i
        page.drawString(40, y, name)
        for x, value in zip((330, 420), values, strict=True):
            if name.endswith("payable") and value.startswith("$"):
                page.drawString(x, y, "$")
                value = value.lstrip("$ ")
            page.drawRightString(x + 60, y, value)
    page.drawString(40, 500, "Annual report of the harbour")
    if linked:
        page.linkURL("https://example.org/report", (40, 498, 160, 508), relative=0, thickness=0)
    page.save()
    assert tables(doctwill.load(path).content) == [rows]


@pytest.mark.parametrize("first", [1, 4])
@pytest.mark.parametrize("angle", [0, 90])
def test_a_row_painted_in_two_passes_is_one_row(tmp_path, first, angle):
    # A producer writes the values of a row, and then goes back for the name before them.
    path = tmp_path / "passes.pdf"
    rows = statement(path, 20 if angle else 40, YEARS, size=6, step=9, angle=angle, first=first)
    assert tables(doctwill.load(path).content) == [rows]


def in_runs(path, count, years, *, size, step, missing, titles=(), below="", over=(), more=None):
    """A statement that paints neighbouring values of most rows in one run, with wide blanks between them.
    Every seventh value can be missing, and one line is a title over the rows below it. The lines of `titles`
    stand above it, and `below` stands below them, but is painted after the first one. Each name of `over`
    stands above as many columns as the others. `more` gets the page and the baseline of each row, to paint
    something else on it."""
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica-Bold", 20)
    for i, title in enumerate(titles, 1):
        if below:
            page.setFont("Helvetica-Bold", 15)
            page.drawCentredString(306, 736 + 18 * (len(titles) - i), title)
        else:
            page.drawString(40, 730 + 24 * (len(titles) - i), title)
        if below and i == 1:
            page.setFont("Helvetica-Oblique", 7)
            page.drawCentredString(306, 722, below)
    page.setFont("Helvetica", size)
    towns = ["Aldby", "Barrow on Sea", "Corley", "Denham Green", "Elsdon", "Formby upon Water", "Garton"]
    rows = [["", *years]]
    for i in range(count):
        values = [f"{11 + i},{137 + 31 * j}" for j in range(len(years))]
        gone = [missing and (i + 2 * j) % 7 == 0 for j in range(len(years))]
        rows.append(
            [f"{towns[i % 7]} {i // 7 + 1}", *("" if g else v for g, v in zip(gone, values, strict=True))]
        )
    title = "Memorandum items of the public and the private sector in the northern districts"
    rows.insert(8, [title, *[""] * len(years)])
    width = page.stringWidth("11,137", "Helvetica", size)
    pitch = width + 0.9 * size
    left = 570 - pitch * len(years)
    for j, name in enumerate(over):
        page.drawCentredString(left + pitch * len(years) * (j + 0.5) / len(over), 710 + step, name)
    for i, row in enumerate(rows):
        y = 710 - step * i
        page.drawString(40, y, row[0])
        # The header and every third row are painted value by value.
        alone = i % 3 < 1 or i == 1
        at = 1
        while at < len(row):
            end = at + 1
            while row[at] and not alone and end < len(row) and row[end]:
                end += 1
            gap = pitch - width - page.stringWidth(" ", "Helvetica", size)
            page.drawString(left + pitch * (at - 1), y, " ".join(row[at:end]), wordSpace=gap)
            at = end
    if more:
        more(page, [710 - step * i for i in range(len(rows))])
    page.save()
    return rows


@pytest.mark.parametrize(
    "form",
    [
        ("ordered_table_pages", 14, 7, 6, 9, True),
        ("reflowed_pages", 14, 5, 8, 15, False),
        ("reflowed_pages", 24, 7, 8, 15, False),
    ],
)
def test_values_painted_in_one_run_stand_in_their_own_columns(tmp_path, form):
    way, count, width, size, step, missing = form
    path = tmp_path / "bank.pdf"
    rows = in_runs(path, count, YEARS[:width], size=size, step=step, missing=missing)
    doc = doctwill.load(path)
    assert doc.metadata[way] == [1]
    assert tables(doc.content) == [rows]


@pytest.mark.parametrize("lines", [1, 2])
def test_a_numbered_title_of_several_lines_leaves_the_rows_whole(tmp_path, lines):
    path = tmp_path / "titled.pdf"
    titles = ["2.4 Debts of the Public and Private Sector", "Reported by the Towns of the Districts"][:lines]
    rows = in_runs(path, 14, YEARS[:7], size=6, step=9, missing=True, titles=titles)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    assert tables(doc.content) == [rows]
    heads = [line for line in doc.content.split("\n") if line.startswith("#")]
    assert [head.lstrip("# ") for head in heads] == [" ".join(titles)]


@pytest.mark.parametrize("lines", [2, 3, 4])
def test_a_line_painted_within_a_title_leaves_the_rows_whole(tmp_path, lines):
    path = tmp_path / "titled.pdf"
    titles = [
        "Debts of the Towns",
        "Northern and Southern Districts",
        "Reported by the Clerks",
        "of the Bank",
    ][:lines]
    below = "All sums in thousands of crowns"
    rows = in_runs(path, 14, YEARS[:7], size=6, step=9, missing=True, titles=titles, below=below)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    assert tables(doc.content) == [rows]
    heads = [line for line in doc.content.split("\n") if line.startswith("#")]
    assert [head.lstrip("# ") for head in heads] == [" ".join(titles)]
    assert doc.content.count(below) == 1


def test_only_the_table_is_read_in_the_order_of_its_rows(tmp_path):
    """The text around it stays in its paragraphs and items, with its stressed words and its signs."""
    path = tmp_path / "around.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(56, 700, "4,140 s")
    start = 56 + page.stringWidth("4,140 s ", "Helvetica-Bold", 11)
    page.setFont("Helvetica", 11)
    page.drawString(
        start, 700, "is the time that the boats need from the harbour to the island and back again,"
    )
    page.drawString(56, 686, "if the wind is good and the letters are on board.")
    page.drawString(66, 660, "• letters for the island, which the first boat of the day carries over and")
    page.drawString(74, 646, "hands out at the quay")
    page.drawString(66, 632, "• parcels")
    page.setFont("Helvetica-Bold", 9.5)
    for x, label in [(57, "Reader"), (158.6, "All files"), (197.7, "Right file"), (251.9, "Seconds")]:
        page.drawString(x, 594.8, label)
    rows = [["Reader", "All files", "Right file", "Seconds"]]
    page.setFont("Helvetica", 9.5)
    for i, name in enumerate(
        ["Aldby, for search", "Aldby, text only", "Barrow", "Corley", "Denham", "Elsdon"]
    ):
        row = [name, f"{32 + i}.{6 - i} %", f"{59 - 2 * i}.{i + 1} %", f"{(i + 1) * 1179:,} s"]
        rows.append(row)
        for x, value in zip([57, 162.5, 208.5], row, strict=False):
            page.drawString(x, 579.8 - 15 * i, value)
        page.drawRightString(286, 579.8 - 15 * i, row[3])
    page.setFont("Helvetica", 10)
    for i, line in enumerate(
        [
            "On the blind question set, ahead of the others on right answers by less than the measuring error when",
            "searching all files; given the right file, behind them. No second judge graded the answers.",
        ]
    ):
        page.drawString(56, 473.8 - 13 * i, line)
    for i, line in enumerate(["£200", "200", "ISLE OF ELD", "Isle of Eld"]):
        page.drawString(56, 430 - 30 * i, line)
    page.save()
    doc = doctwill.load(path)
    assert tables(doc.content) == [rows]
    paragraphs = [part for part in doc.content.split("\n\n") if not part.startswith("|")]
    first = "**4,140 s** is the time that the boats need from the harbour to the island and back again, if the wind is good"
    second = "On the blind question set, ahead of the others on right answers by less than the measuring error when searching"
    items = "- letters for the island, which the first boat of the day carries over and hands out at the quay\n- parcels"
    assert paragraphs == [
        f"{first} and the letters are on board.",
        items,
        f"{second} all files; given the right file, behind them. No second judge graded the answers.",
        "£200",
        "200",
        "ISLE OF ELD",
        "Isle of Eld",
    ]


LEFT = [
    "The boats of the harbour carry letters and",
    "parcels to the island on every day of the year",
    "on which the wind allows it. The first of them",
    "leaves at six, and the last one comes back when",
    "the lamps at the quay are lit.",
]
RIGHT = [
    "The office at the quay is open from seven. It",
    "weighs the parcels, sells the stamps and keeps",
    "a list of what has come. Who misses a parcel",
    "asks there first, and only then at the mill or",
    "at the house of the baker.",
]


@pytest.mark.parametrize(
    "order",
    [
        # As they are printed; the titles last and from the bottom up; the foot first; the table last.
        ["title", "second", "year", "table", "left", "right", "foot"],
        ["table", "left", "right", "foot", "year", "second", "title"],
        ["foot", "title", "second", "year", "table", "left", "right"],
        ["left", "right", "foot", "title", "second", "year", "table"],
        # Something else between the title and the line below it.
        ["year", "second", "table", "title", "left", "right", "foot"],
    ],
    ids=["printed", "titles last", "foot first", "table last", "title in parts"],
)
def test_the_lines_around_a_table_keep_the_order_of_the_page(tmp_path, order):
    path = tmp_path / "order.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    rows = [["Branch", "City", "Warehouse", "Runs", "Share", "Price"]]
    for i in range(12):
        rows.append(
            [
                f"Zone {i}",
                f"Port lane {i + 1}",
                f"W3-{i:02}",
                f"{1200 + 3 * i}",
                f"{10 + i}.25%",
                f"$19.{20 + i}",
            ]
        )

    def table():
        for i, row in enumerate(rows):
            page.setFont("Helvetica" if i else "Helvetica-Bold", 8)
            for x, value in zip([56, 136, 279, 375, 458, 529], row, strict=True):
                page.drawString(x, 640 - 15 * i, value)

    def column(x, lines):
        page.setFont("Helvetica", 10)
        for i, line in enumerate(lines):
            page.drawString(x, 400 - 13 * i, line)

    def line(y, size, text):
        page.setFont("Helvetica-Bold" if size > 14 else "Helvetica", size)
        page.drawString(56, y, text)

    parts = {
        "title": lambda: line(740, 18, "Report of the harbour office"),
        "second": lambda: line(714, 13, "Boats that serve the northern islands"),
        "year": lambda: line(690, 10, "For the year that ended in June"),
        "table": table,
        "left": lambda: column(56, LEFT),
        "right": lambda: column(320, RIGHT),
        "foot": lambda: line(40, 9, "Page 19 of the report"),
    }
    for name in order:
        parts[name]()
    page.save()
    text = doctwill.load(path).content
    assert tables(text) == [rows]
    assert [part.lstrip("# ") for part in text.split("\n\n") if not part.startswith("|")] == [
        "Report of the harbour office",
        "Boats that serve the northern islands",
        "For the year that ended in June",
        " ".join(LEFT),
        " ".join(RIGHT),
        "Page 19 of the report",
    ]


def test_a_title_that_one_reading_has_whole_is_not_written_in_pieces(tmp_path):
    """The unit of the table is painted after the first line of the title and stands below the last one."""
    path = tmp_path / "cargo.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    title = ["Cargo of the Ships", "Northern and Southern Harbours", "Reported by the Pilots"]
    for i, line in enumerate(title, 1):
        page.setFont("Helvetica-Bold", 15)
        page.drawCentredString(306, 790 - 18 * i, line)
        if i == 1:
            page.setFont("Helvetica-Oblique", 7)
            page.drawCentredString(306, 722, "All weights in thousands of tons")
    rows = [["", *(str(2011 + k) for k in range(7))]]
    for i in range(15):
        rows.append([f"Boat {i + 1} of the fleet", *(f"{11 + i},{137 + 31 * k}" for k in range(7))])
    page.setFont("Helvetica", 6)
    pitch = page.stringWidth("11,137", "Helvetica", 6) + 5.4
    for i, row in enumerate(rows):
        page.drawString(40, 710 - 9 * i, row[0])
        # Two rows of three are one run with wide blanks between the values.
        run = row[1:] if i % 3 else []
        blank = 5.4 - page.stringWidth(" ", "Helvetica", 6)
        page.drawString(570 - 7 * pitch, 710 - 9 * i, " ".join(run), wordSpace=blank)
        for k, value in enumerate(row[1:] if not run else []):
            page.drawString(570 - pitch * (7 - k), 710 - 9 * i, value)
    page.save()
    doc = doctwill.load(path)
    assert tables(doc.content) == [rows]
    heads = [line.lstrip("# ") for line in doc.content.split("\n") if line.startswith("#")]
    assert heads == [" ".join(title)]


def test_the_second_pass_of_a_row_stands_in_the_blanks_of_the_first(tmp_path):
    """The points go into the blanks before the last value, and the town in small type stands a little higher."""
    path = tmp_path / "race.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    names = ["Aldby Ann", "Barrow Ben", "Corley Cid", "Denham Dot", "Elsdon Eve", "Formby Fay"]
    rows = []
    for i in range(24):
        name, town = names[i * 5 % 6], ["", "Garton", "Hexham"][i % 3]
        row = [str(i + 1), name, town, f"{9 + i % 3}/{11 + i % 7}", f"{249039 + 41 * i}"]
        row += [
            f"08.{10 + 2 * i}.{17 + i}",
            f"{1187 - 3 * i}.{101 + 7 * i}",
            f"{629 - 5 * i}.{10 + i}",
            "0.00",
        ]
        rows.append(row)
        y = 700 - 11 * i
        page.setFont("Helvetica", 9)
        for x, value in zip([45, 164, 210, 290, 360], [row[0], *row[3:7]], strict=True):
            page.drawString(x, y, value)
        page.drawString(480, y, " " * 12 + row[8])
        page.setFont("Helvetica", 8)
        page.drawString(482, y + 1.4, row[7])
        page.setFont("Helvetica", 5)
        page.drawString(125, y + 2.3, town)
        page.setFont("Helvetica", 8)
        page.drawString(62, y + 1.4, name)
    page.save()
    assert tables(doctwill.load(path).content) == [rows]


def test_labels_in_larger_type_over_narrow_columns_leave_the_rows_whole(tmp_path):
    """The columns stand so near to each other that one reading of the page takes each label for a heading."""
    path = tmp_path / "prices.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 10)
    page.drawString(
        56, 730, "The prices of the makers at the end of the second quarter, with the change since then."
    )
    columns = [197 + 30 * k for k in range(6)]
    page.setFont("Helvetica-Bold", 14.4)
    for y, labels in [
        (684, "Market Forward Price/ Book PEG Sales"),
        (674, "Book PEG Sales Yield Growth Margin"),
    ]:
        for x, label in zip(columns, labels.split(), strict=True):
            page.drawRightString(x, y, label)
    page.setFont("Helvetica", 9)
    rows = []
    for i, name in enumerate(
        ["Aldby", "Barrow Works", "Corley", "Denham", "Elsdon", "Fenby", "Garth", "Holt"]
    ):
        # Each row lacks one or two values.
        row = [f"{(i * 7 + k * 13) % 90 + 1}.{(i + 3 * k) % 10}" for k in range(6)]
        row = ["" if (i * 3 + k) % 5 == 4 else value for k, value in enumerate(row)]
        rows.append([name, *row])
        page.drawString(57, 664 - 10 * i, name)
        for x, value in zip(columns, row, strict=True):
            page.drawRightString(x, 664 - 10 * i, value)
    page.setFont("Helvetica", 10)
    page.drawString(56, 560, "All prices are those of the last day of the quarter and hold for one share.")
    page.save()
    doc = doctwill.load(path)
    assert tables(doc.content) == [rows]
    assert not [line for line in doc.content.split("\n") if line.startswith("#")]


def test_words_that_stand_below_each_other_by_chance_are_no_table(tmp_path):
    """Notes in type of one width, each word painted by itself, as the software of a scanner writes them."""
    path = tmp_path / "notes.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Courier", 10)
    notes = """\
     3. Elsdon order by by 481:2, policy the papers 119 on trade of
the 77:2, report the ministry north files and north 178:2, files
ministry the and the.

     4. Irby 399 467, 215, order papers 390, papers 389 its 273:2,
from on later 221:2, the by.

     5. Garth of and its 451:2, 62, on 419, ministry 137, 361:2,
96, 50, files 141.

     6. Fenby on later order of 244 the 37, 494 389:2, 78:2, 156
166 499:2, 283:2, 493, ministry."""
    y = 700
    for line in notes.split("\n"):
        for word in re.finditer(r"\S+", line):
            page.drawString(72 + 6 * word.start(), y, word[0])
        y -= 15 if line else 10
    page.save()
    doc = doctwill.load(path)
    assert tables(doc.content) == []
    assert doc.content.split() == notes.split()


def test_column_major_stream_cannot_be_treated_as_a_row_major_grid(tmp_path):
    path = tmp_path / "columns.pdf"
    report(path, order="column")
    doc = doctwill.load(path)
    assert not doc.metadata.get("ordered_table_pages")
    for value in ("$19.20", "W3-08", "1203", "20.25%"):
        assert value in doc.content


def test_two_column_reports_are_not_interleaved(tmp_path):
    path = tmp_path / "parallel.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    for x, title in [(40, "West"), (345, "East")]:
        for i in range(12):
            page.drawString(x, 720 - 22 * i, f"{title} office handled {201 + i} reports.")
    page.save()
    doc = doctwill.load(path)
    assert not doc.metadata.get("ordered_table_pages")
    assert len(re.findall(r"handled \d+ reports", doc.content)) == 24


def test_wrapped_fields_rejoin_only_their_own_logical_row(tmp_path):
    path = tmp_path / "inventory.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica-Bold", 11)
    page.drawString(34, 748, "Inventory by region")
    page.setFont("Helvetica", 8)
    for i in range(13):
        y = 698 - 38 * i
        for x, label in [
            (40, f"Crate {i:02}"),
            (205, f"Store {i + 5}"),
            (320, str(32000 + i)),
            (427, f"Dock {i + 1}"),
        ]:
            page.drawString(x, y, label)
            if x in [40, 320]:
                page.drawString(x, y - 10, "Check clearance" if x == 40 else "($2.15)")
    page.save()
    doc = doctwill.load(path)
    assert doc.content.count("($2.15)") == 13
    for i in range(13):
        row = f"| Crate {i:02} Check clearance | Store {i + 5} | {32000 + i} ($2.15) | Dock {i + 1} |"
        assert row in doc.content.splitlines()


def test_confirmed_headers_remain_with_rows_in_chunks(tmp_path):
    path = tmp_path / "totals.pdf"
    rows = report(path)
    graph = doctwill.read_layout(path)
    chunks = graph.chunks(460, graph_aided=True)
    for row in rows:
        (hit,) = [c for c in chunks if row[-1] in c.text]
        assert "Branch | City | Warehouse | Runs | Share | Price" in hit.text
        assert " | ".join(row) in hit.text
        assert all(s["page"] == 1 for s in hit.sources)


@pytest.mark.parametrize("angle", [0, 90, -90])
def test_a_heading_painted_last_precedes_the_first_wrapped_label(tmp_path, angle):
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "annual.pdf"
    page = Canvas(str(path), pagesize=(612, 792) if angle else (792, 612), invariant=1)
    if angle:
        page.drawString(20, 774, "Record of statistical events")
        page.translate(612 if angle > 0 else 0, 792 if angle < 0 else 0)
        page.rotate(angle)
    page.setFont("Helvetica", 8)
    columns = [160, 196, 232, 268]
    page.drawString(20, 457, "Local walk-ins")
    for i in range(14):
        y = 447 - 15 * i
        page.drawString(23, y, f"District {i + 1}")
        for j, x in enumerate(columns):
            page.drawString(x, y, f"{12 + i * 2 + j * 3}.{i % 10}")
    page.drawString(265, 223, "Continued")
    page.drawString(535, 523, "Schedule")
    page.drawString(20, 504, "Net receipts at regional offices by year")
    for j, x in enumerate(columns):
        page.drawString(x, 480, str(1990 + j))
    page.drawString(586, 523.5, "VII")
    page.save()
    text = doctwill.load(path).content
    assert text.index("Schedule") < text.index("VII") < text.index("Net receipts")
    assert text.index("Net receipts") < text.index("1990 1991 1992 1993") < text.index("Local walk-ins")
    assert text.index("Local walk-ins") < text.index("| District 1 | 12.0 | 15.0 | 18.0 | 21.0 |")
    assert text.index("District 14") < text.index("Continued")


def test_row_order_preserves_touching_identifiers_across_font_switches(tmp_path):
    """When syntax-highlighted code or mixed-font identifiers split one token
    across font switches at zero gap (`bufToInt` + `64`, `bufio` + `.` +
    `NewReader` + `(` + `rs` + `)`), row-order recovery must not insert spaces
    between touching pieces whose joined spelling appears in the first view."""
    from reportlab.pdfgen.canvas import Canvas

    path = tmp_path / "code_rows.pdf"
    page = Canvas(str(path), pagesize=(612, 792), invariant=1)
    xs = [42, 110, 260, 410]
    for i in range(12):
        y = 700 - 15 * i
        page.setFont("Courier", 8)
        page.drawString(xs[0], y, str(100 + i))
        # Split identifier across Helvetica / Courier font switches at exact advance width (gap = 0).
        x = xs[1]
        for font, part in [
            ("Courier-Bold", "bufToInt"),
            ("Courier", "64"),
        ]:
            page.setFont(font, 8)
            page.drawString(x, y, part)
            x += page.stringWidth(part, font, 8)
        x = xs[2]
        for font, part in [
            ("Courier", "bufio"),
            ("Courier-Bold", "."),
            ("Courier", "NewReader"),
            ("Courier-Bold", "("),
            ("Courier", f"r{i}"),
            ("Courier-Bold", ")"),
        ]:
            page.setFont(font, 8)
            page.drawString(x, y, part)
            x += page.stringWidth(part, font, 8)
        page.setFont("Courier", 8)
        page.drawString(xs[3], y, f"{200 + i}")
    page.save()
    out = doctwill.load(path).content
    assert "bufToInt64" in out, out
    assert "bufToInt 64" not in out, out
    assert "bufio.NewReader(r0)" in out, out
    assert "bufio . NewReader" not in out, out


@pytest.mark.parametrize("pitch", [12, 17, 24])
def test_the_rows_of_a_tagged_statement_are_no_paragraph_for_each_value(tmp_path, pitch):
    """A sheet that stands in a Word file as a drawing is one element. Its values are painted row by row."""
    rows = [
        ["", "2018", "2017", "2016", "2015"],
        ["Interest and fees", "-18", "0", "0", "0"],
        ["Other income", "1.016", "865", "1.642", "2.695"],
        ["Staff and office", "-7.208", "-3.092", "-2.856", "-2.906"],
        ["Result before tax", "-6.527", "-2.527", "-1.364", "-211"],
        ["Employees", "5", "3", "4", "4"],
        ["Capital required", "1.881", "-", "-", "-"],
    ]
    sheet = [
        t(300 + 60 * column - width(text) if column else 72, 100 + pitch * line, text)
        for line, row in enumerate(rows)
        for column, text in enumerate(row)
        if text
    ]
    note = "The group was founded in the spring of 2002."
    elements = [t(72, 60, "Key figures of the group"), b"".join(sheet), t(72, 130 + pitch * len(rows), note)]
    data = b"".join(b"/P <</MCID %d>> BDC\n%sEMC\n" % element for element in enumerate(elements))
    doc = doctwill.load(tagged_page(tmp_path / "sheet.pdf", data, range(3)))
    assert tables(doc.content) == [rows]
    assert doc.content.startswith("Key figures of the group\n") and doc.content.endswith(note)


@pytest.mark.parametrize("sizes", [(28, 14, 6), (24, 12, 3)])
def test_two_titles_beside_each_other_leave_the_rows_whole(tmp_path, sizes):
    """The name of the maker and that of the product stand at the two margins of a data sheet."""
    sheet = [
        ("", ["The card meets the rules of all countries", "in which the notebook is sold."]),
        ("Antenna type", ["Two antennas with a wide range stand in the", "frame of the display"]),
        ("Form factor", ["Short card of 30 mm"]),
        ("Dimensions", ["1. Kind 22: 2.3 x 22.0 x 30.0 mm", "2. Kind 12: 1.7 x 12.0 x 16.0 mm"]),
        ("Weight", ["1. Kind 22: 2.8 g", "2. Kind 12: 1.3 g"]),
        ("Voltage", ["3.3 V, 9 % more or less"]),
        ("Temperature", ["Running|14 to 158 F", "Stored|-40 to 176 F"]),
        ("Humidity", ["Running|10 to 90 %", "Stored|5 to 95 %"]),
        ("Altitude", ["Running|0 to 10,000 ft", "Stored|0 to 50,000 ft"]),
        ("Light", ["Amber: radio off", "Dark: radio on"]),
    ]
    large, small, drop = sizes
    path = tmp_path / "sheet.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", large)
    page.drawString(27, 743, "QuickSpecs")
    page.setFont("Helvetica-Bold", small)
    page.drawRightString(567, 743 - drop, "Dragonfly Notebook")
    page.setFont("Helvetica", 14)
    page.drawString(27, 705, "Technical Specifications")
    top = 680
    for label, lines in sheet:
        page.setFont("Helvetica-Bold", 9)
        page.drawString(140, top, label)
        for line in lines:
            for x, text in zip((257, 364), line.split("|"), strict=False):
                page.setFont("Helvetica-Bold" if "|" in line and x == 257 else "Helvetica", 9)
                page.drawString(x, top, text)
            top -= 14
        top -= 4
    page.save()
    text = doctwill.load(path).content
    assert text.startswith("# QuickSpecs\n\n## Dragonfly Notebook\n\n## Technical Specifications\n")
    words = " ".join(text.replace("|", " ").split())
    for label, lines in sheet:
        assert f"{label} {lines[0].replace('|', ' ')}".strip() in words


def test_the_rows_of_a_page_with_links_keep_their_values(tmp_path):
    """The names of the towns, a paragraph and a typed address are links; the rows are read as on any other page."""
    path = tmp_path / "links.pdf"
    note = ["The towns send their figures to the office", "once in every year, before the first of May."]

    def more(page, feet):
        for i, y in enumerate(feet):
            if i not in (0, 8):
                page.linkURL(f"https://example.org/town/{i}", (40, y - 1, 84, y + 5), relative=0, thickness=0)
        page.setFont("Helvetica", 9)
        y = feet[-1] - 40
        for line in note:
            page.drawString(40, y, line)
            page.linkURL("https://example.org/office", (40, y - 2, 230, y + 8), relative=0, thickness=0)
            y -= 11
        page.drawString(
            40, y - 20, "Write to clerk@harbour.example or see www.harbour.example/figures for more."
        )

    rows = in_runs(path, 14, YEARS[:7], size=6, step=9, missing=True, more=more)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    plain = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", doc.content)
    assert tables(plain) == [rows]
    links = {}
    for words, address in re.findall(r"\[([^\]]*)\]\(([^)]*)\)", doc.content):
        links.setdefault(address, []).append(words)
    towns = {f"https://example.org/town/{i}": row[0] for i, row in enumerate(rows) if i not in (0, 8)}
    assert {address for address in links if "/town/" in address} == towns.keys()
    assert all(name.startswith(" ".join(links[address])) for address, name in towns.items())
    assert " ".join(links["https://example.org/office"]) == " ".join(note)
    assert links["mailto:clerk@harbour.example"] == ["clerk@harbour.example"]
    assert "for more." in plain


def test_a_stamp_painted_within_a_line_leaves_the_line_whole(tmp_path):
    path = tmp_path / "stamp.pdf"
    note = [
        ("11.", " The ", "towns of the province send"),
        ("their figures to the office of the public works once in every year, and those",),
        ("that are late send them before the first of May.",),
    ]

    def more(page, feet):
        for i, pieces in enumerate(note):
            x, y = 40 + 18 * (i > 0), feet[-1] - 40 - 9 * i
            for piece in pieces:
                page.setFont("Helvetica", 6)
                page.drawString(x, y, piece)
                x += page.stringWidth(piece, "Helvetica", 6)
            if i == 0:
                page.drawString(336, y + 14, "REF 69084-X8")
                page.setFont("Helvetica-Oblique", 6)
                page.drawString(x + 2, y, "all")

    rows = in_runs(path, 14, YEARS[:7], size=6, step=9, missing=True, more=more)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    assert tables(doc.content) == [rows]
    lines = [line for line in doc.content.split("\n") if line and not line.startswith("|")]
    note = "11. The towns of the province send *all* " + " ".join(line for (line,) in note[1:])
    assert lines == ["REF 69084-X8", note]


def test_a_table_that_is_read_by_its_rows_has_the_names_above_its_columns(tmp_path):
    path = tmp_path / "above.pdf"
    names = ["Year ended in March", "Year ended in May"]
    rows = in_runs(path, 14, YEARS[:8], size=6, step=9, missing=True, over=names)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    head = ["<th></th>" + "".join(f'<th colspan="4">{name}</th>' for name in names)]
    head.append("".join(f"<th>{cell}</th>" for cell in rows[0]))
    body = ["".join(f"<td>{cell}</td>" for cell in row) for row in rows[1:]]
    lines = [line for line in doc.content.split("\n") if line]
    assert lines == ["<table>", *(f"<tr>{row}</tr>" for row in head + body), "</table>"]


def test_values_painted_apart_from_their_names_go_into_the_rows_beside_a_table(tmp_path):
    """The values of two rows are painted before the names of the first rows."""
    path = tmp_path / "certificate.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    rows = [
        ["Fineness", "KS 358.1", "", "92.8 %"],
        ["Loss on ignition", "KS 358.3", "", "1.6 %"],
        ["Insoluble residue", "KS 358.14", "", "0.5 %"],
        ["Sulphur", "InHouse", "", "2.4 %"],
        ["Magnesia", "KS 235.2", "15 %", "6.9 %"],
        ["Alumina", "KS 235.2", "18 %", "12.2 %"],
        ["Total iron", "KS 235.2", "", "0.6 %"],
        ["Manganese", "KS 235.2", "", "0.3 %"],
    ]
    xs = (40, 220, 380, 540)

    def cell(i, j, down=0):
        if j == 3:
            page.drawRightString(xs[j] + 30, 560 - 17.5 * i - down, rows[i][j])
        else:
            page.drawString(xs[j], 560 - 17.5 * i - down, rows[i][j])

    page.setFont("Helvetica-Bold", 14)
    page.drawString(200, 700, "Certificate of analysis")
    page.setFont("Helvetica", 10)
    for i in (2, 3):
        cell(i, 3, 1)
    for i in (2, 1, 0, 3):
        cell(i, 0)
        cell(i, 1)
        if i < 2:
            cell(i, 3)
    for i in range(40):
        page.drawString(40, 380 - 7 * i, f"Note {i + 1}")
    for i in range(4, len(rows)):
        for j in range(4):
            cell(i, j)
    page.save()
    assert tables(doctwill.load(path).content) == [rows]


@pytest.mark.parametrize("words", [False, True])
def test_names_painted_before_all_values_stay_in_their_rows(tmp_path, words):
    """Two tables below each other, and a note with a lone mark between its lines. One row can have
    words for its values, which stand beside the columns."""
    path = tmp_path / "budget.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(794, 1123), invariant=1)
    years = ["2021-22", "2022-23", "2023-24", "2024-25", "2025-26", "5-YEAR TOTAL"]
    names = ["General fund", "Own income", "Other funds", "Federal funds", "Local funds", "Annual total"]
    rows = [["OUTLAYS", *years], *([name] + ["$0"] * 6 for name in names)]
    rows += [["RECEIPTS", *years], *([name] + ["$0"] * 6 for name in names[:-1])]
    if words:
        rows[8][1:] = ["DECREASE"] * 5 + [""]
    feet = [740 - 18 * i for i in range(len(rows))]

    def values(i, first=0, last=6):
        xs = (160, 255, 348, 441, 534, 641) if rows[i][1] == "$0" else (128, 223, 316, 409, 502, 577)
        for j in range(first, last):
            page.drawString(xs[j], feet[i] + 2, rows[i][j + 1])

    page.setFont("Helvetica-Bold", 14)
    page.drawString(224, 1080, "OFFICE OF THE BUDGET")
    page.setFont("Helvetica", 9)
    page.drawString(22, 900, "The bill leaves the sales of buses free of the tax once more.")
    for row, y in zip(rows, feet, strict=True):
        page.drawString(22, y, row[0])
    values(1, 0, 1)
    values(0)
    values(1, 1)
    for i in (2, 3, 4, 5, 6, 8, 9, 10, 11, 12, 7):
        values(i)
    notes = [
        "1. Costs of $100,000 or more in each year go to the",
        "x",
        "second house before the first of May",
    ]
    for i, note in enumerate(notes):
        page.drawString(28 if note == "x" else 48, 300 - 6 * i, note)
    page.save()
    text = doctwill.load(path).content.replace("|", " ")
    lines = [" ".join(line.split()) for line in text.split("\n")]
    if words:
        assert "DECREASE DECREASE DECREASE DECREASE DECREASE" in lines
        del rows[8][1:]
    assert [line for line in lines if line.startswith((*names, "OUTLAYS", "RECEIPTS"))] == [
        " ".join(row).strip() for row in rows
    ]


def test_a_name_painted_after_the_table_completes_its_row(tmp_path):
    """Cells with a dash, and names of columns in two lines."""
    path = tmp_path / "segments.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 9)
    rows = [
        ["", "Storage", "Storage", "Division", "Corporate", "Total"],
        ["Revenue", "56,242,356", "3,416,131", "819,423", "-", "60,477,910"],
        ["Operating expenses", "17,501,338", "2,387,309", "-", "-", "19,888,647"],
        ["Net operating income", "38,741,018", "1,028,822", "819,423", "-", "40,589,263"],
        ["Acquisition", "-", "-", "-", "4,981,732", "4,981,732"],
        ["Administration", "-", "-", "-", "4,775,056", "4,775,056"],
        ["Interest", "19,334,182", "-", "-", "-", "19,334,182"],
        ["Depreciation", "34,938,746", "931,473", "209,358", "70,485", "36,150,062"],
        ["Share of loss", "-", "-", "-", "-", "-"],
        ["Tax recovery", "-", "-", "-", "(3,090,592)", "(3,090,592)"],
        ["Net income", "(15,531,910)", "97,349", "610,065", "(10,330,319)", "(25,154,815)"],
    ]
    late = []
    for half in range(2):
        top = 700 - 300 * half
        page.drawString(40, top + 40, f"For the six months ended June 30, 20{19 - half}")
        for j, name in enumerate(["Self", "Portable", "Management"]):
            page.drawRightString(230 + 80 * j, top + 14, name)
        for i, row in enumerate(rows):
            for j, cell in enumerate(row):
                if cell == "Depreciation":
                    late.append(top - 16 * i + 1.5)
                elif j:
                    page.drawRightString(150 + 80 * j, top - 16 * i, cell)
                else:
                    page.drawString(40, top - 16 * i, cell)
    for y in late:
        page.drawString(40, y, "Depreciation")
    page.save()
    found = [row for table in tables(doctwill.load(path).content) for row in table]
    assert [row for row in found if row[0]] == rows[1:] * 2


def test_a_column_painted_after_the_others_goes_into_the_rows(tmp_path):
    """The name of the goods stands in the middle of each row and is painted at the end of the page."""
    path = tmp_path / "goods.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 9)
    rows, step = [], 24
    for i in range(12):
        rows.append([f"A80{191 + 7 * i:05}", "FLEXIDUCT ALLIANCE", f"{i + 1} 1/4 in", f"{100 + 5 * i} m"])
        for x, value in zip([60, 400, 500], [rows[i][0], *rows[i][2:]], strict=True):
            page.drawString(x, 700 - step * i, value)
    page.drawString(60, 380, "The tubes are used on farms and in factories.")
    for i, row in enumerate(rows):
        page.drawString(180, 700 - step * i, row[1])
    page.save()
    text = doctwill.load(path).content
    assert tables(text) == [rows]
    assert "The tubes are used on farms and in factories." in text


@pytest.mark.parametrize("slope", [0.003, 0.006, 0.009])
def test_the_rows_of_a_slanted_scan_stay_whole(tmp_path, slope):
    """The end of a long row stands more than a third of its type below its begin."""
    path = tmp_path / "slanted.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 8)
    rows = [["Branch", "City", "Warehouse", "Runs", "Share", "Price"]]
    for i in range(14):
        rows.append(
            [
                f"Zone {i}",
                f"Port lane {i + 1}",
                f"W3-{i:02}",
                f"{1200 + 3 * i}",
                f"{10 + i}.25%",
                f"$19.{20 + i}",
            ]
        )
    for i, row in enumerate(rows):
        for x, value in zip([42, 122, 265, 361, 444, 535], row, strict=True):
            page.drawString(x, 700 - 15 * i - slope * (x - 42), value)
    page.save()
    assert tables(doctwill.load(path).content) == [rows]


def test_a_value_painted_long_after_its_label_stands_behind_it(tmp_path):
    """The labels of a report are painted in one pass and the values in another one."""
    labels = {
        "Report no.:": "AR-20-CA-711",
        "Batch no.:": "EUDK-20027711",
        "Customer:": "CA0004597",
        "Date:": "27.08.2020",
    }

    def more(page, feet):
        for font, x, texts in [("Helvetica-Bold", 40, labels), ("Helvetica", 110, labels.values())]:
            page.setFont(font, 9)
            for i, text in enumerate(texts):
                page.drawString(x, feet[-1] - 40 - 13 * i, text)
        page.drawString(40, feet[-1] - 110, "The samples were taken at the quay.")

    path = tmp_path / "report.pdf"
    rows = in_runs(path, 14, YEARS[:7], size=6, step=9, missing=True, more=more)
    doc = doctwill.load(path)
    assert doc.metadata["ordered_table_pages"] == [1]
    assert tables(doc.content)[0] == rows
    words = " ".join(word for word in doc.content.replace("*", "").split() if word not in ("|", "---"))
    assert " ".join(f"{label} {value}" for label, value in labels.items()) in words, doc.content


def test_short_lines_below_a_table_stay_lines(tmp_path):
    """Each line of a verse is a paragraph of its own and no half of a cell with two lines."""
    path = tmp_path / "verse.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 8)
    rows = [[f"Crate {i:02}", f"Store {i + 5}", str(32000 + i), f"Dock {i + 1}"] for i in range(9)]
    for i, row in enumerate(rows):
        for x, value in zip([40, 205, 320, 427], row, strict=True):
            page.drawString(x, 698 - 38 * i, value)
            if x in (40, 320):
                page.drawString(x, 688 - 38 * i, "Check clearance" if x == 40 else "($2.15)")
    verse = [
        "For every day that comes,",
        "For all the friends I have,",
        "For words that I may say",
        "On good days.",
    ]
    for i, line in enumerate(verse):
        page.drawString(40, 290 - 11 * i, line)
    page.save()
    doc = doctwill.load(path)
    whole = [[f"{row[0]} Check clearance", row[1], f"{row[2]} ($2.15)", row[3]] for row in rows]
    assert tables(doc.content) == [whole]
    assert [line for line in doc.content.splitlines() if line in verse] == verse


@pytest.mark.parametrize("step", [10, 14, 20])
def test_labels_painted_after_all_values_stand_in_their_rows(tmp_path, step):
    """The labels are painted in a pass of their own, and some rows lack a value. The text at the right of
    the table is none of its labels."""
    path = tmp_path / "statement.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 8)
    names = [
        "Income from ships",
        "Income from land",
        "Wages",
        "Repairs",
        "Fuel and oil",
        "Other costs",
        "Taxes",
        "Profit",
    ]
    rows = [
        [name, str(1 + i) if i % 3 != 1 else "", f"{17 + i},{310 + 7 * i}", f"{21 + i},{118 + 9 * i}"]
        for i, name in enumerate(names)
    ]
    for i, row in enumerate(rows):
        for x, value in zip([200, 260, 330], row[1:], strict=True):
            page.drawString(x, 700 - step * i, value)
    for i, name in enumerate(names):
        page.drawString(40, 700 - step * i, name)
    text = [
        "The ships of the company",
        "were at sea for the whole",
        "year but for a few weeks",
        "in the spring.",
    ]
    for i, line in enumerate(text):
        page.drawString(440, 697 - 11 * i, line)
    page.save()
    content = doctwill.load(path).content
    assert tables(content) == [rows]
    assert " ".join(text) in " ".join(content.split())


@pytest.mark.parametrize("names_first", [True, False])
@pytest.mark.parametrize("group", [2, 4, 7])
def test_a_budget_painted_in_groups_of_rows_below_a_ruled_table_keeps_them(tmp_path, group, names_first):
    """The names of a group of rows are painted one after the other, and their values before or behind them.
    Neither the order of the paint nor that of the columns has whole rows."""
    path = tmp_path / "budget.pdf"
    page = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 9)
    for i in range(4):
        page.line(72, 740 - 14 * i, 500, 740 - 14 * i)
    for x in (72, 200, 350, 500):
        page.line(x, 740, x, 698)
    for i, row in enumerate([["Bus", "Seats", "Year"], ["North", "44", "2019"], ["South", "52", "2021"]]):
        for x, text in zip((76, 204, 354), row, strict=True):
            page.drawString(x, 730 - 14 * i, text)
    rows = {
        "Growth of the town": ["2.50%", "2.75%", "3.00%"],
        "Hours on the road": ["4,529.00", "4,630.00", "7,020.00"],
        "Costs of an hour": ["97.50", "104.00", "113.69"],
        "Costs of all hours": ["441,577.50", "471,016.00", "798,100.00"],
        "Rent of the halls": ["12,300.00", "14,200.00", "15,100.00"],
        "Fuel and oil": ["1,066.00", "1,097.00", "1,125.20"],
        "All costs": ["454,943.50", "486,313.00", "814,325.20"],
    }
    lines = list(enumerate(rows.items()))
    for start in range(0, len(lines), group):
        names = [(72, i, name) for i, (name, _) in lines[start : start + group]]
        values = [
            (left, i, text)
            for i, (_, texts) in lines[start : start + group]
            for x, value in zip((260, 330, 400), texts, strict=True)
            for left, text in ((x, "$"), (x + 60 - 5 * len(value), value))
        ]
        for x, i, text in names + values if names_first else values + names:
            page.drawString(x, 650 - 15 * i, text)
    page.save()
    content = re.sub(r"[|$*]", " ", doctwill.load(path).content)
    lines = [" ".join(line.split()) for line in content.split("\n")]
    for name, values in rows.items():
        row = " ".join(values)
        assert f"{name} {row}" in " ".join(" ".join(lines).split()) or f"{row} {name}" in lines, content
    assert "North 44 2019" in lines


@pytest.mark.parametrize("before", [2, 4])
def test_a_table_painted_between_the_lines_of_a_paragraph_leaves_it_whole(tmp_path, before):
    """The table stands below the text. The rows are read as they were painted, and so are the lines."""
    words = [
        "The runs of the last year were counted at every branch by two people who did",
        "not know the numbers of each other, and only those that both of them had seen",
        "are shown in the table below this text. Where a branch was closed for repairs, the",
        "runs of the neighbouring lane were taken in its place, which is the reason for",
        "the small steps between the first rows of the list and the higher shares of the",
        "branches beside the harbour. No other number was changed after the count.",
    ]
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(tmp_path / "a.pdf"), invariant=1)
    rows = [
        [f"Zone {i}", f"Lane {i + 1}", f"W3-{i:02}", str(1200 + 3 * i), f"{10 + i}.25%"] for i in range(10)
    ]
    for i, line in enumerate(words):
        if i == before:
            canvas.setFont("Helvetica", 8)
            for k, row in enumerate(rows):
                for x, text in zip((42, 142, 252, 361, 464), row):
                    canvas.drawString(x, 640 - 15 * k, text)
        canvas.setFont("Helvetica", 11)
        canvas.drawString(42, 740 - 14 * i, line)
    canvas.save()
    doc = doctwill.load(tmp_path / "a.pdf")
    assert " ".join(words) in doc.content.split("\n\n")
    assert tables(doc.content) == [rows]
