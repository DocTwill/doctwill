"""An item with a label that is no number, such as `a)` or `1.1`, is an item for a viewer of Markdown too. ODT, ODP and
RTF files give it the bullet that Word files have, `- a) one`. As a bare line it ran together with those beside it."""

import doctwill
import pytest
from test_opendocument import load as opendocument
from test_opendocument import p

STYLES = (
    '<text:list-style style:name="L"><text:list-level-style-number text:level="1" style:num-format="{}" style:num-suffix="{}"/>'
    '<text:list-level-style-number text:level="2" style:num-format="i" style:num-suffix="."/></text:list-style>'
)


def items(*texts, inner=""):
    entries = "".join(
        f"<text:list-item>{p(text)}{inner if i == 0 else ''}</text:list-item>" for i, text in enumerate(texts)
    )
    return f'<text:list text:style-name="L">{entries}</text:list>'


@pytest.mark.parametrize(
    ("form", "end", "shown"),
    [
        ("a", ")", "- a) one\n- b) two\n- c) three"),
        ("I", ".", "- I. one\n- II. two\n- III. three"),
        # A viewer counts these itself.
        ("1", ".", "1. one\n2. two\n3. three"),
        ("1", ")", "1) one\n2) two\n3) three"),
    ],
)
def test_the_items_of_an_opendocument_text(form, end, shown):
    text = p("before") + items("one", "two", "three") + p("after")
    assert opendocument("odt", text, STYLES.format(form, end)).content == f"before\n\n{shown}\n\nafter"


def test_items_below_an_item():
    inner = items("deep", "deeper")
    text = items("one", "two", inner=inner)
    lines = opendocument("odt", text, STYLES.format("a", ")")).content.split("\n")
    assert lines == ["- a) one", "    - i. deep", "    - ii. deeper", "- b) two"]


def test_an_entry_that_stands_alone_is_a_paragraph():
    """Such as the number of an article: a list of its own with text above and below"""
    text = p("before") + items("Scope") + p("after")
    assert opendocument("odt", text, STYLES.format("A", ".")).content == "before\n\nA. Scope\n\nafter"


def test_lists_of_one_entry_side_by_side():
    """Slides write each change of style so."""
    more = items("two").replace("<text:list ", '<text:list text:continue-numbering="true" ')
    text = items("one") + more
    assert opendocument("odt", text, STYLES.format("a", ")")).content == "- a) one\n- b) two"


def rtf(*entries):
    pieces = "".join(
        rf"\pard{{\listtext\pard\plain {label}\tab}}\ls1\ilvl{level}\li{360 * level + 360} {text}\par" + "\n"
        for label, level, text in entries
    )
    return doctwill.load_bytes(
        "a.rtf", (r"{\rtf1\ansi\pard before\par " + pieces + r"\pard after\par}").encode()
    ).content


def test_the_items_of_an_rtf_file():
    text = rtf(("a)", 0, "one"), ("i.", 1, "deep"), ("b)", 0, "two"))
    assert text == "before\n\n- a) one\n    - i. deep\n- b) two\n\nafter"
    assert rtf(("1.", 0, "one"), ("1.1", 1, "deep"), ("2.", 0, "two")) == (
        "before\n\n1. one\n    - 1.1 deep\n2. two\n\nafter"
    )
    assert rtf(("A.", 0, "Scope")) == "before\n\nA. Scope\n\nafter"


def test_the_page_has_them_as_items():
    path_text = items("one", "two")
    doc = opendocument("odt", path_text, STYLES.format("a", ")"))
    assert doc.content == "- a) one\n- b) two"


def test_the_text_behind_a_list_in_an_item_belongs_to_the_item(tmp_path):
    """Set in below the inner list it would be a paragraph of its last item, and right below it a part of its text."""
    inner = items("deep").replace("</text:list>", "</text:list>" + p("below"))
    text = items("one", "two", inner=inner)
    lines = opendocument("odt", text, STYLES.format("1", ".")).content.split("\n")
    assert lines == ["1. one", "    - i. deep", "", "    below", "", "2. two"]

    path = tmp_path / "page.html"
    path.write_text("<ul><li>one<ul><li>deep</li></ul>below</li><li>two</li></ul>")
    assert doctwill.load(path).content.split("\n") == ["*   one", "    *   deep", "", "    below", "*   two"]
    page = "".join(doctwill.convert(path, to="html").split())
    assert "<li>deep</li></ul><p>below</p></li>" in page
