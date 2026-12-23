"""The same public call must handle an uncurated batch and keep the reason for each abstention."""

import hashlib
import inspect
import io
import json
import sys
import tarfile
import zipfile
from pathlib import Path

import doctwill
import pytest
from doctwill._native import count_tokens


def test_large_valid_size_does_not_overflow_the_packet_budget():
    (ordinary,) = doctwill.ingest(b"plain string")
    (largest,) = doctwill.ingest(b"plain string", chunk_size=sys.maxsize)
    assert ordinary.status == "ok"
    assert largest == ordinary


def test_a_name_and_a_path_are_what_pathlib_makes_of_them():
    from doctwill._convert import _direct
    from doctwill.ingestion import _Name

    steps = [
        "",
        ".",
        "..",
        "...",
        "a",
        "a.pdf",
        ".pdf",
        "..pdf",
        "a.b.PDF",
        "a.",
        "a .pdf",
        "東/訂單.txt",
        " ",
        "~",
        "a\\b",
    ]
    paths = {
        start + sep.join([a, b, c])
        for start in ("", "/", "//", "///")
        for sep in ("/", "", ".")
        for a in steps
        for b in steps
        for c in steps
    }
    assert len(paths) > 9000
    for path in paths:
        assert str(_direct(path)) == str(Path(path)), path
        name = _Name(path)
        assert name.name == Path(path).name, path
        # Newer releases of Python give a dot alone as an ending too.
        assert name.suffix.rstrip(".") == Path(path).suffix.rstrip("."), path


def test_one_policy_for_zip_and_directory(tmp_path):
    signature = inspect.signature(doctwill.ingest)
    assert list(signature.parameters) == [
        "source",
        "chunk_size",
        "ocr",
        "video",
        "max_video_seconds",
        "max_video_calls",
        "workers",
        "max_batch_bytes",
        "include_macro_source",
        "extract_images",
        "readings",
        "math",
        "limits",
    ]
    assert signature.parameters["chunk_size"].default == 4096
    assert signature.parameters["ocr"].default is None
    assert signature.parameters["video"].default is None
    assert signature.parameters["max_video_seconds"].default is None
    assert signature.parameters["max_video_calls"].default == 32
    folder = tmp_path / "folder"
    archive = tmp_path / "all.zip"
    files = {
        "東/訂單.txt": "訂單 52".encode("utf-16"),
        "西/訂單.txt": "訂單 70".encode(),
        "empty.md": b"",
        "no.bin": b"\x00binary",
        "broken.json": b"{",
        "end.csv": b"part,count\nC,300\n",
    }
    with zipfile.ZipFile(archive, "w") as z:
        for name, data in files.items():
            path = folder / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(data)
            z.writestr(name, data)
    statuses = ["ok", "ok", "empty", "unsupported", "failed", "ok"]
    zipped = {d.path: d for d in doctwill.ingest(archive)}
    assert {d.path: d for d in doctwill.ingest(folder)} == zipped
    assert [zipped[k].status for k in files] == statuses
    assert "52" in zipped["東/訂單.txt"].chunks[0]["text"]
    for name, item in zipped.items():
        for text, packet in item.records():
            assert packet["evidence"] and text.strip()
            assert packet["document"]["sha256"] == item.sha256 == hashlib.sha256(files[name]).hexdigest()


@pytest.mark.parametrize("suffix", [".tar", ".tar.gz", ".tgz"])
def test_tar_member_errors_do_not_leak_or_cancel_valid_files(tmp_path, suffix):
    archive = tmp_path / ("batch" + suffix)
    with tarfile.open(archive, mode="w" if suffix == ".tar" else "w:gz") as t:
        for name in ("../escape.txt", "inside.txt"):
            f = tarfile.TarInfo(name)
            f.size = 6
            t.addfile(f, io.BytesIO(b"sample"))
    rejected, good = doctwill.ingest(archive)
    assert rejected.status == "failed" and good.status == "ok"
    assert good.path == "inside.txt" and not (tmp_path / "escape.txt").exists()


