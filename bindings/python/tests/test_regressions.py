"""Reduced regressions for the real-world corpus and consumer migration."""

import io
from types import SimpleNamespace

import doctwill
import pytest


def test_failed_batch_write_closes_the_file_before_cleanup(tmp_path, monkeypatch):
    import tempfile
    from pathlib import Path

    from doctwill import compat

    temp = tempfile.NamedTemporaryFile(dir=tmp_path, delete=False)  # noqa: SIM115 - closed by the loader
    monkeypatch.setattr(tempfile, "NamedTemporaryFile", lambda **_: temp)
    unlink = Path.unlink

    def fail(_):
        raise OSError("no space")

    def remove(path, **options):
        # Windows refuses deletion while this handle is still open.
        if not temp.closed:
            raise PermissionError("file is in use")
        unlink(path, **options)

    monkeypatch.setattr(temp, "write", fail)
    monkeypatch.setattr(Path, "unlink", remove)
    with pytest.raises(OSError, match="no space"):
        compat.UnifiedDocumentLoader._save_result(
            SimpleNamespace(content="result"), tmp_path / "out", doctwill.OutputFormat.MARKDOWN
        )
    assert temp.closed and not list(tmp_path.iterdir())


def test_stale_values_behind_worksheet_merge(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "accounts.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Accounts")
        sheet.merge_range("A1:C1", "Current period")
        sheet.write_formula("B1", "=1/0", None, "#REF!")
        sheet.write_row("A2", ["Date", "Area", "Total"])
        sheet.write_row("A3", ["2025", "North", 518])
    result = doctwill.load(path)
    assert "Current period" in result.content and "518" in result.content
    assert "#REF!" not in result.content
    assert 'colspan="3"' in result.content
    assert any("worksheet merge" in w for w in result.warnings)


def test_large_prose_header_does_not_consume_a_whole_chunk():
    graph = doctwill.DocumentGraph("forms.docx", "source")
    header = "| " + "long " * 44 + "|"
    body = "| " + "visible " * 512 + "|"
    graph.add("table", header + "\n| --- |\n" + body, {"body_block": 1})
    parts = graph.chunks(max_size=256)
    assert len(parts) < 24
    assert sum(p.text.count("visible") for p in parts) == 512
    assert sum(p.text.count("long") for p in parts) == 44


def test_pdf_location_without_decoding_image(tmp_path):
    pdf = pytest.importorskip("reportlab.pdfgen.canvas")
    image = pytest.importorskip("PIL.Image")
    img = tmp_path / "figure.png"
    image.new("RGB", (100, 100), "red").save(img)
    path = tmp_path / "report.pdf"
    page = pdf.Canvas(str(path))
    page.drawString(30, 600, "Monthly figures")
    page.drawImage(str(img), 100, 50)
    page.save()
    result = doctwill.load(path, image_references=True, max_pixels=50)
    assert not result.images and "Monthly figures" in result.content
    assert any(b["kind"] == "image" for b in result.blocks)
    result = doctwill.load(path, extract_images=True, max_pixels=50)
    assert not result.images and "Monthly figures" in result.content and result.metadata["incomplete"]
    assert result.warnings == ["Left out 1 picture, larger than max_pixels (50) allows: page 1."]


def test_cached_presentation_series_align_by_index():
    fromstring = pytest.importorskip("lxml.etree").fromstring
    from doctwill.layout import _cached_chart_series

    ser = fromstring("""<chart><ofPieChart><ser><tx><v>Visitors</v></tx>
       <cat><pt idx="0"><v>North</v></pt><pt idx="2"><v>South</v></pt></cat>
       <val><pt idx="2"><v>609</v></pt></val></ser></ofPieChart></chart>""")
    assert list(_cached_chart_series(ser)) == ["Visitors", "South: 609"]


def test_empty_structured_result_recovers_one_time_and_counts_both():
    core = pytest.importorskip("langchain_core.runnables")
    messages = pytest.importorskip("langchain_core.messages")
    sent = []

    def model(request):
        sent.append(request)
        answer = '{"status":"empty","text":""}' if len(sent) == 1 else "Total 24"
        return messages.AIMessage(
            content=answer, usage_metadata={"input_tokens": 21, "output_tokens": 4, "total_tokens": 25}
        )

    agent = doctwill.OCRAgent(core.RunnableLambda(model), model_id="test")
    result = agent.recognize(b"png")
    assert result == {"text": "Total 24", "refused": False, "input_tokens": 42, "output_tokens": 8}
    assert len(sent) == 2


