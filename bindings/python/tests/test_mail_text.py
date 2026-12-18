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
