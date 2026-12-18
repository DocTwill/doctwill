"""Text selection in multipart/alternative must not discard related pictures."""

from email.mime.application import MIMEApplication
from email.mime.image import MIMEImage
from email.mime.message import MIMEMessage
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText

import doctwill
import pytest
from test_ocr_objects import read, scan, texts


def multi(kind, *parts):
    message = MIMEMultipart(kind)
    for part in parts:
        message.attach(part)
    return message


def picture(cid="sign", *, data=None, disposition="inline", filename="label.png", generic=False):
    data = scan("Loading bay") if data is None else data
    part = MIMEApplication(data) if generic else MIMEImage(data, "png")
    part.add_header("Content-ID", f"<{cid}>")
    part.add_header("Content-Disposition", disposition, filename=filename)
    return part


def mail(*parts, structure="related", html='<img src="cid:sign">'):
    plain = MIMEText("Please read the sign.\nLast line.")
    rich = MIMEText(f"<p>Only in HTML</p>{html}", "html")
    if structure == "outlook":
        return multi("related", multi("alternative", plain, rich), *parts)
    return multi("alternative", plain, multi(structure, rich, *parts))


def message(body):
    body["Subject"] = "Notice"
    body["From"] = "office@example.org"
    return body.as_bytes()


@pytest.mark.parametrize("structure", ["related", "mixed"])
def test_a_picture_inside_an_alternative_keeps_its_own_place(structure):
    def make(kind):
        body = mail(picture(), structure=kind)
        other = picture("map", data=scan("Other"), disposition="attachment", filename="map.png")
        return message(multi("mixed", body, other, MIMEText("After")))

    outlook = make("outlook")
    data = make(structure)
    for options in ({}, {"max_entries": 1}, {"max_media_bytes": 10}, {"max_pixels": 4}):
        doc, details, reader = read("note.eml", data, **options)
        expected, ref, sent = read("note.eml", outlook, **options)
        assert reader.seen == sent.seen
        assert doc.content == expected.content and doc.warnings == expected.warnings
        assert details["readings"] == ref["readings"]
        assert doc.metadata["attachments"] == ["map.png"]
        assert "Only in HTML" not in doc.content
        if not options:
            assert texts(doc)[2:6] == ["Please read the sign.\nLast line.", "PICTURE 1", "PICTURE 2", "After"]
            assert [r["source"]["element"] for r in doc.readings] == [6, 7]
    off = doctwill.load_bytes("note.eml", data)
    reference = doctwill.load_bytes("note.eml", outlook)
    assert off.content == reference.content
    assert off.warnings == reference.warnings
    assert off.metadata["attachments"] == ["map.png"]


def test_only_visible_inline_images_in_the_other_alternative_are_read():
    html = (
        '<p hidden><img src="cid:secret"></p>'
        '<img style="display:none" src="cid:label">'
        '<img src="CID:sign%40example.org">'
    )
    parts = [picture("secret", data=scan("Hidden")), picture("label"), picture("sign@example.org")]
    data = message(mail(*parts, html=html))
    doc, _, reader = read("notice.eml", data)
    assert len(reader.seen) == len(doc.readings) == 1
    assert doc.readings[0]["source"]["element"] == 7
    assert "Attachments" not in doc.content
    assert "Only in HTML" not in doc.content
    plain = doctwill.load_bytes("notice.eml", data)
    assert plain.metadata["hidden_content"] == {"pictures": 2}
    assert plain.warnings == doc.warnings == ["Left out 2 hidden parts of the page that nothing on it shows."]


@pytest.mark.parametrize("structure", ["outlook", "related", "html", "mixed"])
@pytest.mark.parametrize("hide", ["hidden", 'style="display:none"', 'style="visibility:hidden"'])
def test_a_picture_only_hidden_html_uses_never_leaves_the_message(structure, hide):
    def make(also_shown):
        html = f'<p>Intro</p><div {hide}><img src="cid:sign"></div>'
        if also_shown:
            html += '<img src="cid:sign">'
        if structure in ("outlook", "related"):
            return message(mail(picture(), structure=structure, html=html))
        return message(
            multi("related" if structure == "html" else "mixed", MIMEText(html, "html"), picture())
        )

    data = make(False)
    doc, _, reader = read("note.eml", data)
    assert not reader.seen and not doc.readings
    for result in (doc, doctwill.load_bytes("note.eml", data)):
        assert result.metadata["hidden_content"] == {"pictures": 1}
        assert result.warnings == ["Left out 1 hidden part of the page that nothing on it shows."]
        assert "label.png" not in result.content
    doc, _, reader = read("note.eml", make(True))
    assert len(reader.seen) == len(doc.readings) == 1


def test_no_second_read_of_the_same_picture_or_unselected_words():
    chosen = multi("related", MIMEText("Chosen"), picture())
    other = multi("related", MIMEText('<img src="cid:sign">Other', "html"), picture())
    data = message(multi("alternative", other, chosen))
    doc, _, reader = read("notice.eml", data, max_entries=1)
    assert len(reader.seen) == len(doc.readings) == 1
    assert "Chosen" in doc.content and "Other" not in doc.content
    assert not doc.warnings


