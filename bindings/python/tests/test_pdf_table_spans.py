"""Tables that the tags of a PDF state: their cells, their names and the text around them."""

import re

import doctwill
import pytest
from test_pdf_characters import stream, write

PAGES = (3, 4)
X = (60, 190, 270, 350, 430, 510)


def tagged(path, pages, attributes="/A<</O/Table{}>>", extra=None, head=0, after=(), outer=12):
    """A tagged table. Each page is a list of rows, and a row a list of (tag, column, text, spans).

    A row of artifacts is printed, but the tags do not hold it. The first `head` rows stand in a THead.
    `after` has paragraphs of the first page that the tags put behind the table, wherever they stand: each
    is a list of runs (x, y, text) in one marked-content sequence, with a font size that is not 9 behind them.
    `outer` is the element of the document that holds the table.
    """
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]>>"
        % (len(pages), b" ".join(b"%d 0 R" % n for n in PAGES[: len(pages)])),
        7: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        **(extra or {}),
    }
    number, table, body = 20, [], [f"{outer} 0 R"]
    for page, rows in zip(PAGES, pages, strict=False):
        content, mark = [], 0
        for r, row in enumerate(rows):
            at, number, cells = number, number + 1, []
            for tag, column, text, spans in row:
                lines = [
                    f"BT /F 9 Tf {X[column]} {700 - 18 * r - 10 * n} Td ({line}) Tj ET"
                    for n, line in enumerate(text.split("\n"))
                ]
                if tag.startswith("Artifact"):
                    content.append(f"/{tag} {' '.join(lines)} EMC")
                    continue
                content.append(f"/{tag}<</MCID {mark}>>BDC {' '.join(lines)} EMC")
                stated = attributes.format(spans) if spans else ""
                objects[number] = (
                    f"<</Type/StructElem/S/{tag}/P {at} 0 R/Pg {page} 0 R/K {mark}{stated}>>".encode()
                )
                cells.append(f"{number} 0 R")
                number, mark = number + 1, mark + 1
            if cells or not row:
                objects[at] = f"<</Type/StructElem/S/TR/P 12 0 R/K[{' '.join(cells)}]>>".encode()
                table.append(f"{at} 0 R")
        for runs in after if page == PAGES[0] else ():
            lines = [f"BT /F {(*size, 9)[0]} Tf {x} {y} Td ({text}) Tj ET" for x, y, text, *size in runs]
            content.append(f"/P<</MCID {mark}>>BDC {' '.join(lines)} EMC")
            objects[number] = f"<</Type/StructElem/S/P/P 11 0 R/Pg {page} 0 R/K {mark}>>".encode()
            body.append(f"{number} 0 R")
            number, mark = number + 1, mark + 1
        objects[page] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F 7 0 R>>>>/StructParents %d>>" % (page + 2, page - 3)
        )
        objects[page + 2] = stream("\n".join(content).encode())
    if head:
        objects[13] = f"<</Type/StructElem/S/THead/P 12 0 R/K[{' '.join(table[:head])}]>>".encode()
        objects[14] = f"<</Type/StructElem/S/TBody/P 12 0 R/K[{' '.join(table[head:])}]>>".encode()
        table = ["13 0 R", "14 0 R"]
    objects[12] = f"<</Type/StructElem/S/Table/P 11 0 R/K[{' '.join(table)}]>>".encode()
    objects[11] = f"<</Type/StructElem/S/Document/P 10 0 R/K[{' '.join(body)}]>>".encode()
    return write(path, dict(sorted(objects.items())))


def grid(doc, index=0):
    """The text at every place of a table, also where a merged cell covers it."""
    places = {}
    for cell in doc.tables[index]["cells"]:
        for r in range(cell["row"], cell["row"] + cell["rowspan"]):
            for c in range(cell["column"], cell["column"] + cell["colspan"]):
                places[r, c] = cell["text"]
    return places


def values(rows, first=2):
    """Rows of a label and one value for each of the other columns."""
    return [
        [("TH", 0, f"Depot {name}", ""), *(("TD", c, f"{n}{c}.5", "") for c in range(1, 5))]
        for n, name in enumerate(rows, first)
    ]


GROUPED = [
    [("TH", 0, "Region", "/RowSpan 2"), ("TH", 1, "Winter", "/ColSpan 2"), ("TH", 3, "Summer", "/ColSpan 2")],
    [("TH", 1, "Coal", ""), ("TH", 2, "Gas", ""), ("TH", 3, "Peat", ""), ("TH", 4, "Wood", "")],
    *values(["Aldby", "Barrow", "Corley"]),
]


@pytest.mark.parametrize(
    "attributes",
    [
        "/A<</O/Table{}>>",
        "/A[<</O/Layout/Placement/Block>>0<</O/Table/Scope/Column>><</O/Table{}>>1]",
    ],
)
def test_a_value_stands_below_its_group_and_its_name(tmp_path, attributes):
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [GROUPED], attributes), include_table_cells=True)
    at = grid(doc)
    assert [at[1, c] for c in range(1, 6)] == ["Region", "Winter", "Winter", "Summer", "Summer"]
    assert [at[2, c] for c in range(1, 6)] == ["Region", "Coal", "Gas", "Peat", "Wood"]
    assert [at[4, c] for c in range(1, 6)] == ["Depot Barrow", "31.5", "32.5", "33.5", "34.5"]
    assert '<th rowspan="2">Region</th><th colspan="2">Winter</th><th colspan="2">Summer</th>' in doc.content
    assert "<tr><th>Coal</th><th>Gas</th><th>Peat</th><th>Wood</th></tr>" in doc.content
    assert doc.tables[0]["headers"][3] == "Summer / Peat"


def unit_of(path, value):
    """The search unit that holds a value."""
    packets = next(iter(doctwill.ingest(path))).chunks
    texts = [unit["excerpt"] or unit["text"] for packet in packets for unit in packet.units]
    return next(text for text in texts if value in text)


