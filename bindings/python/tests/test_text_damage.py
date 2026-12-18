"""Text damage must not turn sectors into letters or join words across gaps."""

import doctwill
import pytest


@pytest.mark.parametrize("suffix", ["txt", "md", "csv", "tsv", "html"])
def test_nul_runs_are_marked_after_decoding(tmp_path, suffix):
    path = tmp_path / f"sample.{suffix}"
    path.write_bytes(b"title,value\nvalve," + b"North" + bytes(1024) + b"South\nend,36")
    doc = doctwill.load(path)
    assert "North" in doc.content and "South" in doc.content and "36" in doc.content
    assert "NorthSouth" not in doc.content and "\0" not in doc.content
    assert doc.metadata["incomplete"] and any("NUL" in w for w in doc.warnings)
    (outcome,) = doctwill.ingest(path)
    assert outcome.status == "partial"
    path.write_bytes(bytes(4000))
    doc = doctwill.load(path)
    assert not doc.content and doc.warnings
    (outcome,) = doctwill.ingest(path)
    assert outcome.status == "empty" and not outcome.chunks


def test_utf16_zeros_are_part_of_the_characters():
    for encoding in ("utf-16", "utf-16-be", "utf-16-le"):
        data = "Label,quantity\nZürich,31\n".encode(encoding)
        doc = doctwill.load_bytes("cost.csv", data)
        assert "Zürich" in doc.content and "31" in doc.content
        assert not doc.metadata.get("incomplete")
    doc = doctwill.load_bytes("price.txt", "臺灣，東京".encode("utf-16"))
    assert doc.content == "臺灣，東京" and not doc.warnings


def test_bad_mark_does_not_silently_change_a_table_into_one_cell():
    # Both interpretations are legal Unicode. Report ambiguity rather
    # than overriding the byte order mark.
    data = b"\xfe\xff" + b"key,value\nA,12\nB,38\n"
    doc = doctwill.load_bytes("cost.csv", data)
    assert doc.metadata["encoding"] == "utf-16be"
    assert any("byte order mark" in w for w in doc.warnings)
    assert not doctwill.load_bytes("note.txt", "simple notes".encode("utf-16")).warnings


def test_binary_data_is_not_a_legacy_encoding():
    with pytest.raises(doctwill.DocumentError, match="binary"):
        doctwill.load_bytes("note.txt", bytes(range(256)) * 8)
    legacy = "Käse und Öl, Preis 18\n".encode("cp1252") * 50
    assert "Käse und Öl" in doctwill.load_bytes("note.txt", legacy).content
    assert "Note" in doctwill.load_bytes("note.txt", b"Note \x01with one stray control").content


@pytest.mark.parametrize("lines", [64, 128])
def test_one_broken_sector_cannot_hide_intact_text(lines):
    body = b"Stock range 340 to 870\n" * lines
    doc = doctwill.load_bytes("notes.txt", body + bytes(range(256)) * 2 + body)
    assert doc.content.count("Stock range") == lines * 2 and doc.warnings
