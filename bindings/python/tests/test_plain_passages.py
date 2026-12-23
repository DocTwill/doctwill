"""A passage, an excerpt and an index text hold the words of the file. Only the Markdown output has escapes."""

import csv
import html
import io
import re
import warnings
from email.message import EmailMessage
from html.parser import HTMLParser

import doctwill
import pytest
from test_office_text import deck, paragraph, run, shape, table, word

PROSE = [
    "R&D costs < 5 & > 3",
    "written &amp; as code and &lt;b&gt;",
    "*starred* and **twice**, a * b * c",
    "[June 2013] and [x](y)",
    r"C:\temp and \\server\share and \* and \_",
    "~~two~~ and `tick` and ``two``",
    "<Company Name> in _forms_",
    "# 3 of 4",
]
CELLS = ["R&D", "p < 0.05", r"a\b and \\c\d", "*note* [2]", "AT&amp;T", "<n/a>", "<b>", "`x` _k_"]
ROWS = [["Item", "Share & <type>", "Note"]] + [
    [f"row {i}", cell, CELLS[(i + 3) % len(CELLS)]] for i, cell in enumerate(CELLS)
]


def e(text):
    return html.escape(text, quote=False)


def page():
    rows = "".join("<tr>" + "".join(f"<td>{e(c)}</td>" for c in row) + "</tr>" for row in ROWS)
    return f"<h1>{e(PROSE[0])}</h1>" + "".join(f"<p>{e(p)}</p>" for p in PROSE) + f"<table>{rows}</table>"


def docx():
    heading = paragraph(run(e(PROSE[0])), '<w:pStyle w:val="Heading1"/>')
    rows = [[paragraph(run(e(cell))) for cell in row] for row in ROWS]
    styles = '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/></w:style>'
    return word(heading + "".join(paragraph(run(e(p))) for p in PROSE) + table(*rows), styles=styles)


def pptx():
    return deck(shape(e(PROSE[0]), kind="title") + shape(e("\n".join(PROSE)), kind="body"))


def separated():
    out = io.StringIO()
    csv.writer(out).writerows(ROWS)
    return out.getvalue().encode()


def xls():
    book = pytest.importorskip("xlwt").Workbook()
    sheet = book.add_sheet("R&D _x_")
    for r, row in enumerate(ROWS):
        for c, value in enumerate(row):
            sheet.write(r, c, value)
    out = io.BytesIO()
    book.save(out)
    return out.getvalue()


def mail(kind, body):
    message = EmailMessage()
    message["Subject"] = PROSE[0]
    message["From"] = "a@example.org"
    message.set_content(body, subtype=kind)
    return message.as_bytes()


def xml():
    rows = "".join("<tr>" + "".join(f"<td>{e(c)}</td>" for c in row) + "</tr>" for row in ROWS)
    body = "".join(f"<p>{e(p)}</p>" for p in PROSE)
    return f"<article><title>{e(PROSE[0])}</title>{body}<table>{rows}</table></article>".encode()


FILES = {
    "page.html": (lambda: page().encode(), PROSE + CELLS),
    "memo.docx": (docx, PROSE + CELLS),
    "deck.pptx": (pptx, PROSE),
    "rows.csv": (separated, CELLS),
    "rows.xls": (xls, ["R&D _x_", *CELLS]),
    "page.eml": (lambda: mail("html", page()), PROSE + CELLS),
    "plain.eml": (lambda: mail("plain", "\n\n".join(PROSE)), PROSE),
    "article.xml": (xml, PROSE + CELLS),
    "notes.txt": (lambda: "\n\n".join(PROSE).encode(), PROSE),
}


def passages(name, data, size):
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        return doctwill.convert(named(name, data), to="chunks", size=size)


def named(name, data):
    stream = io.BytesIO(data)
    stream.name = name
    return stream


@pytest.mark.parametrize("name", FILES)
def test_passages_and_excerpts_hold_the_words_of_the_file(name):
    make, shown = FILES[name]
    data = make()
    chunks = passages(name, data, 4096)
    text = "\n".join(c["text"] for c in chunks)
    excerpts = "\n".join(unit["excerpt"] for c in chunks for unit in c["embed"])
    index = "\n".join(unit["text"] for c in chunks for unit in c["embed"])
    for words in shown:
        assert words in text, words
        assert words in excerpts, words
        # An index text drops emphasis, and nothing else of these.
        assert words.replace("**", "") in index.replace("**", ""), words
    # The Rust passages and the inventory for agents say the same.
    doc = doctwill.load_bytes(name, data)
    native = "\n".join(p["text"] for p in doc.passages(2000))
    agent = "\n".join(
        item["text"] for part in ("prose", "data") for item in _items(doc.to_agent()[part]) if "text" in item
    )
    for words in shown:
        assert words in native, words
        assert words in agent, words


