"""Raised and lowered text. `10³` that reads `103` is a wrong value, and nobody can see it.

The files are made up here. `^3^` stands for a raised and `~2~` for a lowered text."""

import io
import json
import re
import struct
import time
import zipfile
from email.message import EmailMessage

import doctwill
import pytest
import test_office_text as office
import test_opendocument as opendocument
import test_ppt_hidden_shapes as old_deck
import test_word_2003 as word_2003
from doctwill._native import _plain_scripts, count_tokens
from doctwill._units import widen
from doctwill.layout import _split
from test_hidden_pictures import ppt_holder, ppt_record, ppt_shape
from test_package_xml import LINKS, parts
from test_part_bounds import pack
from test_sheet_shapes import RELATIONSHIP, book
from test_speaker_note_lists import rewritten, talk
from test_speaker_notes import ppt_slides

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
    page = f"<html><body>{before}{table if rows else ''}</body></html>"
    return "a.html", page.encode("ascii", "xmlcharrefreplace")


def exported(rows, before=""):
    """The same page as Google Docs exports it: a rule for a class raises an exponent."""
    looks = {b"c1": b"baseline", b"c4": b"super", b"c7": b"sub"}
    rules = b"".join(b".%s{color:#000;vertical-align:%s}" % look for look in looks.items())
    name, page = html(rows, before)
    page = page.replace(b"<sup>", b'<span class="c4">').replace(b"<sub>", b'<span class="c7">')
    head = b'<html><head><style type="text/css">ol{margin:0}%s</style></head>' % rules
    return name, re.sub(b"</su[bp]>", b"</span>", page).replace(b"<html>", head)


def pasted(rows, before=""):
    """The same page with what a person copied from there: the element of an exponent says so itself."""
    name, page = html(rows, before)
    for tag, look in ((b"sup", b"super"), (b"sub", b"sub")):
        line = b'<span style="font-size:11pt;vertical-align:baseline;white-space:pre-wrap;">'
        page = page.replace(b"<%s>" % tag, line + b'<span style="font-size:0.6em;vertical-align:%s;">' % look)
        page = page.replace(b"</%s>" % tag, b"</span></span>")
    return name, page


def controls(text):
    signs = {"sup": r"{{\super {}}}", "sub": r"{{\sub {}}}", None: "{}"}
    text = "".join(signs[kind].format(part) for part, kind in pieces(text))
    return "".join(c if c.isascii() else rf"\u{ord(c)}?" for c in text)


def rtf(rows, before=""):
    ends = "".join(rf"\cellx{3000 * (n + 1)}" for n in range(len((rows or [""])[0])))
    lines = ("".join(rf"\intbl {controls(text)}\cell " for text in row) for row in rows)
    table = "".join(rf"\trowd{ends} {line}\row " for line in lines)
    return "a.rtf", rf"{{\rtf1\ansi {before}\pard {table}}}".encode()


def drawn(text):
    """The runs of a text on a slide or in a chart, with a line break for each line end."""
    looks = {"sup": ' baseline="30000"', "sub": ' baseline="-25000"', None: ""}
    lines = (
        "".join(f"<a:r><a:rPr{looks[kind]}/><a:t>{part}</a:t></a:r>" for part, kind in pieces(line))
        for line in text.split("\n")
    )
    return "<a:br/>".join(lines)


def pptx(rows, before=""):
    def cell(text):
        return f"<a:tc><a:txBody><a:bodyPr/><a:p>{drawn(text)}</a:p></a:txBody><a:tcPr/></a:tc>"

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


def style(name, position="", more=""):
    place = f' style:text-position="{position}"' if position else ""
    look = f"<style:text-properties{place}/>"
    return f'<style:style style:name="{name}" style:family="text"{more}>{look}</style:style>'


def span(name, text):
    return f'<text:span text:style-name="{name}">{text}</text:span>'


def spans(text):
    names = {"sup": "Up", "sub": "Down"}
    return "".join(span(names[kind], part) if kind else part for part, kind in pieces(text))


OPEN_STYLES = style("Up", "super 58%") + style("Down", "-33% 58%")


def odt(rows, before=""):
    table = opendocument.table(*(opendocument.row(*map(spans, row)) for row in rows))
    return "a.odt", opendocument.package("odt", before + (table if rows else ""), OPEN_STYLES)


def odp(rows, before=""):
    table = opendocument.table(*(opendocument.row(*map(spans, row)) for row in rows))
    page = f"<draw:page><draw:frame>{table}</draw:frame></draw:page>"
    return "a.odp", opendocument.package("odp", page, OPEN_STYLES)


def rich(text):
    """The runs of a text in a cell of Excel."""
    looks = {"sup": "superscript", "sub": "subscript"}
    look = '<rPr><b/><vertAlign val="{}"/></rPr>'.format
    return "".join(f"<r>{look(looks[kind]) if kind else ''}<t>{part}</t></r>" for part, kind in pieces(text))


def xlsx(rows, inline=False, **more):
    """A workbook with these texts, each as the content of its cell or in the list that all sheets share."""
    texts = [text for row in rows for text in row]
    place = iter(range(len(texts)))

    def cell(name, text):
        number = next(place)
        if text.isdecimal():
            return f'<c r="{name}"><v>{text}</v></c>'
        if text.startswith("="):
            formula, result = text[1:].split("=")
            return f'<c r="{name}" t="str"><f>{formula}</f><v>{result}</v></c>'
        if inline:
            return f'<c r="{name}" t="inlineStr"><is>{rich(text)}</is></c>'
        return f'<c r="{name}" t="s"><v>{number}</v></c>'

    lines = (
        f'<row r="{n}">{"".join(cell(f"{chr(65 + i)}{n}", text) for i, text in enumerate(row))}</row>'
        for n, row in enumerate(rows, 1)
    )
    files = parts(book(rows="".join(lines), **more))
    if not inline:
        link = f'<Relationship Id="texts" Type="{RELATIONSHIP}/sharedStrings" Target="sharedStrings.xml"/>'
        files[LINKS] = files[LINKS].decode().replace("</Relationships>", f"{link}</Relationships>")
        items = "".join(f"<si>{rich(text)}</si>" for text in texts)
        space = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
        files["xl/sharedStrings.xml"] = f'<sst xmlns="{space}">{items}</sst>'
    return pack(files)


def xls(rows, merges=()):
    """The same as an old workbook. A merged range has its corners and a text."""
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet = book.add_sheet("Plan")
    fonts = {kind: xlwt.Font() for kind in (None, "sup", "sub")}
    fonts["sup"].escapement = xlwt.Font.ESCAPEMENT_SUPERSCRIPT
    fonts["sub"].escapement = xlwt.Font.ESCAPEMENT_SUBSCRIPT
    for r, row in enumerate(rows):
        for c, text in enumerate(row):
            if text.isdecimal():
                sheet.write(r, c, int(text))
            elif text:
                sheet.write_rich_text(r, c, [(part, fonts[kind]) for part, kind in pieces(text)])
    for merge in merges:
        sheet.write_merge(*merge)
    data = io.BytesIO()
    book.save(data)
    return data.getvalue()


def excel_2003(rows):
    """The same in the XML of Excel 2003."""
    space, words = "urn:schemas-microsoft-com:office:spreadsheet", "http://www.w3.org/TR/REC-html40"
    lines = ""
    for row in rows:
        texts = [tagged(text).replace("su", "Su") if "<" in tagged(text) else text for text in row]
        cells = [
            f'<Cell><Data ss:Type="Number">{text}</Data></Cell>'
            if text.isdecimal()
            else f'<Cell><ss:Data ss:Type="String" xmlns="{words}"><B>{text}</B></ss:Data></Cell>'
            for text in texts
        ]
        lines += f"<Row>{''.join(cells)}</Row>"
    sheet = f'<Worksheet ss:Name="Plan"><Table>{lines}</Table></Worksheet>'
    return f'<?xml version="1.0"?><Workbook xmlns="{space}" xmlns:ss="{space}">{sheet}</Workbook>'.encode()


PAGES = [html, exported, pasted]
FORMATS = [docx, xml_2003, *PAGES, rtf, pptx, odt, odp]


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
            assert (
                "<su" not in unit["text"] and "Halls of 10^3 m2" in lines[0] and "Volume, m3" in unit["text"]
            )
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


@pytest.mark.parametrize(
    ("title", "typed"), [("Events by group<sup>a</sup>", "group^a"), ("Losses in m<sup>3</sup>", "m3")]
)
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