@pytest.mark.parametrize(
    "element",
    [
        '<table><tr><td background="cid:sign">Sign</td></tr></table>',
        '<div style="background-image:url(cid:sign)">Sign</div>',
        '<a href="cid:sign">Sign</a>',
        '<input type="image" src="cid:sign">',
        '<img srcset="cid:sign 2x, cid:other 3x">',
        '<object data="cid:sign"></object>',
        '<video poster="cid:sign"></video>',
        '<svg><image href="cid:sign"></image></svg>',
        "<p>[cid:sign]</p>",
    ],
)
def test_any_visible_reference_keeps_the_part_and_hidden_ones_alone_do_not(element):
    for html, shown in [(element, True), (f'<div style="display:none">{element}</div>', False)]:
        data = message(mail(picture(), html=html))
        doc, _, reader = read("note.eml", data)
        assert len(reader.seen) == int(shown)
        assert bool(doc.warnings) != shown


@pytest.mark.parametrize(
    "html",
    [
        '<body background="cid:sign"></body>',
        '<style>.banner {background:url("cid:sign")}</style>',
        '<!--<img src="cid:sign">-->',
        '<template><img src="cid:sign"></template>',
        '<img hidden src="cid:sign"><p>[cid:sign]</p>',
        '<img hidden src="cid:sign"><a href="cid:sign">Sign</a>',
    ],
)
def test_only_proven_hidden_references_withhold_a_picture(html):
    doc, _, reader = read("note.eml", message(mail(picture(), html=html)))
    assert len(reader.seen) == 1 and "hidden_content" not in doc.metadata


def test_an_explicit_picture_attachment_remains_in_the_list():
    data = message(mail(picture(disposition="attachment"), html='<img hidden src="cid:sign">'))
    doc, _, reader = read("note.eml", data)
    assert len(reader.seen) == 1 and doc.metadata["attachments"] == ["label.png"]


def test_a_named_text_attachment_is_read_beside_a_picture_in_the_alternative():
    note = MIMEText("Read this note")
    note.add_header("Content-Disposition", "attachment", filename="note.txt")
    data = message(mail(note, picture(generic=True, disposition="attachment", filename="chart.bin")))
    doc, _, reader = read("notice.eml", data)
    assert len(reader.seen) == 1 and doc.metadata["attachments"] == ["note.txt", "chart.bin"]
    plain = doctwill.load_bytes("notice.eml", data)
    assert plain.metadata["attachments"] == ["note.txt", "chart.bin"]
    assert plain.warnings == ["1 attachment named but not read."]
    for result in (doc, plain):
        assert result.content.count("Read this note") == 1 and "Only in HTML" not in result.content


def file(name):
    part = MIMEApplication(b"%PDF-1.7", "pdf")
    part.add_header("Content-Disposition", "attachment", filename=name)
    return part


def test_apple_mail_keeps_attachments_between_fragments_and_a_digest():
    forwarded = MIMEText("Text of attached message")
    forwarded["Subject"] = "Original note"
    attachments = multi("digest", MIMEMessage(forwarded))
    html = MIMEText("<p>Other words</p>", "html")
    data = message(mail(file("terms.pdf"), html, attachments, html, structure="mixed"))
    seen, _, _ = read("note.eml", data)
    for doc in (seen, doctwill.load_bytes("note.eml", data)):
        assert doc.metadata["attachments"] == ["terms.pdf"]
        assert doc.content.count("Text of attached message") == doc.content.count("Original note") == 1
        assert doc.content.count("Please read the sign.") == 1
        assert "Other words" not in doc.content and "Only in HTML" not in doc.content
        assert doc.warnings == ["1 attachment named but not read."]


def test_copies_in_two_alternatives_do_not_use_two_attachment_places():
    first = multi("mixed", MIMEText("A"), file("invoice.pdf"), picture(data=scan("First")))
    last = multi("mixed", MIMEText("B"), file("invoice.pdf"), picture(data=scan("Last")))
    data = message(multi("alternative", first, last))
    doc, _, reader = read("note.eml", data)
    assert len(reader.seen) == 2
    for result in (doc, doctwill.load_bytes("note.eml", data)):
        assert result.content.count("invoice.pdf") == 1
        assert result.metadata["attachments"] == ["invoice.pdf", "label.png", "label.png"]
        assert result.metadata["attachment_count"] == 3


def test_calendar_amp_and_other_html_are_versions_without_attachments():
    data = message(
        multi(
            "alternative",
            MIMEText("Plan"),
            MIMEText("<p>Other version</p>", "html"),
            MIMEText("Calendar", "calendar"),
            MIMEText("AMP", "x-amp-html"),
            MIMEText("<p>Last version</p>", "html"),
        )
    )
    doc, _, reader = read("note.eml", data)
    assert not reader.seen
    for result in (doc, doctwill.load_bytes("note.eml", data)):
        assert texts(result)[-1] == "Plan"
        assert "Attachments" not in result.content and not result.warnings
