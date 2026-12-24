import errno
import hashlib
import io
import os
import tarfile
import zipfile

import doctwill
import pytest


@pytest.mark.parametrize("ext", ["zip", "tar", "tar.gz", "tgz"])
def test_archive(tmp_path, ext):
    path = tmp_path / f"batch.{ext}"
    files = [
        ("one/report.TXT", "héllo".encode()),
        ("../outside.txt", b"bad"),
        ("bad.json", b"{"),
        ("two/report.TXT", b"world"),
        ("two/fail.xyz", b"?"),
        ("two/nested.zip", b"no"),
    ]
    if ext == "zip":
        with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_DEFLATED) as archive:
            for name, data in files:
                archive.writestr(name, data)
    else:
        with tarfile.open(path, "w" if ext == "tar" else "w:gz") as archive:
            for name, data in files:
                info = tarfile.TarInfo(name)
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
    for workers in [1, 3]:
        items = list(doctwill.Loader().batch(path, workers=workers))
        assert [i.path for i in items] == [n for n, _ in files]
        assert [i.document is not None for i in items] == [True, False, False, True, False, False]
        assert items[0].document.content == "héllo"
        assert items[3].document.content == "world"
        assert "invalid archive path" in items[1].error
        assert not (tmp_path / "one").exists()
        assert not (tmp_path.parent / "outside.txt").exists()
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        list(doctwill.Loader(max_entries=3).batch(path))
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        list(doctwill.Loader(max_archive_bytes=4).batch(path))


def test_tar_link_and_duplicate(tmp_path):
    path = tmp_path / "test.tar"
    with tarfile.open(path, "w") as archive:
        info = tarfile.TarInfo("link.txt")
        info.type = tarfile.SYMTYPE
        info.linkname = "real.txt"
        archive.addfile(info)
        for name in ("real.txt", "./real.txt"):
            info = tarfile.TarInfo(name)
            info.size = 3
            archive.addfile(info, io.BytesIO(b"one"))
    link, original, repeated = doctwill.Loader().batch(path)
    assert link.error and original.document.content == "one"
    assert "duplicate" in repeated.error


def test_rows_are_lazy(tmp_path):
    path = tmp_path / "a.csv"
    path.write_bytes(b'code,place\n001,"New York, NY"\n002,\xff\n')
    rows = doctwill.Loader().rows(path)
    assert next(rows) == ["code", "place"]
    assert next(rows) == ["001", "New York, NY"]
    with pytest.raises(doctwill.DocumentError):
        next(rows)
    assert list(rows) == []


def test_bindings(tmp_path):
    raw = "NOTES\r\n這是資料".encode()
    path = tmp_path / "a.txt"
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert doc.to_dict() == doctwill.load_bytes(path.name, raw).to_dict()
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    assert doc.metadata["size_bytes"] == len(raw)
    assert doc.content == "## NOTES\n這是資料"
    assert doc.blocks[0]["level"] == 2
    assert all(doc.content.encode()[c["start"] : c["end"]].decode() == c["text"] for c in doc.chunks(3))
    with pytest.raises(FileNotFoundError):
        doctwill.load(tmp_path / "missing.txt")
    # The content decides: text under an unknown extension is read as text,
    # bytes that are no format still fail.
    assert doctwill.load_bytes("test.unknown", raw).content == doc.content
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("test.unknown", bytes(range(256)) * 4)
    with pytest.raises(doctwill.LimitError):
        doctwill.load(path, max_input_bytes=len(raw) - 1)
    with pytest.raises(ValueError):
        doctwill.Loader().batch(tmp_path, workers=0)


@pytest.mark.parametrize("fmt,part", [("odt", "text"), ("ods", "spreadsheet"), ("odp", "presentation")])
def test_odf(fmt, part):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr(
            "content.xml",
            f'<document><body><{part}><page><table name="A"><table-row><table-cell><p>Hello 世界</p></table-cell></table-row>'
            f"</table></page></{part}></body></document>",
        )
    doc = doctwill.load_bytes(f"book.{fmt}", data.getvalue())
    assert "Hello 世界" in doc.content
    assert "embedded_packages_omitted" not in doc.metadata
    # A chart or a document inside of the file is not read. The result says so.
    with zipfile.ZipFile(data, "a") as archive:
        archive.writestr(
            "Object 1/content.xml", "<document><body><chart><p>Sales</p></chart></body></document>"
        )
    doc = doctwill.load_bytes(f"book.{fmt}", data.getvalue())
    assert "Hello 世界" in doc.content and "Sales" not in doc.content
    assert doc.metadata["embedded_packages_omitted"] is True
    assert doc.metadata["embedded_package_count"] == 1
    assert doc.metadata["embedded_package_types"] == {"OpenDocument object": 1}
    assert "Embedded files were not read separately (1 OpenDocument object)." in doc.warnings


def test_rtf():
    doc = doctwill.load_bytes("hello.rtf", rb"{\rtf1\ansi Hello\emdash world}")
    assert "Hello" in doc.content and "world" in doc.content


