"""The heading that a passage carries is the last one before it on the page, and no other."""

import itertools

import doctwill
import pytest
from doctwill.layout import read_layout
from test_pdf_characters import stream, write
from test_pdf_paint import canvas, width

STORY = (
    "the mine at the river sold more ore than in the year before while the works in the north stood still for"
    " most of the summer and the port took in the rest of the metal for the makers of wire and tube"
)
YEARS = ["Main figures of the year", "2026", "2027", "2028", "2029"]
ROWS = ["Output of the mines", "Imports of ore", "Exports of metal", "Sales from stock", "Use in the country"]
COLUMNS = (50, 330, 390, 450, 510)


def lines(count, room, start=0):
    """Lines of running text that fill a column."""
    words = itertools.islice(itertools.cycle(STORY.split()), start, None)
    word = next(words)
    for _ in range(count):
        line = []
        while width(" ".join([*line, word])) < room:
            line.append(word)
            word = next(words)
        yield " ".join(line)


def text(page, x, y, count, room, start=0):
    page.setFont("Helvetica", 10)
    for line in lines(count, room, start):
        page.drawString(x, y, line)
        y -= 12
    return y - 12


def title(page, x, y, words, size=13):
    page.setFont("Helvetica-Bold", size)
    page.drawString(x if x is not None else (612 - len(words) * size * 0.68) / 2, y, words)
    return y - 2 * size


def figures(page, y, first):
    for r, row in enumerate(
        [YEARS, *([name, *(first + 9 * r + k for k in range(4))] for r, name in enumerate(ROWS))]
    ):
        page.setFont("Helvetica-Bold" if r == 0 else "Helvetica", 10)
        for x, value in zip(COLUMNS, row, strict=True):
            page.drawString(x, y, str(value))
        y -= 12
    return y - 12


def tagged(path, pages):
    """Pages whose tags name the role of each text. A page is its lines and its elements in reading order. An
    element is a tag with other elements or with runs of text: x, y, size, bold, words."""
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 5 0 R/MarkInfo<</Marked true>>>>",
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        4: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>",
        5: b"<</Type/StructTreeRoot/K 6 0 R>>",
    }
    numbers, sheets, body = itertools.count(10), [], []
    for drawn, elements in pages:
        sheet, marks, content = next(numbers), itertools.count(), [drawn]

        def add(tag, inner, parent, sheet=sheet, marks=marks, content=content):
            number = next(numbers)
            if isinstance(inner[0][0], str):
                kids = f"[{' '.join(f'{add(*part, number)} 0 R' for part in inner)}]"
            else:
                kids = next(marks)
                shown = (
                    f"BT /{'FB'[bold]} {size} Tf {x} {y} Td ({words}) Tj ET"
                    for x, y, size, bold, words in inner
                )
                content.append(f"/{tag}<</MCID {kids}>>BDC {' '.join(shown)} EMC")
            objects[number] = f"<</Type/StructElem/S/{tag}/P {parent} 0 R/Pg {sheet} 0 R/K {kids}>>".encode()
            return number

        body += [f"{add(*element, 6)} 0 R" for element in elements]
        objects[inside := next(numbers)] = stream("\n".join(content).encode())
        fonts = "/Resources<</Font<</F 3 0 R/B 4 0 R>>>>/MediaBox[0 0 612 792]"
        objects[sheet] = f"<</Type/Page/Parent 2 0 R/Contents {inside} 0 R{fonts}>>".encode()
        sheets.append(f"{sheet} 0 R")
    objects[2] = f"<</Type/Pages/Count {len(sheets)}/Kids[{' '.join(sheets)}]>>".encode()
    objects[6] = f"<</Type/StructElem/S/Document/P 5 0 R/K[{' '.join(body)}]>>".encode()
    return write(path, dict(sorted(objects.items())))


def paragraph(y, count, room=510, start=0, last=None, lead=""):
    """A tagged paragraph. Its last line can be short and its first words bold."""
    found = [[45, y - 11 * n, 10, False, line] for n, line in enumerate(lines(count, room, start))]
    if last:
        found[-1][4] = next(lines(1, last, start + 3))
    if lead:
        found[0][4] = next(lines(1, room - width(lead) - 12 if count > 1 or not last else last, start))
        found[0][0] += round(width(lead)) + 8
        found.insert(0, [45, y, 10, True, lead])
    return "P", found