def _items(part):
    return part if isinstance(part, list) else part["rows"] + part["annotations"]


SIGNS = [
    "p < 0.05 & n > 3",
    "6.3.3 & 6.3.4",
    "R&D",
    "a<5>b",
    "<",
    "&",
    "a <",
    "<<",
    "&&",
    "& amp;",
    "x?a=1&b=2",
    "&é;",
    "&#",
    "&#x",
]
MARKUP = [
    "a<b",
    "x </td> y",
    "<!-- x -->",
    "<?php",
    "&lt;",
    "&amp;amp;",
    "&copy 2020",
    "&notable",
    "&#60",
    "&#x3c;b",
    "<<i>&&gt;",
]


class _Cells(HTMLParser):
    """The texts of the cells, as a parser of HTML reads them."""

    def __init__(self, text):
        super().__init__()
        self.texts = []
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        if tag in ("td", "th"):
            self.texts.append("")

    def handle_data(self, data):
        if self.texts:
            self.texts[-1] += data.rstrip("\n")


@pytest.mark.parametrize("merged", [False, True])
def test_a_table_has_references_only_for_signs_that_would_be_markup(merged):
    rows = [f"<tr><td>{e(sign)}</td><td>end</td></tr>" for sign in SIGNS + MARKUP]
    head = "<th colspan=2>All signs</th>" if merged else "<th>Sign</th><th>Note</th>"
    data = f"<table><tr>{head}</tr>{''.join(rows)}</table>".encode()
    doc = doctwill.load_bytes("page.html", data)
    for sign in SIGNS:
        assert (f"<td>{sign}</td>" if merged else f"| {sign} |") in doc.content
    # Every sign reads back as the file has it.
    if merged:
        assert doc.content.count("&lt;") == 5 and doc.content.count("&amp;") == 7
        assert [text for text in _Cells(doc.content).texts if text != "end"][1:] == SIGNS + MARKUP
    else:
        # Between bars it is a backslash.
        assert doc.content.count("\\<") == 4 and doc.content.count("\\&") == 4
    page = _Cells(doc.render("html")).texts
    assert all(sign in page for sign in SIGNS + MARKUP if ";" not in sign)
    (chunk,) = passages("page.html", data, 4096)
    for sign in SIGNS + MARKUP:
        assert f"| {sign} | end |" in chunk["text"]


LINES = {
    "numbers": "\n".join(map(str, range(900))),
    "no blanks": "\n".join("合計排出量" * (n % 7) for n in range(500)),
    "a sentence each": "\n".join(f"Pump {n} runs. It is dry." for n in range(200)),
    "empty": "Sum" + "\n" * 900 + "End",
}


def workbook(rows):
    out = io.BytesIO()
    with pytest.importorskip("xlsxwriter").Workbook(out) as book:
        sheet = book.add_worksheet("Notes")
        for n, row in enumerate(rows):
            sheet.write_row(n, 0, row)
    return out.getvalue()


@pytest.mark.parametrize("lines", LINES)
@pytest.mark.parametrize("name", ["page.html", "memo.docx", "book.xlsx"])
def test_the_line_break_of_a_cell_is_not_cut_in_two(name, lines, tmp_path):
    """A passage writes it as `<br>`. No text begins or ends inside of it."""
    rows = [["Name", "Note"], ["North", LINES[lines]], ["South", "short"]]
    if name == "book.xlsx":
        data = workbook(rows)
    elif name == "memo.docx":
        broken = [[cell.replace("\n", "</w:t><w:br/><w:t>") for cell in row] for row in rows]
        data = word(table(*[[paragraph(run(cell)) for cell in row] for row in broken]))
    else:
        broken = "".join(f"<tr><td>{a}</td><td>{b}</td></tr>" for a, b in rows).replace("\n", "<br>")
        data = f"<meta charset=utf-8><table>{broken}</table>".encode()
    chunks = passages(name, data, 4096)
    units = [unit for chunk in chunks for unit in chunk["embed"]]
    path = tmp_path / name
    path.write_bytes(data)
    texts = [chunk["text"] for chunk in [*chunks, *doctwill.read_agent(path).chunks()]]
    texts += [
        part["text"] for size in (150, 151, 152, 153, 2000) for part in doctwill.load(path).passages(size)
    ]
    excerpts = [unit["excerpt"] for unit in units]
    assert len(texts) > 5 and excerpts
    for text in (*texts, *excerpts, *(unit["text"] for unit in units)):
        assert not re.search(r"<(?:b(?:r/?)?)?$|^(?:b?r/?)?>", text)


