"""Only a video's poster supplies a picture to the HTML reader."""

from base64 import b64encode

import doctwill
import pytest
from test_ocr_objects import Reader, read, scan


def uri(label):
    return "data:image/png;base64," + b64encode(scan(label)).decode()


def page(body):
    return f"<html><body><p>Before</p>{body}<p>After</p></body></html>".encode()


def test_embedded_poster_only_with_requested_reading_or_extraction(tmp_path):
    poster, film = uri("Route plan"), uri("Wrong source")
    body = f'<video poster="{poster}" src="{film}"><source src="{film}">Transcript</video>'
    data = page(body)
    plain = doctwill.load_bytes("show.html", data)
    assert not plain.readings and not plain.images and "base64" not in plain.content
    doc, _, reader = read("show.html", data)
    expected = read("ref.html", page(f'<img src="{poster}">'))[2]
    assert len(reader.seen) == 1 and reader.seen == expected.seen
    assert doc.content.index("Before") < doc.content.index("PICTURE 1") < doc.content.index("After")
    assert doc.content.count("Transcript") == plain.content.count("Transcript") == 1
    assert doc.metadata["ocr"]["linked"] == 0
    extracted = doctwill.load_bytes("show.html", data, extract_images=True)
    assert len(extracted.images) == 1 and "img-" in extracted.content
    assert "base64" not in extracted.content and "Transcript" in extracted.content
    path = tmp_path / "show.html"
    path.write_bytes(data)
    (item,) = doctwill.ingest(path, ocr=Reader())
    assert any("PICTURE 1" in packet["text"] for packet in item.chunks)


def test_a_poster_in_a_table_keeps_its_place():
    data = page(
        "<table><tr><th>Stop</th><th>Preview</th><th>Route</th></tr>"
        f'<tr><td>North</td><td><video poster="{uri("Map")}"></video></td><td>Blue</td></tr>'
        "<tr><td>East</td><td>None</td><td>Orange</td></tr></table>"
    )
    doc, _, reader = read("stops.html", data)
    assert len(reader.seen) == 1 and len(doc.tables) == 1
    assert doc.content.index("Orange") < doc.content.index("PICTURE 1") < doc.content.index("After")
    extracted = doctwill.load_bytes("stops.html", data, extract_images=True)
    line = next(line for line in extracted.content.splitlines() if "North" in line)
    assert line.index("North") < line.index("img-") < line.index("Blue")


@pytest.mark.parametrize("style", ["hidden", 'style="display:none"', 'style="visibility:hidden"'])
def test_hidden_poster_is_counted_but_never_read(style):
    data = page(f'<div {style}><video poster="{uri("Closed")}"></video></div>')
    doc, _, reader = read("closed.html", data)
    assert not reader.seen and not doc.readings
    assert not doctwill.load_bytes("closed.html", data, extract_images=True).images
    assert doc.metadata["hidden_content"] == {"pictures": 1}


@pytest.mark.parametrize("poster", ["", 'poster=""', 'poster="https://example.invalid/map.png"'])
def test_video_sources_are_never_pictures_and_external_posters_are_never_fetched(poster):
    film = uri("Wrong source")
    data = page(f'<video {poster} src="{film}" data-src="{film}"><source src="{film}"></video>')
    doc, _, reader = read("show.html", data)
    assert not reader.seen and not doc.readings
    assert doc.metadata["ocr"]["linked"] == int("https" in poster)
    assert not doctwill.load_bytes("show.html", data, extract_images=True).images


def test_broken_poster_keeps_its_warning_and_visible_fallback():
    data = page('<video poster="data:image/png;base64,??!" src="clip.mp4">Read the transcript</video>')
    doc, _, reader = read("show.html", data)
    assert not reader.seen and "Read the transcript" in doc.content
    assert any("Base64" in warning for warning in doc.warnings)


def test_hidden_cid_poster_counts_the_mime_part_once():
    from email.mime.text import MIMEText

    from test_mail_pictures import message, multi, picture

    body = MIMEText('<p>Schedule</p><video poster="cid:sign" hidden></video>', "html")
    doc, _, reader = read("show.eml", message(multi("related", body, picture())))
    assert not reader.seen and not doc.readings
    assert doc.metadata["hidden_content"] == {"pictures": 1}


def test_visible_poster_can_override_inherited_visibility_and_keeps_its_link():
    body = (
        '<div style="visibility:hidden"><a href="/program" style="visibility:visible">'
        f'<video poster="{uri("Poster")}" src="ignored.mp4">See dates</video></a></div>'
    )
    doc, _, reader = read("program.html", page(body))
    assert len(reader.seen) == 1
    assert "[See dates](/program)" in doc.content and "ignored.mp4" not in doc.content
    assert doc.content.index("See dates") < doc.content.index("PICTURE 1") < doc.content.index("After")


def test_hidden_poster_in_a_table_is_not_extracted_or_read():
    data = page(
        "<table><tr><th>Title</th><th>Frame</th></tr>"
        f'<tr><td>Winter</td><td><video hidden poster="{uri("Winter")}"></video></td></tr>'
        "<tr><td>Spring</td><td>Pending</td></tr></table>"
    )
    doc, _, reader = read("program.html", data)
    assert not reader.seen and not doc.readings
    assert not doctwill.load_bytes("program.html", data, extract_images=True).images
