"""A viewer of Markdown counts the items of a list by itself, from the number of the first one. Where a file has another number
than it would show, that number stands in the Markdown so that it is shown."""

import re

import doctwill
import pytest
from test_ocr_objects import opendocument
from test_office_text import paragraph, run, word
from test_pdf_markdown_signs import body, make
from test_plain_passages import named, passages

# Lines as a person types them, and the Markdown of those that a viewer would count otherwise.
LINES = ["1. one", "2. two", "5. five", "6. six", "End.", "1. one again", "3. three", "01. a code"]
MARKDOWN = ["1. one", "2. two", r"5\. five", "6. six", "End.", "1. one again", r"3\. three", r"01\. a code"]

FILES = {
    "list.rtf": lambda: (r"{\rtf1\ansi " + "\n".join(line + r"\par" for line in LINES) + "}").encode(),
    "list.docx": lambda: word("".join(paragraph(run(line)) for line in LINES)),
    "list.odt": lambda: opendocument("odt", "".join(f"<text:p>{line}</text:p>" for line in LINES)),
    "list.html": lambda: "".join(f"<p>{line}</p>" for line in LINES).encode(),
}


@pytest.mark.parametrize("name", FILES)
def test_typed_numbers_stay(name):
    data = FILES[name]()
    doc = doctwill.load_bytes(name, data)
    assert [line for line in doc.content.split("\n") if line] == MARKDOWN
    # In a paragraph of its own, or it would go on with the item above.
    assert "2. two\n\n5\\. five\n\n6. six" in doc.content
    page = doctwill.convert(named(name, data), to="html")
    assert '<li value="5">five</li>' in page and "\\" not in page
    text = doctwill.convert(named(name, data), to="text")
    assert [line for line in text.split("\n") if line] == LINES
    told = "\n".join(chunk["text"] for chunk in passages(name, data, 4096))
    assert [line for line in told.split("\n") if line] == LINES


def test_numbers_of_an_html_list():
    page = (
        "<ol><li>one</li><li>two</li></ol>"
        "<ol><li>again</li><li>two<ol start=3><li>three</li><li>four</li></ol></li></ol>"
        "<p>End.</p>"
        "<ol><li>one</li><li value=4>four<ul><li>below</li></ul></li><li>five</li></ol>"
    )
    doc = doctwill.load_bytes("list.html", page.encode())
    # The second list begins again. One inside an item stands apart, or it would go on with its text.
    assert "2.  two\n\n1\\.  again\n\n2.  two\n\n    3.  three\n    4.  four" in doc.content
    # An item that holds more keeps its place in the list: what it holds would be code without it.
    assert "1.  one\n4.  four\n    *   below\n\n5\\.  five" in doc.content
    shown = doctwill.convert(named("list.html", page.encode()), to="html")
    numbers = [int(part.split('"')[0]) for part in shown.split('<li value="')[1:]]
    assert numbers == [1, 2, 1, 2, 3, 4, 1, 4, 5]


def test_a_markdown_file_keeps_its_numbers():
    text = "1. one\n1. two\n1. three\n"
    assert doctwill.load_bytes("list.md", text.encode()).content == text


def test_a_backslash_that_a_text_file_holds_stays():
    page = doctwill.convert(named("list.txt", b"2. two\n\n5\\. no item\n"), to="html")
    assert "5\\. no item" in page and 'value="5"' not in page


@pytest.mark.parametrize(
    "name, data",
    [
        ("lines.rtf", rb"{\rtf1\ansi {\b The first line\line 1. is the second}\par}"),
        ("lines.html", b"<p><b>The first line<br>1. is the second</b></p>"),
    ],
)
def test_a_number_behind_a_line_break_begins_no_item(name, data):
    text = doctwill.load_bytes(name, data).content
    assert " ".join(text.split()) == "**The first line 1\\. is the second**"


def test_a_number_in_a_paragraph_is_no_item_of_the_page():
    data = rb"{\rtf1\ansi {\b The first line\line 1. is the second}\par}"
    assert "<li" not in doctwill.convert(named("lines.rtf", data), to="html")


def test_a_line_break_ends_no_item_of_the_page():
    lists = (
        "<text:list>"
        + "".join(
            f"<text:list-item><text:p>{item}</text:p></text:list-item>"
            for item in ("One<text:line-break/>and more", "Two")
        )
        + "</text:list>"
    )
    page = doctwill.convert(named("breaks.odt", opendocument("odt", lists)), to="html")
    assert re.search(r"<ul>\s*<li>One<br>\s+and more</li>\s*<li>Two</li>\s*</ul>", page)


def test_an_item_begins_with_a_heading_or_with_another_item():
    body = b"<ul><li><h4>Four</h4></li><li><ul><li>Five</li><li>Six</li></ul></li></ul>"
    page = doctwill.convert(named("items.html", body), to="html").split("<body>")[1]
    assert "<li><strong>Four</strong></li>" in page
    assert re.search(r"<li>\s*<ul>\s*<li>Five</li>\s*<li>Six</li>\s*</ul>\s*</li>", page)
    assert "#" not in page and "*" not in page
    assert doctwill.convert(named("items.html", body), to="text").strip() == "- Four\n- - Five\n  - Six"


def test_the_items_of_a_pdf_below_each_other_keep_their_numbers(tmp_path):
    lines = [
        [(f"{n}. {name}", "", "")] for n, name in ((3, "Three pumps"), (4, "Four valves"), (9, "Nine hoses"))
    ]
    path = make(tmp_path / "items.pdf", body(), lines, body())
    assert "4. Four valves" in doctwill.load(path).content
    page = doctwill.convert(path, to="html")
    assert [int(part.split('"')[0]) for part in page.split('<li value="')[1:]] == [3, 4, 9]
