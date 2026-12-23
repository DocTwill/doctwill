"""The Markdown shows what the file says: a sign that Markdown would take for its own has a backslash, and no other sign has one."""

import csv
import html
import io
import re

import doctwill
import pytest
import test_opendocument as ods
import test_raised_text as raised
from test_ocr_objects import opendocument
from test_office_text import paragraph, run, table, word
from test_plain_passages import mail, named, passages

# What stands in the file, and how Markdown has it.
SIGNS = {
    "(15) = (12)*(13)*(14)": r"(15) = (12)\*(13)\*(14)",
    "the *net* and the __gross__ weight": r"the \*net\* and the \_\_gross\_\_ weight",
    "# 5 of 7": r"\# 5 of 7",
    "1986. A year": r"1986\. A year",
    "- 5 °C at night": r"\- 5 °C at night",
    "+ 3 pieces": r"\+ 3 pieces",
    "> 5 mg a day": r"\> 5 mg a day",
    "press `Enter` or ``Esc``": r"press \`Enter\` or \`\`Esc\`\`",
    "from ~~old~~ to new": r"from \~\~old\~\~ to new",
    "see [a](b) and [^1]": r"see \[a\](b) and \[^1\]",
    "a<b> and <draft> and <ann@example.org>": r"a\<b> and \<draft> and \<ann@example.org>",
    "written &amp; and &copy; as code": r"written \&amp; and \&copy; as code",
    r"C:\temp\*.txt": r"C:\temp\\*.txt",
    # These need nothing.
    "5 * 3, 4* hotel, a_b_c and _x": "5 * 3, 4* hotel, a_b_c and _x",
    "R&D, p < 0.05, a<b, <5 mg> and n > 3": "R&D, p < 0.05, a<b, <5 mg> and n > 3",
    r"about ~5 km, [1], C:\new and #7": r"about ~5 km, [1], C:\new and #7",
}


def e(text):
    return html.escape(text, quote=False)


def rtf():
    lines = (line.replace("\\", "\\\\").replace("°", r"\'b0") + r"\par" for line in SIGNS)
    return (r"{\rtf1\ansi " + "\n".join(lines) + "}").encode()


FILES = {
    "memo.docx": lambda: word("".join(paragraph(run(e(line))) for line in SIGNS)),
    "memo.odt": lambda: opendocument("odt", "".join(f"<text:p>{e(line)}</text:p>" for line in SIGNS)),
    "memo.rtf": rtf,
    "memo.eml": lambda: mail("plain", "\n\n".join(SIGNS)),
    "memo.xml": lambda: f"<article>{''.join(f'<p>{e(line)}</p>' for line in SIGNS)}</article>".encode(),
}


@pytest.mark.parametrize("name", FILES)
def test_only_signs_that_would_be_marks_have_a_backslash(name):
    data = FILES[name]()
    paragraphs = doctwill.load_bytes(name, data).content.split("\n\n")
    assert paragraphs[-len(SIGNS) :] == list(SIGNS.values())
    # The other outputs and the passages have none.
    text = doctwill.convert(named(name, data), to="text")
    page = html.unescape(re.sub(r"<[^>]*>", "", doctwill.convert(named(name, data), to="html")))
    told = "\n".join(chunk["text"] for chunk in passages(name, data, 4096))
    for line in SIGNS:
        assert line in text and line in page and line in told


def rows():
    out = io.StringIO()
    csv.writer(out).writerows([["Sign", "Note"], *([line, "x"] for line in SIGNS)])
    return out.getvalue().encode()


def cells():
    return word(table(*[[paragraph(run(e(line))), paragraph(run("x"))] for line in ["Sign", *SIGNS]]))


@pytest.mark.parametrize(("name", "make"), [("signs.csv", rows), ("signs.docx", cells)])
def test_a_cell_begins_no_line(name, make):
    data = make()
    # What only a line can begin with is no mark in a cell.
    inside = [line if line[0] in "#1-+>" else shown for line, shown in SIGNS.items()]
    content = doctwill.load_bytes(name, data).content
    assert [row[2:-6] for row in content.splitlines()[2:]] == inside
    told = "\n".join(chunk["text"] for chunk in passages(name, data, 4096))
    assert all(line.replace("\\", "\\\\") in told or line in told for line in SIGNS)


