"""Raised and lowered text. `10³` that reads `103` is a wrong value, and nobody can see it.

The files are made up here. `^3^` stands for a raised and `~2~` for a lowered text."""

import json
import re

import doctwill
import pytest
import test_office_text as office
import test_word_2003 as word_2003
from doctwill.layout import _split

ROWS = [
    ["Quantity^1^", "Area, m^2^"],
    ["CO~2~ in air", "10^3^"],
    ["Sales", "1,234^2^"],
    ["Rate^(a)^", "56^a^"],
    ["SO~4~^2-^", "10^-6^"],
]
MARKDOWN = """\
| Quantity<sup>1</sup> | Area, m<sup>2</sup> |
| --- | --- |
| CO<sub>2</sub> in air | 10<sup>3</sup> |
| Sales | 1,234<sup>2</sup> |
| Rate<sup>(a)</sup> | 56<sup>a</sup> |
| SO<sub>4</sub><sup>2-</sup> | 10<sup>-6</sup> |"""
VALUES = [
    ["Quantity¹", "Area, m²"],
    ["CO₂ in air", "10³"],
    ["Sales", "1,234²"],
    ["Rate^(a)", "56^(a)"],
    ["SO₄²⁻", "10⁻⁶"],
]


def pieces(text):
    """The pieces of a text, each with "sup", "sub" or None."""
    kinds = {"^": "sup", "~": "sub"}
    found = re.findall(r"([\^~])(.*?)\1|([^\^~]+)", text)
    return [(inner or plain, kinds.get(sign)) for sign, inner, plain in found]


def runs(text, look=""):
    """The runs of a text in either of the two XML formats of Word."""
    scripts = {
        "sup": '<w:vertAlign w:val="superscript"/>',
        "sub": '<w:vertAlign w:val="subscript"/>',
        None: "",
    }
    return "".join(office.run(part, look + scripts[kind]) for part, kind in pieces(text))


def docx(rows, before=""):
    cell = '<w:tc><w:tcPr><w:tcW w:w="2000" w:type="dxa"/></w:tcPr>{}</w:tc>'.format
    lines = ("".join(cell(office.paragraph(runs(text))) for text in row) for row in rows)
    table = "<w:tbl>" + "".join(f"<w:tr>{line}</w:tr>" for line in lines) + "</w:tbl>"
    return "a.docx", office.word(before + (table if rows else ""))


def xml_2003(rows, before=""):
    table = word_2003.table(*([word_2003.paragraph(runs(text)) for text in row] for row in rows))
    body = before + (table if rows else "")
    data = f"<w:wordDocument {word_2003.SPACES}><w:body><wx:sect>{body}</wx:sect></w:body></w:wordDocument>"
    return "a.xml", data.encode()


def tagged(text):
    return "".join(f"<{kind}>{part}</{kind}>" if kind else part for part, kind in pieces(text))


def html(rows, before=""):
    lines = ("".join(f"<td>{tagged(text)}</td>" for text in row) for row in rows)
    table = "<table>" + "".join(f"<tr>{line}</tr>" for line in lines) + "</table>"
    return "a.html", f"<html><body>{before}{table if rows else ''}</body></html>".encode()


def controls(text):
    signs = {"sup": r"{{\super {}}}", "sub": r"{{\sub {}}}", None: "{}"}
    return "".join(signs[kind].format(part) for part, kind in pieces(text))


def rtf(rows, before=""):
    ends = "".join(rf"\cellx{3000 * (n + 1)}" for n in range(len((rows or [""])[0])))
    lines = ("".join(rf"\intbl {controls(text)}\cell " for text in row) for row in rows)
    table = "".join(rf"\trowd{ends} {line}\row " for line in lines)
    return "a.rtf", rf"{{\rtf1\ansi {before}\pard {table}}}".encode()