@pytest.mark.parametrize("make", [docx, xml_2003, *PAGES, rtf, odt])
def test_raised_text_in_running_text(make):
    line = "Dose of 10^3^ kg per m^2^ and H~2~O, 1,234^2^ on the 7^th^ day"
    before = {
        docx: lambda text: office.paragraph(runs(text)),
        xml_2003: lambda text: word_2003.paragraph(runs(text)),
        rtf: lambda text: rf"\pard {controls(text)}\par ",
        odt: lambda text: opendocument.p(spans(text)),
    }.get(make, lambda text: f"<p>{tagged(text)}</p>")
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
    # The style of a page can move a word to where it looks well, and the mark behind it is a mark.
    mark = ("<sup>1</sup>", "¹") if make in (exported, pasted) else ("1", "1")
    assert lines == [
        f"| Company Name | Phone {mark[0]} |",
        "| Acme | 555 0100 |",
        "| <sup>3</sup> | <sup>a</sup> |",
    ]
    texts = [cell["text"] for cell in doc.tables[0]["cells"]]
    assert texts == ["Company Name", f"Phone {mark[1]}", "Acme", "555 0100", "³", "^(a)"]


@pytest.mark.parametrize(
    ("rules", "body", "expected"),
    [
        # Labels, icons and whole lines, which a page moves to where they look well
        (
            ".i{vertical-align:sub}",
            "<a href='/a'>Home</a> <span class=i>Read more</span> <i class=i>▾</i>",
            "[Home](/a) Read more *▾*",
        ),
        (
            "nav a{vertical-align:sub}",
            "<nav><a href='/a'>Home</a><a href='/b'>News</a></nav>",
            "[Home](/a)[News](/b)",
        ),
        (".s{vertical-align:super}", "Total <span class=s>(in thousands)</span>", "Total (in thousands)"),
        (".s{vertical-align:super}", "one<span class=s>two<br>three</span>", "onetwo  \nthree"),
        # Text that is moved by a length or to an edge, or for a printer or a pointer
        (
            ".m{vertical-align:middle}.t{vertical-align:3px}",
            "x<span class=m>2</span><span class=t>3</span>",
            "x23",
        ),
        (
            "@media print{.p{vertical-align:super}}.p:hover{vertical-align:super}",
            "x<span class=p>2</span>",
            "x2",
        ),
        # The strongest rule counts, and before most of them the style of an element.
        (
            "span{vertical-align:sub}.a{vertical-align:super}",
            "x<span>1</span> y<span class=a>2</span>",
            "x<sub>1</sub> y<sup>2</sup>",
        ),
        (".a{vertical-align:super}#b{vertical-align:baseline}", "x<span class=a id=b>1</span>", "x1"),
        (".a{vertical-align:super}", "x<span class=a style='vertical-align:baseline'>1</span>", "x1"),
        (
            "p .a{vertical-align:sub !important}",
            "x<b class=a style='vertical-align:super'>1</b>",
            "x<sub>**1**</sub>",
        ),
        # What stands in raised text is raised with it.
        (
            ".s{vertical-align:super}",
            "10<sup><span class=s>3</span></sup> or 10<span class=s><b class=s>4</b></span>",
            "10<sup>3</sup> or 10<sup>**4**</sup>",
        ),
        # Marks of notes, side by side and in front of a note
        (
            ".s{vertical-align:super}",
            "Lee<span class=s>1</span><span class=s>,</span><span class=s>2</span> <a class=s href='#n'>*</a>",
            "Lee<sup>1,2</sup> <sup>[*](#n)</sup>",
        ),
    ],
)
def test_a_style_raises_an_exponent_and_no_label(rules, body, expected):
    page = f"<html><head><style>{rules}</style></head><body><p>{body}</p></body></html>"
    assert doctwill.load_bytes("a.html", page.encode()).content == expected


@pytest.mark.parametrize(
    ("plain", "rich"),
    [
        # What programs write for those who cannot read the other version
        ("Load: 103 kg for 5 m2.\nCosts: 1,2342 (10-6 lost)", True),
        ("Load: kg for 5 m2.\nCosts: *1,2342*.", True),
        # The plain text says it right, or no number is wrong in it.
        ("Load: 10^3 kg for 5 m2.\nCosts: 1,234 (2), 10^-6 lost", False),
        ("Load: 10³ kg for 5 m².\nCosts: 1,234² (10⁻⁶ lost)", False),
        ("Load: see below, for 5 m2.\nCosts: 1,234", False),
        # It says much that the other version leaves out.
        (
            "Load: 103 kg\nThe meeting moves to Tuesday. Bring your notes and a drawing of the old bridge.",
            False,
        ),
    ],
)
@pytest.mark.parametrize("make", PAGES)
def test_a_mail_is_read_from_the_version_with_the_right_numbers(make, plain, rich):
    _, page = make(
        [],
        f"<p>Load: {tagged('10^3^')} kg for 5 {tagged('m^2^')}.</p><p>Costs: <b>{tagged('1,234^2^')}</b> ({tagged('10^-6^')} lost)</p>",
    )
    message = EmailMessage()
    message["Subject"], message["From"] = "Bridge", "mia@example.com"
    message.set_content(plain)
    message.add_alternative(page.decode(), subtype="html")
    doc = doctwill.load_bytes("a.eml", message.as_bytes())
    right = (
        "Load: 10<sup>3</sup> kg for 5 m<sup>2</sup>.\n\nCosts: **1,234<sup>2</sup>** (10<sup>-6</sup> lost)"
    )
    assert (right in doc.content) == rich, doc.content
    assert (plain.split("\n")[0] in doc.content) != rich
    # A number that the plain text has wrong is no word that is missing.
    assert "hidden_content" not in doc.metadata


def test_a_mail_with_units_and_ordinals_stays_plain():
    message = EmailMessage()
    message.set_content("The hall has 500 m2. We meet on the 7th.")
    message.add_alternative(
        "<p>The <b>hall</b> has 500 m<sup>2</sup>. We meet on the 7<sup>th</sup>.</p>", subtype="html"
    )
    assert "The hall has 500 m2" in doctwill.load_bytes("a.eml", message.as_bytes()).content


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


def grouped_html(names):
    """A table with two groups over the names of its columns."""
    groups = '<tr><th rowspan="2">Region</th><th colspan="2">Forests</th><th colspan="2">Parks</th></tr>'
    head = "".join(f"<th>{tagged(name)}</th>".replace("\n", "<br>") for name in names)
    rows = "".join(f"<tr><td>Region {n}</td>{f'<td>{n},100</td>' * 4}</tr>" for n in range(1, 400))
    return "a.html", f"<html><body><table>{groups}<tr>{head}</tr>{rows}</table></body></html>".encode()


def grouped_sheet(names):
    """The same as an old workbook."""
    rows = [[], ["", *names], *([f"Region {n}", *[f"{n}100"] * 4] for n in range(1, 400))]
    merges = [(0, 1, 0, 0, "Region"), (0, 0, 1, 2, "Forests"), (0, 0, 3, 4, "Parks")]
    return "a.xls", xls(rows, merges)


@pytest.mark.parametrize("make", [grouped_html, grouped_sheet])
def test_a_passage_says_the_names_below_a_group_once(make, tmp_path):
    """The name of a column that has two lines and raised text is the one of its cell."""
    name, data = make(["Volume\n(000 m^3^)", "Change^1^\n(%)", "Volume\n(000 m^3^)", "Change^1^\n(%)"])
    path = tmp_path / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path)
    assert len(result.chunks) > 1
    names = " | ".join(
        f"{group} / {name}"
        for group in ("Forests", "Parks")
        for name in ("Volume (000 m<sup>3</sup>)", "Change<sup>1</sup> (%)")
    )
    for packet in result.chunks:
        assert f"| Region | {names} |\n| --- |" in packet["text"]
        assert packet["text"].count("(000 m<sup>3</sup>)") == 2
        assert "³" not in packet["text"] and "¹" not in packet["text"]


def test_a_table_in_a_cell_says_the_raised_names_around_it(tmp_path):
    def table(*rows):
        cells = ("".join(f"<td>{text}</td>" for text in row) for row in rows)
        return "<table>" + "".join(f"<tr>{row}</tr>" for row in cells) + "</table>"

    def held(town):
        return table(["Good", "Load"], *([f"{town} {good}", 7] for good in ("fish", "ore")))

    names = [f"<b>{tagged(name)}</b>" for name in ("Port", "Site", "Load, 10^3^ t")]
    rows = [[tagged("Hof^a^"), tagged("CO~2~"), held("Hof")], [tagged("Pier 10^2^"), "Quay", held("Ulm")]]
    path = tmp_path / "a.html"
    path.write_text(f"<html><body>{table(names, *rows)}</body></html>")
    [result] = doctwill.ingest(path)
    for good, place, typed in (
        ("Hof ore", "Hof<sup>a</sup> › CO<sub>2</sub>", "Hof^a › CO2"),
        ("Ulm ore", "Pier 10<sup>2</sup> › Quay", "Pier 10^2 › Quay"),
    ):
        [packet] = [packet for packet in result.chunks if good in packet["text"]]
        assert f"{place} › Load, 10<sup>3</sup> t\n" in packet["text"]
        for text in (packet["index_text"], *(unit["text"] for unit in packet.units)):
            assert f"{typed} › Load, 10^3 t\n" in text


