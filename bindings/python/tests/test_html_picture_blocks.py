"""Inline HTML wrappers cannot span a standalone OCR paragraph."""

import base64

import doctwill
import pytest
from test_ocr_objects import Reader, read, scan, texts


def image(alt="Sign [A]", *, bad=False, attributes=""):
    payload = "!?" if bad else base64.b64encode(scan("SIGN 702")).decode()
    return f'<img {attributes} alt="{alt}" src="data:image/png;base64,{payload}">'


def render(body):
    page = f"<!doctype html><p>First</p>{body}<p>Last</p>".encode()
    doc, _, reader = read("index.html", page)
    assert len(reader.seen) == 1
    assert texts(doc)[0] == "First" and texts(doc)[-1] == "Last"
    assert texts(doc).count("PICTURE 1") == 1
    return doc


@pytest.mark.parametrize(
    "tag", ['a href="https://example.org/"', "em", "strong", "h2", "b", "i", 'p role="heading"', "dt"]
)
def test_a_picture_alone_leaves_no_empty_markup(tag):
    doc = render(f"<{tag}>{image('')}</{tag.split()[0]}>")
    assert texts(doc) == ["First", "PICTURE 1", "Last"]


def test_a_link_with_words_and_a_title_keeps_its_label():
    doc = render(f'<p>See <a href="https://example.org/a(b)" title="Plan">the {image()} page</a> now.</p>')
    assert '[the page](https://example.org/a%28b%29 "Plan")' in doc.content
    assert doc.content.count("https://") == 1 and "Sign [A]" not in doc.content
    assert "now." in doc.content


def test_only_a_link_title_can_name_the_picture_and_a_hidden_copy_stays_out():
    body = f'<a href="/label" title="Label [A]">{image("")}</a><strong hidden>{image("Secret")}</strong>'
    assert texts(render(body)) == ["First", "[Label [A]](/label)", "PICTURE 1", "Last"]


def test_nested_emphasis_and_a_heading_stay_balanced():
    doc = render(f'<h2>Today <em><a href="/offer">special {image()} price</a></em></h2>')
    assert texts(doc) == ["First", "## Today *[special price](/offer)*", "PICTURE 1", "Last"]


def test_the_rest_of_an_item_keeps_its_list_marker():
    doc = render(f"<ul><li>One</li><li>See {image()} here</li><li>Three</li></ul>")
    assert "*   See here" in texts(doc)
    assert "*   Three" in texts(doc)
    assert texts(doc).index("PICTURE 1") < texts(doc).index("*   Three")


def test_a_picture_before_a_nested_list_does_not_double_its_first_bullet():
    doc = render(f'<ul><li><a href="#">{image("")}</a><ul><li>Open</li><li>Close</li></ul></li></ul>')
    assert "*   *" not in doc.content
    assert doc.content.index("PICTURE 1") < doc.content.index("Open")


def test_a_cell_image_follows_an_intact_grid():
    table = (
        "<table><tr><th>Day</th><th>Hours</th></tr>"
        f"<tr><td>Mon</td><td>{image()}</td></tr><tr><td>Tue</td><td>closed</td></tr></table>"
    )
    doc = render(table)
    assert "| Mon | Sign [A] |" in doc.content
    assert doc.content.index("closed") < doc.content.index("PICTURE 1")
    assert len(doc.tables) == 1


def test_a_failed_picture_with_brackets_keeps_its_alternative_once():
    page = f'<p>First</p><a href="/plan">{image(bad=True)}</a><p>Last</p>'.encode()
    doc, _, reader = read("index.html", page)
    assert not reader.seen and texts(doc) == ["First", "[Sign [A]](/plan)", "Last"]
    assert "[Sign [A]](/plan)" in doctwill.load_bytes("index.html", page).content


def test_a_picture_alone_keeps_the_link_and_title_before_its_reading():
    body = f'<a href="/hours" title="Schedule">{image("Opening hours")}</a>'
    assert texts(render(body)) == ["First", '[Opening hours](/hours "Schedule")', "PICTURE 1", "Last"]
    doc = render(f'<p><strong><a href="/map">{image("Floor [B]")}</a></strong></p>')
    assert "**[Floor [B]](/map)**" in doc.content


def test_one_placeholder_for_many_pictures_keeps_every_alternative():
    names = ["Harbour", "Crane", "Pier"]
    page = "".join(f"<p>{i}</p>{image(name)}" for i, name in enumerate(names)).encode()

    class Blank(Reader):
        def recognize(self, picture, neighbors):
            self.seen.append(picture)
            return {"text": "", "confidence": 0.0}

    reader = Blank()
    doc = doctwill.load_bytes("index.html", page, ocr=reader)
    assert len(reader.seen) == 1
    assert texts(doc) == ["0", "Harbour", "1", "Crane", "2", "Pier"]
    assert "Harbour" not in read("index.html", page)[0].content


def test_a_text_link_and_a_linked_external_picture_keep_their_urls():
    body = '<p><a href="/text" title="Maps">Plan</a> <a href="/large"><img src="/small" alt="A"></a></p>'
    doc, _, reader = read("index.html", body.encode())
    assert not reader.seen and '[Plan](/text "Maps")' in doc.content
    assert "[![A](/small)](/large)" in doc.content
