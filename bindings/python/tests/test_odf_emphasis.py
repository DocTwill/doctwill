"""OpenDocument emphasis from text styles and inherited properties."""

import pytest
from test_opendocument import load, p

STYLES = """
<style:style style:name="Bold" style:family="text">
  <style:text-properties fo:font-weight="bold"/>
</style:style>
<style:style style:name="Italic" style:family="text">
  <style:text-properties fo:font-style="italic"/>
</style:style>
<style:style style:name="Child" style:family="text" style:parent-style-name="Bold"/>
<style:style style:name="Reset" style:family="text" style:parent-style-name="Bold">
  <style:text-properties fo:font-weight="normal"/>
</style:style>
<style:style style:name="Invisible" style:family="text" style:parent-style-name="Bold">
  <style:text-properties text:display="none"/>
</style:style>
"""


def span(name, text):
    return f'<text:span text:style-name="{name}">{text}</text:span>'


@pytest.mark.parametrize("fmt", ["odt", "odp"])
@pytest.mark.parametrize(
    ("xml", "expected"),
    [
        (span("Bold", "north"), "**north**"),
        (span("Italic", "north"), "*north*"),
        (span("Child", "north "), "**north**"),
        (span("Bold", "nor") + span("Child", "th"), "**north**"),
        (span("Italic", span("Bold", "north")), "***north***"),
        (span("Reset", "north"), "north"),
        (span("Bold", span("Reset", "north")), "north"),
        (span("Invisible", "forbidden") + "north", "north"),
        ("north", "north"),
    ],
)
def test_text_style_marks_follow_the_visible_words(fmt, xml, expected):
    body = p("Turn " + xml + " at the next intersection.")
    if fmt == "odp":
        body = f"<draw:page><draw:frame><draw:text-box>{body}</draw:text-box></draw:frame></draw:page>"
    doc = load(fmt, body, STYLES)
    assert f"Turn {expected} at the next intersection." in doc.content
    assert "forbidden" not in doc.content


def test_paragraph_emphasis_can_be_cancelled_by_a_span():
    style = (
        '<style:style style:name="Notice" style:family="paragraph">'
        '<style:text-properties fo:font-weight="700"/></style:style>'
    )
    body = '<text:p text:style-name="Notice">Drive ' + span("Reset", "slowly") + " today.</text:p>"
    doc = load("odt", body, STYLES, f"<office:styles>{style}</office:styles>")
    assert doc.content == "**Drive** slowly **today.**"


def test_emphasis_does_not_change_the_link_target_or_the_text_of_a_heading():
    link = (
        '<text:a xmlns:xlink="http://www.w3.org/1999/xlink" xlink:href="https://example.org/map">'
        + span("Child", "guide")
        + "</text:a>"
    )
    title = '<text:h text:outline-level="1">' + span("Bold", "Routes") + "</text:h>"
    doc = load("odt", title + p("See the " + link + " for distances."), STYLES)
    assert doc.content.splitlines()[0] == "# Routes"
    assert "[**guide**](https://example.org/map)" in doc.content