def test_emphasis_stands_where_every_reader_takes_it():
    body = [
        run("Period") + run("[any member]", "<w:i/>") + run(" of"),
        run("La ", "<w:b/>") + run("Ley 963 ", "<w:b/>") + run("of 2005"),
        run("Total: 4*", "<w:b/>") + run(" and "),
        run("a", '<w:b/><w:vertAlign w:val="superscript"/>') + run(" Ann Lee", "<w:b/>"),
        run("5", "<w:b/>") + run("(b)", "<w:b/><w:i/>") + run("c"),
    ]
    content = doctwill.load_bytes("memo.docx", word("".join(map(paragraph, body)))).content
    assert content.split("\n\n") == [
        "Period[*any member]* of",
        "**La Ley 963** of 2005",
        r"**Total: 4\*** and",
        "**<sup>a</sup> Ann Lee**",
        # A star between "5" and "(" opens nothing, and one between ")" and "c" closes nothing.
        "**5(*b***)c",
    ]


def test_an_item_of_a_list_does_not_end_bold_text():
    text = (
        "<w:r><w:rPr><w:b/></w:rPr><w:t>First line</w:t><w:br/><w:t>1. one</w:t><w:br/><w:t>- two</w:t></w:r>"
    )
    assert (
        doctwill.load_bytes("memo.docx", word(paragraph(text))).content
        == "**First line  \n1\\. one  \n\\- two**"
    )


# In a workbook the tags of raised text are ours, and a tag that somebody typed is a text like any other.
RAISED = [
    ["Area", "Sign"],
    ["10^3^", "&lt;sup>2&lt;/sup>"],
    ["^1^ *a* &lt;sup>4&lt;/sup>", r"C:\*.* and \&lt;sub>5&lt;/sub>"],
]
BOX = "Not 10^3^ but &lt;sup>2&lt;/sup> or *b*"


def sheet():
    box = f"<draw:frame><draw:text-box>{ods.p(raised.spans(BOX))}</draw:text-box></draw:frame>"
    rows = (ods.row(*map(raised.spans, row)) for row in RAISED)
    return ods.package("ods", ods.table(ods.tag("shapes", box), *rows, name="Plan"), raised.OPEN_STYLES)


@pytest.mark.parametrize(
    ("name", "make"), [("a.xlsx", lambda: raised.xlsx(RAISED)), ("a.ods", sheet)], ids=["xlsx", "ods"]
)
def test_a_workbook_tells_raised_text_from_a_tag_that_somebody_typed(name, make):
    data, box = make(), name == "a.ods"
    doc = doctwill.load_bytes(name, data, include_table_cells=True)
    lines = [
        r"| 10<sup>3</sup> | \<sup>2\</sup> |",
        r"| <sup>1</sup> \*a\* \<sup>4\</sup> | C:\\\*.\* and \\\<sub>5\</sub> |",
        *(["", r"Not 10<sup>3</sup> but \<sup>2\</sup> or \*b\*"] if box else []),
    ]
    assert doc.content.splitlines()[-len(lines) :] == lines
    cells = ["10³", "<sup>2</sup>", "¹ *a* <sup>4</sup>", r"C:\*.* and \<sub>5</sub>"]
    assert [cell["text"] for cell in doc.tables[0]["cells"]][2:] == cells

    text = doctwill.convert(named(name, data), to="text")
    assert "{}\t{}\n{}\t{}".format(*cells) in text
    page = doctwill.convert(named(name, data), to="html")
    assert "<td>10<sup>3</sup></td><td>&lt;sup&gt;2&lt;/sup&gt;</td>" in page
    assert "<td><sup>1</sup> *a* &lt;sup&gt;4&lt;/sup&gt;</td>" in page
    assert r"<td>C:\*.* and \&lt;sub&gt;5&lt;/sub&gt;</td>" in page
    if box:
        assert "\nNot 10³ but <sup>2</sup> or *b*\n" in text
        assert "<p>Not 10<sup>3</sup> but &lt;sup&gt;2&lt;/sup&gt; or *b*</p>" in page

    [passage] = passages(name, data, 4096)
    told = passage["text"].replace(" | ", ": ")
    for line in (
        "10<sup>3</sup>: <sup>2</sup>",
        r"<sup>1</sup> *a* <sup>4</sup>: C:\*.* and \<sub>5</sub>",
        *(["Not 10<sup>3</sup> but <sup>2</sup> or *b*"] if box else []),
    ):
        assert line in told