@pytest.mark.parametrize(
    ("position", "tag"),
    [
        *[("super 58%", "sup"), ("33%", "sup"), ("17% 100%", "sup"), ("sub 58%", "sub"), ("-33% 58%", "sub")],
        # A text that is moved by a hair stands on its line.
        *[("16% 100%", None), ("-5% 100%", None), ("0% 100%", None), ("0% 58%", None), ("high", None)],
    ],
)
def test_where_the_text_of_an_opendocument_file_stands(position, tag):
    body = opendocument.p("Dose of 10" + span("Moved", "3") + " kg")
    for styles, common in [
        (style("Moved", position), None),
        # The name of a common style, itself or as the parent of one in the text
        ("", f"<office:styles>{style('Moved', position)}</office:styles>"),
        (
            style("Moved", more=' style:parent-style-name="Far"'),
            f"<office:styles>{style('Far', position)}</office:styles>",
        ),
    ]:
        content = opendocument.load("odt", body, styles, common).content
        assert content == ("Dose of 103 kg" if tag is None else f"Dose of 10<{tag}>3</{tag}> kg")


@pytest.mark.parametrize(
    ("text", "expected"),
    [
        # An exponent in smaller letters, as LaTeX converters and LibreOffice write it
        (r"E = 10{\up6\fs16 -3} J of CO{\dn6\fs16 2}", "E = 10<sup>-3</sup> J of CO<sub>2</sub>"),
        (r"1,234{\*\updnprop5801}\up8 2\up0  and {\up8 1} Source", "1,234<sup>2</sup> and 1 Source"),
        # Six half points unless the word says how many, which is half of these letters
        (r"m{\up 2}, x{\dn 1}", "m<sup>2</sup>, x<sub>1</sub>"),
        # A sixth of the size, and a little less
        (r"\fs36 a{\up6 2} b{\up5 2} c{\dn6 2} d{\dn5 2}", "a<sup>2</sup> b2 c<sub>2</sub> d2"),
        # Several runs are one mark, whatever they look like.
        (r"Lee{\up8 1{\b ,}2} of Bonn", "Lee<sup>1,2</sup> of Bonn"),
        (r"x{\up8 2\plain  and 3}", "x<sup>2</sup> and 3"),
        # Words that are moved to their place, a gap, an ornament, and a line that is moved as a whole
        (r"Name:{\dn8 Mia Example}", "Name:Mia Example"),
        (r"Total {\up8 a}{\up8  b}", "Total a b"),
        (r"W{\up8 a}v{\dn8 e}s", "Waves"),
        (r"{\up8 Offer}", "Offer"),
        # The file says itself what it is.
        (
            r"x{\up8\super 2} y{\up8\sub 2} z{\super\nosupersub\up8 2}",
            "x<sup>2</sup> y<sub>2</sub> z<sup>2</sup>",
        ),
    ],
)
def test_text_that_an_rtf_file_moves_off_its_line(text, expected):
    data = rf"{{\rtf1\ansi\deff0{{\fonttbl{{\f0 Arial;}}}}\pard {text}\par}}"
    assert doctwill.load_bytes("a.rtf", data.encode()).content == expected
    row = rf"{{\rtf1\ansi \trowd\cellx3000\cellx6000 \intbl {text}\cell B\cell \row}}"
    doc = doctwill.load_bytes("a.rtf", row.encode(), include_table_cells=True)
    assert doc.content.split("\n")[0] == f"| {expected.replace('**', '')} | B |"


def test_raised_text_in_the_spans_and_links_of_an_opendocument_file():
    def link(text):
        return f'<text:a {opendocument.XLINK} xlink:href="https://example.org/a">{text}</text:a>'

    cited = "<text:note-citation>1</text:note-citation>"
    note = (
        f"<text:note>{cited}<text:note-body>{opendocument.p(spans('In m^3^'))}</text:note-body></text:note>"
    )
    remark = f"<office:annotation>{opendocument.p(spans('Not H~2~O'))}</office:annotation>"
    lines = {
        # A part of a raised text is raised too, unless it says that it stands on the line.
        "10" + span("Up", "1" + span("Bold", "2")) + " t": "10<sup>12</sup> t",
        "m" + span("Up", "2" + span("Flat", " of") + " a") + " hall": "m<sup>2</sup> of <sup>a</sup> hall",
        # No mark is left of raised text that holds nothing.
        "One"
        + span("Up", "")
        + " two"
        + span("Up", " ")
        + "three"
        + span("Up", "<text:s/>"): "One two three",
        "Paid 56" + span("Up", link("2")) + " and " + link(spans("10^3^")): (
            "Paid 56[<sup>2</sup>](https://example.org/a) and [10<sup>3</sup>](https://example.org/a)"
        ),
        # The mark of a note says itself what it is.
        "Paid 7"
        + span("Up", note)
        + remark: "Paid 7[^1]\n\n[^1]: In m<sup>3</sup>\n\n**Comment:** Not H<sub>2</sub>O",
    }
    more = style("Flat", "0% 100%") + style("Bold", more="")
    body = "".join(map(opendocument.p, lines))
    content = opendocument.load("odt", body, OPEN_STYLES + more).content
    assert content == "\n\n".join(lines.values())


@pytest.mark.parametrize(
    ("own", "common", "expected"),
    [
        # The text names a common style, one that has it as its parent, or a style of its own that has it so.
        ("", "", "10<sup>3</sup>"),
        ("", style("T", more=' style:parent-style-name="Up"'), "10<sup>3</sup>"),
        (style("T", more=' style:parent-style-name="Up"'), "", "10<sup>3</sup>"),
        (style("T", "0% 100%", ' style:parent-style-name="Up"'), "", "103"),
    ],
)
def test_common_styles_raise_the_text_of_an_opendocument_file(own, common, expected):
    text = opendocument.p("10" + span("T" if own or common else "Up", "3"))
    common = f"<office:styles>{style('Up', 'super 58%')}{common}</office:styles>"
    assert opendocument.load("odt", text, own, common).content == expected


def test_raised_text_in_headings_lists_and_slides():
    heading = f'<text:h text:outline-level="1">{spans("Halls of 10^3^ m^2^")}</text:h>'
    items = opendocument.entries(
        opendocument.entry(spans("CO~2~")), opendocument.entry(spans("On the 7^th^"))
    )
    content = opendocument.load("odt", heading + items, OPEN_STYLES).content
    assert content.startswith("# Halls of 10<sup>3</sup> m<sup>2</sup>\n")
    assert "- CO<sub>2</sub>\n- On the 7th" in content

    def frame(text, kind=""):
        kind = kind and f' presentation:class="{kind}"'
        return f"<draw:frame{kind}><draw:text-box>{opendocument.p(spans(text))}</draw:text-box></draw:frame>"

    page = frame("Area, m^2^", "title") + frame("SO~4~^2-^") + frame("Rate^1^", "footer")
    slide = opendocument.load("odp", f"<draw:page>{page}</draw:page>", OPEN_STYLES)
    assert slide.content.split("\n\n") == [
        "## Area, m<sup>2</sup>",
        "SO<sub>4</sub><sup>2-</sup>",
        "Rate<sup>1</sup>",
    ]


def test_raised_text_in_a_worksheet(tmp_path):
    grid = [opendocument.row(*map(spans, row)) for row in ROWS]
    box = f"<draw:frame><draw:text-box>{opendocument.p(spans('All in 10^3^'))}</draw:text-box></draw:frame>"
    path = tmp_path / "a.ods"
    path.write_bytes(
        opendocument.package("ods", opendocument.table(opendocument.tag("shapes", box), *grid), OPEN_STYLES)
    )
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.content == f"# Data\n\n{MARKDOWN}\n\nAll in 10<sup>3</sup>"
    [table] = doc.tables
    assert table["headers"] == VALUES[0]
    assert [cell["text"] for cell in table["cells"]] == [text for row in VALUES for text in row]
    [result] = doctwill.ingest(path)
    text = "\n".join(unit["text"] for packet in result.chunks for unit in packet.units)
    assert "<su" not in text and "10^3" in text and "CO2 in air" in text and "103" not in text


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
    # Without blanks, as in Chinese, neither the number nor a tag is cut in two.
    for budget in range(24, 90):
        for part in _split("合計1,234<sup>2</sup>排出量" * 9, "", budget, len):
            assert re.sub("1,234<sup>2</sup>|[合計排出量]", "", part) == ""
    # A text that is all raised is cut where it must be.
    parts = list(_split("<sup>" + "1" * 200 + "</sup>", "", 50, len))
    assert "".join(parts) == "<sup>" + "1" * 200 + "</sup>" and len(parts) == 5
    # An excerpt does not take a part of it.
    text = "Area\n<sup>" + "as of " * 60 + "</sup>"
    assert widen(text, 0, 4, size=40) == (0, 4, "")
    for size in range(10, 60):
        start, end, _ = widen("Area\n" + "<sup>2</sup>" * 40, 0, 4, size=size, measure=len)
        assert start == 0 and re.fullmatch("Area(\n(<sup>2</sup>)+)?", ("Area\n" + "<sup>2</sup>" * 40)[:end])


