"""HTML output of Markdown phrases, quoted lists and structural rules."""

from html.parser import HTMLParser

import doctwill
import pytest


def rendered(body, kind="md"):
    data = body.encode() if isinstance(body, str) else body
    return doctwill.load_bytes(f"notes.{kind}", data).render("html").split("<body>")[1].split("</body>")[0]


def test_balanced_inline_elements_keep_their_meaning_in_markdown():
    raw = "Press <kbd>Ctrl</kbd> and <kbd><b>K</b></kbd>.<br>H<sub>2</sub>O or m<sup>2</sup>."
    page = rendered(raw)
    assert "<kbd>Ctrl</kbd>" in page and "<kbd><b>K</b></kbd>" in page
    assert "<br>" in page and "H<sub>2</sub>O" in page and "m<sup>2</sup>" in page
    assert doctwill.load_bytes("notes.md", raw.encode()).content.strip() == raw


def test_literal_tags_are_not_activated_from_words_code_or_entities():
    for line in [r"\<kbd>Esc\</kbd>", "`<kbd>Esc</kbd>`", "&lt;kbd&gt;Esc&lt;/kbd&gt;"]:
        assert "<kbd>" not in rendered(line)
    assert "<kbd>" not in rendered("<kbd>Esc")
    assert "<kbd>" not in rendered("<kbd>Esc</kbd>", "txt")


class Tags(HTMLParser):
    def __init__(self, text):
        super().__init__()
        self.seen = []
        self.feed(text)
        self.close()

    def handle_starttag(self, tag, attrs):
        self.seen.append((tag, dict(attrs)))


@pytest.mark.parametrize("sep", ["", "\n"])
def test_html_tables_are_rebuilt_with_only_structural_attributes(sep):
    raw = sep.join(
        [
            "<table>",
            "<thead>",
            '<tr><th colspan="2">Keys</th></tr>',
            "</thead>",
            "<tbody>",
            '<tr><td onclick="run()">Press <kbd>Enter</kbd></td><td><script>run()</script>Save</td></tr>',
            "</tbody>",
            "</table>",
        ]
    )
    page = rendered(raw)
    tags = Tags(page).seen
    assert ("table", {}) in tags and ("th", {"colspan": "2"}) in tags
    assert ("kbd", {}) in tags and tags.count(("td", {})) == 2
    assert "<p><table" not in page
    assert all(tag != "script" and "onclick" not in attrs for tag, attrs in tags)


def test_no_active_element_or_attribute_is_admitted_as_inline_html():
    raw = (
        '<kbd onclick="run()">Esc</kbd><script>run()</script><img src=x onerror="run()">'
        '<a href="javascript:bad()">link</a><svg onload="run()"></svg><style>p{display:none}</style>'
    )
    assert all(tag == "p" and not attrs for tag, attrs in Tags(rendered(raw)).seen)


def test_quote_lines_and_their_lists_share_one_block():
    page = rendered(
        "> First line\n> Second **line**\n>\n> - Turn\n> - Stop\n> 3. Lock\n> 4. Leave\n\nOutside"
    )
    assert page.count("<blockquote>") == page.count("</blockquote>") == 1
    inside, outside = page.split("</blockquote>")
    assert "First line Second <strong>line</strong>" in inside
    assert inside.count("<ul>") == inside.count("<ol>") == 1
    assert "<li>Turn</li>" in inside and "<li>Stop</li>" in inside
    assert '<li value="3">Lock</li>' in inside and "Outside" in outside


def test_empty_lines_outside_a_quote_part_two_quotes():
    assert rendered("> First\n\n> Second").count("<blockquote>") == 2


@pytest.mark.parametrize(
    ("kind", "raw"), [("md", "Before\n\n---\n\nAfter"), ("html", "<p>Before</p><hr><p>After</p>")]
)
def test_horizontal_rules_survive_the_html_output(kind, raw):
    page = rendered(raw, kind)
    assert page.count("<hr>") == 1 and page.index("Before") < page.index("<hr>") < page.index("After")
    assert "<hr>" not in rendered(r"\---")


def test_a_word_rule_and_literal_dashes_are_distinct():
    from test_office_text import paragraph, word

    border = '<w:pBdr><w:bottom w:val="single" w:sz="8"/></w:pBdr>'
    body = paragraph("Before") + paragraph("", border) + paragraph("After") + paragraph("---")
    page = rendered(word(body), "docx")
    assert page.count("<hr>") == 1 and "<p>---</p>" in page


def test_table_attributes_are_discarded_and_the_span_is_numeric():
    raw = """<TABLE border="1" class="notes"><TR title=">">
    <TH COLSPAN='2' onclick="work()">Press <KBD>Esc</KBD></TH></TR>
    <tr><TD rowspan=2>Left</TD><td>Top</td></tr><tr><td>Bottom</td></tr></TABLE>"""
    result = rendered(raw)
    tags = Tags(result).seen
    assert ("table", {}) in tags and ("th", {"colspan": "2"}) in tags
    assert ("td", {"rowspan": "2"}) in tags and "<kbd>Esc</kbd>" in result
    assert "onclick" not in result and "title=" not in result and "border=" not in result


def test_hard_breaks_and_blank_lines_inside_one_quote():
    page = rendered("> The first line  \n> The next line\n>\n> A new paragraph")
    assert page.count("<blockquote>") == 1 and page.count("<p>") == 2
    assert page.count("<br>") == 1 and page.index("<br>") < page.index("The next line")


@pytest.mark.parametrize("value", ["0", "-1", "many", "99999999999999999999999999"])
def test_a_malformed_cell_span_keeps_the_words(value):
    page = rendered(f'<table><tr><td colspan="{value}">Weather</td></tr></table>')
    assert "<td>Weather</td>" in page and "colspan" not in page
