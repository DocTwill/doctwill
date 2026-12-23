"""Lists of web pages and mails, also in the forms that editors write."""

import doctwill
import pytest


def lines(body):
    """The lines of a page that are not blank."""
    page = f"<!DOCTYPE html><html><body>{body}</body></html>"
    text = doctwill.load_bytes("page.html", page.encode()).content
    return [line for line in text.split("\n") if line.strip()]


def word(label, text, level=1, tag="p", font="Calibri"):
    """A paragraph as Word and Outlook save the entry of a list."""
    pad = "<span style='font:7.0pt \"Times New Roman\"'>&nbsp;&nbsp;&nbsp;&nbsp; </span>"
    return (
        f"<{tag} class=MsoListParagraph style='margin-left:36.0pt;text-indent:-18.0pt;mso-list:l0 level{level} lfo1'>"
        f"<![if !supportLists]><span style='font-family:{font}'><span style='mso-list:Ignore'>{label}{pad}</span></span>"
        f"<![endif]>{text}<o:p></o:p></{tag}>"
    )


def test_a_list_right_inside_a_list_belongs_to_the_entry_before_it():
    assert lines("<ul><li>a</li><ul><li>b</li><ol><li>c</li></ol></ul><li>d</li></ul>") == [
        "*   a",
        "    *   b",
        "        1.  c",
        "*   d",
    ]
    entries = "".join(f"<li>{n}</li>" for n in range(1, 11))
    assert lines(f"<ol>{entries}<ul><li>below ten</li></ul></ol>")[-2:] == ["10.  10", "     *   below ten"]
    # Without an entry before it, there is nothing that it could belong to.
    assert lines("<ul><ul><li>a</li></ul><li>b</li></ul>") == ["*   a", "*   b"]
    # Other text in a list stands apart from the entries.
    body = b"<ul><li>a</li><ul><li>b</li></ul>so <b>it</b> <i>is</i> now<h3>T</h3><li><p>c</p></li><li>d</li><ul><li>e</li></ul></ul>"
    page = doctwill.load_bytes("page.html", body).content
    assert page == "*   a\n    *   b\n\nso **it** *is* now\n\n### T\n\n*   c\n\n*   d\n    *   e"


def test_paragraphs_that_word_shows_as_a_list():
    body = (
        "<p>Before</p>"
        + word("·", "First <b>part</b>", font="Symbol")
        + word("o", "Below", 2, font='"Courier New"')
        + word("§", "Deep", 3, font="Wingdings")
        + word("<img src='a.gif' alt='*'>", "Picture")
        + "<p>Between</p>"
        + word("9.", "Nine")
        + word("10.", "Ten")
        + word("a)", "Letter", 2)
        + word("1.1", "Clause")
        + word("·", " ")
        + word("2", "Scope", tag="h2")
        + "<p>After</p>"
    )
    assert lines(body) == [
        "Before",
        "*   First **part**",
        "    *   Below",
        "        *   Deep",
        "*   Picture",
        "Between",
        "9.  Nine",
        "10. Ten",
        "    a) Letter",
        "1.1 Clause",
        "## 2 Scope",
        "After",
    ]
    # A list stays together, and what follows it stands apart.
    page = (
        word("·", "a")
        + "\n"
        + word("·", "b", 2)
        + word("i.", "c")
        + word("1.", "d")
        + word("2.", " ")
        + "end"
    )
    page = doctwill.load_bytes("page.html", page.encode()).content
    assert page == "*   a\n    *   b\n\ni. c\n\n1.  d\n\nend"