@pytest.mark.parametrize("inline", [False, True])
def test_raised_text_in_the_cells_of_a_workbook(inline, tmp_path):
    path = tmp_path / "a.xlsx"
    path.write_bytes(xlsx(ROWS, inline))
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.content == f"# Plan\n\n{MARKDOWN}"
    [table] = doc.tables
    assert table["headers"] == VALUES[0]
    assert [cell["text"] for cell in table["cells"]] == [text for row in VALUES for text in row]

    [result] = doctwill.ingest(path)
    [packet] = result.chunks
    rows = [line.strip("| ") for line in MARKDOWN.split("\n") if "---" not in line]
    # A list of two columns without a header
    assert packet["text"].split("\n") == ["Plan!A1:B5", *(row.replace(" | ", ": ") for row in rows)]
    # Values are plain, and a search finds them as people type them.
    cells = packet["data"]["cells"]
    assert [cell["value"] for cell in cells] == [text for row in VALUES for text in row]
    assert all("shown" not in cell for cell in cells)
    assert packet["index_text"].split("\n") == [
        "Plan",
        "Quantity^1 | Area, m2",
        "CO2 in air | 10^3",
        "Sales | 1,234^2",
        "Rate^a | 56^a",
        "SO42- | 10^-6",
    ]


def test_conversions_of_a_workbook_with_raised_text(tmp_path):
    rows = (opendocument.row(*map(spans, row)) for row in ROWS)
    ods = opendocument.package("ods", opendocument.table(*rows), OPEN_STYLES)
    for name, data in (
        ("a.xlsx", xlsx(ROWS)),
        ("a.xls", xls(ROWS)),
        ("a.xml", excel_2003(ROWS)),
        ("a.ods", ods),
    ):
        path = tmp_path / name
        path.write_bytes(data)
        assert "Sales\t1,234²\nRate^(a)\t56^(a)\nSO₄²⁻\t10⁻⁶" in doctwill.convert(path, to="text")
        for form in ("html", "xml"):
            text = doctwill.convert(path, to=form)
            assert ">10<sup>3</sup></" in text and ">CO<sub>2</sub> in air</" in text and "&lt;" not in text
    # A tag that a cell itself holds is a text.
    path = tmp_path / "b.xlsx"
    path.write_bytes(xlsx([["Tag", "Area"], ["m&lt;sup>2&lt;/sup> *a*", "10^3^ &lt;br>\n&amp;lt;"]]))
    assert "m<sup>2</sup> *a*\t10³ <br> &lt;" in doctwill.convert(path, to="text")
    text = doctwill.convert(path, to="html")
    assert ">m&lt;sup&gt;2&lt;/sup&gt; *a*</td>" in text
    assert ">10<sup>3</sup> &lt;br&gt;<br>\n&amp;lt;</td>" in text


def test_raised_text_in_a_workbook_with_a_long_list_of_texts():
    files = zipfile.ZipFile(io.BytesIO(xlsx([["Area", "10^3^ m^2^"]])))
    files = {name: files.read(name).decode() for name in files.namelist()}
    more = "".join(f"<si><t>Text {n:099}</t></si>" for n in range(40_000))
    files["xl/sharedStrings.xml"] = files["xl/sharedStrings.xml"].replace("</sst>", f"{more}</sst>")
    assert len(files["xl/sharedStrings.xml"]) > 4 << 20
    assert "10<sup>3</sup> m<sup>2</sup>" in doctwill.load_bytes("a.xlsx", pack(files)).content


def test_a_workbook_repeats_the_names_of_its_columns_with_their_tags(tmp_path):
    names = ["Station", "Area, m^2^", "Output^1^", "CO~2~ in air"]
    path = tmp_path / "a.xlsx"
    path.write_bytes(xlsx([names, *([f"Station {n}", str(n), str(n * 7), str(n * 9)] for n in range(1, 90))]))
    typed = ["Station", "Area, m²", "Output¹", "CO₂ in air"]
    assert doctwill.load(path).tables[0]["headers"] == typed
    [result] = doctwill.ingest(path, chunk_size=300)
    assert len(result.chunks) > 3
    for packet in result.chunks:
        assert (
            "Station | Area, m<sup>2</sup> | Output<sup>1</sup> | CO<sub>2</sub> in air\n" in packet["text"]
        )
        fields = {cell["field"] for cell in packet["data"]["cells"] if "field" in cell}
        assert fields <= set(typed) and len(fields) >= 3
        assert "Area, m2" in packet["index_text"] and "<" not in packet["index_text"]
        assert all("<" not in unit["text"] for unit in packet.units)


def test_formulas_name_the_cells_with_raised_text(tmp_path):
    path = tmp_path / "a.xlsx"
    rows = [
        ["Station", "Area, m^2^", "Rate"],
        ["A^(a)^", "17", "=B2*2=34"],
        ["CO~2~", "23", "=SUM(B2:B3)=40"],
    ]
    path.write_bytes(xlsx([*rows, ["D", "29", "=A2=A"]]))
    [result] = doctwill.ingest(path)
    said = result.chunks[1]
    assert (
        said["text"]
        == """\
Plan › Formulas
A<sup>(a)</sup> · Rate (C2) = Area, m<sup>2</sup> (B2) × 2
C2: =B2*2 → 34, from B2 = 17
Rate (C3) = sum of Area, m<sup>2</sup> (B2:B3: A<sup>(a)</sup>, CO<sub>2</sub>)
C3: =SUM(B2:B3) → 40, from B2 = 17, B3 = 23
D · Rate (C4) = Station (A2)
C4: =A2 → A, from A2 = A<sup>(a)</sup>"""
    )
    for text in (said["index_text"], *(unit["text"] for unit in said.units)):
        assert "A^a · Rate = Area, m2 × 2\nRate = sum of Area, m2 (A^a, CO2)" in text


def test_a_long_cell_of_a_workbook_is_not_cut_inside_raised_text(tmp_path):
    long = "".join(f"10^{n}^ kg of CO~2~ and\nm^2^ " for n in range(100, 160))
    raised, small = ("Remark ^" + "in small print " * n + "^ behind it" for n in (6, 9))
    path = tmp_path / "a.xlsx"
    path.write_bytes(xlsx([["Remark", "Text"], ["1", long], ["2", raised], ["3", small]]))
    letters = re.compile(r"[\s^()]").sub
    expected = {"B2": _plain_scripts(tagged(long)), "B3": raised, "B4": small}
    for size in range(24, 60):
        [result] = doctwill.ingest(path, chunk_size=size)
        cells = [cell for packet in result.chunks for cell in packet["data"]["cells"]]
        for name, text in expected.items():
            parts = [cell["value"] for cell in cells if cell["cell"] == name]
            assert letters("", "".join(parts)) == letters("", text)
            assert len(parts) > 1 or name != "B2"
        for packet in result.chunks:
            for text in (packet["text"], *(unit["excerpt"] for unit in packet.units)):
                assert "<" not in re.sub(r"<(su[bp])>[^<]+</\1>", "", text)


@pytest.mark.parametrize("make", [xls, excel_2003])
def test_raised_text_in_the_cells_of_an_old_workbook(make, tmp_path):
    path = tmp_path / {xls: "a.xls", excel_2003: "a.xml"}[make]
    path.write_bytes(make(ROWS))
    doc = doctwill.load(path, include_table_cells=True)
    assert doc.content.split("\n\n")[-1] == MARKDOWN
    [table] = doc.tables
    assert table["headers"] == VALUES[0]
    assert [cell["text"] for cell in table["cells"]] == [text for row in VALUES for text in row]
    [result] = doctwill.ingest(path)
    [packet] = result.chunks
    assert MARKDOWN in packet["text"] and "<" not in packet["index_text"]
    assert "10^3" in packet["index_text"] and "CO2 in air" in packet["index_text"]


def test_a_cell_with_a_raised_blank_is_empty():
    rows = [["Station", "Area"], ["A", "^ ^"], ["^ ^", "17"], ["B", "19"]]
    for name, data in (("a.xlsx", xlsx(rows)), ("a.xls", xls(rows)), ("a.xml", excel_2003(rows))):
        content = doctwill.load_bytes(name, data).content
        assert content.endswith("| Station | Area |\n| --- | --- |\n| A |  |\n|  | 17 |\n| B | 19 |"), name


