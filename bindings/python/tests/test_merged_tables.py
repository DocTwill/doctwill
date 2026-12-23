"""Test coordinates and the values they describe, including covered rows and columns."""

import re

import doctwill
import pytest


@pytest.mark.parametrize("ext", ("xlsx", "docx", "pptx", "pdf"))
def test_two_axis_tables(tmp_path, ext):
    pytest.importorskip({"xlsx": "xlsxwriter", "docx": "docx", "pptx": "pptx", "pdf": "reportlab"}[ext])
    pytest.importorskip("lxml")
    from benchmarks.merged_tables import covered_axes, html_grid, plan, write

    for n, make in enumerate([plan] if ext == "pdf" else [plan, covered_axes]):
        path = tmp_path / f"mixed{n}.{ext}"
        data = make(9)
        rows, columns, cells = data
        write(path, data, 9)
        doc = doctwill.load(path, include_table_cells=True)
        (table,) = doc.tables
        assert (table["rows"], table["columns"]) == (rows, columns)
        assert html_grid(doc.content[doc.content.index("<table>") :]) == cells
        assert [
            (t["row"] - 1, t["column"] - 1, t["rowspan"], t["colspan"], t["text"]) for t in table["cells"]
        ] == cells
        expected = []
        for r, c, h, w, value in cells:
            tag = f"R{r + 1}C{c + 1}"
            if h * w > 1:
                tag += f":R{r + h}C{c + w}"
            expected.append(tag + "=" + value)
        graph = doctwill.read_layout(path)
        for chunks in (
            [c.text for c in graph.chunks(120)],
            doctwill.split_table_text(doc.content, max_size=120, measure=len, split_text=lambda s: [s]),
        ):
            assert chunks and all(len(s) <= 120 for s in chunks)
            for field in expected:
                assert sum(s.count(field) for s in chunks) == 1, field


