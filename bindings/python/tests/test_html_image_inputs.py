"""Image submit buttons may carry the only readable label in a form."""

from base64 import b64encode

import doctwill
import pytest
from test_ocr_objects import read, scan, texts


def button(attrs="", src=None):
    if src is None:
        src = "data:image/png;base64," + b64encode(scan("Order now")).decode()
    return f'<input type="ImAgE" alt="Order" {attrs} src="{src}">'


def page(body):
    return f"<html><body><p>Cart</p>{body}<p>Receipt</p></body></html>".encode()


def test_inline_image_submit_is_read_in_place_only_on_request():
    data = page(f"<form>{button('value=private')}</form>")
    plain = doctwill.load_bytes("shop.html", data)
    assert not plain.readings and not plain.images and "private" not in plain.content
    doc, _, reader = read("shop.html", data)
    assert len(reader.seen) == 1
    assert texts(doc) == ["Cart", "PICTURE 1", "Receipt"]
    assert len(doc.readings) == 1
    extracted = doctwill.load_bytes("shop.html", data, extract_images=True)
    assert len(extracted.images) == 1 and "img-" in extracted.content
    assert "base64" not in extracted.content and "private" not in extracted.content


def test_submit_image_in_a_grid_keeps_its_label_and_location():
    data = page(
        "<table><tr><th>Item</th><th>Action</th><th>Price</th></tr>"
        f"<tr><td>Cable</td><td>{button()}</td><td>42</td></tr>"
        "<tr><td>Clip</td><td>Wait</td><td>12</td></tr></table>"
    )
    doc, _, reader = read("shop.html", data)
    assert len(reader.seen) == 1 and len(doc.tables) == 1
    assert "| Cable | Order | 42 |" in doc.content
    assert doc.content.index("Wait") < doc.content.index("PICTURE 1") < doc.content.index("Receipt")
    extracted = doctwill.load_bytes("shop.html", data, extract_images=True)
    row = next(line for line in extracted.content.splitlines() if "Cable" in line)
    assert row.index("Cable") < row.index("img-") < row.index("42")


@pytest.mark.parametrize("style", ["hidden", 'style="display:none"', 'style="visibility:hidden"'])
def test_invisible_image_control_never_reaches_the_reader(style):
    data = page(f"<div {style}>{button()}</div>")
    doc, _, reader = read("shop.html", data)
    assert not reader.seen and not doc.readings and "Order" not in doc.content
    assert not doctwill.load_bytes("shop.html", data, extract_images=True).images
    assert doc.metadata["hidden_content"] == {"pictures": 1}


def test_image_control_never_downloads_external_content():
    doc, _, reader = read("shop.html", page(button(src="https://example.invalid/submit.png")))
    assert not reader.seen and doc.metadata["ocr"]["linked"] == 1
    assert any("never downloaded" in w for w in doc.warnings)


@pytest.mark.parametrize("kind", ["hidden", "password", "submit", "text", "checkbox", ""])
def test_other_controls_with_a_source_attribute_are_not_pictures(kind):
    data = page(button("value=private").replace("ImAgE", kind))
    doc, _, reader = read("shop.html", data)
    assert not reader.seen and not doc.readings
    assert ("private" in doc.content) == (kind in ("text", ""))
    assert not doctwill.load_bytes("shop.html", data, extract_images=True).images


def test_a_broken_image_control_keeps_its_alternative_and_warning():
    doc, _, reader = read("shop.html", page(button(src="data:image/png;base64,!??")))
    assert not reader.seen and doc.content.count("Order") == 1
    assert any("Base64" in warning for warning in doc.warnings)


def test_a_hidden_cid_image_control_counts_the_hidden_mime_part_once():
    from email.mime.text import MIMEText

    from test_mail_pictures import message, multi, picture

    body = MIMEText('<p>Shop</p><input type="image" src="cid:sign" hidden>', "html")
    doc, _, reader = read("shop.eml", message(multi("related", body, picture())))
    assert not reader.seen and not doc.readings
    assert doc.metadata["hidden_content"] == {"pictures": 1}