def test_only_the_markdown_has_escapes():
    doc = doctwill.load_bytes("page.html", page().encode())
    assert r"\<Company Name>" in doc.content and r"| AT\&amp;T |" in doc.content
    assert doc.content == doctwill.convert(named("page.html", page().encode()))
    assert "unescaped" not in doc.to_dict()
    # Spans of the Markdown still give the Markdown.
    data = doc.content.encode()
    for part in doc.chunks(50):
        assert data[part["start"] : part["end"]].decode() == part["text"]


@pytest.mark.parametrize("name", FILES)
@pytest.mark.parametrize("size", [40, 64, 150, 4096])
def test_places_count_the_characters_of_the_passage(name, size):
    make, _ = FILES[name]
    data = make()
    for chunk in passages(name, data, size):
        text = chunk["text"]
        for unit in chunk["embed"]:
            start, end = unit["span"]
            first, last = unit["excerpt_span"]
            assert first <= start < end <= last <= len(text)
            assert unit["excerpt"][unit["lead"] :] == text[first:last]
        # A cited block stands in its place, whole and as the file has it.
        for entry in chunk["packet"]["evidence"]:
            if "span" in entry:
                start, end = entry["span"]
                stretch = text[start:end]
                assert stretch and stretch == stretch.strip("\n")
                assert "&lt;" not in stretch.replace("&lt;b&gt;", "")


def test_a_bar_inside_a_cell_keeps_the_row_whole():
    data = b'Name,Rule,Note\nfirst,"a|b","x & y"\nsecond,"c\\|d","two\nlines"\nthird,e\\,"AT&amp;T"\n'
    (chunk,) = passages("rules.csv", data, 4096)
    assert chunk["text"].split("\n") == [
        "| Name | Rule | Note |",
        "| --- | --- | --- |",
        "| first | a\\|b | x & y |",
        "| second | c\\\\|d | two<br>lines |",
        "| third | e\\ | AT&amp;T |",
    ]
    (unit,) = chunk["embed"]
    assert unit["text"].split("\n") == [
        "Name  Rule  Note",
        "first  a|b  x & y",
        "second  c\\|d  two lines",
        "third  e\\  AT&amp;T",
    ]


def test_the_caption_of_a_table_has_no_marks_in_the_index_text(tmp_path):
    rows = "".join(
        f"<tr><td>Berth {n}</td><td>Quay {n % 7}</td><td>free since May {n}</td></tr>" for n in range(90)
    )
    body = (
        "<p><b>Table 2.</b> Berths of the harbour with 40 m<sup>2</sup> and more<b>*</b></p>"
        f"<table><tr><th>Berth</th><th>Quay</th><th>State</th></tr>{rows}</table>"
    )
    chunks = passages("berths.html", body.encode(), 1024)
    units = [unit for chunk in chunks for unit in chunk["embed"]]
    assert len(units) > len(chunks) > 1
    for chunk in chunks:
        assert (
            chunk["text"].split("\n")[0]
            == r"**Table 2.** Berths of the harbour with 40 m<sup>2</sup> and more**\***"
        )
    path = tmp_path / "berths.html"
    path.write_text(body)
    [document] = doctwill.ingest(path)
    packets = document.chunks
    for text in [unit["text"] for unit in units] + [packet["index_text"] for packet in packets]:
        assert text.split("\n")[0] == "Table 2. Berths of the harbour with 40 m2 and more*"


def test_a_sign_beside_a_mark_of_its_kind_keeps_its_backslash():
    body = "<p><b>*p &lt; 0.05 for both</b> against *p</p><p><b>400 mg**</b> and <b>x*</b> too</p>"
    (chunk,) = passages("notes.html", body.encode(), 4096)
    # `***p` would read as a longer mark. The index text drops the marks, and what they need.
    assert chunk["text"].split("\n") == [
        r"**\*p < 0.05 for both** against *p",
        r"**400 mg\*\*** and **x\*** too",
    ]
    assert chunk["embed"][0]["text"].split("\n") == [
        "*p < 0.05 for both against *p",
        "400 mg** and x* too",
    ]