@pytest.mark.parametrize("make", [xlsx, lambda rows: xlsx(rows, inline=True), xls, excel_2003])
def test_raised_text_in_the_typed_cells_of_a_workbook(make):
    names = ["Station", "Area, m^2^", "Output^1^"]
    rows = [["A^1^", "17", "1,234^2^"], ["B", "19", "10^-6^"], ["CO~2~", "23", "7^th^ day"]]
    with doctwill.read_workbook(make([names, *rows])) as book:
        [table] = book.sheets[0].tables
        assert [column.name for column in table.columns] == ["Station", "Area, m²", "Output¹"]
        values = [row.values for row in table.iter_rows()]
    assert values == [("A¹", 17, "1,234²"), ("B", 19, "10⁻⁶"), ("CO₂", 23, "7th day")]


def test_raised_text_in_the_title_of_a_slide(tmp_path):
    def holder(number, text, kind="title"):
        return (
            f'<p:sp><p:nvSpPr><p:cNvPr id="{number}" name="Title {number}"/><p:cNvSpPr/><p:nvPr><p:ph type="{kind}"/></p:nvPr>'
            f"</p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p>{drawn(text)}</a:p></p:txBody></p:sp>"
        )

    path = tmp_path / "a.pptx"
    # The first shape that says it is the title has no words.
    path.write_bytes(
        office.deck(holder(2, "") + holder(3, "CO~2~ from 10^3^ km^2^\nof the 7^th^ *site*", "ctrTitle"))
    )
    doc = doctwill.load(path)
    title = r"CO<sub>2</sub> from 10<sup>3</sup> km<sup>2</sup> of the 7th \*site\*"
    assert doc.content == f"## {title}"
    [result] = doctwill.ingest(path)
    [packet] = result.chunks
    assert packet["text"] == f"## {title}".replace("\\", "")
    assert "CO2 from 10^3 km2 of the 7th" in packet["index_text"]
    assert doctwill.convert(path, to="text").strip() == "CO₂ from 10³ km² of the 7th *site*"
    # A whole title in small print is no power.
    path.write_bytes(office.deck(holder(2, "^Results of the year^")))
    assert doctwill.load(path).content == "## Results of the year"


def diagram(*points):
    """The data of a SmartArt drawing. Each point has the number of the one above it, or `top`."""
    space = 'xmlns:dgm="http://schemas.openxmlformats.org/drawingml/2006/diagram"'
    words = '<dgm:pt modelId="{}"><dgm:t><a:bodyPr/><a:p>{}</a:p></dgm:t></dgm:pt>'.format
    link = '<dgm:cxn modelId="{}" srcId="{}" destId="{}" srcOrd="{}" destOrd="0"/>'.format
    rows = "".join(words(n, drawn(text)) for n, (_, text) in enumerate(points))
    links = "".join(link(100 + n, above, n, n) for n, (above, _) in enumerate(points))
    return (
        f'<dgm:dataModel {space} xmlns:a="{office.DRAWING}"><dgm:ptLst><dgm:pt modelId="top" type="doc"/>{rows}'
        f"</dgm:ptLst><dgm:cxnLst>{links}</dgm:cxnLst></dgm:dataModel>"
    )


DIAGRAM = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
GRAPHIC = (
    f'<a:graphic xmlns:a="{office.DRAWING}"><a:graphicData uri="{DIAGRAM}">'
    f'<dgm:relIds xmlns:dgm="{DIAGRAM}" r:dm="data"/></a:graphicData></a:graphic>'
)


def slide_diagram(points):
    frame = (
        '<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id="9" name="Flow"/><p:cNvGraphicFramePr/><p:nvPr/>'
        f"</p:nvGraphicFramePr><p:xfrm/>{GRAPHIC}</p:graphicFrame>"
    )
    space = f'xmlns:p="{office.SLIDES}" xmlns:a="{office.DRAWING}" xmlns:r="{office.OFFICE}"'
    main, slide = "ppt/presentation.xml", "ppt/slides/slide1.xml"
    files = {
        main: f'<p:presentation {space}><p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst></p:presentation>',
        slide: f"<p:sld {space}><p:cSld><p:spTree>{frame}</p:spTree></p:cSld></p:sld>",
        "ppt/diagrams/data1.xml": diagram(*points),
    }
    links = {
        main: [("s", "slide", "slides/slide1.xml")],
        slide: [("data", "diagramData", "../diagrams/data1.xml")],
    }
    return "a.pptx", office.package(main, "presentationml.presentation", files, links)


def word_diagram(points):
    space = f'xmlns:w="{office.WORD}" xmlns:r="{office.OFFICE}"'
    inline = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
    body = (
        f'<w:p><w:r><w:drawing><wp:inline xmlns:wp="{inline}"><wp:extent cx="9" cy="9"/>'
        f'<wp:docPr id="1" name="Flow"/>{GRAPHIC}</wp:inline></w:drawing></w:r></w:p>'
    )
    main = "word/document.xml"
    files = {
        main: f"<w:document {space}><w:body>{body}</w:body></w:document>",
        "word/diagrams/data1.xml": diagram(*points),
    }
    links = {main: [("data", "diagramData", "diagrams/data1.xml")]}
    return "a.docx", office.package(main, "wordprocessingml.document", files, links)


@pytest.mark.parametrize("make", [slide_diagram, word_diagram])
@pytest.mark.parametrize("above", ["top", 0])
def test_raised_text_in_a_diagram(make, above, tmp_path):
    name, data = make(
        [
            ("top", "D = 5.81 × 10^-6^"),
            (above, "Fe(OH)~3~ on the 2^nd^ day"),
            ("top", "^small print^"),
        ]
    )
    path = tmp_path / name
    path.write_bytes(data)
    content = doctwill.load(path).content
    # Slides show the points below others as a list.
    assert ("\n  - Fe(OH)" in content) == (name == "a.pptx" and above == 0)
    lines = [line.lstrip("- ") for line in content.split("\n") if line]
    assert lines == ["D = 5.81 × 10<sup>-6</sup>", "Fe(OH)<sub>3</sub> on the 2nd day", "small print"]
    [result] = doctwill.ingest(path)
    texts = "\n".join(packet["index_text"] or packet["text"] for packet in result.chunks)
    assert "10^-6" in texts and "Fe(OH)3 on the 2nd day" in texts and "<su" not in texts
    assert "10⁻⁶" in doctwill.convert(path, to="text")


NOTES = ["Dose of 10^3^ mg/m^2^", "At 56^(a)^ of CO~2~", "On the 7^th^ day"]
SPOKEN = "Dose of 10<sup>3</sup> mg/m<sup>2</sup>\nAt 56<sup>(a)</sup> of CO<sub>2</sub>\nOn the 7th day"


def old_notes(*lines):
    """The box of a page of notes in a binary deck."""
    paragraphs = characters = b""
    for line in lines:
        parts = pieces(line)
        paragraphs += struct.pack("<IHI", sum(len(part) for part, _ in parts) + 1, 0, 0)
        for n, (part, kind) in enumerate(parts, 1):
            characters += struct.pack("<II", len(part) + (n == len(parts)), (kind is not None) << 19)
            characters += struct.pack("<h", {"sup": 30, "sub": -25}[kind]) if kind else b""
    words = "\r".join("".join(part for part, _ in pieces(line)) for line in lines)
    text = old_deck.text_header(2) + old_deck.chars(words) + ppt_record(0x0FA1, paragraphs + characters)
    name = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    return ppt_holder(0xF004, name, ppt_holder(0xF00D, text))


@pytest.mark.parametrize("form", ["pptx", "ppt", "ppt without pages"])
def test_raised_text_in_the_notes_of_a_slide(form, tmp_path):
    path = tmp_path / f"a.{form[:4].strip()}"
    if form == "pptx":
        path = talk(tmp_path, *(f"<a:p>{drawn(line)}</a:p>" for line in NOTES))
    elif form == "ppt":
        slide = [old_deck.text_shape("Zeitplan")]
        path.write_bytes(old_deck.build_deck(slide_shapes=slide, notes_shapes=[old_notes(*NOTES)]))
    else:
        path.write_bytes(ppt_slides(([ppt_shape(text="Zeitplan"), old_notes(*NOTES)], False)))
    [result] = doctwill.ingest(path)
    [packet] = result.chunks
    assert packet["text"].endswith(f"Zeitplan\nNotes\n{SPOKEN}")
    [unit] = [unit for unit in packet.units if unit["text"].startswith("Notes")]
    assert unit["text"] == "Notes\nDose of 10^3 mg/m2\nAt 56^a of CO2\nOn the 7th day"
    assert packet["text"][slice(*unit["span"])] == f"Notes\n{SPOKEN}"


