"""Search chunks from an immutable, explicitly retained input."""

import io
import json
import zipfile
from concurrent.futures import ThreadPoolExecutor

import doctwill
import pytest
from test_macro_passages import macro_book, project
from test_sheet_shapes import TABLE


def stock():
    rows = TABLE.replace('<c r="B2"><v>7</v>', '<c r="B2"><f>5+2</f><v>7</v>')
    content = macro_book(
        project('Sub Update()\r\nWorksheets("Plan").Range("B2").Value = 12\r\nEnd Sub'), rows=rows
    )
    out = io.BytesIO(content)
    with zipfile.ZipFile(out, "a") as archive:
        archive.comment = b"Private marker in a zip comment"
    return out.getvalue()


@pytest.mark.parametrize("source", ["path", "bytes", "loader", "loader_bytes"])
@pytest.mark.parametrize("size,layers", [(4096, None), (100, ["scope", "content"])])
def test_search_chunks_keep_the_original_input(tmp_path, source, size, layers):
    path = tmp_path / "parts.xlsm"
    data = stock()
    path.write_bytes(data)
    expected = doctwill.convert(path, to="chunks", size=size, layers=layers)
    (indexed,) = doctwill.ingest(path, chunk_size=size)
    plain = doctwill.load(path)
    reader = doctwill.Loader() if source.startswith("loader") else doctwill
    doc = (
        reader.load_bytes(path.name, data, retain_input=True)
        if source.endswith("bytes")
        else reader.load(path, retain_input=True)
    )
    assert doc.to_dict() == plain.to_dict()
    assert doc.chunks() == plain.chunks() and doc.passages() == plain.passages()
    assert "Private marker" not in repr(doc) + json.dumps(doc.to_dict()) + json.dumps(doc.to_agent())
    path.write_bytes(b"Changed after loading")
    actual = doc.search_chunks(size=size, layers=layers)
    assert actual == expected
    assert [p["text"] for p in actual] == [p["text"] for p in indexed.chunks]
    assert {"procedure", "workbook"} <= {p["packet"]["kind"] for p in actual}
    assert any("5+2" in p["text"].replace(" ", "") for p in actual)
    assert all("Private marker" not in str(p) for p in actual)
    path.unlink()
    actual[0]["text"] = "modified"
    assert doc.search_chunks(size=size, layers=layers) == expected
    assert doc.to_dict() == plain.to_dict()


@pytest.mark.parametrize(
    "suffix,data",
    [
        (".txt", b"Four engines and a pump."),
        (".csv", b"Type,Index\nMotor,28\nValve,8\n"),
        (".md", b"# Stock\n\nA pump.\n\n- red\n- blue"),
        (".html", b"<html><body><h1>Post</h1><p>Today is fine.</p></body></html>"),
    ],
)
def test_single_file_search_uses_the_same_reader(tmp_path, suffix, data):
    folder = tmp_path / "folder"
    folder.mkdir()
    path = folder / ("notes" + suffix)
    path.write_bytes(data)
    doc = doctwill.load(path, retain_input=True)
    expected = doctwill.convert(path, "chunks")
    path.unlink()
    with ThreadPoolExecutor(max_workers=2) as pool:
        assert list(pool.map(lambda _: doc.search_chunks(), range(4))) == [expected] * 4
    assert "folder" not in str(expected)


def test_ordinary_document_has_no_implicit_path_access(tmp_path):
    path = tmp_path / "plain.txt"
    path.write_bytes(b"Ordinary document")
    doc = doctwill.load(path)
    path.unlink()
    with pytest.raises(ValueError, match="retain_input=True"):
        doc.search_chunks()
    assert doc.chunks() and doc.passages()


def test_limits_and_options_are_checked_before_search(tmp_path):
    path = tmp_path / "values.csv"
    path.write_bytes(b"name,value\npumps,3\nvalves,9\n")
    with pytest.raises(doctwill.LimitError, match="max_input_bytes"):
        doctwill.load(path, max_input_bytes=1, retain_input=True)
    with pytest.raises(doctwill.LimitError, match="max_input_bytes"):
        doctwill.load_bytes(path.name, path.read_bytes(), max_input_bytes=1, retain_input=True)
    doc = doctwill.load(path, retain_input=True)
    with pytest.raises(ValueError, match="size"):
        doc.search_chunks(size=0)
    with pytest.raises(ValueError, match="layer"):
        doc.search_chunks(layers=["mystery"])


def test_a_retained_input_cannot_repeat_ocr():
    class Unexpected:
        def recognize(self, *args):
            raise AssertionError("recognition must not run")

    with pytest.raises(ValueError, match="ocr"):
        doctwill.load_bytes("hello.txt", b"hello", retain_input=True, ocr=Unexpected())


def test_methods_distinguish_document_offsets_from_search_packets():
    for fn in (doctwill.Document.chunks, doctwill.Document.passages):
        assert "search_chunks" in fn.__doc__
        assert "formulas" in fn.__doc__ and "macros" in fn.__doc__


def test_search_on_a_legacy_workbook_keeps_its_calculations(tmp_path):
    from test_old_workbooks import calculations

    path = tmp_path / "totals.xls"
    path.write_bytes(calculations())
    expected = doctwill.convert(path, "chunks")
    doc = doctwill.load(path, retain_input=True)
    path.unlink()
    actual = doc.search_chunks()
    assert actual == expected
    assert any("SUM(A1:A2)" in p["text"] for p in actual)
    assert "formulas" not in doc.metadata


def test_search_preserves_exported_images_and_offline_readings(tmp_path):
    from test_ingest_readings import letter, scan

    path = tmp_path / "message.docx"
    path.write_bytes(letter(scan("PUMP LABEL")))
    expected = doctwill.convert(path, "chunks", extract_images=True)
    doc = doctwill.load(path, retain_input=True, extract_images=True)
    saved = {expected.images[0]["id"]: "Saved reading of a pump label"}
    annotated = doctwill.load(path, retain_input=True, readings=saved)
    annotated_expected = doctwill.convert(path, "chunks", readings=saved)
    path.unlink()
    chunks = doc.search_chunks()
    assert chunks == expected and chunks.images == expected.images and chunks.metadata == expected.metadata
    assert annotated.search_chunks() == annotated_expected
    assert any("Saved reading" in p["text"] for p in annotated_expected)


def test_reusing_a_loader_does_not_retain_other_inputs():
    loader = doctwill.Loader()
    a = loader.load_bytes("value.txt", b"An earlier account", retain_input=True)
    b = loader.load_bytes("value.txt", b"A later account", retain_input=True)
    c = loader.load_bytes("value.txt", b"Current account")
    assert a.search_chunks()[0]["text"] == "An earlier account"
    assert b.search_chunks()[0]["text"] == "A later account"
    with pytest.raises(ValueError, match="retain_input=True"):
        c.search_chunks()