def test_xlsx_visibility_and_citations(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "rows.xlsx"
    with xlsxwriter.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Cases")
        sheet.write_row(0, 0, ["ID", "other"])
        sheet.write_row(1, 0, ["hidden-value", "ignored"])
        sheet.set_row(1, None, None, {"hidden": True})
        sheet.write_row(2, 0, ["visible", "hidden-column"])
        sheet.set_column(1, 1, None, None, {"hidden": True})
        hidden = workbook.add_worksheet("Secret")
        hidden.write(0, 0, "other-hidden-value")
        hidden.hide()
    doc = doctwill.load(path)
    assert "hidden" not in doc.content and "visible" in doc.content
    assert doc.metadata["sheet_names"] == ["Cases"]
    assert doc.blocks[-1]["source"] == {"type": "sheet", "sheet": "Cases", "row": 3}
    assert doctwill.load_bytes("sample.xlsm", path.read_bytes()).content == doc.content


def test_email_headers_and_body():
    raw = b"Subject: Report\r\nContent-Type: text/plain\r\n\r\nJune report"
    doc = doctwill.load_bytes("message.eml", raw)
    assert doc.metadata["subject"] == "Report"
    assert doc.content == "# Report\n\nJune report"


def test_legacy_sheet():
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet = book.add_sheet("Inventory")
    sheet.write(0, 0, "Name")
    sheet.write(1, 0, "Apple")
    buf = io.BytesIO()
    book.save(buf)
    doc = doctwill.load_bytes("table.xls", buf.getvalue())
    assert "Apple" in doc.content
    assert doc.blocks[0]["source"]["sheet"] == "Inventory"


def test_streamed_records(tmp_path):
    path = tmp_path / "items.jsonl"
    path.write_bytes(b'\n{"a":1}\n[]\nnot-json\nnull\n')
    records = doctwill.Loader().records(path)
    assert next(records) == (2, {"a": 1})
    assert next(records) == (3, [])
    with pytest.raises(doctwill.DocumentError, match="line 4"):
        next(records)
    assert list(records) == [(5, None)]


def test_close_iterator(tmp_path):
    for i in range(5):
        (tmp_path / f"{i}.txt").write_text(str(i))
    batch = doctwill.Loader().batch(tmp_path, workers=2)
    assert next(batch).document.content == "0"
    batch.close()
    assert list(batch) == []


def every_reader(path):
    """Each way to read one path, as a call that reads it."""
    loader = doctwill.Loader()
    return {
        "load": lambda: doctwill.load(path),
        "Loader.load": lambda: loader.load(path),
        "rows": lambda: loader.rows(path),
        "model rows": lambda: loader.rows(path, table="Sales"),
        "records": lambda: loader.records(path),
        "batch": lambda: list(loader.batch(path)),
        "read_agent": lambda: doctwill.read_agent(path),
    }


@pytest.mark.parametrize("place", ["here", "absolute", "below a file"])
def test_a_wrong_path_is_named_wherever_it_is_read(tmp_path, monkeypatch, place):
    monkeypatch.chdir(tmp_path)
    (tmp_path / "notes.txt").write_text("words")
    path = {
        "here": "reports/q3-report.csv",
        "absolute": str(tmp_path / "q3-report.csv"),
        "below a file": "notes.txt/q3-report.csv",
    }[place]
    with pytest.raises(FileNotFoundError) as converted:
        doctwill.convert(path)
    for name, read in every_reader(path).items():
        with pytest.raises(FileNotFoundError) as caught:
            read()
        error = caught.value
        assert str(error) == str(converted.value), name
        assert (error.errno, error.filename) == (errno.ENOENT, path), name
    (item,) = doctwill.Loader().batch_files([path])
    assert item.error == f"{converted.value.strerror}: {path}"
    (item,) = doctwill.ingest(path)
    assert (item.status, item.warnings) == ("failed", [str(converted.value)])
    with pytest.raises(doctwill.DocumentError, match="No such file"):
        doctwill.to_png(path)


def test_a_folder_is_named_and_points_to_convert_all(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    (tmp_path / "reports.csv").mkdir()
    for name, read in every_reader("reports.csv").items():
        if name == "batch":
            continue
        with pytest.raises(doctwill.DocumentError) as caught:
            read()
        assert str(caught.value) == (
            "A folder, not a file; doctwill.convert_all converts every file in it: reports.csv"
        ), name


@pytest.mark.skipif(os.name != "posix" or os.geteuid() == 0, reason="needs a file that cannot be read")
def test_a_file_without_permission_is_named(tmp_path):
    path = tmp_path / "salaries.csv"
    path.write_text("a,b\n")
    path.chmod(0)
    with pytest.raises(PermissionError) as caught:
        doctwill.load(path)
    assert (caught.value.errno, caught.value.filename) == (errno.EACCES, str(path))
    assert str(caught.value) == f"[Errno 13] Permission denied: {str(path)!r}"
