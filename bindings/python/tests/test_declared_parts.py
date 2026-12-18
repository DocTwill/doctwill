"""A package can mix byte orders and legacy XML encodings."""

import hashlib

import doctwill
import pytest
from test_package_xml import ROWS, SHEET, TITLE, parts, sample
from test_part_bounds import pack
from test_sheet_shapes import book


def declared(data, label, codec, text):
    prolog = f'<?xml version="1.0" encoding = "{label}" standalone="yes"?>'
    return (prolog + data.decode().replace(TITLE, text)).encode(codec)


@pytest.mark.parametrize("fmt", ["docx", "pptx", "xlsx", "xlsm", "ods", "odt", "odp"])
@pytest.mark.parametrize(
    ("label", "codec", "text"),
    [
        ("ISO-8859-1", "latin-1", "Maßstab, preço, île"),
        ("Shift_JIS", "shift_jis", "東京から大阪"),
        ("windows-1251", "cp1251", "Республика"),
        ("Big5", "big5", "海洋世界"),
    ],
)
def test_package_xml_declares_its_own_encoding(tmp_path, fmt, label, codec, text):
    source, part = sample(fmt)
    files = parts(source)
    files[part] = declared(files[part], label, codec, text)
    raw = pack(files)
    path = tmp_path / f"journey.{fmt}"
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert text in doc.content and "Not for display" not in doc.content
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    (item,) = doctwill.ingest(path)
    assert text in str(item.chunks) and "Not for display" not in str(item.chunks)


@pytest.mark.parametrize("fmt", ["docx", "xlsx", "pptx", "odt"])
@pytest.mark.parametrize("label", ["UTF-16", "unknown-label"])
def test_unusable_declaration_with_valid_utf8_preserves_the_text(fmt, label):
    raw, part = sample(fmt)
    files = parts(raw)
    files[part] = declared(files[part], label, "utf-8", TITLE)
    doc = doctwill.load_bytes(f"x.{fmt}", pack(files))
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert any("UTF-8" in w and part in w for w in doc.warnings)


def test_unknown_encoding_drops_only_the_bad_sheet(tmp_path):
    files = parts(book(rows=ROWS, more=[("Other", "")]))
    files[SHEET] = declared(files[SHEET], "x-unknown", "latin-1", "Renée")
    path = tmp_path / "data.xlsx"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    assert "Pump" in doc.content and "Ren" not in doc.content
    assert "Not for display" not in doc.content
    assert any(SHEET in w and "encoding" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and "Pump" in str(item.chunks)


def test_mark_wins_over_a_contradictory_label():
    raw, part = sample("xlsx")
    files = parts(raw)
    files[part] = declared(files[part], "windows-1252", "utf-16", TITLE)
    doc = doctwill.load_bytes("table.xlsx", pack(files))
    assert TITLE in doc.content and "Not for display" not in doc.content
    assert any(part in w and "UTF-16" in w for w in doc.warnings)


@pytest.mark.parametrize("fmt", ["docx", "pptx", "odt", "odp", "ods"])
def test_unreadable_body_warns_instead_of_inventing_characters(fmt):
    raw, part = sample(fmt)
    files = parts(raw)
    files[part] = declared(files[part], "x-unknown", "latin-1", "Renée")
    doc = doctwill.load_bytes(f"lost.{fmt}", pack(files))
    assert "Ren" not in doc.content and "Not for display" not in doc.content
    assert doc.metadata["incomplete"] and any("encoding" in w and part in w for w in doc.warnings)


@pytest.mark.parametrize("fmt", ["docx", "xlsx", "odt"])
def test_legacy_properties_are_metadata_only(fmt):
    data, _ = sample(fmt)
    files = parts(data)
    target = "meta.xml" if fmt == "odt" else "docProps/core.xml"
    xml = "<core><title>Résumé</title></core>".encode()
    files[target] = declared(xml, "ISO-8859-1", "latin-1", "")
    doc = doctwill.load_bytes(f"properties.{fmt}", pack(files))
    assert doc.metadata["properties"]["title"] == "Résumé"
    assert TITLE in doc.content and "Résumé" not in doc.content