def pptx(rows, before=""):
    looks = {"sup": ' baseline="30000"', "sub": ' baseline="-25000"', None: ""}

    def cell(text):
        parts = "".join(f"<a:r><a:rPr{looks[kind]}/><a:t>{part}</a:t></a:r>" for part, kind in pieces(text))
        return f"<a:tc><a:txBody><a:bodyPr/><a:p>{parts}</a:p></a:txBody><a:tcPr/></a:tc>"

    lines = "".join(f'<a:tr h="100">{"".join(map(cell, row))}</a:tr>' for row in rows)
    grid = "".join('<a:gridCol w="1000"/>' for _ in rows[0])
    frame = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="4" name="Table 3"/><p:cNvGraphicFramePr/><p:nvPr/>'
        '</p:nvGraphicFramePr><p:xfrm><a:off x="0" y="0"/><a:ext cx="2000" cy="900"/></p:xfrm><a:graphic>'
        '<a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/table">'
        f'<a:tbl><a:tblPr firstRow="1"/><a:tblGrid>{grid}</a:tblGrid>{lines}</a:tbl>'
        "</a:graphicData></a:graphic></p:graphicFrame>"
    )
    return "a.pptx", office.deck(frame)


FORMATS = [docx, xml_2003, html, rtf, pptx]


@pytest.mark.parametrize("make", FORMATS)
def test_raised_text_in_a_table(make, tmp_path):
    name, data = make(ROWS)
    doc = doctwill.load_bytes(name, data, include_table_cells=True)
    assert doc.content.strip() == MARKDOWN
    # The value of a cell has no markup.
    [table] = doc.tables
    texts = [cell["text"] for cell in table["cells"]]
    assert texts == [text for row in VALUES for text in row]
    assert not table.get("headers") or table["headers"] == VALUES[0]

    path = tmp_path / name
    path.write_bytes(data)
    text = doctwill.convert(path, to="text")
    assert "10³" in text and "1,234²" in text and "<su" not in text
    assert "<td>10<sup>3</sup></td>" in doctwill.convert(path, to="html")
    [result] = doctwill.ingest(str(path))
    [packet] = result.chunks
    assert packet["text"].strip() == MARKDOWN
    # A search finds it as people type it, and no number runs into another one. The amount of a row is no
    # word to search for, with the mark of a note or without.
    for unit in packet.units:
        lines = [line.split("  ") for line in unit["text"].split("\n")]
        assert lines == [
            ["Quantity^1", "Area, m2"],
            ["CO2 in air", "10^3"],
            ["Sales"],
            ["Rate^a", "56^a"],
            ["SO42-", "10^-6"],
        ]


def test_raised_text_in_merged_cells(tmp_path):
    span = '<table><tr><th colspan="2">Area, m<sup>2</sup></th></tr><tr><th>Hall</th><th>Volume, m<sup>3</sup></th></tr>'
    cells = [f"{n},000<sup>a</sup> + 10<sup>{n}</sup>" for n in range(400)]
    rows = "".join(f"<tr><td>Hall {n}</td><td>{cell}</td></tr>" for n, cell in enumerate(cells))
    data = f"<html><body><h1>Halls of 10<sup>3</sup> m<sup>2</sup></h1>{span}{rows}</table></body></html>"
    doc = doctwill.load_bytes("a.html", data.encode())
    assert '<th colspan="2">Area, m<sup>2</sup></th>' in doc.content
    assert f"<tr><td>Hall 7</td><td>{cells[7]}</td></tr>" in doc.content
    assert doc.content.startswith("# Halls of 10<sup>3</sup> m<sup>2</sup>\n")

    path = tmp_path / "halls.html"
    path.write_text(data)
    [result] = doctwill.ingest(path)
    assert len(result.chunks) > 1
    text = "\n".join(packet["text"] for packet in result.chunks)
    for n, cell in enumerate(cells):
        assert text.count(f"| Hall {n} | {cell} |") == 1
    for packet in result.chunks:
        assert packet["document"]["title"] == "Halls of 10³ m²"
        assert "Volume, m<sup>3</sup>" in packet["text"]
        for unit in packet.units:
            lines = unit["text"].split("\n")
            assert "<su" not in unit["text"] and "Halls of 10^3 m2" in lines[0] and "Volume, m3" in unit["text"]
    assert "Hall 7  7,000^a + 10^7" in result.chunks[0].units[0]["text"]


def test_the_brackets_of_a_name_stay(tmp_path):
    """The plain form of a lowered text is `x_(max)`. A name that looks like it is no lowered text."""
    rows = "".join(f"<tr><td>Hall {n}</td><td>{n},000</td></tr>" for n in range(400))
    path = tmp_path / "a.html"
    path.write_text(f"<h1>Volumes_(old)</h1><table><tr><th>Hall</th><th>Volume</th></tr>{rows}</table>")
    [result] = doctwill.ingest(path)
    units = [unit["text"] for packet in result.chunks for unit in packet.units]
    assert len(units) > 3
    assert all(text.startswith("Volumes_(old)\n") for text in units)