def test_what_a_page_hides_in_a_list_stays_out(tmp_path):
    hidden = "x;display:none"
    body = (
        word("LEAK", "SEEN", font=hidden)
        + word("LEAK.", "SEEN", tag="h2", font=hidden)
        + word("·", "SEEN <span style='display:none'>LEAK</span>")
        + word("1.", "LEAK").replace("margin-left:36.0pt", "display:none")
        + word("2.", "SEEN")
        + "<ol start=4><li hidden>LEAK</li><ul><li>SEEN</li><li hidden>LEAK</li></ul><li>SEEN</li></ol>"
        + "<ul style='display:none'><li>LEAK</li></ul>"
        + f"<table><tr><th>SEEN</th><th>SEEN</th></tr><tr><td>{word('LEAK', 'SEEN', font=hidden)}</td>"
        + "<td><ol><li hidden>LEAK</li><li>SEEN</li></ol></td></tr></table>"
    )
    path = tmp_path / "page.html"
    path.write_text(f"<!DOCTYPE html><html><body>{body}</body></html>")
    doc = doctwill.load(path)
    (item,) = doctwill.ingest([path])
    passages = "\n".join(chunk["text"] for chunk in item.chunks)
    assert (doc.content.count("LEAK"), doc.content.count("SEEN")) == (0, 10)
    # The table and the text beside it share one passage.
    assert (passages.count("LEAK"), passages.count("SEEN")) == (0, 10)
    assert "LEAK" not in str(list(item.records()))
    # What does not show does not count.
    assert "4.  SEEN" in doc.content and "| SEEN | 1. SEEN |" in doc.content


def test_a_list_can_begin_at_zero():
    assert lines("<ol start=0><li>a</li><li></li><li>b</li></ol>") == ["0.  a", "1.", "2.  b"]


def test_lists_of_google_documents_tell_their_depth_by_a_class():
    def part(tag, level, *entries, start=""):
        name = f"c1 lst-kix_x0y1-{level}{' start' if not start else ''}"
        return (
            f'<{tag} class="{name}" start="{start or 1}">'
            + "".join(f"<li>{e}</li>" for e in entries)
            + f"</{tag}>"
        )

    body = (
        part("ol", 0, "one")
        + part("ul", 1, "a", "b")
        + part("ol", 2, "deep")
        + part("ol", 0, "two", "three", start=2)
        + "<p>text</p>"
        + part("ul", 0, "c")
    )
    page = doctwill.load_bytes("page.html", body.encode()).content
    assert page == "1.  one\n    *   a\n    *   b\n        1.  deep\n2.  two\n3.  three\n\ntext\n\n*   c"


@pytest.mark.parametrize(
    ("cell", "text"),
    [
        ("<ul><li>a</li><li><p>b</p></li></ul>", "- a<br>- b"),
        (
            "Do:<ol start=3><li>a</li><li value=7>b</li><li>c<ul><li>d</li></ul></li></ol>",
            "Do:<br>3. a<br>7. b<br>8. c<br>- d",
        ),
        ("<ol type=a><li>a</li><li>b</li></ol>", "a. a<br>b. b"),
        ("<ul><li> <ul><li>a</li></ul></li><li></li><li hidden>b</li></ul>", "- a"),
        (
            "<ul><li><div></div><div><a href='/'>a</a></div></li><li><br>b<br>c</li></ul>",
            "- [a](/)<br>- b<br>c",
        ),
        (word("·", "a") + word("2.", "b"), "- a<br>2. b"),
        # An empty item leaves the words behind it alone.
        ("<ul><li>one<ul><li></li></ul>中文字</li><li>é</li></ul>", "- one<br>中文字<br>- é"),
    ],
)
def test_lists_in_the_cells_of_a_table(cell, text):
    assert lines(f"<table><tr><th>k</th><th>v</th></tr><tr><td>1</td><td>{cell}</td></tr></table>") == [
        "| k | v |",
        "| --- | --- |",
        f"| 1 | {text} |",
    ]


def test_a_heading_is_not_bold_as_well():
    assert lines("<h2><strong>Scope</strong></h2><h3><b>One</b> and <b>two</b></h3><h4><b></b>x</h4>") == [
        "## Scope",
        "### **One** and **two**",
        "#### x",
    ]


