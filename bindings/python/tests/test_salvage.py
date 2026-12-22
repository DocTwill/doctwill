"""A syntax error must not turn the surviving lines into invented records."""

import hashlib

import doctwill
import pytest


def partial(doc, data, name):
    assert doc.metadata["filename"] == name and doc.metadata["sha256"] == hashlib.sha256(data).hexdigest()
    assert doc.metadata["incomplete"] and len(doc.warnings) == 1
    assert "line " in doc.warnings[0] and "column " in doc.warnings[0]


@pytest.mark.parametrize("fault", ['"cut', "?", '"raw\x00gap"', '"bad\\u12'])
def test_json_source_lines(tmp_path, fault):
    path = tmp_path / "relevé.json"
    text = '{\n "nom": "梅",\n "suite": ' + fault + '\n "prix": 125.00\n'
    data = text.encode()
    path.write_bytes(data)
    doc = doctwill.load(path)
    partial(doc, data, path.name)
    assert "line 3" in doc.warnings[0]
    assert doc.content == text and all(b["kind"] == "text" for b in doc.blocks)
    assert [b["source"]["first"] for b in doc.blocks] == [1, 2, 3, 4]
    (outcome,) = doctwill.ingest(path)
    assert outcome.status == "partial" and outcome.chunks
    assert all("partial document" in p["limitations"] and "data" not in p for p in outcome.chunks)


def test_long_string_keeps_original_digits_escapes_and_offsets():
    text = '{"value": "雪\\n' + "東京 42" * 30000
    data = text.encode()
    doc = doctwill.load_bytes("a.json", data)
    partial(doc, data, "a.json")
    assert doc.content == text and len(doc.blocks) > 1
    assert all(b["source"]["first"] == 1 for b in doc.blocks)
    assert "".join(data[b["start"] : b["end"]].decode() for b in doc.blocks) == text
    for option in ["max_input_bytes", "max_output_bytes", "max_blocks"]:
        with pytest.raises(doctwill.LimitError, match=option):
            doctwill.load_bytes("a.json", data, **{option: 1})


def test_json_lines_warn_once_without_changing_strict_mode():
    data = b'\n{"ok":1}\n{"lost":\n[]\n{"cut"\n'
    doc = doctwill.load_bytes("a.ndjson", data)
    partial(doc, data, "a.ndjson")
    assert "line 3" in doc.warnings[0] and doc.metadata["record_count"] == 2
    assert [b["kind"] for b in doc.blocks] == ["record", "text", "record", "text"]
    with pytest.raises(doctwill.DocumentError, match="line 3"):
        doctwill.load_bytes("a.ndjson", data, strict_jsonl=True)
    assert not doctwill.load_bytes("a.jsonl", b'{"ok":1}\n[]\n').warnings


def test_utf16_requires_evidence_of_a_json_value_after_decoding():
    text = '{"site":"東京",\n "note":"part'
    raw = text.encode("utf-16")
    doc = doctwill.load_bytes("a.json", raw)
    partial(doc, raw, "a.json")
    assert doc.content == text
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("a.json", b'\xfe\xff{"ok":1}')


def test_unfinished_csv_tail_does_not_consume_later_lines():
    prefix = 'stadt;wert\r\n"München\r\nSüd";2\r\n'
    tail = 'Oslo;"lost ""value\r\nLima;5\r\n'
    raw = (prefix + tail).encode()
    doc = doctwill.load_bytes("a.csv", raw, delimiter=";")
    partial(doc, raw, "a.csv")
    assert "line 4 column 6" in doc.warnings[0]
    assert doc.metadata["row_count"] == 2
    assert doc.content.endswith(tail.replace("\r\n", "\n"))
    assert [b["source"]["first"] for b in doc.blocks[2:]] == [4, 5]
    good = doctwill.load_bytes("a.csv", raw + b'"', delimiter=";")
    assert good.metadata["row_count"] == 3 and not good.warnings
    cut = doctwill.load_bytes("a.csv", raw, delimiter=";", max_cells=5)
    assert cut.warnings == ["Left out the rows from row 3 on: max_cells (5) is reached."]
    assert cut.metadata["row_count"] == 2 and "Oslo" not in cut.content


@pytest.mark.parametrize("ext", ["txt", "csv"])
def test_damaged_utf8_with_byte_order_mark(ext):
    name = f"file.{ext}"
    data = b"\xef\xbb\xbfitem,cost\npear,12\nmelon,\xff\xfe\napple,17"
    doc = doctwill.load_bytes(name, data)
    partial(doc, data, name)
    assert "pear" in doc.content and "apple" in doc.content and "��" in doc.content
    assert "2 invalid" in doc.warnings[0] and "line 3" in doc.warnings[0]
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes(name, data, encoding="utf-8")