def test_search_units_name_the_group_of_a_value(tmp_path):
    text = unit_of(tagged(tmp_path / "a.pdf", [GROUPED]), "33.5")
    assert "Summer" in text and "Peat" in text


def test_a_label_that_reaches_over_the_page_break_keeps_the_columns(tmp_path):
    def row(name, n, label=None):
        cells = [("TD", 1, name, ""), *(("TD", c, f"{n}{c}.5", "") for c in range(2, 5))]
        return [("TH", 0, label, "/RowSpan 4"), *cells] if label else cells

    header = [("TH", c, name, "") for c, name in enumerate(["Region", "Depot", "Coal", "Gas", "Peat"])]
    pages = [
        [header, row("Aldby", 2, "North"), row("Barrow", 3)],
        [row("Corley", 4), row("Denham", 5), row("Elmley", 6, "South")],
    ]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", pages), include_table_cells=True)
    first = grid(doc)
    assert [first[3, c] for c in range(1, 6)] == ["North", "Barrow", "32.5", "33.5", "34.5"]
    # The label ends two rows below the break. Its place stays empty there.
    assert rows_of(doc) == [
        ["", "Corley", "42.5", "43.5", "44.5"],
        ["", "Denham", "52.5", "53.5", "54.5"],
        ["South", "Elmley", "62.5", "63.5", "64.5"],
    ]


def test_covered_cells_that_the_tags_write_out_do_not_move_the_values(tmp_path):
    groups = [
        ("TH", 0, "Region", ""),
        ("TH", 1, "Winter", "/ColSpan 2"),
        ("TH", 2, "a", ""),
        ("TH", 3, "Summer", "/ColSpan 2"),
        ("TH", 4, "b", ""),
    ]
    text = doctwill.load(tagged(tmp_path / "a.pdf", [[groups, *values(["Aldby", "Barrow"])]])).content
    assert re.search(r"\| Region \| Winter \| a \| Summer \| b \|", text), text
    assert re.search(r"Depot Aldby\*{0,2} \| 21.5 \| 22.5 \| 23.5 \| 24.5 \|", text), text


@pytest.mark.parametrize(
    "spans", ["/ColSpan 2147483647", "/ColSpan 99999/RowSpan 99999", "/ColSpan -3", "/RowSpan 0"]
)
def test_an_absurd_span_costs_no_text(tmp_path, spans):
    rows = [[("TH", 0, "Region", spans), *GROUPED[1]], *values(["Aldby", "Barrow"])]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [rows]))
    assert all(word in doc.content for word in ("Region", "Wood", "Depot Barrow", "34.5"))
    assert len(doc.content) < 5000


def rows_of(doc):
    lines = [line for line in doc.content.split("\n") if line.startswith("|") and "---" not in line]
    return [[cell.strip(" *") for cell in line.strip("|").split("|")] for line in lines]


def test_a_row_without_its_empty_cells_keeps_its_values_in_their_columns(tmp_path):
    """Chrome leaves an empty cell out of the tags."""
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    full = [("TD", 0, "Aldby", ""), *(("TD", c, f"2{c}.5", "") for c in range(1, 5))]
    table = [
        header,
        full,
        [("TD", 0, "Barrow", ""), ("TD", 2, "32.5", ""), ("TD", 4, "34.5", "")],
        [("TD", 0, "Corley", ""), ("TD", 3, "43.5", "")],
        [("TD", 0, "All depots", "")],
        [("TD", 0, "Denham", ""), ("TD", 1, "51.5", ""), ("TD", 2, "52.5", ""), ("TD", 3, "53.5", "")],
        [("TD", 4, "64.5", "")],
    ]
    assert rows_of(doctwill.load(tagged(tmp_path / "a.pdf", [table]))) == [
        ["Depot", "Coal", "Gas", "Peat", "Wood"],
        ["Aldby", "21.5", "22.5", "23.5", "24.5"],
        ["Barrow", "", "32.5", "", "34.5"],
        ["Corley", "", "", "43.5", ""],
        ["All depots", "", "", "", ""],
        ["Denham", "51.5", "52.5", "53.5", ""],
        ["", "", "", "", "64.5"],
    ]


def test_an_empty_corner_that_the_tags_leave_out_does_not_move_the_names(tmp_path):
    header = [("TH", c, name, "") for c, name in enumerate(["", "Coal", "Gas", "Peat", "Wood"]) if name]
    table = [header, *values(["Aldby", "Barrow"])]
    rows = rows_of(doctwill.load(tagged(tmp_path / "a.pdf", [table])))
    assert rows[0] == ["", "Coal", "Gas", "Peat", "Wood"]
    assert rows[1] == ["Depot Aldby", "21.5", "22.5", "23.5", "24.5"]


def test_columns_are_found_where_no_row_is_complete(tmp_path):
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    later = [
        [("TD", 0, "Barrow", ""), ("TD", 2, "32.5", ""), ("TD", 4, "34.5", "")],
        [("TD", 0, "Corley", ""), ("TD", 1, "41.5", ""), ("TD", 3, "43.5", "")],
    ]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[header, *values(["Aldby", "Boxley"])], later]))
    rows = rows_of(doc)
    assert ["Barrow", "", "32.5", "", "34.5"] in rows and ["Corley", "41.5", "", "43.5", ""] in rows, rows


def test_a_cell_keeps_every_line_of_its_text(tmp_path):
    """One marked-content sequence can hold several lines."""
    table = [
        [("TH", 0, "Depot", ""), ("TH", 1, "Coal\nin tonnes\nper week", ""), ("TH", 2, "Gas\nin litres", "")],
        [("TD", 0, "Aldby\nby the river", ""), ("TD", 1, "21.5", ""), ("TD", 2, "22.5", "")],
        [("TD", 0, "Barrow", ""), ("TD", 1, "31.5", ""), ("TD", 2, "32.5", "")],
    ]
    # The rows of the helper stand 18 points apart: an empty row makes room for the third line.
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[table[0], [], table[1], [], table[2]]]))
    assert [row for row in rows_of(doc) if any(row)] == [
        ["Depot", "Coal in tonnes per week", "Gas in litres"],
        ["Aldby by the river", "21.5", "22.5"],
        ["Barrow", "31.5", "32.5"],
    ]
    assert doc.content.count("tonnes") == 1 and doc.content.count("river") == 1


