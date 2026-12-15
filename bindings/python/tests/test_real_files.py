"""Real files written by independent libraries. No network or production data."""

import base64
import json
import os
import shutil
import subprocess
from pathlib import Path

import doctwill
import pytest


@pytest.fixture(scope="module")
def fixtures(tmp_path_factory):
    for package in ("reportlab", "PIL", "docx", "pptx", "xlsxwriter"):
        pytest.importorskip(package)
    from benchmarks.make_corpus import make

    root = tmp_path_factory.mktemp("actual")
    make(root)
    return root


def test_office_tables_and_pixel_payloads(fixtures):
    for ext in ("docx", "pptx"):
        doc = doctwill.load(fixtures / f"merged.{ext}", extract_images=True)
        assert "DRAFT-REMOVED" not in doc.content
        assert 'rowspan="2"' in doc.content and 'colspan="2"' in doc.content
        assert "Area &amp; product" in doc.content
        assert len(doc.tables) == 1 and len(doc.tables[0]["merges"]) == 2
        assert len(doc.images) == 1
        assert base64.b64decode(doc.images[0]["data"]).startswith(b"\x89PNG")
        assert doc.images[0]["width"] == 1500


def test_spreadsheet_semantics(fixtures):
    path = fixtures / "ledger.xlsx"
    native = doctwill.load(path, include_formulas=True)
    assert [t["range"] for t in native.tables] == ["A1:E5", "A8:B9", "D8:E9"]
    assert "NEVER-INDEX" not in native.content
    for text in ("2026-10-02", "00003", "$1,236.50", "7.5%", "$2,474.00"):
        assert text in native.content
    assert native.metadata["formulas"] == [
        {"sheet": "Ledger", "cell": "D5", "formula": "=SUM(D3:D4)", "cached": "2474"}
    ]
    assert native.tables[0]["headers"] == ["Site", "Date", "ID", "Price", "Tax"]
    pytest.importorskip("openpyxl")
    with doctwill.read_workbook(path, include_formulas=True) as book:
        sheet = book.sheets[0]
        assert sheet.formulas["D5"] == "=SUM(D3:D4)"
        assert sheet.hidden_rows == (10,)
        assert len(sheet.images) == 1
        assert len(sheet.images[0].read()) > 100
        assert "1236.5" in doctwill.render_for_model(book)
        assert len(list(sheet.tables[0].iter_rows())) == sheet.tables[0].row_count


def test_pdf_layout_and_spans(fixtures):
    page = doctwill.load(fixtures / "table.pdf")
    assert page.tables[0]["merges"] == [{"row": 1, "column": 1, "colspan": 2, "rowspan": 1}]
    assert (
        page.content.index("Summary sheet")
        < page.content.index("Quarter One")
        < page.content.index("End summary")
    )
    report = doctwill.load(fixtures / "columns.pdf")
    assert report.content.count("Operations Manual") == 1
    assert report.metadata["page_routes"] == ["native"] * 3
    for i in range(1, 4):
        assert (
            report.content.index(f"West {i}.1")
            < report.content.index(f"West {i}.5")
            < report.content.index(f"East {i}.1")
        )
    assert len(report.metadata["block_boxes"]) == len(report.blocks)
    for p in report.passages(140, context_chars=350):
        assert len(p["text"]) <= 140 and len(p["document"]) <= 350
        assert len({s["page"] for s in p["sources"]}) == 1
        assert p["text"] in p["document"]


def test_archive_and_file_list(fixtures):
    loader = doctwill.Loader()
    items = list(loader.batch(fixtures / "batch.zip", workers=3))
    assert len(items) == 7
    for item in items:
        assert not item.error
        path = fixtures / Path(item.path).name
        assert item.document.to_dict() == loader.load(path).to_dict()
    paths = [fixtures / "ledger.xlsx", fixtures / "missing.csv", fixtures / "merged.pptx"]
    listed = list(loader.batch_files(paths, workers=2))
    assert [i.path for i in listed] == [str(p) for p in paths]
    assert [bool(i.error) for i in listed] == [False, True, False]


@pytest.mark.skipif(not shutil.which("tesseract"), reason="Tesseract is optional")
def test_local_ocr(fixtures):
    loader = doctwill.Loader(ocr="tesseract")
    for name in (
        "scan.png",
        "scan.jpeg",
        "scan.gif",
        "scan.webp",
        "scan.bmp",
        "scan.tiff",
        "scan.pdf",
        "merged.docx",
        "merged.pptx",
        "ledger.xlsx",
    ):
        doc = loader.load(fixtures / name)
        assert "INVOICE 78421" in doc.content and "TOTAL 1530 USD" in doc.content, (name, doc.warnings)
        assert doc.metadata["ocr"]["calls"] == 1
    assert loader.load(fixtures / "columns.pdf").metadata["ocr"]["calls"] == 0


