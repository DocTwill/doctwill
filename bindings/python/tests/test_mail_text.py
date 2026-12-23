"""Attachment content keeps its own name in the searchable reading."""

from email.message import EmailMessage

import doctwill


def test_attachment_hits_carry_the_file_name(tmp_path):
    message = EmailMessage()
    message["Subject"] = "Shipping"
    message.set_content("Please check the enclosed lists.")
    message.add_attachment("Manganese samples\n" * 170 + "Last parcel 811", filename="weights.txt")
    message.add_attachment(
        "<h1>Inventory</h1><p>Warehouse 723</p><script>secret()</script>",
        filename="stock.html",
        subtype="html",
    )
    path = tmp_path / "notice.eml"
    path.write_bytes(message.as_bytes())
    doc = doctwill.load(path)
    assert "secret" not in doc.content
    assert doc.metadata["attachments"] == ["weights.txt", "stock.html"]
    (item,) = doctwill.ingest(path, chunk_size=400)
    packets = [packet for _, packet in item.records()]
    for marker, name in [("Last parcel", "weights.txt"), ("Warehouse 723", "stock.html")]:
        hits = [p for p in packets if marker in p["text"]]
        assert hits and all(name in p["text"] for p in hits)
        units = [u for packet in hits for u in packet.units if marker in u["text"]]
        assert units and all(name in u["text"] for u in units)


def test_a_mail_that_begins_with_lines_of_blanks(tmp_path):
    """One mail service exports its mails so. The first line was taken for the end of the head, and the whole message
    came out as it stands in the file."""
    message = (
        "Delivered-To: bo@example.org\r\nReceived: from mail.example.org\r\n by mx.example.org\r\n"
        "From: Ann <ann@example.org>\r\nTo: bo@example.org\r\nSubject: Prices\r\nMIME-Version: 1.0\r\n"
        "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n"
        "The lamps cost 12=E2=82=AC.\r\n"
    )
    plain = doctwill.load_bytes("a.eml", message.encode())
    assert "The lamps cost 12€." in plain.content
    for front in ("   \r\n", "\r\n", " \t \n\n"):
        doc = doctwill.load_bytes("a.eml", (front + message).encode())
        assert (doc.content, doc.metadata["subject"]) == (plain.content, "Prices"), front
    # No head follows these: they are the text of a message without one.
    for text in (
        "Dear Bo: the lamps are here.\nNote: call me.\n",
        "Subject: a word of the text\nand no field\n",
    ):
        content = doctwill.load_bytes("a.eml", ("\n" + text).encode()).content
        assert content.split() == text.split()