def test_equal_indexes_are_told_apart_with_the_words_of_the_file():
    # Two tables that differ in their amounts alone keep them in the index text.
    body = "{}{}".format(
        *(
            "<table><tr><th>R&amp;D</th><th>p &lt; 1</th></tr>"
            f"<tr><td>a &amp; b</td><td>{n}1.5</td></tr><tr><td>c</td><td>{n}2.5</td></tr></table>"
            for n in (3, 7)
        )
    )
    units = [u for c in passages("a.html", body.encode(), 4096) if c["kind"] == "data" for u in c["embed"]]
    assert "R&D  p < 1\na & b  31.5\nc  32.5" in [u["text"] for u in units]
    assert not any("&amp;" in u["text"] + u["excerpt"] for u in units)


def test_code_and_addresses_keep_their_backslashes():
    body = (
        r"<p>Use <code>a\*b</code>, not a\*b.</p><pre>x\_y &amp; z</pre>"
        r'<p>See <a href="https://example.org/a_(b)?x=1&amp;y=\_">[1] *here*</a>.</p>'
    )
    text = "\n".join(c["text"] for c in passages("code.html", body.encode(), 4096))
    assert r"Use `a\*b`, not a\*b." in text
    assert r"x\_y & z" in text
    assert r"[[1] *here*](https://example.org/a_%28b%29?x=1&y=\_)" in text


def test_words_that_a_picture_draws_itself_are_told_as_they_are():
    from test_metafile_text import box, emf, font, multiformats, one_page_pdf
    from test_metafile_text import run as drawn
    from test_metafile_text import word as pictured

    lines = [line for line in PROSE if "\\" not in line]
    drawing = emf(font(1, 10), *[drawn(5, 15 + 18 * i, line, width=4) for i, line in enumerate(lines)])
    told = " ".join(c["text"] for c in passages("plan.docx", pictured(("emf", drawing)), 4096))
    assert [line for line in lines if line not in told] == []
    # Office for Mac keeps a PDF of the picture instead.
    drawing = emf(multiformats(one_page_pdf("R&D costs | < 5 & > 3 *a* [2]")), box(10, 10, 300, 60))
    told = " ".join(c["text"] for c in passages("plan.docx", pictured(("emf", drawing)), 4096))
    assert "R&D costs | < 5 & > 3 *a* [2]" in told


def test_a_markdown_file_keeps_the_lines_of_its_author():
    data = b"# R&amp;D\n\nA \\*star\\* and $\\{x\\}$.\n\n| a | b |\n| --- | --- |\n| R&amp;D \\| x | y |\n"
    (passage,) = passages("notes.md", data, 4096)
    assert "A \\*star\\* and $\\{x\\}$." in passage["text"]
    assert "| R&amp;D \\| x | y |" in passage["text"]
    assert "R&D | x  y" in passage["embed"][0]["text"]
    native = doctwill.load_bytes("notes.md", data).passages(400)
    assert any("R&D | x  y" in p["index_text"] for p in native)


def test_html_inside_xml_is_told_apart_from_the_words_around_it():
    item = "<item><title>a \\* b</title><body>&lt;p&gt;p &amp;lt; 1 for &amp;lt;n&amp;gt; \\*&lt;/p&gt;</body></item>"
    data = f"<items>{item}{item.replace('a ', 'c ')}</items>".encode()
    text = "\n".join(c["text"] for c in passages("feed.xml", data, 4096))
    assert "a \\* b" in text and "p < 1 for <n> \\*" in text
    content = doctwill.load_bytes("feed.xml", data).content
    assert "p < 1 for \\<n> \\\\*" in content and "\x02" not in content


def test_a_cached_document_gives_the_same_passages(tmp_path):
    path = tmp_path / "page.html"
    path.write_bytes(page().encode())
    loader = doctwill.Loader(cache_dir=tmp_path / "cache")
    first, second = loader.load(path), loader.load(path)
    assert second.metadata["cache_hit"] is True
    assert first.passages(400) == second.passages(400)
    assert first.to_agent()["prose"] == second.to_agent()["prose"]
    assert "<Company Name> in _forms_" in "\n".join(p["text"] for p in second.passages(2000))