def test_matching_adjacent_image_strips_are_read_once(tmp_path):
    pdf = pytest.importorskip("reportlab.pdfgen.canvas")
    image = pytest.importorskip("PIL.Image")
    path = tmp_path / "tiles.pdf"
    page = pdf.Canvas(str(path), pagesize=(600, 800))
    page.drawString(80, 740, "West inventory, monthly receipts")
    for n in range(10):
        part = tmp_path / f"strip{n}.png"
        strip = image.new("RGB", (400, 8), (20 * n, 10, 0))
        # Marks like letters, so that the figure may carry text.
        for x in range(100, 300):
            for y in range(2, 7):
                if x % 12 < 7:
                    strip.putpixel((x, y), (255, 255, 255))
        strip.save(part)
        page.drawImage(str(part), 100, 500 - n * 8, 400, 8)
    page.save()
    shapes = []

    def read(data, context):
        with image.open(io.BytesIO(data)) as decoded:
            shapes.append(decoded.size)
            assert decoded.getpixel((4, 4))[0] == 0
            assert decoded.getpixel((4, 76))[0] == 180
        return "Closing quantity 16"

    doc = doctwill.load(path, ocr=SimpleNamespace(recognize=read))
    assert shapes == [(400, 80)]
    assert "Closing quantity 16" in doc.content


def test_low_confidence_answer_not_indexed_or_cached(tmp_path):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    png = io.BytesIO()
    page = image.new("RGB", (90, 130), "white")
    draw.Draw(page).text((10, 50), "words", fill="black")
    page.save(png, format="PNG")
    values = iter([20.0, 92.0])
    ocr = SimpleNamespace(
        cache_key="provider", recognize=lambda *_: {"text": "words", "confidence": next(values)}
    )
    loader = doctwill.Loader(ocr=ocr, cache_dir=tmp_path)
    first = loader.load_bytes("image.png", png.getvalue())
    assert first.metadata["incomplete"] and not first.content
    second = loader.load_bytes("image.png", png.getvalue())
    assert second.content == "words" and second.metadata["ocr"]["calls"] == 1


