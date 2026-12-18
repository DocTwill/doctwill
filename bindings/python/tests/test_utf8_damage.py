"""Changing one byte must not reinterpret a whole multilingual document."""

import doctwill
import pytest


@pytest.mark.parametrize(
    ("ext", "template"),
    [
        ("csv", "Name,Size\n{},12\nEnd,42"),
        ("tsv", "Name\tSize\n{}\t12\nEnd\t42"),
        ("md", "# Sizes\n\n{}"),
        ("txt", "{}"),
        ("html", "<html><body><p>{}</p></body></html>"),
        ("xml", "<sizes><size>{}</size></sizes>"),
        ("json", '{{"description":"{}"}}'),
        ("jsonl", '{{"description":"{}"}}\n'),
    ],
)
def test_isolated_invalid_byte_preserves_other_languages(tmp_path, ext, template):
    words = "Bâle Αθήνα 雪だるま • Кириллица Écosse ? Łódź"
    data = template.format(words).encode().replace(b"?", b"\xff")
    path = tmp_path / f"inventory.{ext}"
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert "雪だるま" in doc.content and "Łódź" in doc.content and "�" in doc.content
    assert doc.metadata["encoding"] == "utf-8"
    assert doc.metadata["incomplete"]
    assert any("UTF-8" in w and "1 invalid byte" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    assert "雪だるま" in str(item.chunks) and "Łódź" in str(item.chunks)


@pytest.mark.parametrize("damage", [b"\xe2\x82", b"\x80\xff", b"\xf0\x9f"])
def test_count_bytes_not_replacement_characters(damage):
    words = "საქართველო Ελλάδα Санкт-Петербург "
    doc = doctwill.load_bytes("c.txt", words.encode() + damage)
    assert words in doc.content
    assert any("2 invalid bytes" in w for w in doc.warnings)


def test_legacy_text_and_valid_replacement_character_survive():
    doc = doctwill.load_bytes("c.txt", b"caf\xe9")
    assert doc.content == "café" and not doc.metadata.get("incomplete")
    assert "UTF-8" not in str(doc.warnings)
    doc = doctwill.load_bytes("c.txt", "雪だるま �".encode())
    assert doc.content == "雪だるま �" and not doc.warnings
    # One coincidentally valid UTF-8 sequence is weak evidence.
    mixed = doctwill.load_bytes("c.txt", b"caf\xe9 and \xc3\xa8")
    assert mixed.metadata["encoding"] != "utf-8"
    assert "�" not in mixed.content


def test_explicit_encoding_still_decides():
    data = "Kraków 東京 紅茶茶園 Copenhagen — São Paulo".encode() + b"\xfe"
    doc = doctwill.load_bytes("cities.txt", data, encoding="windows-1252")
    assert doc.metadata["encoding"] == "windows-1252"
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("cities.txt", data, encoding="utf-8")
