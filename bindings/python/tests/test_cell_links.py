"""The links in the cells of web pages, mails, OpenDocument, RTF and XML files keep their addresses, as those of a
paragraph do. The names of columns, the values of cells and the text of a search have the words alone."""

import doctwill
import pytest
from test_opendocument import XLINK, cell, p, row, table
from test_opendocument import load as opendocument

SITE = "https://example.org/"
ROWS = (
    f"<tr><th><a href='{SITE}name'>Name</a></th><th>Price</th></tr>"
    f"<tr><td>see <a href='{SITE}list'>the list</a></td><td><a href='{SITE}price'>12</a></td></tr>"
    "<tr><td>pear</td><td>13</td></tr>"
)
LIST = f"see [the list]({SITE}list)"


@pytest.fixture
def named(tmp_path):
    def write(name, text):
        path = tmp_path / name
        path.write_text(text)
        return path

    return write


def test_every_way_out_has_the_addresses(named):
    page = named("page.html", f"<table>{ROWS}</table>")
    doc = doctwill.load(page, include_table_cells=True)
    assert doc.content == (
        f"| [Name]({SITE}name) | Price |\n| --- | --- |\n| {LIST} | [12]({SITE}price) |\n| pear | 13 |"
    )
    assert doc.tables[0]["headers"] == ["Name", "Price"]
    assert [c["text"] for c in doc.tables[0]["cells"]] == [
        "Name",
        "Price",
        "see the list",
        "12",
        "pear",
        "13",
    ]
    link = f'<a href="{SITE}list" rel="noopener noreferrer nofollow">the list</a>'
    assert f"<td>see {link}</td>" in doctwill.convert(page, to="html")
    xml = doctwill.convert(page, to="xml")
    assert f'<cell column="1">see <link href="{SITE}list">the list</link></cell>' in xml
    assert f"see the list ({SITE}list)\t12 ({SITE}price)\n" in doctwill.convert(page, to="text")


def test_a_table_with_merged_cells(named):
    rows = ROWS.replace("<th>Price", "<th colspan='2'>Price").replace("13</td>", "13</td><td>14</td>")
    doc = doctwill.load(named("page.html", f"<table>{rows}</table>"))
    assert doc.content.startswith(
        f'<table>\n<tr><th>[Name]({SITE}name)</th><th colspan="2">Price</th></tr>\n'
    )
    assert f"<tr><td>{LIST}</td><td>[12]({SITE}price)</td>" in doc.content
    assert doc.tables[0]["headers"] == ["Name", "Price", "Price"]


@pytest.mark.parametrize("merged", [False, True])
def test_the_search_text_is_the_same_as_without_links(named, merged):
    rows = ROWS + "".join(
        f"<tr><td><a href='{SITE}{n}?a=1&amp;b={'x' * 90}'>pump {n}</a></td><td>{n} bar</td></tr>"
        for n in range(90)
    )
    rows = rows.replace("<th>Price", "<th colspan='2'>Price") if merged else rows
    rows = rows.replace("bar</td>", "bar</td><td>steel</td>") if merged else rows
    bare = rows
    while "<a " in bare:
        start = bare.index("<a ")
        bare = bare[:start] + bare[bare.index(">", start) + 1 :].replace("</a>", "", 1)

    def lines(rows):
        page = named("page.html", f"<table>{rows}</table>")
        (item,) = doctwill.ingest([page])
        texts = [text for text, _ in item.records()]
        units = [unit["text"] for chunk in item.chunks for unit in chunk.units]
        assert all(text.startswith("Name  Price") for text in texts)
        return [{line for text in part for line in text.split("\n")} for part in (texts, units)]

    assert lines(rows) == lines(bare)


@pytest.mark.parametrize(
    ("html", "shown"),
    [
        # Blanks at the ends of a link are not in it, and no link goes over the end of a line.
        (f"a<a href='{SITE}'> b </a>c", f"a [b]({SITE}) c"),
        (f"<a href='{SITE}'>one<br>two</a>", f"[one]({SITE})<br>two"),
        # Signs in the words of a link, and in its address
        (f"<a href='{SITE}'>a [1] | b</a>", rf"[a \[1\] \| b]({SITE})"),
        (f"<a href='{SITE}a (b)?c=d|e'>f</a>", rf"[f]({SITE}a%20%28b%29?c=d\|e)"),
        (f"<a href='{SITE}'>H<sub>2</sub>O</a>", f"[H<sub>2</sub>O]({SITE})"),
        # A picture is told by its words, and an icon by its label.
        (f"<a href='{SITE}'><img src='a.png' alt='Plan'></a>", f"[Plan]({SITE})"),
        (f"<a href='{SITE}' title='Edit'><i class='pen'></i></a>", f"[Edit]({SITE})"),
        (f"<ul><li><a href='{SITE}'>a</a></li><li>b</li></ul>", f"- [a]({SITE})<br>- b"),
        # A list in a link has lines of its own.
        (f"<a href='{SITE}'><ul><li>a</li><li>b</li></ul></a>", "- a<br>- b"),
        (f"<a href='{SITE}'>a<ul><li>b</li></ul></a>", "a<br>- b"),
        # An address says nothing beside itself, and these lead nowhere outside of the page.
        (f"<a href='{SITE}x'>{SITE}x</a>", f"{SITE}x"),
        ("<a href='mailto:desk@example.org'>desk@example.org</a>", "desk@example.org"),
        ("<a href='#note-1'>1</a>", "1"),
        ("<a href='javascript:show()'>show</a>", "show"),
        ("<a name='x'>place</a>", "place"),
        (f"<a href='{SITE}'><i class='pen'></i></a>", ""),
        # What nothing on the page shows stays out.
        (f"a <a href='{SITE}' style='display:none'>b</a>", "a"),
    ],
)
def test_one_link(named, html, shown):
    page = f"<table><tr><th>A</th><th>B</th></tr><tr><td>{html}</td><td>x</td></tr></table>"
    row = doctwill.load(named("page.html", page)).content.split("\n")[2]
    assert row == f"| {shown} | x |"