@pytest.mark.parametrize("size", [256, 2048, 4096])
def test_literal_tokens_and_multilingual_budgets(tmp_path, size):
    path = tmp_path / "quotes"
    value = "法規與合約 臺北市 é Ω 🐳 <|endoftext|> 𠮷　"
    path.write_text(value * 800)
    (doc,) = doctwill.ingest(path, chunk_size=size)
    assert doc.format == "txt" and len(doc.chunks) > 1
    assert all(0 < count_tokens(text) <= size for text, _ in doc.records())
    assert "".join("".join(p["text"].split()) for p in doc.chunks) == "".join((value * 800).split())
    assert count_tokens("hello world") == 2 and count_tokens("<|endoftext|>") > 1
    if size == 4096:
        assert list(doctwill.ingest(path)) == [doc]


@pytest.mark.parametrize("size", [False, 0, -2, 2.0, "2048"])
def test_invalid_budgets_raise_before_read(tmp_path, size):
    with pytest.raises(ValueError, match="chunk_size"):
        list(doctwill.ingest(tmp_path / "missing.txt", chunk_size=size))


def test_broken_container_gets_one_receipt(tmp_path):
    path = tmp_path / "bad.zip"
    path.write_bytes(b"PK\x03\x04broken")
    (result,) = doctwill.ingest(path)
    assert result.status == "failed" and result.warnings and not list(result.records())


def test_record_fragments_do_not_repeat_unrelated_fields(tmp_path):
    path = tmp_path / "logs.jsonl"
    path.write_text(json.dumps({"id": "222", "description": "long description " * 600, "end": "last"}) + "\n")
    (doc,) = doctwill.ingest(path, chunk_size=256)
    assert doc.status == "partial" and len(doc.chunks) > 2
    for p in doc.chunks:
        assert "partial record" in p["limitations"] and "data" not in p
    assert "last" not in doc.chunks[0]["text"] and "last" in doc.chunks[-1]["text"]


def test_signature_beats_wrong_suffix_and_ocr_is_optional(tmp_path):
    image = pytest.importorskip("PIL.Image")
    f = tmp_path / "scan.txt"
    picture = image.new("RGB", (12, 18), "green")
    for x in range(3, 9):
        for y in range(5, 13):
            picture.putpixel((x, y), (0, 0, 0))
    picture.save(f, format="PNG")
    (item,) = doctwill.ingest(f)
    assert item.status == "needs_ocr" and item.format == "png" and not item.chunks

    class OCR:
        cache_key = "test"
        calls = 0

        def recognize(self, png, neighbors):
            self.calls += 1
            return {"text": "Invoice 150", "input_tokens": 2, "output_tokens": 2}

    reader = OCR()
    (doc,) = doctwill.ingest(f, ocr=reader)
    assert doc.format == "png" and reader.calls == 1
    assert doc.chunks[0]["text"] == "Invoice 150" and doc.chunks[0]["category"] == "media"


def test_no_workbook_settings_and_no_macro_execution():
    books = Path(__file__).resolve().parents[3] / "benchmarks" / "rules" / "matched.zip"
    if not books.is_file():
        pytest.skip("source checkout fixture")
    item = next(d for d in doctwill.ingest(books) if d.path.endswith(".xlsm"))
    assert {"program", "data"} <= {p["category"] for p in item.chunks}
    assert all(p.get("program", {}).get("executed") is not True for p in item.chunks)


def test_dense_coordinate_metadata_does_not_displace_values(tmp_path):
    path = tmp_path / "metrics.csv"
    path.write_text("A,B,C,D\n" + "".join(f"{i},{i + 1},{i + 2},{i + 3}\n" for i in range(180)))
    (doc,) = doctwill.ingest(path)
    ((passage, packet),) = doc.records()
    assert doc.status == "ok" and count_tokens(passage) <= 4096
    encoded = json.dumps(packet, separators=(",", ":"), ensure_ascii=False)
    assert 3 * 4096 < count_tokens(encoded) <= 8 * 4096
    assert len(packet["data"]["cells"]) == 724
    assert packet["data"]["cells"][-1]["text"] == "182"