@pytest.mark.skipif(not shutil.which("tesseract"), reason="Tesseract is optional")
def test_modern_images(fixtures):
    plugin = pytest.importorskip("pillow_heif")
    from PIL import Image

    plugin.register_heif_opener()
    import io

    with Image.open(fixtures / "scan.png") as im:
        for fmt in ("HEIF", "AVIF"):
            buf = io.BytesIO()
            im.save(buf, format=fmt, quality=95)
            doc = doctwill.load_bytes("scan." + fmt.lower(), buf.getvalue(), ocr="tesseract")
            assert "INVOICE 78421" in doc.content and "TOTAL 1530 USD" in doc.content


class Reader:
    def __init__(self, model="a", answers=None):
        self.cache_key = model
        self.seen = []
        self.answers = iter(answers) if answers else None

    def recognize(self, png, neighbors):
        assert png.startswith(b"\x89PNG")
        self.seen.append(len(neighbors))
        answer = next(self.answers) if self.answers else "Read the invoice"
        return {"text": answer, "input_tokens": 11, "output_tokens": 3}


def test_cache_and_usage(fixtures, tmp_path):
    reader = Reader()
    path = fixtures / "scan.png"
    loader = doctwill.Loader(ocr=reader, cache_dir=tmp_path)
    first = loader.load(path)
    assert first.metadata["token_usage"]["total_tokens"] == 14
    second = loader.load(path)
    assert second.metadata["cache_hit"] and "token_usage" not in second.metadata
    assert second.metadata["token_usage_cached"]["input_tokens"] == 11
    different = loader.load_bytes("new.png", path.read_bytes())
    assert different.metadata["ocr"]["cached"] == 1
    assert "token_usage" not in different.metadata
    assert reader.seen == [0]
    assert doctwill.load(path, ocr=Reader("other"), cache_dir=tmp_path).metadata["ocr"]["calls"] == 1
    assert doctwill.load(path, ocr=reader, cache_dir=tmp_path, cache_ttl=0).metadata["ocr"]["calls"] == 1
    # Force page OCR so that neighbor selection is independent of page legibility.
    multi = doctwill.load(fixtures / "columns.pdf", ocr=reader, force_ocr=True, context_pages=1)
    assert reader.seen[-3:] == [1, 2, 1] and multi.metadata["token_usage"]["total_tokens"] == 42


def test_refusal_and_failed_judge_do_not_poison_cache(fixtures, tmp_path):
    reader = Reader(answers=["I cannot transcribe this image.", "Actual text", "Recovered"])

    class Judge:
        hooks = ("non_content",)
        cache_key = "v1"

        def score(self, hook, text):
            return None if text == "Actual text" else 0.01

    loader = doctwill.Loader(ocr=reader, judge=Judge(), cache_dir=tmp_path)
    path = fixtures / "scan.png"
    first = loader.load(path)
    assert first.metadata["ocr"]["refused"] == 1 and not first.content
    second = loader.load(path)
    assert second.metadata["incomplete"] and second.content == "Actual text"
    assert loader.load(path).content == "Recovered"
    assert loader.load(path).metadata["cache_hit"]
    assert len(reader.seen) == 3


def test_judged_page_and_token_budget(fixtures):
    reader = Reader()

    class Judge:
        hooks = ("legibility", "non_content")

        def score(self, hook, text):
            return 0.1 if hook == "non_content" or "Warehouse 2" in text else 0.99

    loader = doctwill.UnifiedDocumentLoader(ocr_provider=reader, judge=Judge())
    result = loader.load(fixtures / "columns.pdf", ocr_images=True)
    assert result.native.metadata["page_routes"] == ["native", "ocr", "native"]
    assert result.metadata.extra["token_usage"]["total_tokens"] == 14
    assert reader.seen == [0]
    assert [v[0] for v in doctwill.iter_native_sections(result)] == ["page 1", "page 2", "page 3"]


def test_cli_and_python_documents(fixtures):
    cli = os.getenv("DOCTWILL_CLI")
    if not cli:
        pytest.skip("Set DOCTWILL_CLI to the release executable")
    for path in sorted(fixtures.iterdir()):
        if path.suffix == ".zip":
            continue
        result = json.loads(subprocess.check_output([cli, str(path), "--format", "json", "--extract-images"]))
        assert result == doctwill.load(path, extract_images=True).to_dict(), path.name