def test_cells_are_unescaped_sparse_and_cached_by_option(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "special.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.merge_range("B2:D4", "R&D <2026> | 物流")
        sheet.write("E2", 0)
        sheet.write("B6", "Next table")
    doc = doctwill.load(path, cache_dir=tmp_path)
    assert "cells" not in doc.tables[0]
    structured = doctwill.load(path, cache_dir=tmp_path, include_table_cells=True)
    assert structured.content == doc.content
    assert [t["range"] for t in structured.tables] == ["B2:E4", "B6:B6"]
    expected = [
        {"row": 1, "column": 1, "rowspan": 3, "colspan": 3, "text": "R&D <2026> | 物流"},
        {"row": 1, "column": 4, "rowspan": 1, "colspan": 1, "text": "0"},
    ]
    assert structured.to_dict()["tables"][0]["cells"] == expected
    assert (
        doctwill.load(path, include_table_cells=True, table_style="markdown_grid").tables[0]["cells"]
        == expected
    )
    assert doctwill.load(path, cache_dir=tmp_path, include_table_cells=True).metadata["cache_hit"]


def test_line_breaks_keep_words_apart(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "breaks.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.merge_range("A1:C1", "Net\nsales")
        sheet.write_row("A2", ["North\nregion", 12, "a<br>b"])
    doc = doctwill.load(path, include_table_cells=True)
    # Many readers only drop the tags
    plain = re.sub(r"<[^>]+>", "", doc.content)
    assert "Net sales" in plain and "North region" in plain
    assert [c["text"] for c in doc.tables[0]["cells"]] == ["Net\nsales", "North\nregion", "12", "a<br>b"]
    # Saved layouts can have the earlier form without a space
    for text in (doc.content, doc.content.replace("<br> ", "<br>")):
        chunk = doctwill.split_table_text(text, max_size=500, measure=len, split_text=lambda s: [s])[-1]
        assert "R1C1:R1C3=Net sales" in chunk and "R2C1=North region" in chunk and "a<br>b" in chunk
    assert any("| North<br>region | 12 | a<br>b |" in passage["text"] for passage in doc.passages(400))


def passages(path, size):
    (item,) = doctwill.ingest(path, chunk_size=size)
    return [(chunk["text"], chunk["index_text"]) for chunk in item.chunks]


def test_the_rows_of_a_merged_table_keep_the_lines_of_their_cells(tmp_path):
    path = tmp_path / "form.html"
    form = "Impact Assessment (IA)<br>Date: 21 May 2012<br>Stage: Final"
    rows = f"<tr><td rowspan=2>Title:<br>Boats</td><td colspan=2>{form}</td></tr><tr><td>Source</td><td>A<br>B</td></tr>"
    path.write_text(f"<table>{rows}</table>")
    ((text, index),) = passages(path, 4096)
    assert text.split("\n") == [
        f"| Title:<br>Boats | {form} | {form} |",
        "| Title:<br>Boats | Source | A<br>B |",
    ]
    # A search reads words, not tags.
    form = form.replace("<br>", " ")
    assert index == f"Title: Boats  {form}  {form}\nTitle: Boats  Source  A B"


def test_a_long_cell_goes_on_line_by_line_outside_of_its_row(tmp_path):
    path = tmp_path / "duties.html"
    duties = [f"Duty {n}: keep the log of boat {n} and sign it | twice." for n in range(60)]
    head = "<tr><th>Post</th><th colspan=2>Duties of the post</th></tr>"
    rows = f"<tr><td>Harbour<br>master</td><td>{'<br>'.join(duties)}</td><td>Full time</td></tr>"
    path.write_text(f"<table>{head}{rows}<tr><td>Cook</td><td>Meals</td><td>Half</td></tr></table>")
    texts = [text for text, _ in passages(path, 200)]
    lines = [line.removeprefix("Duties of the post: ") for text in texts for line in text.split("\n")]
    # Each line stands in one passage, whole, and the label of the row above each part.
    assert [line for line in lines if line.startswith("Duty")] == duties
    assert sum("Post: Harbour master\n" in text for text in texts) == len(texts) - 1 > 3


@pytest.mark.parametrize("wide", [1, 2])
def test_equal_lines_of_a_long_cell_all_stay(tmp_path, wide):
    path = tmp_path / "log.html"
    lines = "<br>".join(["quiet"] * 2000)
    head = "<tr><th>Boat</th><th>Watch</th><th>Mate</th></tr>"
    rows = f"<tr><td>Elsa</td><td colspan={wide}>{lines}</td>{'<td>Kim</td>' * (2 - wide)}</tr>"
    # The row below begins with the same label and the same lines.
    path.write_text(f"<table>{head}{rows}{rows}<tr><td>Ida</td><td colspan=2>storm</td></tr></table>")
    texts = [text for text, _ in passages(path, 300)]
    assert sum(text.count("quiet") for text in texts) == 4000
    # Each part says its label once, and no empty line stands where a part ends.
    assert all(text.count("Boat: Elsa") == 1 for text in texts if "quiet" in text)
    assert not any("quiet\n\n" in text or text.endswith("\n") for text in texts)


def test_an_area_past_the_limit_is_left_out_of_the_table(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "large.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet()
        sheet.merge_range("A1:F30", "Activity")
    doc = doctwill.load(path, include_table_cells=True)
    assert [(m["rowspan"], m["colspan"]) for m in doc.tables[0]["merges"]] == [(30, 6)] and not doc.warnings
    doc = doctwill.load(path, max_cells=100, include_table_cells=True)
    assert "Activity" in doc.content and not doc.tables[0]["merges"]
    assert doc.warnings == ["The tables show a merged area as single cells: max_cells (100) is reached."]


def test_replay_long_merged_value_repeats_range():
    value = "問題" * 300
    text = '<table>\n<tr><th rowspan="2" colspan="2">' + value + "</th></tr>\n<tr></tr>\n</table>"
    pieces = doctwill.split_table_text(text, max_size=64, measure=len, split_text=lambda s: [s])
    assert all(s.startswith("R1C1:R2C2=") and len(s) <= 64 for s in pieces)
    assert "".join(s.split("=", 1)[1] for s in pieces) == value
    for raw in ("~~~\n" + text + "\n~~~", text.replace('rowspan="2"', 'rowspan="3"')):
        assert doctwill.split_table_text(raw, max_size=2000, measure=len, split_text=lambda s: [s]) == [raw]


def test_no_standalone_marker_and_check_normalized_token_budget():
    def cost(s):
        return len(s) if "  " in s else len(s) * 2

    parts = doctwill.split_table_text(
        "<!-- page 4 -->\n\nA\n  BCDEFG",
        max_size=10,
        measure=cost,
        split_text=lambda s: ["<!-- page 4 -->", "A\n  BCDEFG"],
    )
    assert all(cost(part) <= 10 for part in parts)
    assert "".join(parts) == "A\nBCDEFG"


def test_nested_word_grid_keeps_parent_cell(tmp_path):
    docx = pytest.importorskip("docx")
    document = docx.Document()
    outer = document.add_table(rows=2, cols=2)
    outer.cell(0, 0).text = "Region"
    outer.cell(1, 0).text = "North"
    box = outer.cell(1, 1)
    box.text = "Figures"
    child = box.add_table(rows=3, cols=3)
    child.cell(0, 0).merge(child.cell(1, 1)).text = "Revenue"
    for row, column, text in ((0, 2, "2024"), (1, 2, "net"), (2, 1, "4"), (2, 2, "128")):
        child.cell(row, column).text = text
    path = tmp_path / "figures.docx"
    document.save(path)
    d = doctwill.load(path, include_table_cells=True)
    assert len(d.tables) == 2 and d.content.count("Revenue") == 1
    assert d.tables[1]["parent_cell"] == {"table_index": 0, "row": 2, "column": 2}
    assert d.tables[1]["cells"][0] == {"row": 1, "column": 1, "rowspan": 2, "colspan": 2, "text": "Revenue"}
    assert re.search(
        r'<td>Figures\n<table>\n<tr><t. rowspan="2" colspan="2">Revenue<', doctwill.convert(path, to="html")
    )


def test_empty_worksheet_ranges_are_metadata_only(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "template.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Plan")
        sheet.write("A1", "Budget")
        sheet.merge_range("B5:F7", "", book.add_format({"border": 1}))
        sheet.merge_range("A10:B11", "Do not include")
        sheet.set_row(9, None, None, {"hidden": True})
        sheet.set_row(10, None, None, {"hidden": True})
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.metadata["worksheet_merges"] == {"Plan": ["B5:F7"]}
    assert len(doc.tables) == 1 and doc.tables[0]["range"] == "A1:A1"
    assert "Do not include" not in str(doc.to_dict())


def test_oversized_pipe_label_does_not_break_other_merged_tables():
    text = '<table>\n<tr><th colspan="2">SKU</th></tr>\n</table>\n\n'
    text += "| " + "x" * 110 + " |\n| --- |\n| qty |"
    parts = doctwill.split_table_text(
        text, max_size=60, measure=len, split_text=lambda s: [s[i : i + 60] for i in range(0, len(s), 60)]
    )
    assert parts[0] == "R1C1:R1C2=SKU"
    assert "qty" in "".join(parts)
    assert sum(t.count("x") for t in parts) == 110


def rows_of(page):
    rows = re.findall(r"<tr>(.*?)</tr>", page, re.DOTALL)
    return [re.findall(r"<t[dh][^>]*>(.*?)</t[dh]>", row, re.DOTALL) for row in rows]


def test_the_rule_of_a_grid_is_no_row():
    page = b'<table><tr><td colspan="2">Ways</td></tr><tr><td>-</td><td>---</td></tr></table>'
    for style in ("markdown_grid", "minimal_html"):
        doc = doctwill.load_bytes("ways.html", page, table_style=style)
        assert rows_of(doc.render("html")) == [["Ways"], ["-", "---"]]
        assert doc.render("text") == "Ways\n-\t---\n"


ARROWS = [
    ["Key", "Meaning", "Note"],
    ["←", "back one", "a"],
    ["→", "forward", "b"],
    ["↓", "down", "→"],
    ["Sum ⊕", "↓", "→"],
]


@pytest.mark.parametrize("ext", ("html", "csv", "md", "docx", "pptx", "xlsx"))
def test_arrows_of_the_file_stay_in_their_cells(tmp_path, ext):
    """The Markdown grid style has the same signs in the places that a merged cell covers."""
    path = tmp_path / f"keys.{ext}"
    if ext == "html":
        rows = ("<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in ARROWS)
        path.write_text(f"<table>{''.join(rows)}</table>", encoding="utf-8")
    elif ext == "csv":
        path.write_text("\n".join(",".join(row) for row in ARROWS), encoding="utf-8")
    elif ext == "md":
        lines = [f"| {' | '.join(row)} |" for row in ARROWS]
        path.write_text("\n".join([lines[0], "| --- | --- | --- |", *lines[1:]]), encoding="utf-8")
    elif ext == "xlsx":
        with pytest.importorskip("xlsxwriter").Workbook(path) as book:
            sheet = book.add_worksheet()
            for r, row in enumerate(ARROWS):
                sheet.write_row(r, 0, row)
    elif ext == "docx":
        doc = pytest.importorskip("docx").Document()
        table = doc.add_table(len(ARROWS), 3)
        for r, row in enumerate(ARROWS):
            for c, cell in enumerate(row):
                table.cell(r, c).text = cell
        doc.save(path)
    else:
        deck = pytest.importorskip("pptx").Presentation()
        slide = deck.slides.add_slide(deck.slide_layouts[6])
        table = slide.shapes.add_table(len(ARROWS), 3, 0, 0, 6000000, 3000000).table
        for r, row in enumerate(ARROWS):
            for c, cell in enumerate(row):
                table.cell(r, c).text = cell
        deck.save(path)
    doc = doctwill.load(path)
    assert rows_of(doc.render("html")) == ARROWS
    assert [line.split("\t") for line in doc.render("text").split("\n") if "\t" in line] == ARROWS
    cells = re.findall(r"<cell[^>]*>(.*?)</cell>", doc.render("xml"))
    assert cells == [cell for row in ARROWS for cell in row]


def test_signs_of_merged_cells_beside_arrows_of_the_file():
    page = (
        '<table><tr><td colspan="2">Ways</td><td>→</td><td>Key</td></tr>'
        '<tr><td rowspan="2"></td><td>→</td><td>↓</td><td>Up ⊕</td></tr>'
        '<tr><td>↓</td><td rowspan="1" colspan="2">↓</td></tr></table>'
    )
    doc = doctwill.load_bytes("keys.html", page.encode(), table_style="markdown_grid")
    assert "| Ways ⊕ | → | → | Key |" in doc.content
    assert "| ↓ | ↓ | ↓ ⊕ | → |" in doc.content
    assert rows_of(doc.render("html")) == [["Ways", "→", "Key"], ["", "→", "↓", "Up ⊕"], ["↓", "↓"]]
    styled = doctwill.load_bytes("keys.html", page.encode())
    assert rows_of(styled.render("html")) == rows_of(doc.render("html"))