def test_the_place_of_a_table_holds_all_its_cells(tmp_path):
    """The cell beside a high one begins far above its last line. It stands in no next column of the page."""
    high = "\n".join(f"line {n} of the notes" for n in range(1, 9))
    rows = [
        [("TH", 0, "Depot", ""), ("TH", 1, "Coal", ""), ("TH", 2, "Gas", "")],
        [("TD", 0, high, ""), ("TD", 1, "21.5", ""), ("TD", 2, "22.5", "")],
        *([] for _ in range(5)),
        [("TD", 0, "Barrow", ""), ("TD", 1, "31.5", ""), ("TD", 2, "32.5", "")],
    ]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [rows]))
    places = [
        doc.metadata["block_boxes"][str(n)]
        for n, block in enumerate(doc.blocks)
        if block["kind"].startswith("table")
    ]
    assert places
    for left, top, right, bottom in places:
        # From "Depot" to the last value.
        assert left <= X[0] and right > X[2] + 10
        assert top < 792 - 700 and bottom > 792 - (700 - 18 * 7) - 1


def test_a_wide_gap_between_two_columns_does_not_make_the_tags_wrong(tmp_path):
    """The cells of a row stand side by side by nature. The remark stands at the top of the page, and the tags
    put it last."""
    names = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby", "Garton", "Hexham"]
    header = [("TH", 0, "Depot", ""), ("TH", 5, "Opened", "")]
    rows = [[("TD", 0, name, ""), ("TD", 5, f"19{n}4", "")] for n, name in enumerate(names)]
    remark = [(430, 750, "Remark of the printer")]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[header, *rows]], after=[remark]))
    assert rows_of(doc) == [["Depot", "Opened"], *([name, f"19{n}4"] for n, name in enumerate(names))]
    assert doc.content.index("Remark") > doc.content.index("1974")


def test_a_paragraph_with_wide_blanks_keeps_its_lines(tmp_path):
    """A blank in the same place of all lines makes the page look like one with two columns."""
    lines = [
        ("The {} has set it", "with the other boards"),
        ("in May for all depot", "and for every quarry,"),
        ("sites near the coast", "where the ships call,"),
        ("and in the old ports", "as the members asked."),
    ]
    courier = {7: b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>"}
    names = ["board", "guild", "court", "union"]
    # At 12 points each letter takes 7.2: twenty letters, a blank of three and the other part.
    paragraphs = [
        [
            run
            for r, (a, b) in enumerate(lines)
            for run in ((60, 640 - 80 * n - 14 * r, a.format(name), 12), (226, 640 - 80 * n - 14 * r, b, 12))
        ]
        for n, name in enumerate(names)
    ]
    table = [[("TH", 0, "Depot", ""), ("TH", 2, "Coal", "")], [("TD", 0, "Aldby", ""), ("TD", 2, "21.5", "")]]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [table], extra=courier, after=paragraphs))
    words = " ".join(doc.content.split())
    for name in names:
        assert " ".join(f"{a} {b}" for a, b in lines).format(name) in words, doc.content


def test_a_page_in_one_sequence_keeps_its_rows(tmp_path):
    """Some files mark a whole page as one sequence. Its order says nothing about the columns of a table."""
    names = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby", "Garton", "Hexham"]
    rows = [
        ("Depot", "Coal", "Gas", "Peat"),
        *((name, f"{n}1.5", f"{n}2.5", f"{n}3.5") for n, name in enumerate(names)),
    ]
    runs = [(60 + 120 * c, 640 - 16 * r, text) for r, row in enumerate(rows) for c, text in enumerate(row)]
    plain = {10: b"<</Type/StructTreeRoot>>"}
    pages = [
        tagged(tmp_path / f"{x}.pdf", [[]], extra=extra, after=[runs])
        for x, extra in (("a", None), ("b", plain))
    ]
    a, b = (doctwill.load(page).content for page in pages)
    assert rows_of(doctwill.load(pages[0]))[1] == ["Aldby", "01.5", "02.5", "03.5"], a
    assert a == b


def test_a_later_part_without_names_is_still_a_table(tmp_path):
    """Markdown has a rule below the first row. Without it the rows are text."""
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    pages = [[header, *values(["Aldby", "Barrow"])], values(["Corley", "Denham"], 6)]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", pages, head=1))
    assert "\\|" not in doc.content
    lines = [line for line in doc.content.split("\n") if line.startswith("|")]
    assert [n for n, line in enumerate(lines) if "---" in line] == [1, 5]
    assert ["Depot Corley", "61.5", "62.5", "63.5", "64.5"] in rows_of(doc)


def test_a_second_row_of_names_stays_in_the_table(tmp_path):
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    units = [("TH", c, name, "") for c, name in enumerate(["", "tonnes", "litres", "bales", "cords"])]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[header, units, *values(["Aldby"])]], head=2))
    lines = [line for line in doc.content.split("\n") if "|" in line]
    assert lines[0].startswith("| Depot | Coal |") and not lines[1].strip(" |:-"), lines
    assert rows_of(doc)[1] == ["", "tonnes", "litres", "bales", "cords"]


@pytest.mark.parametrize(
    "rows", [["The board met in May and in June."], ["Decisions", "The board met in May and in June."]]
)
def test_a_frame_around_text_is_no_table(tmp_path, rows):
    table = [[("TD", 0, text, "")] for text in rows]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [table], after=[[(60, 600, "Below the frame.")]]))
    assert "|" not in doc.content and not doc.tables
    assert doc.content.split() == " ".join([*rows, "Below the frame."]).split()


