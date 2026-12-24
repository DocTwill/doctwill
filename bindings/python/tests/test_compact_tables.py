"""Only cell end tags are optional. Row boundaries and the full grid survive."""

import json
import re

import doctwill
import pytest

STYLE = "compact_html"


def split(text):
    return doctwill.split_table_text(text, max_size=120, measure=len, split_text=lambda s: [s])


@pytest.mark.parametrize("ext", ("xlsx", "docx", "pptx", "pdf"))
def test_the_same_grid_in_a_browser_a_passage_and_an_export(tmp_path, ext):
    pytest.importorskip({"xlsx": "xlsxwriter", "docx": "docx", "pptx": "pptx", "pdf": "reportlab"}[ext])
    pytest.importorskip("lxml")
    from benchmarks.merged_tables import html_grid, plan, write

    path = tmp_path / ("span." + ext)
    data = plan(47)
    write(path, data, 47)
    default = doctwill.load(path, include_table_cells=True)
    brief = doctwill.load(path, table_style=STYLE, include_table_cells=True)
    assert brief.tables == default.tables
    assert html_grid(brief.content[brief.content.index("<table>") :]) == data[2]
    assert brief.content == re.sub(r"</t[hd]>", "", default.content)
    assert len(brief.content) < len(default.content)
    assert doctwill.index_text(brief.content) == doctwill.index_text(default.content)
    assert split(brief.content) == split(default.content)
    for fmt in ("text", "html", "xml"):
        assert brief.render(fmt) == default.render(fmt)
    assert doctwill.convert(path, table_style=STYLE) == brief.content
    converted = json.loads(doctwill.convert(path, to="json", table_style=STYLE))
    assert converted["content"] == brief.content and converted["tables"] == brief.tables
    a, b = doctwill.convert_all([path, path], workers=2, table_style=STYLE)
    assert a.output == b.output == brief.content


def test_empty_cells_literal_tags_and_scripts_keep_their_places(tmp_path):
    path = tmp_path / "units.html"
    path.write_text(
        "<table><tr><th rowspan='2'>Place<th colspan='3'>Flow"
        "<tr><th>North<th>East<th>South"
        "<tr><td>台北<td><td>H<sub>2</sub>O<br>r<sup>2</sup><td>15"
        "<tr><td>&lt;td&gt;<td>&lt;/td&gt;<td>&amp;<td>"
        "<tr><td colspan='4'>End</table>",
        encoding="utf-8",
    )
    regular = doctwill.load(path, include_table_cells=True, cache_dir=tmp_path)
    brief = doctwill.load(path, include_table_cells=True, cache_dir=tmp_path, table_style=STYLE)
    assert len(brief.tables) == 1 and brief.tables == regular.tables
    assert "</td>" in regular.content and "</td>" not in brief.content
    assert "<td><td>" in brief.content
    assert brief.render("text") == regular.render("text")
    assert brief.render("html") == regular.render("html")
    assert doctwill.index_text(brief.content) == doctwill.index_text(regular.content)
    assert brief._table_passages(0, 600, "") == regular._table_passages(0, 600, "")
    assert split(brief.content) == split(regular.content)
    assert "cache_hit" not in brief.metadata
    assert doctwill.load(path, include_table_cells=True, cache_dir=tmp_path, table_style=STYLE).metadata[
        "cache_hit"
    ]
    assert doctwill.load(path).content == regular.content
    for block in brief.blocks:
        row = brief.content.encode()[block["start"] : block["end"]].decode()
        assert row.count("<tr>") == row.count("</tr>") == 1


def test_more_complete_rows_fit_without_a_change_to_the_default(tmp_path):
    book = pytest.importorskip("xlsxwriter")
    path = tmp_path / "ledger.xlsm"
    with book.Workbook(path) as b:
        sheet = b.add_worksheet("Lines")
        sheet.merge_range("A1:H1", "Annual measurements")
        sheet.write_row(1, 0, ["Site", *[f"Day {n}" for n in range(7)]])
        for n in range(1, 121):
            sheet.write_row(n + 1, 0, [f"Gauge-{n:03}", *range(7)])
    default = doctwill.load(path).content
    short = doctwill.convert(path, table_style=STYLE)
    assert "Gauge-100" in short[:8000] and "Gauge-100" not in default[:8000]
    assert short == re.sub(r"</t[hd]>", "", default)
    assert doctwill.convert(path) == default
    limit = len(short.encode())
    assert doctwill.load(path, table_style=STYLE, max_output_bytes=limit).content == short
    partial = doctwill.load(path, table_style=STYLE, max_output_bytes=limit - 1)
    assert partial.metadata["incomplete"] and any("max_output_bytes" in w for w in partial.warnings)
    assert len(partial.content.encode()) < limit and partial.content.endswith("</tr>\n</table>")
    assert "Gauge-119" in partial.content and "Gauge-120" not in partial.content


def test_literal_markup_in_prose_and_pipe_tables_stays_unchanged(tmp_path):
    for name, data in [
        ("plain.csv", b"Name,Number\nLake,7\n"),
        ("tags.txt", b"Type </td> to end the cell."),
    ]:
        path = tmp_path / name
        path.write_bytes(data)
        assert doctwill.convert(path, table_style=STYLE) == doctwill.load(path).content
    with pytest.raises(ValueError, match="table_style"):
        doctwill.convert(path, to="chunks", table_style=STYLE)
    with pytest.raises(ValueError, match="table_style"):
        list(doctwill.convert_all([path], to="text", table_style=STYLE))


def test_empty_rows_are_not_indexed_as_literal_markup():
    full = (
        '<table>\n<tr><th colspan="2">Ports</th></tr>\n'
        "<tr><td></td><td> </td></tr>\n<tr><td>Bay</td><td>Low</td></tr>\n</table>"
    )
    brief = re.sub(r"</t[hd]>", "", full)
    for markup in [full, brief]:
        assert doctwill.index_text(markup) == "Ports\nBay  Low"
        code = f"```html\n{markup}\n```"
        assert doctwill.index_text(code) == code


def test_arrows_in_html_are_values_even_when_other_cells_are_empty():
    row = "<tr><td></td><td>←</td><td>↑</td></tr>"
    for markup in [row, re.sub(r"</td>", "", row)]:
        assert doctwill.index_text(f"Direction\n{markup}\nWeather") == "Direction\n←  ↑\nWeather"
