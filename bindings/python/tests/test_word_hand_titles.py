import doctwill
import pytest
from test_word_2003 import paragraph, read, run

BODY = "The committee supplied further details about the roof and the window frames before the vote."


@pytest.mark.parametrize("format", ["wordml", "web"])
def test_a_bold_paragraph_over_text_is_a_title(format):
    title = "Workshop maintenance"
    if format == "wordml":
        doc = read(paragraph(run(title, "<w:b/>")) + paragraph(BODY))
    else:
        doc = doctwill.load_bytes(
            "report.html",
            f'<html><body><p class="MsoNormal"><b>{title}</b></p><p class="MsoNormal">{BODY}</p></body></html>'.encode(),
        )
    assert doc.content.startswith("# " + title)
    assert doc.blocks[0]["kind"] == "heading"


def test_normal_html_keeps_emphasis():
    data = f"<html><body><p><b>Workshop maintenance</b></p><p>{BODY}</p></body></html>"
    assert doctwill.load_bytes("index.html", data.encode()).content.startswith("**Workshop")