def table(y, columns, rows, right=False):
    """A tagged table. Its values can end below each other."""
    found = []
    for r, row in enumerate(rows):
        places = (
            x - (round(width(str(v))) if right and c else 0)
            for c, (x, v) in enumerate(zip(columns, row, strict=True))
        )
        cells = [
            ("TD" if r else "TH", [(x, y - 11 * r, 10, not r, v)]) for x, v in zip(places, row, strict=True)
        ]
        found.append(("TR", cells))
    return "Table", found


def headings(path, words):
    """The headings above the passages that hold some words, from the outermost to the innermost."""
    graph = read_layout(path)
    names = {b.id: b for b in graph.blocks}
    found = []
    for block in graph.blocks:
        if words in block.text and block.kind != "heading":
            above, at = [], names.get(block.parent)
            while at is not None:
                above.insert(0, at.text)
                at = names.get(at.parent)
            found.append(above)
    return found


@pytest.mark.parametrize("beside", ["", "12", "both"])
def test_a_title_in_the_middle_of_a_page_heads_the_table_below(tmp_path, beside):
    page = canvas(tmp_path / "metals.pdf")
    y = title(page, None, 740, "Metals of the country", 24)
    figures(page, text(page, 50, y, 6, 510), 100)
    page.showPage()
    y = title(page, None, 740, "Tin")
    if beside:
        # A number or a date on the line of the title is no column.
        page.setFont("Helvetica", 9)
        page.drawString(50, 740, "12")
    if beside == "both":
        # Neither are two texts side by side below it.
        text(page, 50, y, 8, 240)
        y = text(page, 320, y, 8, 240, 5)
    figures(page, text(page, 50, y, 6, 510, 3), 500)
    page.save()
    assert headings(tmp_path / "metals.pdf", "500") == [["Metals of the country", "Tin"]]
    (passage,) = (
        c["text"] for c in doctwill.convert(tmp_path / "metals.pdf", to="chunks") if "| 500 |" in c["text"]
    )
    assert "Tin" in passage.partition("|")[0]
    (item,) = doctwill.ingest(tmp_path / "metals.pdf")
    found = [(p, u) for p in item.chunks for u in p.units]
    (unit,) = (u["text"] for p, u in found if "500" in p["text"][slice(*u["span"])])
    assert "Tin" in unit