@pytest.mark.parametrize(("look", "mark"), [("<w:i/>", "*"), ("<w:b/>", "**"), ("<w:b/><w:i/>", "***")])
def test_a_note_in_italics_keeps_its_own_stars(look, mark):
    notes = {
        "Price*: net": r"Price\*: net",
        "Smith*, Jones* and Lee": r"Smith\*, Jones\* and Lee",
        "Rate 5*, 6** and 7***.": r"Rate 5\*, 6\*\* and 7\*\*\*.",
    }
    file = word("".join(paragraph(run(note, look)) for note in notes))
    doc = doctwill.load_bytes("notes.docx", file)
    assert doc.content.split("\n\n") == [mark + note + mark for note in notes.values()]
    assert doc.render("text").strip().split("\n\n") == list(notes)
    page = doc.render("html")
    assert all(f">{note}<" in page for note in notes), page


def test_a_single_backtick_before_quotes_of_two_opens_no_code():
    """Backslashes make runs of one out of the longer row, and one of them would close it."""
    text = "He said `yes', then ``no'' and ``maybe''."
    mail = f"From: a@example.org\nSubject: s\n\n{text}\n"
    content = doctwill.load_bytes("a.eml", mail.encode()).content
    assert content.strip().endswith(r"He said \`yes', then \`\`no'' and \`\`maybe''.")


@pytest.mark.parametrize(
    "line", ["```bash echo `date`", "```npm install```", "```", "```bash", "~~~", "~~~ a `b`"]
)
@pytest.mark.parametrize("to", ["text", "html", "xml"])
def test_a_row_of_backticks_that_somebody_typed_begins_no_code(line, to):
    lines = ["first words", line, "words behind it, 5 * 3", "last *words* here"]
    for name, data in {
        "typed.docx": word("".join(paragraph(run(e(text))) for text in lines)),
        "typed.rtf": ("{\\rtf1\\ansi " + "\\par ".join(lines) + "\\par}").encode(),
    }.items():
        shown = doctwill.convert(named(name, data), to=to)
        assert "<pre" not in shown and "last *words* here" in shown
        shown = html.unescape(re.sub(r"<[^>]*>", "", shown))
        assert all(word in shown for word in re.findall(r"\w+", line))


def test_a_merged_table_has_the_signs_of_the_file_in_every_way_out():
    """Its rows are HTML, where no reader of Markdown looks for marks."""
    texts = [
        r"C:\_new\#1",
        r"\\server\.git",
        "(12)*(13)*(14)",
        "`code` __a__",
        "&amp; &nbsp; R&D",
        "<sup>3</sup> <b>",
    ]
    rows = "".join(f"<tr><td>{e(text)}</td><td>x</td></tr>" for text in texts)
    page = f'<table><tr><td colspan="2">*Signs* 10<sup>3</sup></td></tr>{rows}</table>'
    for more in ({}, {"include_table_cells": True}):
        doc = doctwill.load_bytes("signs.html", page.encode(), **more)
        assert doc.content.startswith("<table>")
        assert doc.render("text").strip().split("\n") == ["*Signs* 10³", *(f"{text}\tx" for text in texts)]
        cells = re.findall("<td[^>]*>(.*?)</td>", doc.render("html"))
        assert cells[0] == "*Signs* 10<sup>3</sup>"
        assert [html.unescape(cell) for cell in cells[1::2]] == texts