@pytest.mark.parametrize("marked", [False, True])
def test_table_tags_without_matching_words_do_not_print_empty_rows(tmp_path, marked):
    # A cover page can have the tags of many tables but none of the text of their cells.
    empty = [("TD", c, "", "") for c in range(5)]
    title = "Maintenance schedule for the current year."
    rows = [empty] * 30
    if not marked:
        rows = [[("Artifact", 0, title, "")], *rows]
    after = [[(60, 740, title)]] if marked else []
    path = tagged(tmp_path / "cover.pdf", [rows], after=after)
    doc = doctwill.load(path, max_output_bytes=256)
    assert not doc.tables
    assert "|" not in doc.content and title in doc.content
    assert doctwill.convert(path) == doc.content
    (result,) = doctwill.ingest(path)
    assert result.status == "ok"
    assert not any("|" in chunk["text"] for chunk in result.chunks)


def test_a_missing_table_does_not_turn_two_lists_into_a_replacement_table(tmp_path):
    # The printed paragraphs are separate from the table in the structure
    # tree. The second column follows the first in the reading order.
    blank = [("TD", c, "", "") for c in range(3)]
    paragraphs = [
        [(x, 720 - 19 * i, f"{name}{i}")]
        for x, name in [(52, "Service "), (302, "Step 0-")]
        for i in range(4)
    ]
    path = tagged(tmp_path / "lists.pdf", [[blank] * 6], after=paragraphs)
    doc = doctwill.load(path)
    assert "|" not in doc.content
    assert doc.content.split() == [word for line in paragraphs for word in line[0][2].split()]


def test_a_tagged_form_with_a_heading_keeps_its_empty_rows(tmp_path):
    names = ["Station", "Start", "End", "Notes"]
    header = [("TH", c, name, "") for c, name in enumerate(names)]
    empty = [("TD", c, "", "") for c in range(len(names))]
    doc = doctwill.load(tagged(tmp_path / "log.pdf", [[header, *([empty] * 15)]]))
    assert rows_of(doc) == [names, *([[""] * len(names)] * 15)]


def test_table_tags_of_another_page_do_not_hide_the_real_rows(tmp_path):
    empty = [("TD", c, "", "") for c in range(5)]
    path = tagged(tmp_path / "schedule.pdf", [[empty] * 20, GROUPED], after=[[(60, 740, "Annual report.")]])
    doc = doctwill.load(path, include_table_cells=True)
    assert "Annual report." in doc.content
    assert not any(b["kind"] == "table" and b["source"]["page"] == 1 for b in doc.blocks)
    assert grid(doc)[3, 1] == "Depot Aldby"


def test_a_table_in_a_frame_is_a_table(tmp_path):
    """Some forms put each part of a page into a table of one cell."""
    inner = [
        [("TD", 0, "Currency unit", ""), ("TD", 1, "Dollar", "")],
        [("TD", 0, "Fiscal year", ""), ("TD", 1, "2015", "")],
    ]
    objects = {
        15: b"<</Type/StructElem/S/Table/P 11 0 R/K 16 0 R>>",
        16: b"<</Type/StructElem/S/TR/P 15 0 R/K 17 0 R>>",
        17: b"<</Type/StructElem/S/TD/P 16 0 R/K 12 0 R>>",
    }
    doc = doctwill.load(
        tagged(tmp_path / "b.pdf", [inner], extra=objects, outer=15, after=[[(60, 600, "Below the frame.")]])
    )
    assert rows_of(doc) == [["Currency unit", "Dollar"], ["Fiscal year", "2015"]], doc.content


def test_a_chinese_mark_in_a_run_of_its_own_stays(tmp_path):
    """Marks are often set closer than their boxes are wide, so the runs overlap a little."""
    runs = ["該標誌是為了提醒使用者", "，", "產品機殼內存在著", "「", "危險電壓", "」", "請勿打開", "。"]
    x, content = 60.0, []
    for n, run in enumerate(runs):
        shown = "".join(f"{ord(c):04X}" for c in run)
        content.append(f"/Span<</MCID {n}>>BDC BT /F 12 Tf {x:.1f} 700 Td <{shown}> Tj ET EMC")
        x += 12 * len(run) - 2
    pairs = "\n".join(f"<{ord(c):04X}> <{ord(c):04X}>" for c in sorted(set("".join(runs))))
    count = pairs.count("\n") + 1
    cmap = f"1 begincodespacerange <0000> <FFFF> endcodespacerange\n{count} beginbfchar\n{pairs}\nendbfchar"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream("\n".join(content).encode()),
        5: b"<</Type/Font/Subtype/Type0/BaseFont/Sample/Encoding/Identity-H/DescendantFonts[9 0 R]"
        b"/ToUnicode 8 0 R>>",
        6: b"<</Type/StructTreeRoot/K 7 0 R>>",
        7: b"<</Type/StructElem/S/P/P 6 0 R/Pg 3 0 R/K[0 1 2 3 4 5 6 7]>>",
        8: stream(cmap.encode()),
        9: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/Sample/DW 1000"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>",
    }
    doc = doctwill.load(write(tmp_path / "a.pdf", objects))
    assert doc.content.strip() == "".join(runs)


def test_columns_without_text_are_no_columns(tmp_path):
    """A title can state more columns than the table has, and a layout can hold empty ones."""
    title = [("TH", 0, "Stocks in winter", "/ColSpan 6")]
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "", "Coal", "Gas"])]
    rows = [
        [("TD", 0, name, ""), ("TD", 1, "", ""), ("TD", 2, f"{n}2.5", ""), ("TD", 3, f"{n}3.5", "")]
        for n, name in enumerate(["Aldby", "Barrow", "Corley"], 2)
    ]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[title, header, *rows]]), include_table_cells=True)
    at = grid(doc)
    assert {c for _, c in at} == {1, 2, 3}
    assert [at[2, c] for c in (1, 2, 3)] == ["Depot", "Coal", "Gas"]
    assert [at[4, c] for c in (1, 2, 3)] == ["Barrow", "32.5", "33.5"]


