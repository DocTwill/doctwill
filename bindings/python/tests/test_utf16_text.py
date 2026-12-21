"""Sparse ASCII in BOM-less UTF-16 must still provide directional evidence."""

import doctwill
import pytest


@pytest.mark.parametrize("order", ["be", "le"])
def test_utf16_without_bom_has_strictly_paired_record_separators(tmp_path, order):
    lines = [
        "早上好春天的風景在山上一起散步很快樂",
        "Ամենուրեք ճանապարհները գրեթե դատարկ էին",
        "冬天的風景還是很美麗 旅行的路很長",
        "停車場旁邊有很多花和樹我們想再去一次",
    ]
    text = "\r\n".join(lines) + "\r\n"
    path = tmp_path / "notes.txt"
    path.write_bytes(text.encode("utf-16-" + order))
    doc = doctwill.load(path)
    assert all(s in doc.content for s in lines)
    assert doc.metadata["encoding"] == "utf-16" + order
    assert any("Inferred text encoding" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert lines[0] in str(item.chunks)


@pytest.mark.parametrize(
    "data", [b"First\0\nSecond\nThird\n", b"AB\0\nCD\0\rEF\nmore\xff", bytes(range(256)) * 4]
)
def test_an_isolated_separator_does_not_prove_utf16(data):
    assert not doctwill._native.guess_encoding(data).startswith("UTF-16")


@pytest.mark.parametrize(
    ("enc", "bom", "expected_enc"),
    [
        ("utf-32-le", b"\xff\xfe\x00\x00", "utf-32le"),
        ("utf-32-be", b"\x00\x00\xfe\xff", "utf-32be"),
    ],
)
def test_utf32_bom_decodes_text_csv_and_json_cleanly(tmp_path, enc, bom, expected_enc):
    txt = bom + "Hello 日本語 🚀\nSecond line".encode(enc)
    doc = doctwill.load_bytes("note.txt", txt)
    assert doc.content == "Hello 日本語 🚀\nSecond line"
    assert doc.metadata["encoding"] == expected_enc and not doc.warnings

    csv_path = tmp_path / "data.csv"
    csv_path.write_bytes(bom + "Item,Note\nValve,日本語\n".encode(enc))
    csv_doc = doctwill.load(csv_path)
    assert "| Valve | 日本語 |" in csv_doc.content and csv_doc.metadata["encoding"] == expected_enc
    (ing,) = doctwill.ingest(csv_path)
    assert "日本語" in str(ing.chunks)

    js = bom + '{"title": "Meridian €50 🚀"}'.encode(enc)
    js_doc = doctwill.load_bytes("record.json", js)
    assert "Meridian €50 🚀" in js_doc.content and js_doc.metadata["encoding"] == expected_enc