def test_a_heading_of_the_right_column_does_not_head_the_text_below_both_columns(tmp_path):
    page = canvas(tmp_path / "columns.pdf")
    y = title(page, None, 740, "Review of the year", 24)
    text(page, 50, y, 30, 240)
    below = text(page, 320, y, 12, 240, 5)
    end = text(page, 320, title(page, 320, below, "Exports"), 14, 240, 9)
    page.setFont("Helvetica", 10)
    for n, line in enumerate(lines(4, 510, 2)):
        page.drawString(50, end - 60 - 12 * n, line if n else "Below " + line[: len(line) * 9 // 10])
    page.showPage()
    # The column goes on.
    page.setFont("Helvetica", 10)
    page.drawString(50, 740, "Later sales went to the ports of the south.")
    page.save()
    assert headings(tmp_path / "columns.pdf", "Below") == [["Review of the year"]]
    assert headings(tmp_path / "columns.pdf", "Later") == [["Review of the year", "Exports"]]
    assert headings(tmp_path / "columns.pdf", "summer")[-2][-1] == "Exports"


def test_a_title_keeps_the_level_of_its_tag_beside_a_ruled_table(tmp_path):
    pages = []
    for n, name in enumerate(["COPPER", "TIN", "ZINC"]):
        values = [
            YEARS,
            *([row, *(100 * n + 9 * r + k + 100 for k in range(4))] for r, row in enumerate(ROWS)),
        ]
        drawn = [f"40 {609 - 11 * r} m 560 {609 - 11 * r} l S" for r in range(7)]
        drawn += [f"{x - 10} 609 m {x - 10} 543 l S" for x in (*COLUMNS, 570)]
        above = [
            ("H1", [(280, 747, 12, True, name)]),
            paragraph(720, 6),
            ("H2", [(45, 630, 10, True, "Table 4. The year")]),
        ]
        below = [("H2", [(45, 525, 10, False, "Source: the office for metals.")]), paragraph(500, 5, start=4)]
        # Only the second page has a table with lines.
        pages.append(("\n".join(drawn) if n == 1 else "", [*above, table(600, COLUMNS, values), *below]))
    path = tagged(tmp_path / "tagged.pdf", pages)
    assert [headings(path, f"| {first} |")[0][0] for first in (100, 200, 300)] == ["COPPER", "TIN", "ZINC"]
    # The caption and the source of the table with lines are no headings, whatever their tags say.
    blocks = doctwill.load(path)._compat_blocks(plain=True)
    around = [
        kind
        for _, kind, _, place, words in blocks
        if place["page"] == 2 and ("Table 4." in words or "Source:" in words)
    ]
    assert len(around) == 2 and "heading" not in around


@pytest.mark.parametrize("apart", [False, True], ids=["one tag", "a tag for each line"])
def test_a_title_of_two_lines_keeps_the_level_of_its_tag(tmp_path, apart):
    # Its letters alone would make it a title of the first level.
    lines = [(45, 747, 18, True, "Metals that the Ports"), (45, 725, 18, True, "of the North Sold")]
    title = [("H3", lines[:1]), ("H2", lines[1:])] if apart else [("H3", lines)]
    pages = [[("H1", [(45, 747, 18, True, "COPPER")]), paragraph(720, 6)], [*title, paragraph(700, 6)]]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page) for page in pages])).content
    assert [line for line in content.split("\n") if line.startswith("#")] == [
        "# COPPER",
        "### Metals that the Ports of the North Sold",
    ]


def test_items_that_the_tags_call_headings_are_items(tmp_path):
    items = ["Bread for the villages", "Wheels for the mills", "Letters for the port"]
    titles = [("H1", [(45, 747 - 24 * n, 18, True, f"- {words}")]) for n, words in enumerate(items)]
    page = [*titles, paragraph(640, 6)]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page)])).content
    assert "#" not in content
    assert [line for line in content.split("\n") if line.startswith("- ")] == [
        f"- **{words}**" for words in items
    ]


def test_every_line_of_an_item_that_the_tags_call_a_heading_is_the_item(tmp_path):
    lines = [
        (45, 747, "- The council of the port asks that"),
        (60, 725, "nobody pays for the bread"),
        (45, 703, "- Letters for the ships that leave in the winter"),
        (45, 660, "Harbour"),
    ]
    page = [*(("H1", [(x, y, 18, True, words)]) for x, y, words in lines), paragraph(630, 6)]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page)])).content
    items = ["The council of the port asks that nobody pays for the bread", lines[2][2][2:]]
    assert content.startswith(f"- **{items[0]}**\n- **{items[1]}**\n\n# Harbour\n")


def test_an_item_with_a_plain_sign_and_a_bold_text_is_one_item(tmp_path):
    lines = [
        [(45, 747, False, "\\225"), (60, 747, True, "The council asks that nobody has to pay for the")],
        [(60, 725, True, "bread that the mills send")],
        [(45, 703, False, "\\225"), (60, 703, True, "Letters for the ships")],
    ]
    runs = [(x, y, 18, bold, words) for line in lines for x, y, bold, words in line]
    page = [("H1", runs), paragraph(660, 6)]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page)])).content
    first, on, second = (line[-1][-1] for line in lines)
    assert content.startswith(f"- **{first} {on}**\n- **{second}**\n")
    assert "#" not in content