def test_a_word_divided_at_the_end_of_a_line_stays_one_word(tmp_path):
    header = [
        ("TH", 0, "Depot", ""),
        ("TH", 2, "Un-\nemployment", ""),
        ("TH", 4, "Left-\nand right-hand", ""),
    ]
    rows = [[("TD", 0, "Aldby", ""), ("TD", 2, "21.5", ""), ("TD", 4, "22.5", "")] for _ in range(2)]
    text = doctwill.load(tagged(tmp_path / "a.pdf", [[header, [], *rows]])).content
    assert "Unemployment" in text and "Left- and right-hand" in text, text


def test_lines_that_end_with_a_blank_are_joined_by_one(tmp_path):
    """Word writes the blank at the end of a line."""
    header = [("TH", 0, "Depot", ""), ("TH", 2, "Coal \nin tonnes", ""), ("TH", 4, "Gas", "")]
    rows = [[("TD", 0, "Aldby", ""), ("TD", 2, "21.5", ""), ("TD", 4, "22.5", "")] for _ in range(2)]
    text = doctwill.load(tagged(tmp_path / "a.pdf", [[header, [], *rows]])).content
    assert "Coal in tonnes" in text, text


# LibreOffice does not say what kind of artifact it is, and Typst does.
KINDS = ["Artifact BMC", "Artifact<</Type/Pagination>>BDC"]


def again(kind, rows):
    """Rows that a later page prints again, but that the tags do not hold there."""
    return [[(kind, *cell[1:3], "") for cell in row] for row in rows]


NAMES = [[("TH", c, name, "") for c, name in enumerate(["Depot", "Coal\nmined", "Gas", "Peat", "Wood"])], []]


@pytest.mark.parametrize("kind", KINDS)
@pytest.mark.parametrize("tag", ["TH", "TD"])
def test_a_header_that_the_next_page_prints_again_names_its_columns(tmp_path, tag, kind):
    names = [[(tag, *cell[1:]) for cell in row] for row in NAMES]
    title = [[(KINDS[1], 0, "Coal and gas in the north", "")]]
    later = [*title, *again(kind, names), *values(["Corley", "Denham"], 6)]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[*names, *values(["Aldby", "Barrow"])], later]))
    assert [row for row in rows_of(doc) if any(row)][-3:] == [
        ["Depot", "Coal mined", "Gas", "Peat", "Wood"],
        ["Depot Corley", "61.5", "62.5", "63.5", "64.5"],
        ["Depot Denham", "71.5", "72.5", "73.5", "74.5"],
    ]
    assert doc.content.count("mined") == 2


@pytest.mark.parametrize("kind", KINDS)
def test_a_header_of_two_rows_that_the_next_page_prints_again(tmp_path, kind):
    later = values(["Corley", "Denham"], 6)
    path = tagged(tmp_path / "a.pdf", [GROUPED, [*again(kind, GROUPED[:2]), *later]])
    at = grid(doctwill.load(path, include_table_cells=True), 1)
    assert [at[1, c] for c in range(1, 6)] == ["Region", "Winter", "Winter", "Summer", "Summer"]
    assert [at[2, c] for c in range(1, 6)] == ["Region", "Coal", "Gas", "Peat", "Wood"]
    assert [at[4, c] for c in range(1, 6)] == ["Depot Denham", "71.5", "72.5", "73.5", "74.5"]
    text = unit_of(path, "74.5")
    assert "Summer" in text and "Wood" in text


@pytest.mark.parametrize("kind", KINDS)
def test_other_words_above_a_later_part_are_no_header(tmp_path, kind):
    other = [[("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Oil", "Peat", "Wood"])]]
    later = [*again(kind, other), *values(["Corley", "Denham"], 6)]
    doc = doctwill.load(tagged(tmp_path / "a.pdf", [[*NAMES, *values(["Aldby", "Barrow"])], later]))
    rows = rows_of(doc)
    assert ["Depot Corley", "61.5", "62.5", "63.5", "64.5"] in rows
    assert not any("Oil" in cell for row in rows for cell in row)


def excerpts(path):
    """What each search unit of a file gives to a reader."""
    packets = next(iter(doctwill.ingest(path))).chunks
    return [unit["excerpt"] or unit["text"] for packet in packets for unit in packet.units]


