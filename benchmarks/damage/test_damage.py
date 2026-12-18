"""In-memory and generated cases only. No development files are needed."""

import io
import json
import subprocess
import sys
import zipfile
from types import SimpleNamespace

import pytest

from . import report, run
from .mutate import copies, repack


def test_reproducible_changes():
    data = b"bonjour,Monde\r\n" * 400
    results = list(copies(data, "csv"))
    assert results == list(copies(data, "csv"))
    assert results != list(copies(data, "csv", seed=9))
    raw = {kind: sample for kind, _, sample in results}
    assert len(raw) == 20
    assert raw["cut-10"] == data[:600]
    assert raw["tail-100"] == data[:-100]
    for size in (512, 4096):
        assert raw[f"zero-{size}"].count(0) == size
        assert len(raw[f"noise-{size}"]) == len(data)
    for n in (1, 10, 100):
        assert sum(a != b for a, b in zip(data, raw[f"change-{n}"], strict=True)) == n
    assert ("renamed", "xlsx", data) in results
    assert all(raw[k] != data for k in raw if k not in ("renamed", "good"))


@pytest.mark.parametrize(
    ("extension", "main", "rels", "attribute"),
    [
        ("docx", "word/document.xml", "_rels/.rels", "Target"),
        ("pptx", "ppt/slides/slide1.xml", "_rels/.rels", "Target"),
        ("xlsm", "xl/worksheets/sheet1.xml", "_rels/.rels", "Target"),
        ("odt", "content.xml", "META-INF/manifest.xml", "manifest:full-path"),
        ("epub", "c.xhtml", "book.opf", "href"),
    ],
)
def test_package(extension, main, rels, attribute):
    parts = {main: b'<body id="here">one</body>', rels: f'<x {attribute}="{main}"/>'.encode()}
    data = repack(parts, None)
    raw = {kind: sample for kind, _, sample in copies(data, extension)}
    assert len(raw) == 23
    with zipfile.ZipFile(io.BytesIO(raw["missing-part"])) as z:
        assert main not in z.namelist()
    with zipfile.ZipFile(io.BytesIO(raw["duplicate"])) as z:
        assert z.namelist().count(main) == 2
    with zipfile.ZipFile(io.BytesIO(raw["bad-link"])) as z:
        assert b"absent-part" in z.read(rels)
    with zipfile.ZipFile(io.BytesIO(raw["bad-sizes"])) as z:
        assert z.getinfo(main).file_size != len(parts[main])
    for kind in ("cut-part", "not-xml", "bad-value"):
        with zipfile.ZipFile(io.BytesIO(raw[kind])) as z:
            assert z.read(main) != parts[main]
            assert z.read(rels) == parts[rels]


def test_dev_filter_and_size_order(tmp_path):
    for prefix, size in [("0", 3), ("2", 2), ("c", 1)]:
        (tmp_path / (prefix * 64 + ".txt")).write_bytes(b"a" * size)
    (tmp_path / "0.txt").write_bytes(b"a")
    args = SimpleNamespace(folder=tmp_path, dev=True, formats=None, per_format=1)
    assert run.select(args) == [tmp_path / ("2" * 64 + ".txt")]


def test_half_of_repeated_text_and_priority():
    good = {"status": "ok", "cpu": 1, "rss": 1000}
    run.compare(good, "字字 oui oui", None)
    result = {"status": "ok", "cpu": 11, "rss": 1_100_000_000, "warnings": 0, "panic": True}
    run.compare(result, "字 oui non", good)
    assert list(run.findings("load", result, good)) == ["slow", "memory", "panic", "new", "silent"]
    result["warnings"] = 1
    assert "silent" not in run.findings("load", result, good)
    assert "silent" in run.findings("ingest", result, good)
    result["status"] = "partial"
    assert "silent" not in run.findings("ingest", result, good)
    with pytest.raises(ValueError, match="different bytes"):
        list(report.pair({"doc": {"sha256": "a"}}, {"doc": {"sha256": "b"}}))


def test_growth_needs_successful_reads():
    rows = {
        kind: {"size": n, "load": {"status": "ok", "words": n, "cpu": n**2 / 10000}}
        for kind, n in zip(("cut-10", "cut-50", "cut-90", "good"), (10, 50, 90, 100), strict=True)
    }
    assert report.growth(rows, "load")
    rows["cut-50"]["load"]["status"] = "document-error"
    assert not report.growth(rows, "load")


def test_reader_and_report(tmp_path):
    if not sys.platform.startswith("linux"):
        with pytest.raises(SystemExit):
            run.main()
        return
    folder = tmp_path / "files"
    folder.mkdir()
    (folder / "small.txt").write_text("one two three four\n" * 5)
    out = tmp_path / "read.jsonl"
    subprocess.run([sys.executable, "-I", run.__file__, folder, out], check=True, timeout=90)
    rows = report.read(out)
    assert len(rows) == 20
    for api in ("load", "ingest"):
        assert rows["small.txt", "good"][api]["status"] == "ok"
        assert "silent" in rows["small.txt", "cut-10"][api]["flags"]
    assert all("reference" not in r["load"] for r in map(json.loads, out.read_text().splitlines()))
    assert next(report.table(report.pair(rows, rows), ("format",)))[:2] == ["txt", 19]