@pytest.mark.parametrize("size", [10, 14])
def test_a_numbered_title_that_the_tags_call_an_item_is_a_title(tmp_path, size):
    """Word writes a numbered title that has no style of its own as an item. One with a sign, one right
    below another one and an entry of a table of contents stay items."""

    def item(y, sign, words):
        label = ("Lbl", [(45, y, size, True, sign)])
        return "L", [("LI", [label, ("LBody", [(45 + 2.2 * size, y, size, True, words)])])]

    titles = [("2.1.", "Terms of the port"), ("2.2.", "Letters for the mills")]
    page = [
        paragraph(750, 4),
        item(690, *titles[0]),
        paragraph(665, 4),
        item(605, *titles[1]),
        paragraph(580, 4),
        item(520, "\\225", "Bread for the villages"),
        paragraph(495, 4),
        *(item(435 - 1.3 * size * n, f"3.{n + 1}.", words) for n, words in enumerate(ROWS)),
        paragraph(330, 4),
        item(270, "2.3.", "Boats . . . . . . . . . . . . . . . . 9"),
        paragraph(245, 4),
    ]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page)])).content
    found = [line.lstrip("# ") for line in content.split("\n") if line.startswith("#")]
    assert found == [" ".join(title) for title in titles]


@pytest.mark.parametrize("size", [10, 14])
@pytest.mark.parametrize("parts", ["item", "sign and text"])
@pytest.mark.parametrize("below", ["text", "table"])
def test_a_numbered_title_reads_the_same_with_the_tag_of_an_item(tmp_path, size, parts, below):
    """Its second line has no sign, and the first row of a table is as bold as a title is."""
    words = ["Terms on which the council of the lower harbour lets the boats of", "the villages"]
    sign = (45, 690, size, True, "2.3.")
    text = [(45 + 2.2 * size, 690 - 1.2 * size * n, size, True, line) for n, line in enumerate(words)]
    apart = ("LI", [("Lbl", [sign]), ("LBody", text)])
    tags = [("P", [sign, *text]), ("L", [apart if parts == "sign and text" else ("LI", [sign, *text])])]
    rows = [["Year", "Boats"], ["2026", "41"], ["2027", "52"]]
    y = 690 - 3.7 * size
    rest = [table(y, (50, 200), rows), paragraph(y - 60, 4)] if below == "table" else [paragraph(y, 4)]
    as_text, as_item = (
        doctwill.load(tagged(tmp_path / "a.pdf", [("", [paragraph(750, 4), tag, *rest])])).content
        for tag in tags
    )
    assert as_item == as_text and f"2.3. {' '.join(words)}" in as_item


@pytest.mark.parametrize("foot", ["", "9", "Report of the council"])
@pytest.mark.parametrize("bold", [False, True])
def test_a_numbered_item_at_the_foot_of_a_page_is_no_title(tmp_path, bold, foot):
    """No text of the page stands below it. In a report with numbered paragraphs the number is bold."""
    words = "The boats of the villages"
    item = ("L", [("LI", [(45, 200, 10, True, "2.3."), (67, 200, 10, bold, words)])])
    page = [paragraph(750, 4), item, *([("P", [(45, 60, 8, False, foot)])] if foot else [])]
    content = doctwill.load(tagged(tmp_path / "a.pdf", [("", page)])).content
    line = next(line for line in content.split("\n") if words in line)
    assert line.lstrip("#") == (f" 2.3. {words}" if bold else f"- **2.3.** {words}")


ADDRESSES = ["www.harbour-council.example", "https://harbour.example/mills", "mills@harbour.example"]


@pytest.mark.parametrize(
    "words",
    [*([line] for line in ADDRESSES), ["\\234 \\214 j \\234"], [" ", " "]],
    ids=[*ADDRESSES, "notes", "blanks"],
)
def test_an_address_and_lone_letters_and_blanks_are_no_title(tmp_path, words):
    """Tags and large letters make titles of them."""

    def line(y, *words):
        return [(45 + 90 * n, y, 16, True, word) for n, word in enumerate(words)]

    page = [paragraph(750, 4), ("H2", line(690, *words)), paragraph(660, 4), ("P", line(600, *words))]
    page += [paragraph(570, 4), ("H2", line(500, "Boats"))]
    content = doctwill.load(tagged(tmp_path / "tagged.pdf", [("", page)])).content
    assert [line for line in content.split("\n") if line.startswith("#")] == ["## Boats"]