@pytest.mark.parametrize(("title", "typed"), [("Events by group<sup>a</sup>", "group^a"), ("Losses in m<sup>3</sup>", "m3")])
def test_a_title_with_a_raised_figure_stands_once_in_a_text_for_a_search(title, typed, tmp_path):
    rows = "".join(f"<tr><td>Hall {n}</td><td>{n},000</td></tr>" for n in range(9))
    path = tmp_path / "a.html"
    path.write_text(f"<h1>{title}</h1><table><tr><th>Hall</th><th>Volume</th></tr>{rows}</table>")
    [result] = doctwill.ingest(path)
    [packet] = result.chunks
    for text in (packet["index_text"], *(unit["text"] for unit in packet.units)):
        assert text.count(typed) == 1
        assert text.count(title.split()[0]) == 1


@pytest.mark.parametrize("columns", [8, 20, 30])
def test_a_long_name_of_a_column_is_not_cut_in_an_exponent(columns, tmp_path):
    name = "CO<sub>2</sub> emission of plant {} in all of its years in 10<sup>12</sup> tons".format
    head = "".join(f"<th>{name(n)}</th>" for n in range(columns))
    rows = (f"<td>row {n}</td>" + f"<td>text {n}</td>" * (columns - 1) for n in range(40))
    path = tmp_path / "wide.html"
    path.write_text(f"<table><tr>{head}</tr>{''.join(f'<tr>{row}</tr>' for row in rows)}</table>")
    [result] = doctwill.ingest(path)
    texts, shortened = [], 0
    for packet in result.chunks:
        texts += [(packet["text"], True), (packet["index_text"], False)]
        for unit in packet.units:
            texts += [(unit["text"], False), (unit.get("excerpt") or "", True)]
    for text, tags in texts:
        shortened += "…" in text
        rest = re.sub("CO<sub>2</sub>|10<sup>12</sup>" if tags else r"CO2|10\^12", "", text)
        assert not re.search(r"[<>^_]|10(?! )", re.sub(r"(row|text|plant) \d+", "", rest)), text
    assert shortened


@pytest.mark.parametrize("make", [docx, xml_2003, html, rtf])
def test_raised_text_in_running_text(make):
    line = "Dose of 10^3^ kg per m^2^ and H~2~O, 1,234^2^ on the 7^th^ day"
    before = {
        docx: lambda text: office.paragraph(runs(text)),
        xml_2003: lambda text: word_2003.paragraph(runs(text)),
        html: lambda text: f"<p>{tagged(text)}</p>",
        rtf: lambda text: rf"\pard {controls(text)}\par ",
    }[make]
    # A line that is raised as a whole is small print. A note begins with its mark.
    small, note = "^This offer ends on 5 May.^", "^1^ Without tax"
    content = doctwill.load_bytes(
        *make([], before("Report") + before(line) + before(small) + before(note))
    ).content
    assert [text for text in content.split("\n") if text][-3:] == [
        "Dose of 10<sup>3</sup> kg per m<sup>2</sup> and H<sub>2</sub>O, 1,234<sup>2</sup> on the 7th day",
        "This offer ends on 5 May.",
        "<sup>1</sup> Without tax",
    ]


@pytest.mark.parametrize("make", FORMATS)
def test_a_cell_in_small_print_is_not_raised(make):
    rows = [["~Company Name~", "~Phone~ ^1^"], ["^Acme^", "555 0100"], ["^3^", "^a^"]]
    doc = doctwill.load_bytes(*make(rows), include_table_cells=True)
    lines = [line for line in doc.content.split("\n") if line.startswith("|") and "--" not in line]
    assert lines == ["| Company Name | Phone 1 |", "| Acme | 555 0100 |", "| <sup>3</sup> | <sup>a</sup> |"]
    texts = [cell["text"] for cell in doc.tables[0]["cells"]]
    assert texts == ["Company Name", "Phone 1", "Acme", "555 0100", "³", "^(a)"]