def test_struck_text_is_struck_in_every_way_out():
    fee = run("Fee ") + run("$40", "<w:strike/>") + run(" $35, 10~12 ~~ or so")
    data = word(paragraph(fee))

    def shown(to):
        return doctwill.convert(named("fee.docx", data), to=to)

    assert "Fee ~~$40~~ $35, 10~12 ~~ or so" in shown("markdown")
    for to in ("html", "xml"):
        assert "<p>Fee <del>$40</del> $35, 10~12 ~~ or so</p>" in shown(to)
    # Without its signs the old price would be one more price.
    assert "Fee ~~$40~~ $35, 10~12 ~~ or so" in shown("text")


def test_plain_text_has_the_numbers_as_they_were_typed():
    lines = ["12) twelve", "13) thirteen", "007. seven", "- - -x"]
    data = word("".join(map(paragraph, lines)))
    text = doctwill.convert(named("numbers.docx", data), to="text")
    assert [line for line in text.split("\n") if line] == lines


@pytest.mark.parametrize("name", ["a.md", "a.html"])
def test_links_of_every_form_are_links_in_every_way_out(tmp_path, name):
    """With a title, with brackets in the address or in the words, and around a picture."""
    markdown = (
        'See [the page](https://a.org/x "The title"), [Foo](https://a.org/Foo_(bar)), [a [b] c](https://a.org/y) '
        "and [![Build](https://a.org/b.svg)](https://a.org/ci)."
    )
    page = (
        '<p>See <a href="https://a.org/x" title="The title">the page</a>, <a href="https://a.org/Foo_(bar)">Foo</a>, '
        '<a href="https://a.org/y">a [b] c</a> and '
        '<a href="https://a.org/ci"><img src="https://a.org/b.svg" alt="Build"></a>.</p>'
    )
    path = tmp_path / name
    path.write_text(markdown if name == "a.md" else page)
    shown = doctwill.convert(path, to="html")
    assert '<a href="https://a.org/x" title="The title"' in shown
    text = re.sub(r"<[^>]+>", "", shown[shown.index("<body") :]).strip()
    assert text == "See the page, Foo, a [b] c and Build."
    assert re.search(r'"https://a.org/Foo_(\(bar\)|%28bar%29)"', shown)
    xml = doctwill.convert(path, to="xml")
    assert '<link href="https://a.org/ci"><figure src="https://a.org/b.svg">Build</figure></link>' in xml
    assert "](" not in xml + doctwill.convert(path, to="text")


LABELS = {
    "Rules (see [4] and [5": r"Rules (see [4] and \[5",
    "5] of the list": r"5\] of the list",
    "] and [": r"\] and \[",
    "Rules ![4": r"Rules !\[4",
    # A pair of its own does no harm.
    "Rules [4] of 5": "Rules [4] of 5",
}


@pytest.mark.parametrize("words", LABELS)
def test_a_bracket_without_a_partner_ends_no_link(tmp_path, words):
    address = "https://example.org/rules"
    forms = {
        f"<p>See <a href='{address}'>{e(words)}</a>, please.</p>": "See [{}]({}), please.",
        f"<p>See <a href='{address}' aria-label='{e(words)}'></a> please.</p>": "See [{}]({}) please.",
        f"<p>See <img src='{address}' alt='{e(words)}'> please.</p>": "See ![{}]({}) please.",
        f"<p><a href='{address}'><img src='{address}/p' alt='A [b'> {e(words)}</a></p>": r"[![A \[b]({1}/p) {0}]({1})",
    }
    for body, wanted in forms.items():
        path = tmp_path / "rules.html"
        path.write_text(body)
        assert doctwill.load(path).content.strip() == wanted.format(LABELS[words], address)
        page = doctwill.convert(path, to="html")
        assert words in html.unescape(re.sub(r"<[^>]*>", "", page)) or f'alt="{e(words)}"' in page
    path = tmp_path / "plain.html"
    path.write_text(f"<p>{e(words)}</p>")
    assert doctwill.load(path).content.strip() == words