def test_a_title_stands_before_the_text_that_runs_across_the_page_below_it(tmp_path):
    def said(y, lead, words):
        return "P", [(45, y, 10, True, lead), (45 + round(width(lead)) + 8, y, 10, False, words)]

    duties = [
        ["Duty: Item", "Number", "Usual trade relations"],
        [" ", " ", "31 December 2026"],
        ["Plates and sheets", "8575.87.8823", "Free."],
    ]
    page = [
        ("P", [(45, 40, 9, False, "Written by the office for metals, room 12, second floor")]),
        ("H1", [(275, 747, 12, True, "TIN PLATE")]),
        ("P", [(197, 725, 10, False, "Figures in tons of metal unless stated otherwise")]),
        paragraph(472, 4, last=200, lead="Output and use:"),
        said(406, "Recycling:", "Old metal came from both parts of the country."),
        said(384, "Sources of the imports:", "Ports of the south."),
        table(351, (54, 300, 440), duties),
        said(296, "Relief:", "14% for mines in the country."),
        said(274, "Stocks of the state:", "None."),
        paragraph(252, 1, lead="Events of the year:"),
        said(230, "Mines of the world:", "See the table."),
        paragraph(219, 1, start=7),
        said(197, "Other metals:", "Lead can stand for tin in some uses."),
    ]
    path = tagged(
        tmp_path / "late.pdf",
        [("", [("H1", [(270, 747, 12, True, "COPPER")]), paragraph(720, 3)]), ("", page)],
    )
    # Each line starts at the margin, and the title alone in the middle.
    assert headings(path, "Old metal") == headings(path, "8575.87.8823") == [["TIN PLATE"]]
    (passage,) = (c["text"] for c in doctwill.convert(path, to="chunks") if "8575.87.8823" in c["text"])
    copper, _, tin = passage.partition("\n# TIN PLATE\n")
    assert (
        "8575.87.8823" in tin
        and "Old metal" in tin
        and "COPPER" not in tin
        and copper.startswith("# COPPER\n")
    )


def test_a_title_does_not_pass_the_line_at_the_foot_of_two_facing_pages(tmp_path):
    page = canvas(tmp_path / "facing.pdf")
    page.setPageSize((1224, 792))
    title(page, 60, 700, "A WALK ALONG", 30)
    title(page, 60, 664, "THE LOWER RIVER", 30)
    title(page, 60, 30, "18", 9)
    page.setFont("Helvetica", 9)
    page.drawString(74, 30, "| Summer | the letters of the valley")
    page.drawString(1100, 30, "The valley |")
    title(page, 1150, 30, "19", 9)
    page.setFont("Times-Italic", 9)
    page.drawString(60, 640, "told by the clerk of the harbour")
    y = text(page, 660, 700, 14, 160, 17)
    title(page, 660, y - 8, "The mills of the lower", 12)
    title(page, 660, y - 22, "river and their wheels", 12)
    text(page, 660, y - 40, 32, 160, 25)
    y = text(page, 840, 700, 22, 160, 31)
    title(page, 840, y - 8, "Bread of the nine villages", 12)
    text(page, 840, y - 26, 26, 160, 5)
    page.save()
    content = doctwill.load(tmp_path / "facing.pdf").content
    places = [
        content.index(words) for words in ("A WALK", next(lines(1, 160, 17)), "The mills of", "Bread of")
    ]
    assert places == sorted(places)


def test_a_list_of_contents_does_not_draw_a_title_to_itself(tmp_path):
    page = canvas(tmp_path / "contents.pdf")
    names = ["Changes of the year", "Teams and drivers", "Calendar of all races"]
    y = title(page, 50, 740, "Contents")
    page.setFont("Helvetica-Bold", 10)
    for name in names:
        page.drawString(60, y, name)
        y -= 26
    # The last section stands on another page.
    for n, name in enumerate(names[:2]):
        y = text(page, 50, title(page, 50, y - 14, name), 4, 480, 11 * n)
    page.save()
    blocks = doctwill.load(tmp_path / "contents.pdf")._compat_blocks(plain=True)
    shown = [(kind, words.strip("#* ")) for _, kind, _, _, words in blocks]
    for n, name in enumerate(names[:2]):
        kind, words = shown[shown.index(("heading", name)) + 1]
        assert kind == "text" and words.startswith(next(lines(1, 480, 11 * n))[:30])