def test_a_power_in_a_power():
    cell = "<td>10<sup>10<sup>100</sup></sup></td><td>x<sub>i<sub>max</sub></sub></td>"
    data = f"<p>e<sup>-x<sup>2</sup></sup></p><table><tr><td>A</td><td>B</td></tr><tr>{cell}</tr></table>"
    doc = doctwill.load_bytes("a.html", data.encode(), include_table_cells=True)
    assert doc.content.startswith("e<sup>-x²</sup>\n")
    assert "| 10<sup>10¹⁰⁰</sup> | x<sub>i_(max)</sub> |" in doc.content
    assert [cell["text"] for cell in doc.tables[0]["cells"]][2:] == ["10^(10¹⁰⁰)", "x_(i_(max))"]


def test_the_names_of_columns_in_every_passage_of_a_table(tmp_path):
    rows = [["Vessel^1^", "Volume, m^3^"], *([f"Vessel {n}", f"{n}00^{n}^"] for n in range(500))]
    name, data = docx(rows)
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path)
    assert len(result.chunks) > 2
    names = "| Vessel<sup>1</sup> | Volume, m<sup>3</sup> |"
    assert all(packet["text"].startswith(names) for packet in result.chunks)
    text = "\n".join(packet["text"] for packet in result.chunks)
    assert all(text.count(f"| Vessel {n} | {n}00<sup>{n}</sup> |") == 1 for n in range(500))
    for packet in result.chunks:
        assert "<su" not in json.dumps([unit["text"] for unit in packet.units])


def test_units_that_keep_the_bars_of_a_table_have_no_tags(tmp_path):
    # Only the amounts tell the units of these rows apart, so they keep them in their columns.
    names = "<th>Site</th>" + "<th>SO<sub>2</sub> (µg m<sup>-3</sup>)</th><th>Flag</th><th>Comment</th>" * 5
    rows = (f"<tr><td>Ringsend</td>{f'<td>{n}</td><td></td><td></td>' * 5}</tr>" for n in range(200, 400))
    path = tmp_path / "a.html"
    path.write_text(f"<table><tr>{names}</tr>{''.join(rows)}</table>")
    [result] = doctwill.ingest(path)
    texts = [unit["text"] for packet in result.chunks for unit in packet.units]
    assert any("| Ringsend |" in text for text in texts)
    assert all("SO2 (µg m-3)" in text and "<su" not in text for text in texts)


def test_units_of_single_rows_have_no_tags(tmp_path):
    # Two tables that differ in their amounts only are searched row by row.
    table = "<h2>Halls, m<sup>2</sup></h2><table><tr><th>Site</th><th>SO<sub>2</sub></th></tr>{}</table>"
    rows = "<tr><td>North</td><td>{}</td></tr><tr><td>South</td><td>{}</td></tr>"
    path = tmp_path / "a.html"
    path.write_text("<h1>Air</h1>" + table.format(rows.format(4, 5)) + table.format(rows.format(6, 7)))
    [result] = doctwill.ingest(path)
    texts = [unit["text"] for packet in result.chunks for unit in packet.units]
    assert sum(text.endswith("South  7") for text in texts) == 1
    assert all("m2" in text and "SO2" in text and "<su" not in text for text in texts)


def test_an_exponent_stays_with_its_number_where_a_text_is_cut(tmp_path):
    powers = [f"{n}0<sup>{n + 100}</sup>" for n in range(10, 400)]
    path = tmp_path / "powers.html"
    places = " ".join(f"a<sub>{n} of {n}</sub>" for n in range(300))
    path.write_text(f"<h1>Powers</h1><p>{'*'.join(powers)}</p><p>{places}</p>")
    [result] = doctwill.ingest(path, chunk_size=300)
    texts = [packet["text"] for packet in result.chunks]
    excerpts = [unit.get("excerpt") or "" for packet in result.chunks for unit in packet.units]
    assert len(texts) > 4 and len(excerpts) > 20
    for text in (*texts, *excerpts):
        assert re.sub(r"\b\d+0<sup>\d+</sup>|\ba<sub>(\d+) of \1</sub>", "", text).strip("# Powers*\n") == ""
    # A text that is all raised is cut where it must be.
    parts = list(_split("<sup>" + "1" * 200 + "</sup>", "", 50, len))
    assert "".join(parts) == "<sup>" + "1" * 200 + "</sup>" and len(parts) == 5
