"""MHTML picture locations are local MIME references. No file or URL is fetched."""

import doctwill
import pytest
from test_mail_pictures import message, multi, picture
from test_ocr_objects import MIMEText, read


def archive(location, html, *, base=None, container=None, cid=None, css=None):
    page = MIMEText(f"<html><body><p>Plan</p>{html}</body></html>", "html")
    if base:
        page["Content-Location"] = base
    part = picture(cid or "unused")
    if not cid:
        del part["Content-ID"]
    del part["Content-Disposition"]
    part["Content-Location"] = location
    body = multi("related", page, part)
    if container:
        body["Content-Location"] = container
    if css:
        body.attach(MIMEText(css, "css"))
    return message(body)


@pytest.mark.parametrize(
    "location,src",
    [
        ("https://example.org/a/pic.png", "https://example.org/a/pic.png"),
        ("https://example.org/a/pic.png", "pic.png"),
        ("https://example.org/b/pic.png", "../b/pic.png"),
        ("https://example.org/a/pic.png", "/a/pic.png"),
        ("https://example.org/a/pic.png", "../../../a/pic.png"),
        ("https://example.org/a/pic.png", "pic.png#detail"),
        ("https://example.org/a/pic.png?v=2", "//example.org/a/pic.png?v=2#detail"),
        ("cid:frame-1@mhtml.blink", "cid:frame-1@mhtml.blink"),
        ("pic.png", "pic.png"),
    ],
)
@pytest.mark.parametrize("owner", ["base", "container"])
def test_a_hidden_location_is_not_an_attachment(location, src, owner):
    options = {owner: "https://example.org/a/index.html"}
    image = f'<img src="{src}">'
    data = archive(location, f"<p hidden>{image}</p>", **options)
    doc, _, reader = read("page.mhtml", data)
    assert not reader.seen and not doc.readings
    for result in (doc, doctwill.load_bytes("page.mht", data)):
        assert result.metadata["hidden_content"] == {"pictures": 1}
        assert result.warnings == ["Left out 1 hidden part of the page that nothing on it shows."]
        assert "Attachments" not in result.content
    _, _, reader = read("page.mhtml", archive(location, f"<p hidden>{image}</p>{image}", **options))
    assert len(reader.seen) == 1


def test_a_saved_file_address_is_resolved_without_opening_it():
    data = archive(
        "file:///C:/saved/page_files/pic.png",
        '<div style="display:none"><img src="page_files/pic.png"></div>',
        base="file:///C:/saved/page.htm",
    )
    doc, _, reader = read("page.mht", data)
    assert not reader.seen and doc.metadata["hidden_content"] == {"pictures": 1}


@pytest.mark.parametrize(
    "extra",
    [
        {"cid": "sign"},
        {"css": "div {background:url(https://example.org/img.png)}"},
    ],
)
def test_a_second_visible_address_keeps_the_picture(extra):
    html = '<img hidden src="https://example.org/img.png">'
    if "cid" in extra:
        html += '<img src="cid:sign">'
    _, _, reader = read("page.mhtml", archive("https://example.org/img.png", html, **extra))
    assert len(reader.seen) == 1


def test_an_unresolved_relative_address_hides_nothing():
    data = archive("https://example.org/pic.png", '<img hidden src="pic.png">')
    doc, _, reader = read("page.mhtml", data)
    assert len(reader.seen) == 1 and "Attachments" in doc.content


def test_a_long_base_allows_only_direct_matches():
    location = "https://example.org/images/pic.png"
    base = "https://example.org/" + "a/" * 1100 + "index.html"
    links = '<a href="other">x</a>' * 2000
    for src, calls in [(location, 0), ("/images/pic.png", 1)]:
        data = archive(location, links + f'<img hidden src="{src}">', base=base)
        _, _, reader = read("page.mhtml", data)
        assert len(reader.seen) == calls