def charted(data, **texts):
    """The package with raised and lowered runs in the texts of its charts, each found by its first word."""

    def change(xml):
        for text in texts.values():
            word, runs = re.match(r"\w+", text)[0], drawn(text)
            first, *rest = re.split(rf"<a:r>(?:<a:rPr[^>]*/>)?<a:t>{word}</a:t></a:r>", xml)
            assert len(rest) == 1, word
            xml = first + runs + rest[0]
        return xml

    return rewritten(data, r"(xl|ppt)/charts/chart[^/]*\.xml", change)


def test_raised_text_in_the_titles_of_a_chart_on_a_sheet(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    data = io.BytesIO()
    with xlsxwriter.Workbook(data) as made:
        sheet = made.add_worksheet("Wells")
        for row, values in enumerate([("Dose", "Yield"), (5, 1200), (10, 1350), (20, 1410)]):
            sheet.write_row(row, 0, values)
        chart = made.add_chart({"type": "line"})
        chart.add_series(
            {"name": "=Wells!$B$1", "categories": "=Wells!$A$2:$A$4", "values": "=Wells!$B$2:$B$4"}
        )
        chart.set_title({"name": "Flow"})
        chart.set_x_axis({"name": "Area"})
        chart.set_y_axis({"name": "Carbon"})
        sheet.insert_chart("D2", chart)
    path = tmp_path / "a.xlsx"
    path.write_bytes(
        charted(data.getvalue(), title="Flow, 10^3^ m^3^/s", x="Area, m^2^", y="Carbon as CO~2~^(a)^")
    )
    doc = doctwill.load(path)
    title = "Flow, 10<sup>3</sup> m<sup>3</sup>/s"
    assert f"## Line chart: {title}\n" in doc.content
    assert "Value axis: Carbon as CO<sub>2</sub><sup>(a)</sup>." in doc.content
    assert "| Area, m<sup>2</sup> | Yield |" in doc.content
    assert doc.tables[-1]["headers"] == ["Area, m²", "Yield"]
    assert doc.metadata["charts"][0]["title"] == "Flow, 10³ m³/s"
    [result] = doctwill.ingest(path)
    [packet] = [packet for packet in result.chunks if packet["data"].get("chart")]
    assert packet["data"]["chart"]["title"] == "Flow, 10³ m³/s"
    assert packet["data"]["chart"]["series"][0]["values"] == "Wells!$B$2:$B$4"
    assert (
        f"Wells › Line chart: {title}\n" in packet["text"] and "| Area, m<sup>2</sup> |" not in packet["text"]
    )
    assert "Area, m<sup>2</sup> | Yield\n5 | 1200" in packet["text"]
    assert "Flow, 10^3 m3/s" in packet["index_text"] and "Carbon as CO2^a" in packet["index_text"]
    assert "<" not in packet["index_text"] and all("<" not in unit["text"] for unit in packet.units)
    text = doctwill.convert(path, to="text")
    assert "Line chart: Flow, 10³ m³/s" in text and "Area, m²\tYield" in text and "<" not in text
    with doctwill.read_workbook(path) as book:
        assert [chart.title for chart in book.sheets[0].charts] == ["Flow, 10³ m³/s"]


def test_raised_text_in_a_chart_on_a_slide(tmp_path):
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck = pptx.Presentation()
    data = CategoryChartData()
    data.categories = ["CO2", "Methane"]
    data.add_series("2024", (1.5, 3))
    box = (0, 0, 5_000_000, 3_000_000)
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    chart = slide.shapes.add_chart(XL_CHART_TYPE.BAR_CLUSTERED, *box, data).chart
    chart.has_title = True
    chart.chart_title.text_frame.text = "Emissions"
    chart.category_axis.axis_title.text_frame.text = "Gas"
    chart.value_axis.axis_title.text_frame.text = "Tonnes"
    points = chart.plots[0].series[0].points
    points[0].data_label.text_frame.text = "Same"
    points[1].data_label.text_frame.text = "Three"
    data = io.BytesIO()
    deck.save(data)
    path = tmp_path / "a.pptx"
    texts = {
        "title": "Emissions, 10^3^ t",
        "x": "Gas^1^",
        "y": "Tonnes of CO~2~",
        "label": "Three^2^",
    }
    made = charted(data.getvalue(), **texts)
    path.write_bytes(rewritten(made, r"ppt/charts/chart[^/]*\.xml", lambda xml: xml.replace("Same", "CO2")))
    doc = doctwill.load(path)
    caption = "Bar chart: Emissions, 10<sup>3</sup> t. Value axis: Tonnes of CO<sub>2</sub>."
    # The label of the first point says its category again.
    table = "| Gas<sup>1</sup> | 2024 | 2024 (label) |\n| --- | --- | --- |\n| CO2 | 1.5 |  |\n| Methane | 3 | Three<sup>2</sup> |"
    assert doc.content == f"{caption}\n\n{table}"
    assert doc.metadata["charts"][0]["title"] == "Emissions, 10³ t"
    [result] = doctwill.ingest(path)
    text = "\n".join(packet["text"] for packet in result.chunks)
    assert "Emissions, 10<sup>3</sup> t" in text and "Three<sup>2</sup>" in text
    for packet in result.chunks:
        assert "<" not in (packet["index_text"] or packet["text"])


SAID = "Dose of 10^3^ mg/m^2^\nAt 56^(a)^ of CO~2~\nOn the 7^th^ day"
SAID_PLAIN = "Dose of 10³ mg/m²\nAt 56^(a) of CO₂\nOn the 7th day"


def commented(indented=False, **texts):
    """A workbook with a comment on a cell and a text box. Some programs write each element of a part on a
    line of its own."""
    xlsxwriter = pytest.importorskip("xlsxwriter")
    data = io.BytesIO()
    with xlsxwriter.Workbook(data) as made:
        sheet = made.add_worksheet("Wells")
        sheet.write_row(0, 0, ["Dose", "Yield"])
        sheet.write_row(1, 0, [5, 1200])
        sheet.write_comment("B2", "Commented")
        sheet.insert_textbox("D2", "Boxed")

    def change(xml):
        [(whole, before, after)] = re.findall(r"(<r>((?:(?!<r>).)*?)<t[^>]*>Commented</t>(.*?)</r>)", xml)
        assert before.startswith("<rPr>") and not after
        looks = {"sup": '<vertAlign val="superscript"/>', "sub": '<vertAlign val="subscript"/>', None: ""}
        words = (
            f'<r><rPr>{looks[kind]}<sz val="8"/></rPr><t xml:space="preserve">{part}</t></r>'
            for part, kind in pieces(texts["note"])
        )
        xml = xml.replace(whole, "".join(words))
        return re.sub(r"(</?(?:comment|text|r|rPr)\b[^>]*>)", r"\n  \1\n  ", xml) if indented else xml

    def box(xml):
        lines = "".join(f"<a:p>{drawn(line)}</a:p>" for line in texts["box"].split("\n"))
        xml, count = re.subn(r"<a:p>(?:(?!<a:p>).)*Boxed</a:t></a:r></a:p>", lambda _: lines, xml)
        assert count == 1
        return xml

    return rewritten(
        rewritten(data.getvalue(), r"xl/comments\d*\.xml", change), r"xl/drawings/drawing1\.xml", box
    )


@pytest.mark.parametrize("indented", [False, True])
def test_raised_text_in_the_comments_and_text_boxes_of_a_workbook(indented, tmp_path):
    path = tmp_path / "a.xlsx"
    path.write_bytes(commented(indented, note=SAID, box="Area of 5 km^2^, *net*\n^Source: own work^"))
    doc = doctwill.load(path)
    assert doc.content.endswith("\n\nArea of 5 km<sup>2</sup>, \\*net\\*\n\nSource: own work")
    [result] = doctwill.ingest(path)
    texts = {packet["kind"]: packet for packet in result.chunks}
    note, box = texts["note"], texts["text"]
    assert note["text"] == (
        "Wells › Notes\nB2: Dose of 10<sup>3</sup> mg/m<sup>2</sup>\nAt 56<sup>(a)</sup> of CO<sub>2</sub>\n"
        "On the 7th day"
    )
    assert "Dose of 10^3 mg/m2\nAt 56^a of CO2\nOn the 7th day" in note["index_text"]
    assert box["text"] == "Wells\nArea of 5 km<sup>2</sup>, *net*\nSource: own work"
    assert "Area of 5 km2, *net*" in box["index_text"]
    assert all("<" not in unit["text"] for packet in (note, box) for unit in packet.units)
    text = doctwill.convert(path, to="text")
    assert "Area of 5 km², " in text and "<" not in text
    with doctwill.read_workbook(path) as book:
        assert book.sheets[0].comments == {"B2": SAID_PLAIN}


@pytest.mark.parametrize("place", ["Commented", "Boxed", "Titled"])
def test_a_run_with_many_texts_is_read_in_one_pass(place, tmp_path):
    """A run can hold any number of texts and no look. None of them searches the whole run for one."""
    xlsxwriter = pytest.importorskip("xlsxwriter")
    data = io.BytesIO()
    with xlsxwriter.Workbook(data) as made:
        sheet = made.add_worksheet("Wells")
        sheet.write_row(0, 0, ["Dose", 5])
        sheet.write_comment("B1", "Commented")
        sheet.insert_textbox("D2", "Boxed")
        chart = made.add_chart({"type": "line"})
        chart.add_series({"values": "=Wells!$B$1"})
        chart.set_title({"name": "Titled"})
        sheet.insert_chart("D20", chart)
    path = tmp_path / "a.xlsx"

    def spent(many):
        def runs(found):
            a = found[1]
            look = '<a:rPr baseline="30000"/>' if a else '<rPr><vertAlign val="superscript"/></rPr>'
            texts = f"<{a}t> a</{a}t>" * many
            return f"<{a}r><{a}t>m</{a}t></{a}r><{a}r>{look}<{a}t>2</{a}t></{a}r><{a}r>{texts}</{a}r>"

        def change(xml):
            return re.sub(rf"<(a:|)r>(?:(?!<\1r>).)*?>{place}</\1t></\1r>", runs, xml, flags=re.DOTALL)

        parts = r"xl/(comments\d*|drawings/drawing1|charts/chart1)\.xml"
        path.write_bytes(rewritten(data.getvalue(), parts, change))
        seconds = []
        for _ in range(3):
            start = time.process_time()
            [result] = doctwill.ingest(path)
            seconds.append(time.process_time() - start)
        # Notes stand in the passages alone, and no passage says a title of this length.
        said = [doctwill.load(path).content, *(packet["text"] for packet in result.chunks)]
        assert any("m<sup>2</sup> a a a" in text for text in said)
        return min(seconds)

    small, large = spent(10_000), spent(40_000)
    # Four times as many texts take about four times as long, and not sixteen times.
    assert large < 10 * small + 0.01


@pytest.mark.parametrize("words", ["b", " ".join(f"word{n}" for n in range(400))])
def test_a_wide_table_says_its_raised_names_once_and_beside_each_value_plain(words, tmp_path):
    """With more columns than somebody can count each value has the name of its column. The tags there made a third
    more passages than the same table without raised letters has."""
    names = [f"Part^[{n}]^ {n}, m^2^" for n in range(30)]
    rows = [names, *([f"a{r}", *(f"{words} {r} {c}" for c in range(29))] for r in range(8))]
    path = tmp_path / "wide.xlsx"
    path.write_bytes(xlsx(rows))
    [raised] = doctwill.ingest(path)
    path.write_bytes(xlsx([[bare(name) for name in names], *rows[1:]]))
    [plain] = doctwill.ingest(path)
    assert len(raised.chunks) == len(plain.chunks)
    texts = [packet["text"] for packet in raised.chunks]
    # A row that takes several passages has no line of names above it.
    line = "Part<sup>[0]</sup> 0, m<sup>2</sup> | Part<sup>[1]</sup> 1, m<sup>2</sup> | "
    assert texts[0].split("\n")[1].startswith(line if words == "b" else "Part^[0] 0, m²: a0")
    assert sum(text.count("<sup>[7]</sup>") for text in texts) == (words == "b")
    assert sum(text.count("Part^[7] 7, m²: ") for text in texts) >= 8
    for packet in raised.chunks:
        fields = [cell["field"] for cell in packet["data"]["cells"] if "field" in cell]
        assert all(f"{field}: " in packet["text"] for field in fields)
        found = [packet["index_text"], *(unit["text"] for unit in packet.units)]
        assert not any("<su" in text or "m²" in text for text in found)
    assert any("Part^[7] 7, m2: " in unit["text"] for packet in raised.chunks for unit in packet.units)


def test_a_description_that_says_the_raised_words_of_its_shape_is_not_told_twice(tmp_path):
    def described(xml):
        return re.sub(r'(<xdr:cNvPr id="\d+" name="TextBox[^"]*")', r'\1 descr="Area of 5 km2"', xml)

    path = tmp_path / "a.xlsx"
    made = commented(note="As of May", box="Area of 5 km^2^")
    path.write_bytes(rewritten(made, r"xl/drawings/drawing1\.xml", described))
    assert doctwill.load(path).content.endswith("|\n\nArea of 5 km<sup>2</sup>")


# The fonts of an old workbook. The fifth and the sixth one have the numbers 5 and 6: no font has the number 4.
FONTS = [
    (0x0031, struct.pack("<5H4xBB", 200, 0, 0x7FFF, 400, look, 5, 0) + b"Arial")
    for look in (0, 0, 0, 0, 1, 2)
]


def bare(text):
    return "".join(part for part, _ in pieces(text))


def fonts(text):
    """The places where the runs of a text begin, each with its font. The last one says where the text ends."""
    starts, at = [], 0
    for part, kind in pieces(text):
        starts.append((at, {"sup": 5, "sub": 6, None: 0}[kind]))
        at += len(part)
    return [*starts, (at, 0)]


def lifted(records, text):
    """The records of a note or a box of an old workbook with the runs of its text."""
    looks = b"".join(struct.pack("<HH4x", *run) for run in fonts(text))
    [n] = [n for n, (kind, _) in enumerate(records) if kind == 0x01B6]
    data = records[n][1]
    records[n] = 0x01B6, data[:12] + struct.pack("<H", len(looks)) + data[14:]
    records[n + 2] = records[n + 2][0], looks
    return records


def shared(*texts):
    """The list of the texts of an old workbook, each with its runs."""
    data = struct.pack("<II", len(texts), len(texts))
    for text in texts:
        runs = fonts(text)[:-1]
        data += struct.pack("<HBH", len(bare(text)), 9, len(runs)) + bare(text).encode("utf-16-le")
        data += b"".join(struct.pack("<HH", *run) for run in runs)
    return 0x00FC, data


def test_raised_text_in_the_notes_and_boxes_of_an_old_workbook(tmp_path):
    pytest.importorskip("xlwt")
    import test_old_workbooks as old
    from test_xls_shapes import box

    boxed = "Area of 5 km^2^, *net*\r^Source: own work^"
    texts = ["Site", "Yield, t/km^2^", "North^1^"]
    lines = [
        *((0x00FD, struct.pack("<HHHI", n // 2, n % 2, old.PLAIN, n)) for n in range(len(texts))),
        old.cell(1, 1, 1200),
        *lifted(old.note(1, 1, 7, bare(SAID)), SAID),
        *lifted(box(8, bare(boxed), row=3, props=[(0x381, bare(boxed))]), boxed),
    ]
    path = tmp_path / "a.xls"
    path.write_bytes(old.book(("Wells", 0, lines), more=[*FONTS, shared(*texts)]))
    doc = doctwill.load(path)
    assert doc.content == (
        "# Wells\n\n| Site | Yield, t/km<sup>2</sup> |\n| --- | --- |\n| North<sup>1</sup> | 1200 |\n\n"
        "Area of 5 km<sup>2</sup>, \\*net\\*  \nSource: own work"
    )
    assert doc.metadata["hidden_content"] == {"notes": 1}
    [result] = doctwill.ingest(path)
    [table, note] = result.chunks
    assert table["text"].endswith("\nArea of 5 km<sup>2</sup>, *net*  \nSource: own work")
    assert note["text"] == (
        "Wells › Notes\nNorth<sup>1</sup> · Yield, t/km<sup>2</sup> (B2, Ann): "
        "Dose of 10<sup>3</sup> mg/m<sup>2</sup>\nAt 56<sup>(a)</sup> of CO<sub>2</sub>\nOn the 7th day"
    )
    found = "North^1 · Yield, t/km2 (B2, Ann): Dose of 10^3 mg/m2\nAt 56^a of CO2\nOn the 7th day"
    assert found in note["index_text"] and "Area of 5 km2, *net*" in table["index_text"]
    assert all("<" not in unit["text"] for packet in (table, note) for unit in packet.units)
    text = doctwill.convert(path, to="text")
    assert "\nArea of 5 km², *net*  \nSource: own work" in text and "<" not in text
    with doctwill.read_workbook(path) as book:
        assert book.sheets[0].comments == {"B2": SAID_PLAIN}


def test_raised_text_in_the_comments_of_an_excel_2003_file():
    words = "http://www.w3.org/TR/REC-html40"
    said = tagged(SAID).replace("su", "Su")
    note = f'<Comment ss:Author="Ann"><ss:Data xmlns="{words}"><Font>{said}</Font></ss:Data></Comment></Cell>'
    data = excel_2003([["Dose", "Yield"], ["5", "1200"]]).decode()
    head, tail = data.rsplit("</Cell>", 1)
    with doctwill.read_workbook((head + note + tail).encode(), filename="a.xml") as book:
        assert book.sheets[0].comments == {"B2": SAID_PLAIN}


def test_raised_text_in_the_title_of_a_chart_of_an_old_workbook(tmp_path):
    pytest.importorskip("xlwt")
    import test_old_workbooks as old

    title = "Flow, 10^3^ m^3^/s as CO~2~"
    kept = [(0x1065, struct.pack("<H", 2)), *old.rows([["May"], ["June"]])]
    kept += [(0x1065, struct.pack("<H", 1)), *old.rows([[7], [8]])]
    chart = old.drawn(old.series("Yield", (1, b""), (2, b"")), title=bare(title), kept=kept)
    # The runs stand in front of the text.
    [at] = [
        n for n, (kind, data) in enumerate(chart) if kind == 0x100D and "Flow".encode("utf-16-le") in data
    ]
    runs = fonts(title)
    chart.insert(
        at, (0x1050, struct.pack("<H", len(runs)) + b"".join(struct.pack("<HH", *run) for run in runs))
    )
    path = tmp_path / "a.xls"
    lines = [*old.rows([["Dose", "Yield"], [5, 1200]]), *old.placed(chart)]
    path.write_bytes(old.book(("Wells", 0, lines), more=FONTS))
    with doctwill.read_workbook(path) as book:
        assert [chart.title for chart in book.sheets[0].charts] == ["Flow, 10³ m³/s as CO₂"]
    shown = "Flow, 10<sup>3</sup> m<sup>3</sup>/s as CO<sub>2</sub>"
    assert shown in doctwill.load(path).content
    [result] = doctwill.ingest(path)
    assert any(shown in packet["text"] for packet in result.chunks)
    assert any("Flow, 10^3 m3/s as CO2" in packet["index_text"] for packet in result.chunks)
    assert "Flow, 10³ m³/s as CO₂" in doctwill.convert(path, to="text")


def characters(text):
    """The same text with the characters of Unicode in place of its raised and lowered digits."""
    kinds = {
        "sup": str.maketrans("0123456789-", "⁰¹²³⁴⁵⁶⁷⁸⁹⁻"),
        "sub": str.maketrans("0123456789", "₀₁₂₃₄₅₆₇₈₉"),
        None: {},
    }
    return "".join(part.translate(kinds[kind]) for part, kind in pieces(text))


def searched(name, data, folder):
    """The passages of a file and what a search reads for each of them and for its units."""
    path = folder / name
    path.write_bytes(data)
    [result] = doctwill.ingest(path)
    texts = [(text, *(unit["text"] for unit in packet.units)) for text, packet in result.records()]
    assert texts and all(packet["index_text"] == text for text, packet in result.records())
    return [packet["text"] for packet in result.chunks], texts


@pytest.mark.parametrize(
    "make", [*FORMATS, lambda rows: ("a.xlsx", xlsx(rows)), lambda rows: ("a.xls", xls(rows))]
)
def test_a_search_finds_a_character_like_a_raised_digit(make, tmp_path):
    """`m²` is typed in one file, and the next one raises the 2 of `m2`. Who asks for `m2` finds both."""
    rows = [
        ["Quantity^1^", "Area, m^2^", "Note"],
        ["CO~2~ in air", "10^3^", "per km^2^ and W/m^2^K"],
        ["SO~4~^2-^", "10^-6^", "E^2^PROM"],
        ["Sales", "1,234^2^", "^1^ Source: DocTwill^3^"],
    ]
    raised = searched(*make(rows), tmp_path)
    typed = searched(*make([[characters(text) for text in row] for row in rows]), tmp_path)
    assert raised[1] == typed[1] and "m²" in typed[0][0] and "m²" not in raised[0][0]
    [(text, *_)] = typed[1]
    for words in ("Quantity^1", "Area, m2", "CO2 in air", "10^3", "per km2 and W/m2K", "SO42-", "10^-6"):
        assert words in text
    assert "E2PROM" in text and "1 Source: DocTwill^3" in text
    assert "1,234" not in text or "1,234^2" in text


@pytest.mark.parametrize("make", [docx, html])
def test_a_search_finds_the_characters_of_running_text(make, tmp_path):
    head, words = "Halls by m^2^", "The area is 5 m^2^, CO~2~ is low, and Revenue^1^ rose. " * 400

    def body(change):
        if make is html:
            return f"<h1>{tagged(change(head))}</h1><p>{tagged(change(words))}</p>"
        title = office.paragraph(runs(change(head)), '<w:outlineLvl w:val="0"/>')
        return title + office.paragraph(runs(change(words)))

    for change, text in ((str, "5 m<sup>2</sup>, CO<sub>2</sub>"), (characters, "5 m², CO₂")):
        passages, texts = searched(*make([], body(change)), tmp_path)
        assert all(text in passage for passage in passages)
        limits = [4096 if n == 0 else 384 for passage in texts for n, _ in enumerate(passage)]
        texts = [text for passage in texts for text in passage]
        assert all(count_tokens(text) <= limit for text, limit in zip(texts, limits, strict=True))
        # Each unit of a long passage has them, too.
        assert len(texts) > 5 and all("Halls by m2" in text and "5 m2, CO2" in text for text in texts)
        assert not any(re.search("[²₂<]", text) for text in texts)
        # A full passage has no room for the sign in front of each of its notes.
        assert all("Revenue^1 rose" in text or "Revenue¹ rose" in text for text in texts)


def test_the_characters_of_code_stay():
    text = "Use `x² + m<sup>2</sup>` for m² and CO₂.\n\n```\ny = x²\n```\n\nIt is 10⁻⁶ m."
    assert doctwill.index_text(text) == text.replace("for m² and CO₂", "for m2 and CO2").replace(
        "10⁻⁶", "10^-6"
    )


@pytest.mark.parametrize(
    "make", [*FORMATS, lambda rows: ("a.xlsx", xlsx(rows)), lambda rows: ("a.xls", xls(rows))]
)
def test_a_search_finds_a_unit_in_one_character(make, tmp_path):
    """East Asian fonts have `㎡`, `㎏` and `℃` as one character. People type `m2`, `kg` and `°C`."""
    rows = [["建坪", "重さ", "温度"], ["100㎡以上", "5㎏", "15℃"], ["面積m^2^", "3㎏/㎝", "10㌔"]]
    passages, [(text, *_)] = searched(*make(rows), tmp_path)
    for words in ("m2以上", "kg", "°C", "面積m2", "kg/cm", "キロ"):
        assert words in text
    assert not re.search("[㎡㎏℃㎝㌔]", text)
    # The passage has them as the file does.
    assert all(words in passages[0] for words in ("㎡以上", "㎏/㎝", "15℃", "10㌔"))


def test_a_full_table_is_searched_by_its_units(tmp_path):
    """`m2` can take more than the character `㎡`. No text for a search is longer for it than it may be."""
    rows = [["Lot", "Site", "Built"], *([f"Lot {n}", f"{n}.5 ㎡", f"{n * 7} ㎡"] for n in range(1, 500))]
    for name, data in (docx(rows), html(rows), ("a.xlsx", xlsx(rows))):
        _, texts = searched(name, data, tmp_path)
        assert len(texts) > 2 and all(count_tokens(text) <= 4096 for text, *_ in texts)
        units = [unit for _, *units in texts for unit in units]
        assert len(units) > 9 and all(count_tokens(unit) <= 384 for unit in units)
        found = [text for passage in texts for text in passage]
        assert all("m2" in text for text in found), name
        assert not any("㎡" in text for text in found), name


@pytest.mark.parametrize("name", ["a.txt", "a.html"])
def test_a_full_text_types_as_many_units_as_fit(name, tmp_path):
    """Where not all of them fit as `m2` and `10^2`, the first ones do, and only the others stay `㎡` and `10²`."""
    text = " ".join(f"Site {n} has {n}7 ㎡ and {n}0² lots." for n in range(10, 700))
    _, texts = searched(name, f"<meta charset=utf-8><p>{text}</p>".encode(), tmp_path)
    units = [unit for _, *units in texts for unit in units]
    assert len(units) > 9 and all(count_tokens(unit) <= 384 for unit in units)
    kept = [re.search("[㎡²]", unit) for unit in units]
    assert any(kept)
    for unit, sign in zip(units, kept):
        words = unit[: sign and sign.start()]
        assert "7 m2" in words and "0^2" in words


def test_the_time_for_a_page_grows_with_its_rules_and_not_with_their_square():
    """A page can have as many rules for a class as elements of it, and each of these asks for its rules."""

    def seconds(many):
        page = (
            b"<style>"
            + b".a{vertical-align:super}" * many
            + b"</style><p>"
            + b"<span class=a>x</span> " * many
        )
        start = time.process_time()
        doctwill.load_bytes("a.html", page)
        return time.process_time() - start

    # A machine that is busy for a moment is asked again.
    assert any(seconds(60_000) < 9 * max(seconds(15_000), 0.05) for _ in range(3))
