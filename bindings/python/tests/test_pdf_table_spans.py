"""Tables that the tags of a PDF state: their cells, their names and the text around them."""

import doctwill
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


def values(rows, first=2):
    """Rows of a label and one value for each of the other columns."""
    return [
        [("TH", 0, f"Depot {name}", ""), *(("TD", c, f"{n}{c}.5", "") for c in range(1, 5))]
        for n, name in enumerate(rows, first)
    ]


def rows_of(doc):
    lines = [line for line in doc.content.split("\n") if line.startswith("|") and "---" not in line]
    return [[cell.strip(" *") for cell in line.strip("|").split("|")] for line in lines]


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


def test_a_word_divided_at_the_end_of_a_line_stays_one_word(tmp_path):
    header = [
        ("TH", 0, "Depot", ""),
        ("TH", 2, "Un-\nemployment", ""),
        ("TH", 4, "Left-\nand right-hand", ""),
    ]
    rows = [[("TD", 0, "Aldby", ""), ("TD", 2, "21.5", ""), ("TD", 4, "22.5", "")] for _ in range(2)]
    text = doctwill.load(tagged(tmp_path / "a.pdf", [[header, [], *rows]])).content
    assert "Un-employment" in text and "Left- and right-hand" in text, text


def test_lines_that_end_with_a_blank_are_joined_by_one(tmp_path):
    """Word writes the blank at the end of a line."""
    header = [("TH", 0, "Depot", ""), ("TH", 2, "Coal \nin tonnes", ""), ("TH", 4, "Gas", "")]
    rows = [[("TD", 0, "Aldby", ""), ("TD", 2, "21.5", ""), ("TD", 4, "22.5", "")] for _ in range(2)]
    text = doctwill.load(tagged(tmp_path / "a.pdf", [[header, [], *rows]])).content
    assert "Coal in tonnes" in text, text