def test_every_unit_ends_with_a_whole_row(tmp_path):
    """The name of a row and all of its values stay together."""
    names = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    title = [("TD", 0, "Stocks of the north", "/ColSpan 5")]
    towns = [
        "Aldby",
        "Barrow",
        "Corley",
        "Denham",
        "Elsdon",
        "Formby",
        "Garton",
        "Hexham",
        "Ilkley",
        "Jarrow",
    ]
    several = 0
    for wide in range(8):
        yard = " and the smaller yard" * (wide % 4) + " in the north" * (wide // 4)
        rows = values([f"{town} yard number {n}{yard}" for n in range(3) for town in towns], 20)
        path = tagged(tmp_path / "a.pdf", [[names, title, *rows]])
        packets = next(iter(doctwill.ingest(path))).chunks
        texts = [packet["text"][slice(*unit["span"])] for packet in packets for unit in packet.units]
        several += len(texts) > 2
        for text in texts:
            assert re.fullmatch(r"\| Depot [^|]+( \| \d+\.5){4} \|", text.split("\n")[-1]), (wide, text)
    assert several


def test_every_unit_of_a_group_of_rows_has_its_title(tmp_path):
    """A title over the whole width names the rows below it, up to the next one."""
    names = [[("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]]
    title = {name: [("TD", 0, f"Stocks of the {name}", "/ColSpan 5")] for name in ("north", "south")}
    towns = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby", "Garton"]
    towns += ["Hexham", "Ilkley", "Jarrow", "Kendal", "Louth", "Malton", "Norton"]
    north = values([f"{town} upper and lower yard" for town in towns], 20)
    south = values([f"{town} harbour and railway yard" for town in towns], 50)
    path = tagged(tmp_path / "a.pdf", [[*names, title["north"], *north, title["south"], *south]])
    texts = excerpts(path)
    assert len(texts) > 1
    for name, other, rows in (("north", "south", north), ("south", "north", south)):
        for value in (row[2][2] for row in rows):
            text = next(text for text in texts if value in text)
            assert title[name][0][2] in text.split(value)[0], text
            assert text.split(value)[0].rfind(title[other][0][2]) < text.split(value)[0].rfind(
                title[name][0][2]
            )


def ruled(path, parts):
    """A page without tags. Each part is a line of text or a table with lines around its cells."""
    y, content = 750, []
    for part in parts:
        if isinstance(part, int):
            y -= part
        elif isinstance(part, str):
            y -= 20
            shown = part.replace("(", r"\(").replace(")", r"\)")
            content.append(f"BT /F 10 Tf 60 {y} Td ({shown}) Tj ET")
            y -= 6
        else:
            for row in part:
                y -= 14
                for c, text in enumerate(row):
                    content.append(
                        f"{60 + 90 * c} {y} 90 14 re S BT /F 9 Tf {63 + 90 * c} {y + 4} Td ({text}) Tj ET"
                    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream("\n".join(content).encode()),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    }
    return write(path, objects)


def stock(first, count=3, more=""):
    """A table of depots whose numbers start with `first`."""
    names = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby", "Garton", "Hexham"]
    rows = [
        [f"{names[n % 8]} {n}{more}", *(f"{first}{n:02}{c}.5" for c in range(1, 5))] for n in range(count)
    ]
    return [["Depot", "Coal", "Gas", "Peat", "Wood"], *rows]


def test_every_unit_of_a_table_has_its_caption(tmp_path):
    caption = "Table 3. Stocks of the northern depots in tonnes, at the end of the winter"
    path = ruled(
        tmp_path / "a.pdf",
        ["The board met in May.", caption, stock(7, 36, " (a, b, c)"), "Prices rose in June."],
    )
    texts = [text for text in excerpts(path) if ".5" in text]
    assert len(texts) > 2 and all(caption in text for text in texts), texts
    assert doctwill.load(path).content.count(caption) == 1


def test_a_title_in_the_first_rows_of_a_table_does_not_take_the_place_of_the_names(tmp_path):
    """Yearbooks print the country and the unit of the values right above the years."""
    names = [("TH", c, name, "") for c, name in enumerate(["", "1994", "1995", "1996", "1997"]) if name]
    towns = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby"]
    towns += ["Garton", "Hexham", "Ilkley", "Jarrow", "Kendal", "Ludlow"]
    yards = ("upper", "middle", "lower")
    rows = values([f"{town} {yard} yard of the northern coast" for yard in yards for town in towns])
    title = [[("TD", 0, "ALBANIA", "")], [("TD", 0, "in tonnes of coal", "")]]
    path = tagged(tmp_path / "a.pdf", [[*title, names, *rows]])
    content = doctwill.load(path).content
    assert content.startswith("ALBANIA in tonnes of coal\n\n|"), content[:200]
    assert rows_of(doctwill.load(path))[0] == ["", "1994", "1995", "1996", "1997"]
    texts = [text for text in excerpts(path) if ".5" in text]
    assert len(texts) > 1
    for text in texts:
        assert "ALBANIA in tonnes of coal" in text and "1996" in text, text


@pytest.mark.parametrize("titles", [["Stocks of the north"], ["Stocks of the north", "in tonnes of coal"]])
def test_a_title_over_all_columns_does_not_take_the_place_of_the_names(tmp_path, titles):
    names = [("TD", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    towns = ["Aldby", "Barrow", "Corley", "Denham", "Elsdon", "Formby", "Garton", "Hexham"]
    rows = values(
        [f"{town} {yard} yard of the northern coast" for yard in ("upper", "lower") for town in towns]
    )
    pages = [[*([("TD", 0, title, "/ColSpan 5")] for title in titles), names, *rows]]
    path = tagged(tmp_path / "a.pdf", pages)
    content = doctwill.load(path).content
    assert "<th>Coal</th><th>Gas</th>" in content, content[:400]
    texts = [text for text in excerpts(path) if ".5" in text]
    assert len(texts) > 1
    for text in texts:
        assert all(title in text for title in titles), text
        assert "| Depot | Coal | Gas | Peat | Wood |" in text, text


def test_the_label_of_a_group_of_rows_is_no_title(tmp_path):
    header = [("TH", c, name, "") for c, name in enumerate(["Depot", "Coal", "Gas", "Peat", "Wood"])]
    group = [("TD", 0, "Northern depots", "")]
    pages = [
        [header, group, *values(["Aldby", "Barrow"])],
        [group, *values(["Corley", "Denham", "Elsdon"], 6)],
    ]
    rows = rows_of(doctwill.load(tagged(tmp_path / "a.pdf", pages)))
    assert rows[1] == rows[4] == ["Northern depots", "", "", "", ""], rows


@pytest.mark.parametrize("above", [True, False])
def test_a_caption_between_two_tables_goes_with_the_side_of_the_others(tmp_path, above):
    captions = ["Table 1. Stocks in the north", "Table 2. Stocks in the south", "Table 3. Stocks in the west"]
    tables = [stock(first, 12) for first in (1, 2, 3)]
    parts = ["The board met in May and in June."]
    for caption, table in zip(captions, tables, strict=True):
        parts += [caption, 6, table] if above else [table, caption, 4]
    texts = excerpts(ruled(tmp_path / "a.pdf", parts))
    for first, caption in enumerate(captions, 1):
        text = next(text for text in texts if f"{first}05{first}.5" in text or f"{first}051.5" in text)
        assert caption in text and not any(
            other in text.split("\n")[0] for other in captions if other != caption
        )


def tables(path, value):
    """The passages of tables that hold a value."""
    (doc,) = doctwill.ingest(path)
    return [p for p in doc.chunks if p["kind"] == "table" and value in p["text"]]


def own_text(passage):
    """What the passage of a table shows of the table itself, with its caption and without the text beside it."""
    (table,) = (e for e in passage["evidence"] if e["kind"] == "table")
    return passage["text"][slice(*table["span"])]


@pytest.mark.parametrize(
    "line",
    [
        "Table 3 shows the stocks of the northern depots at the end of the winter.",
        "Table 3) and the stocks of the northern depots",
        "Table 3. Stocks of the northern depots ................ 17",
        "The stocks of the northern depots are in table 3.",
    ],
)
def test_other_lines_about_a_table_are_no_captions(tmp_path, line):
    path = ruled(tmp_path / "a.pdf", ["The board met in May.", line, stock(7, 36)])
    graph = doctwill.layout.read_layout(path)
    assert not [r for r in graph.relations if r["type"] == "caption"]
    # The line stands above the table all the same, as any other line does there. An entry of
    # contents has a tab for its leaders.
    (passage,) = tables(path, "7301.5")
    assert re.sub(r" \.{5,} ", "\t", line) + "\n| Depot |" in passage["text"]


def test_a_caption_without_its_table_does_not_name_the_one_above(tmp_path):
    parts = ["The board met in May.", stock(1, 8), "Table 2. Stocks in the south"]
    parts += ["The sheet of the southern depots was lost.", "Table 3. Stocks in the west", 6, stock(3, 8)]
    path = ruled(tmp_path / "a.pdf", parts)
    (first,), (last,) = tables(path, "1051.5"), tables(path, "3051.5")
    assert "Table 2." not in own_text(first) and own_text(last).startswith("Table 3. Stocks in the west\n")


def test_a_caption_far_from_a_table_names_another_one(tmp_path):
    caption = "Table 3. Stocks of the northern depots in tonnes"
    path = ruled(tmp_path / "a.pdf", ["The board met in May.", caption, 90, stock(7, 30)])
    (passage,) = tables(path, "7251.5")
    assert [e["kind"] for e in passage["evidence"]] == ["normal", "normal", "table"]
    assert own_text(passage).startswith("| Depot |") and caption in passage["text"]


@pytest.mark.parametrize("angle", ["0 1 -1 0", "0 -1 1 0"])
def test_a_stamp_in_the_margin_is_no_table(tmp_path, angle):
    """Turned words stand side by side across the page only if they are taken for upright ones."""
    stamps = [f"BT /F 11 Tf {angle} 17 {y} Tm (Public Notice Released) Tj ET" for y in (107, 287, 447, 617)]
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream("\n".join([*stamps, "BT /F 22 Tf 479 760 Td (63946) Tj ET"]).encode()),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    }
    text = doctwill.load(write(tmp_path / "a.pdf", objects)).content
    assert "|" not in text, text
    assert text.count("Public Notice Released") == 4 and text.count("63946") == 1


@pytest.mark.parametrize("matrix,rotate", [("0 1 -1 0 {down} {x}", 90), ("0 -1 1 0 {y} {left}", 270)])
def test_a_landscape_page_keeps_its_tables(tmp_path, matrix, rotate):
    """A landscape page that is stored turned gives the same as one that is stored as it is shown."""
    lines = [(60, 540, "Fuel that the depots of the north keep in stock at the end of the year")]
    lines += [
        (60 + 100 * c, 500 - 18 * r, text) for r, row in enumerate(stock(3, 6)) for c, text in enumerate(row)
    ]
    lines += [(60, 340, "The board met in May and in June, and prices rose in the north.")]
    found = []
    for shape, box, turn in ((matrix, "0 0 612 792", rotate), ("1 0 0 1 {x} {y}", "0 0 792 612", 0)):
        content = [
            f"BT /F 10 Tf {shape.format(x=x, y=y, down=612 - y, left=792 - x)} Tm ({text}) Tj ET"
            for x, y, text in lines
        ]
        page = f"<</Type/Page/Parent 2 0 R/MediaBox[{box}]/Rotate {turn}/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>"
        objects = {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: page.encode(),
            4: stream("\n".join(content).encode()),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        }
        found.append(doctwill.load(write(tmp_path / f"{turn}.pdf", objects)).content)
    assert "| Barrow 1 | 3011.5 | 3012.5 | 3013.5 | 3014.5 |" in found[0]
    assert found[0] == found[1]


def printed_again(path, names, corner=False, last=()):
    """A worksheet as Acrobat writes it: each page prints the names of the columns again, and one row of the tags
    holds them all, page after page. `corner` puts an empty cell before each row, `last` are cells for the last row."""
    first, objects, parts, rows = 3, {}, [], []
    number, head = 40, []
    blank = b"<</Type/StructElem/S/TD/P 12 0 R>>"
    for n, depots in enumerate(names):
        page, content = first + 2 * n, []
        table = [("Depot", "Coal"), *((name, f"{n}{i}.5") for i, name in enumerate(depots, 1))]
        for r, row in enumerate(table):
            cells = []
            for c, text in enumerate(row):
                mark = 2 * r + c
                content.append(
                    f"/TD<</MCID {mark}>>BDC BT /F 9 Tf {X[c]} {700 - 18 * r} Td ({text}) Tj ET EMC"
                )
                objects[number] = f"<</Type/StructElem/S/TD/P 12 0 R/Pg {page} 0 R/K {mark}>>".encode()
                cells.append(number)
                number += 1
            if corner and (r or not n):
                objects[number] = blank
                cells.insert(0, number)
                number += 1
            if r:
                rows.append(cells)
            else:
                head += cells
        objects[page] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources<</Font<</F 7 0 R>>>>"
            b"/StructParents %d>>" % (page + 1, n)
        )
        objects[page + 1] = stream("\n".join(content).encode())
        parts.append(b"%d 0 R" % page)
    for _ in last:
        objects[number] = blank
        rows[-1].append(number)
        number += 1
    kids = []
    for cells in [head, *rows]:
        listed = " ".join(f"{cell} 0 R" for cell in cells)
        objects[number] = f"<</Type/StructElem/S/TR/P 12 0 R/K[{listed}]>>".encode()
        kids.append(f"{number} 0 R")
        number += 1
    font = objects.pop(7, None), objects.pop(8, None)
    objects = {
        **objects,
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]>>" % (len(parts), b" ".join(parts)),
        7: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: b"<</Type/StructElem/S/Document/P 10 0 R/K 12 0 R>>",
        12: f"<</Type/StructElem/S/Table/P 11 0 R/K[{' '.join(kids)}]>>".encode(),
    }
    assert font == (None, None)
    return write(path, dict(sorted(objects.items())))


DEPOTS = [["Aldby", "Barrow", "Corley"], ["Denham", "Elsdon", "Formby"]]


@pytest.mark.parametrize("corner", [False, True])
def test_names_that_each_page_prints_again_make_no_columns(tmp_path, corner):
    """The row of the names has four cells in the tags, two for each page, and the table two columns."""
    doc = doctwill.load(printed_again(tmp_path / "a.pdf", DEPOTS, corner))
    rows = [[cell for cell in row if cell] if corner else row for row in rows_of(doc)]
    assert rows == [
        ["Depot", "Coal"],
        *([name, f"0{i}.5"] for i, name in enumerate(DEPOTS[0], 1)),
        ["Depot", "Coal"],
        *([name, f"1{i}.5"] for i, name in enumerate(DEPOTS[1], 1)),
    ], doc.content
    assert max(line.count("|") for line in doc.content.split("\n")) == (4 if corner else 3)


def test_a_row_that_is_wider_by_itself_keeps_its_columns(tmp_path):
    """Two more cells in the last row: they are not of another page, so the table is as wide as the tags say."""
    doc = doctwill.load(printed_again(tmp_path / "a.pdf", DEPOTS, last=("", "")))
    for word in ("Depot", "Coal", *DEPOTS[0], *DEPOTS[1], "03.5", "13.5"):
        assert word in doc.content, doc.content


def packed(path, fields):
    return tagged(path, [[[("TD", c, s, "") for c, s in enumerate(row)] for row in fields]])


@pytest.mark.parametrize("labels", [("Low", "High"), ("Input", "Output")])
def test_repeated_subheadings_separate_padded_pairs(tmp_path, labels):
    heading = "    ".join(labels)
    fields = [
        ["", "Canal", "Creek", "Inlet"],
        ["Station", heading, heading, heading],
        ["Northern", "", "", ""],
        ["Swan", "-    -", "4.2   6.1", "3   5"],
        ["Jetty", "0.4   1", "8.5  9.1", "5    7"],
        ["Landing", "2    4", "8.3   9.6", "6    9"],
    ]
    path = packed(tmp_path / "paired.pdf", fields)
    doc = doctwill.load(path, include_table_cells=True)
    at = grid(doc)
    assert [at[1, c] for c in range(1, 8)] == [
        "Station",
        *(f"{site} / {value}" for site in fields[0][1:] for value in labels),
    ]
    assert [at[3, c] for c in range(1, 8)] == ["Swan", "-", "-", "4.2", "6.1", "3", "5"]
    assert doc.tables[0]["headers"][4] == f"Creek / {labels[1]}"
    assert doc.content.count("Northern") == 1
    assert f"Creek / {labels[1]}" in unit_of(path, "6.1")


@pytest.mark.parametrize("name, value", [("Net    total", "3   6"), ("Low    High", "3 - 6")])
def test_unproven_column_splits_leave_the_original_fields(tmp_path, name, value):
    fields = [
        ["", "Bay", "Hill"],
        ["Site", "Low    High", name],
        ["Dock", "1   2", value],
        ["Wall", "7   8", "5   9"],
        ["Pier", "2   5", "6   7"],
    ]
    doc = doctwill.load(packed(tmp_path / "control.pdf", fields))
    assert value in doc.content
    assert "colspan" not in doc.content
    assert "Low    High" in doc.content


def test_uncertainty_stays_with_its_measurement_in_a_paired_column(tmp_path):
    fields = [
        ["Table 4: Recorded volumes during testing", "", ""],
        ["", "West", "East"],
        ["Source", "Mean   Limit", "Mean   Limit"],
        ["Tank", r"1.23\2610,4   4.5", "9.4   12"],
        ["Spring", r"2.1\261003   3.7", "-   -"],
        ["Lake", "2   4", "007   8"],
    ]
    doc = doctwill.load(packed(tmp_path / "volumes.pdf", fields), include_table_cells=True)
    assert doc.content.count("Table 4") == 1
    assert grid(doc)[2, 2] == "1.23±0,4"
    assert grid(doc)[2, 3] == "4.5"
    assert grid(doc)[3, 2] == "2.1±003"
    assert grid(doc)[4, 4] == "007"


def test_inferred_groups_keep_their_names_beside_each_column_in_markdown(tmp_path):
    fields = [
        ["", "Warehouse", "Shop"],
        ["Month", "Min    Max", "Min    Max"],
        ["May", "3   8", "5   7"],
        ["June", "5   9", "6   9"],
    ]
    doc = doctwill.load(packed(tmp_path / "stocks.pdf", fields))
    assert "| Month | Warehouse / Min | Warehouse / Max | Shop / Min | Shop / Max |" in doc.content
    assert "| May | 3 | 8 | 5 | 7 |" in doc.content