@pytest.mark.parametrize(
    ("page", "text"),
    [
        (
            "<h2>Menu<ul><li>Members</li><li>Partners</li></ul></h2><p>x</p>",
            ["## Menu", "*   Members", "*   Partners", "x"],
        ),
        ("<h2><ul><li>German</li><li>English</li></ul></h2>", ["*   German", "*   English"]),
        (
            "<h3>Steps<br>to take<ol><li>Cut</li></ol>and more</h3>",
            ["### Steps to take", "1.  Cut", "and more"],
        ),
        (
            "<h2><b>Menu</b> of <i>parts</i><div><ul><li>Ring</li></ul></div></h2>",
            ["## **Menu** of *parts*", "*   Ring"],
        ),
        ("<h2>Seals<pre>a = 1\nb = 2</pre></h2>", ["## Seals", "```", "a = 1", "b = 2", "```"]),
        ("<h2>Seals<blockquote>as they said</blockquote></h2>", ["## Seals", "> as they said"]),
        ("<h2>Seals<hr></h2><p>x</p>", ["## Seals", "* * *", "x"]),
        ("<h1><table><tr><td>Seals and rings</td></tr></table></h1>", ["# Seals and rings"]),
        (
            "<h1><table><tr><td>Part</td><td>Mass</td></tr><tr><td>Ring</td><td>4</td></tr></table></h1>",
            ["| Part | Mass |", "| --- | --- |", "| Ring | 4 |"],
        ),
        ("<h2>SEEN<ul hidden><li>LEAK</li></ul></h2>", ["## SEEN"]),
        ("<ul><li><h3>Seals<ul><li>Ring</li></ul></h3></li></ul>", ["*   ### Seals", "    *   Ring"]),
    ],
)
def test_a_list_or_a_table_ends_the_heading_around_it(page, text):
    assert [line for line in lines(page) if line] == text


@pytest.mark.parametrize(
    ("page", "text"),
    [
        # Word and other editors put parts of a word in elements of their own.
        ("<p><b><span>rain</span></b><b><span>bow</span></b> x</p>", "**rainbow** x"),
        ("<p><b>r<i>a</i></b><strong>in</strong><b><a href='/x'>bow</a></b></p>", "**r*a*in[bow](/x)**"),
        ("<p><i><span>rain</span></i><em><span>bow </span></em>x</p>", "*rainbow* x"),
        (
            "<p><b>one</b><b>two</b><b><span>three</span></b><b class=a>four</b></p>",
            "**onetwo****threefour**",
        ),
        ("<p><b><span>one </span></b><b><span> two</span></b></p>", "**one two**"),
        # Bold text in bold text is as bold.
        (
            "<p><b><strong>Scope</strong></b> and <strong>all <b>of</b> it</strong></p>",
            "**Scope** and **all of it**",
        ),
        ("<p><b><a href='/x'><b><b>Scope</b></b></a></b></p>", "**[Scope](/x)**"),
        ("<p><b><i>one</i></b><b> </b><b><span>two</span></b></p>", "***one*** **two**"),
        (
            "<p><b><span>SEEN</span></b><b><span hidden>LEAK</span></b><b><span>SEEN</span></b></p>",
            "**SEEN****SEEN**",
        ),
        ("<p><b><span>one</span></b><b><br>two</b></p>", "**one**  \n**two**"),
        ("<pre>x <b>one</b><b><i>two</i></b> y</pre>", "```\nx onetwo y\n```"),
        ("<p>x <code>a<b>one</b><b><i>two</i></b></code> y</p>", "x `aonetwo` y"),
        ("<p><code>copy(<em>from</em>, <a href='/to'><i>to</i></a>)</code></p>", "`copy(from, to)`"),
        ("<p><b>one<i>two</i></b><b><i>three</i> four</b></p>", "**one*two******three* four**"),
        ("<p><b>one</b><b><i>two</i></b></p>", "**one*two***"),
        # Raised and lowered letters are parts as well.
        ("<p><b>the 28</b><b><sup>th</sup></b><b> May</b></p>", "**the 28th May**"),
        (
            "<p><i>H</i><i><sub>2</sub></i><i>O</i> <b>x</b><sup><b>2</b></sup></p>",
            "*H<sub>2</sub>O* **x**<sup>**2**</sup>",
        ),
    ],
)
def test_no_signs_stand_between_the_parts_of_a_bold_text(page, text):
    assert "\n".join(lines(page)) == text
