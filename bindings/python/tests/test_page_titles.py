"""What a web page says about itself, and the title that its passages carry."""

import doctwill
import pytest

BODY = "".join(
    f"<p>The shaft of a pump needs oil {i} times, and its seals last for a year.</p>" for i in range(200)
)


def page(head, body=BODY):
    return f"<!DOCTYPE html><html><head>{head}</head><body>{body}</body></html>"


def properties(head):
    return doctwill.load_bytes("page.html", page(head).encode()).metadata.get("properties")


def test_the_head_of_a_page_gives_its_properties():
    doc = doctwill.load_bytes(
        "page.html",
        page(
            "<title>Care of Pumps &amp; Seals</title>"
            '<meta charset="utf-8"><meta name="viewport" content="width=device-width">'
            '<meta property="og:description" content="Shared text">'
            '<meta name="Description" content="How to oil a shaft">'
            '<meta name="author" content="A. Lin"><meta name="keywords" content="pump, seal">'
            '<meta property="article:published_time" content="2026-05-04T08:00:00Z">'
            '<meta property="article:modified_time" content="2026-06-01">'
        ).encode(),
    )
    assert doc.metadata["title"] == "Care of Pumps & Seals"
    assert doc.metadata["properties"] == {
        "title": "Care of Pumps & Seals",
        "description": "How to oil a shaft",
        "author": "A. Lin",
        "keywords": "pump, seal",
        "created": "2026-05-04T08:00:00Z",
        "modified": "2026-06-01",
    }
    # They are no content.
    assert "How to oil" not in doc.content and "A. Lin" not in doc.content


def test_empty_values_and_other_names_say_nothing():
    assert (
        properties('<title> </title><meta name="author" content=" "><meta name="robots" content="all">')
        is None
    )
    assert properties(
        '<meta name="description" content=""><meta property="og:description" content="Pumps">'
    ) == {"description": "Pumps"}


def names(tmp_path, head, body):
    path = tmp_path / "page.html"
    path.write_text(page(head, body), encoding="utf-8")
    (item,) = doctwill.ingest([path], chunk_size=512)
    texts = [text for text, _ in item.records()]
    assert len(texts) > 3
    return {text.split("\n")[0] for text in texts[1:-1]}


@pytest.mark.parametrize("menu", ["<h2>Main menu</h2><ul><li>Home<li>Contact</ul>", "<h2>Menu</h2>", ""])
def test_passages_carry_the_title_of_the_page(tmp_path, menu):
    head = "<title>Care of the Pump Shaft - ACME</title>"
    assert names(tmp_path, head, f"{menu}<h1>Care of the Pump Shaft</h1>{BODY}") == {
        "Care of the Pump Shaft - ACME"
    }


def test_a_title_that_the_text_does_not_bear_out_is_not_used(tmp_path):
    head = "<title>Untitled Document</title>"
    assert names(tmp_path, head, f"<h1>Pump Shaft Care</h1>{BODY}") == {"Pump Shaft Care"}


def test_the_subject_names_a_mail():
    mail = (
        "Subject: Oil for the pump\r\nFrom: a@example.com\r\nMIME-Version: 1.0\r\n"
        "Content-Type: text/html; charset=utf-8\r\n\r\n" + page("<title>Newsletter template</title>")
    )
    doc = doctwill.load_bytes("pump.eml", mail.encode())
    assert "Newsletter" not in str(doc.metadata) and doc.content.startswith("# Oil for the pump")
