"""The Markdown shows what the file says: a sign that Markdown would take for its own has a backslash, and no other sign has one."""

import csv
import html
import io
import re

import doctwill
import pytest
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