def test_judge_receipts_are_per_document(fixtures):
    from types import SimpleNamespace

    from doctwill import TypeSafeJudge

    class Client:
        def system_one(self, state, questions, *, model):
            name = next(iter(questions))
            return SimpleNamespace(
                answers={name: {"noul": 0.99}}, model=model, usage=SimpleNamespace(input_tokens=7)
            )

    judge = TypeSafeJudge(client=Client(), cache_dir=False, hooks=("boilerplate", "legibility"))
    loader = doctwill.UnifiedDocumentLoader(judge=judge, ocr_provider=Reader())
    one = loader.load(fixtures / "columns.pdf")
    assert one.metadata.extra["judge"]["input_tokens"] == 7
    assert one.metadata.extra["judge"]["cached"] == 1
    two = loader.load(fixtures / "columns.pdf", ocr_images=True)
    assert two.metadata.extra["judge"]["input_tokens"] == 21
    assert two.metadata.extra["judge"]["fresh"] == 3
    assert two.metadata.extra["judge"]["cached"] == 2
    assert "token_usage" not in two.metadata.extra
    again = loader.load(fixtures / "columns.pdf", ocr_images=True)
    assert again.metadata.extra["judge"]["input_tokens"] == 0
    assert again.metadata.extra["judge"]["cached"] == 5


def test_table_styles_and_sheet_picture(fixtures, tmp_path):
    path = fixtures / "merged.pptx"
    grid = doctwill.load(path, table_style="markdown_grid", cache_dir=tmp_path)
    html = doctwill.load(path, table_style="minimal_html", cache_dir=tmp_path)
    assert "R1C1:1x2" in grid.content and "R2C1:2x1" in grid.content
    assert "↓" in grid.content and "→" in grid.content
    assert 'colspan="2"' in html.content and "cache_hit" not in html.metadata
    ledger = doctwill.load(fixtures / "ledger.xlsx", extract_images=True)
    assert ledger.images[0]["source"] == {"type": "cell", "row": 1, "column": 7, "sheet": "Ledger"}


def test_hidden_sheet_picture_is_never_sent(fixtures, tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "visible.xlsx"
    with xlsxwriter.Workbook(path) as book:
        book.add_worksheet("Public").write("A1", "OK")
        hidden = book.add_worksheet("Private")
        hidden.insert_image("A1", str(fixtures / "scan.png"))
        hidden.hide()
    reader = Reader()
    result = doctwill.load(path, ocr=reader, extract_images=True)
    assert not result.images and not reader.seen


def test_native_passages_and_encoding():
    raw = "SKU,城市\n" + "".join(f"X-{i:05},台北\n" for i in range(101))
    doc = doctwill.load_bytes("entries.csv", raw.encode("big5"), encoding="big5")
    passages = doc.passages(120, context_chars=256, window=2)
    assert len(passages) > 2
    assert sum(p["text"].count("X-") for p in passages) == 101
    for p in passages:
        assert "SKU" in p["text"] and "城市" in p["text"]
        assert len(p["text"]) <= 120 and len(p["document"]) <= 256
        assert all(key.startswith(doc.metadata["sha256"]) for key in p["block_ids"])


@pytest.mark.parametrize(
    "initial,oriented,expected",
    [(82, 99, "First read"), (38, 82, "Oriented text"), (38, 51, "")],
)
def test_local_orientation_retry(fixtures, tmp_path, monkeypatch, initial, oriented, expected):
    import os

    if os.name != "posix":
        pytest.skip("The temporary CLI fixture is a POSIX script")
    script = tmp_path / "tesseract"
    calls = tmp_path / "calls.txt"
    script.write_text("""#!/bin/sh
set -eu
echo "$@" >> "$READ_LOG"
case " $* " in
  *" --psm 1 "*) score="$SECOND_SCORE"; value="Oriented text" ;;
  *) score="$FIRST_SCORE"; value="First read" ;;
esac
printf '%s\\n' "$value" > "$2.txt"
printf '5\\t1\\t1\\t1\\t1\\t1\\t2\\t2\\t20\\t20\\t%s\\tword\\n' "$score" > "$2.tsv"
""")
    script.chmod(0o700)
    monkeypatch.setenv("READ_LOG", str(calls))
    monkeypatch.setenv("FIRST_SCORE", str(initial))
    monkeypatch.setenv("SECOND_SCORE", str(oriented))
    monkeypatch.setenv("PATH", str(tmp_path) + os.pathsep + os.environ["PATH"])
    doc = doctwill.Loader(ocr="tesseract", languages="eng").load(fixtures / "scan.png")
    assert doc.content.strip() == expected
    assert bool(doc.metadata.get("incomplete")) == (not expected)
    lines = calls.read_text().splitlines()
    assert len(lines) == (1 if initial >= 55 else 2)
    assert ("--psm 1" in lines[-1]) == (initial < 55)