def test_count_mixed_pdf_before_sending_and_keep_spend_on_partial_read(tmp_path):
    pdf = pytest.importorskip("reportlab.pdfgen.canvas")
    image = pytest.importorskip("PIL.Image")
    path = tmp_path / "mixed.pdf"
    page = pdf.Canvas(str(path), pagesize=(600, 800))
    draw = pytest.importorskip("PIL.ImageDraw")
    for n in (100, 100, 160):
        part = tmp_path / f"figure{n}.png"
        figure = image.new("RGB", (n, n), "green")
        draw.Draw(figure).text((10, n // 2), "Total 18", fill="black")
        figure.save(part)
        page.drawString(30, 600, "Monthly figures")
        page.drawImage(str(part), 100, 50)
        page.showPage()
    # Page of vector drawings with no embedded image or text layer.
    page.rect(80, 90, 120, 130, fill=1)
    page.save()
    calls = []

    def read(data, context):
        calls.append(1)
        return {"text": "Total 18", "input_tokens": 22, "output_tokens": 3}

    recorder = SimpleNamespace(recognize=read)
    loader = doctwill.UnifiedDocumentLoader(ocr_provider=recorder)
    preview = loader.load(path)
    assert not calls and not preview.images
    assert preview.metadata.extra["image_count"] == 3
    assert preview.content == doctwill.load(path, location_markers=True).content
    assert "<!-- page 3 -->" in preview.content and "<!-- page 4 -->" not in preview.content
    assert "<!--" not in doctwill.load(path).content
    loader.load(path, extract_images=True, ocr_images=True)
    assert len(calls) == 3

    partial = doctwill.load(path, ocr=recorder, extract_images=True, max_pixels=15000)
    assert partial.metadata["incomplete"] and partial.metadata["ocr"]["failed"] >= 1
    assert partial.metadata["token_usage"]["total_tokens"] == partial.metadata["ocr"]["calls"] * 25
    assert "Monthly figures" in partial.content
    assert any("max_pixels" in warning for warning in partial.warnings)


def test_compat_markers_keep_native_spans_and_worksheet_names(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    path = tmp_path / "replay.xlsx"
    with xlsxwriter.Workbook(path) as book:
        for name in ("北", "南"):
            sheet = book.add_worksheet(name)
            sheet.write_row("A1", ["ID", "Count"])
            sheet.write_row("A2", ["X", 0])
    result = doctwill.UnifiedDocumentLoader(ocr_provider=None).load(path)
    assert "<!-- sheet 1 -->\n\n# Sheet: 北" in result.content
    assert "<!-- sheet 2 -->\n\n# Sheet: 南" in result.content
    raw = result.content.encode()
    for b in result.native.blocks:
        block = raw[b["start"] : b["end"]].decode()
        assert block and "<!--" not in block
    assert result.tables[1]["content"].startswith("| ID | Count |")


def test_wide_row_packs_fields_without_losing_keys_or_combining_rows():
    fields = ["ID"] + [f"cost-{i:03}" for i in range(70)]
    table = "# Sheet: 費用\n" + "| " + " | ".join(fields) + " |\n"
    table += "|" + " --- |" * len(fields) + "\n"
    for key in ("BR-1", "BR-2"):
        table += f"| {key} |" + "".join(f" {i} |" for i in range(70)) + "\n"
    chunks = doctwill.split_table_text(table, max_size=240, measure=len, split_text=lambda s: [s])
    assert 2 < len(chunks) < 18
    assert all(len(c) <= 240 and "Sheet: 費用" in c for c in chunks)
    for key in ("BR-1", "BR-2"):
        rows = [c for c in chunks if key in c]
        assert not any("BR-1" in c and "BR-2" in c for c in rows)
        for i in range(70):
            assert sum(c.count(f"cost-{i:03}: {i}") for c in rows) == 1


def emf_bitmap():
    import struct

    from PIL import Image

    dib = io.BytesIO()
    Image.new("RGB", (90, 80), "blue").save(dib, format="BMP")
    pixels = dib.getvalue()[14:]
    header = bytearray(108)
    struct.pack_into("<II", header, 0, 1, len(header))
    record = bytearray(80)
    struct.pack_into("<II", record, 0, 81, 80 + len(pixels))
    struct.pack_into("<10I", record, 40, 90, 80, 80, 40, 120, len(pixels) - 40, 0, 0xCC0020, 90, 80)
    trailer = struct.pack("<5I", 14, 20, 0, 0, 20)
    raw = header + record + pixels + trailer
    struct.pack_into("<4sIII", raw, 40, b" EMF", 0x10000, len(raw), 3)
    return raw


def test_office_bitmap_wrapper_requires_a_complete_drawing(tmp_path):
    import struct
    import zipfile

    docx = pytest.importorskip("docx")
    image = pytest.importorskip("PIL.Image")
    png = tmp_path / "picture.png"
    image.new("RGB", (90, 80), "red").save(png)
    page = docx.Document()
    page.add_picture(str(png))
    base = tmp_path / "base.docx"
    page.save(base)
    raw = emf_bitmap()
    wrapped = tmp_path / "wrapped.docx"

    def load_picture(raw):
        with zipfile.ZipFile(base) as original, zipfile.ZipFile(wrapped, "w") as new:
            for entry in original.namelist():
                data = original.read(entry)
                if entry.endswith("image1.png"):
                    data = raw
                if entry.endswith((".rels", ".xml")):
                    data = (
                        data.replace(b"image1.png", b"image1.emf")
                        .replace(b'"png"', b'"emf"')
                        .replace(b"image/png", b"image/x-emf")
                    )
                new.writestr(entry.replace("image1.png", "image1.emf"), data)
        return doctwill.load(wrapped, extract_images=True)

    result = load_picture(raw)
    assert [(im["width"], im["height"]) for im in result.images] == [(90, 80)]
    struct.pack_into("<I", raw, 52, 4)
    assert not load_picture(raw).images