def test_a_table_in_a_link_keeps_its_place(named):
    page = f"<table><tr><td>a</td><td>b <a href='{SITE}'>c<table><tr><td>d</td><td>1</td></tr></table></a></td></tr></table>"
    text = doctwill.load(named("page.html", page)).content
    assert text.startswith("| a | b c") and "d" in text


def test_the_web_part_of_a_mail(named):
    mail = (
        "From: a@example.org\r\nSubject: Prices\r\nMIME-Version: 1.0\r\n"
        f"Content-Type: text/html; charset=utf-8\r\n\r\n<table>{ROWS}</table>"
    )
    text = doctwill.load(named("mail.eml", mail)).content
    assert f"| {LIST} | [12]({SITE}price) |" in text


def test_a_sheet_that_is_a_web_page_names_each_address_once(named):
    text = doctwill.load(named("sheet.xls", f"<html><body><table>{ROWS}</table></body></html>")).content
    assert f"| {LIST} | [12]({SITE}price) |" in text
    assert text.count(SITE) == 3


def linked(text, address):
    return f'<text:a {XLINK} xlink:href="{address}">{text}</text:a>'


@pytest.mark.parametrize("merged", [False, True])
def test_a_table_of_an_opendocument_file(merged):
    head = [f"see {linked('Name', SITE + 'name')}", "Price"]
    rows = [head, [f"see {linked('the list', SITE + 'list')}", linked("12", SITE + "price")], ["pear", "13"]]
    last = [row(cell("end", number_columns_spanned=2, number_rows_spanned=1))] if merged else []
    doc = opendocument("odt", table(*(row(*cells) for cells in rows), *last), include_table_cells=True)
    lines = doc.content.split("\n")
    if merged:
        assert f"<tr><td>{LIST}</td><td>[12]({SITE}price)</td></tr>" in lines
    else:
        assert lines[0] == f"| see [Name]({SITE}name) | Price |"
        assert lines[2:] == [f"| {LIST} | [12]({SITE}price) |", "| pear | 13 |"]
    assert doc.tables[0]["headers"] == ["see Name", "Price"]
    assert [c["text"] for c in doc.tables[0]["cells"]][2:4] == ["see the list", "12"]


def test_a_list_and_a_frame_in_an_opendocument_cell():
    items = "".join(f"<text:list-item>{p(text)}</text:list-item>" for text in (linked("a", SITE), "b"))
    box = f"<draw:frame><draw:text-box>{p(linked('in a box', SITE + 'box'))}</draw:text-box></draw:frame>"
    cells = f"<table:table-cell><text:list>{items}</text:list><text:p>c{box}</text:p></table:table-cell>"
    text = opendocument("odt", table(row("k", "v"), row("1", cells), row("2", "d"))).content
    assert text.split("\n")[2] == f"| 1 | - [a]({SITE})<br>- b<br>c<br>[in a box]({SITE}box) |"


def test_a_table_of_an_rtf_file():
    def field(text, address):
        return rf'{{\field{{\*\fldinst HYPERLINK "{address}"}}{{\fldrslt {text}}}}}'

    rows = [["Name", "Price"], [f"see {field('the list', SITE + 'list')}", field("12", SITE + "price")]]
    body = "".join(
        r"\trowd\cellx3000\cellx6000" + "".join(rf"\pard\intbl {cell}\cell" for cell in cells) + r"\row"
        for cells in rows
    )
    doc = doctwill.load_bytes("a.rtf", (r"{\rtf1\ansi " + body + r"\pard end\par}").encode())
    assert f"| {LIST} | [12]({SITE}price) |" in doc.content.split("\n")


def test_a_table_of_an_xml_file(named):
    link = f"<ulink url='{SITE}list'>the list</ulink>"
    rows = f"<row><entry>Name</entry><entry>Price</entry></row><row><entry>see {link}</entry><entry>12</entry></row>"
    xml = f"<article><para>See {link}</para><informaltable><tgroup cols='2'><tbody>{rows}</tbody></tgroup></informaltable></article>"
    lines = doctwill.load(named("a.xml", xml)).content.split("\n")
    assert f"See [the list]({SITE}list)" in lines and f"| {LIST} | 12 |" in lines
