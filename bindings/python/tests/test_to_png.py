"""The public PNG export has the same pixels and limits as OCR."""

import io
import struct
import time

import doctwill
import pytest
from PIL import Image, ImageChops, ImageOps, PngImagePlugin
from test_convert import locked_pdf, workbook
from test_ocr_reading import document, scanned, stream
from test_office_text import paragraph, run, word
from test_picture_files import Reader, cases, chunk, read, save, scan


def rgb(data):
    assert isinstance(data, bytes)
    with Image.open(io.BytesIO(data)) as image:
        assert image.format == "PNG"
        assert image.mode in ("1", "L", "RGB")
        assert not image.getexif()
        return image.convert("RGB")


def sources(tmp_path, data):
    path = tmp_path / "wrong.docx"
    path.write_bytes(data)
    result = doctwill.to_png(data)
    assert type(result) is list and result
    assert doctwill.to_png(path) == result
    with path.open("rb") as file:
        assert doctwill.to_png(file) == result
        assert file.tell() == len(data)
    return result


def test_picture_pixels_from_paths_bytes_and_streams(tmp_path):
    for kind, data, expected in cases():
        (png,) = sources(tmp_path, data)
        actual = rgb(png)
        if expected is not None:
            assert actual.size == expected.size, kind
            assert actual.tobytes() == expected.convert("RGB").tobytes(), kind
        elif kind in ("jxl", "jxr"):
            # Pillow has no decoder for these two generated fixtures.
            assert png == read(data)
        else:
            # Lossy decoders can round differently. Compare to the decoded file.
            reference = Image.open(io.BytesIO(data)).convert("RGB")
            assert actual.size == reference.size, kind
            delta = ImageChops.difference(actual, reference)
            assert max(top for _, top in delta.getextrema()) <= 4, kind


def test_exif_transparency_and_private_metadata(tmp_path):
    orientation = Image.Exif()
    orientation[274] = 6
    turned = save(scan(), "JPEG", quality=95, exif=orientation)
    (png,) = sources(tmp_path, turned)
    reference = ImageOps.exif_transpose(Image.open(io.BytesIO(turned)))
    assert rgb(png).size == reference.size == (128, 256)
    delta = ImageChops.difference(rgb(png), reference)
    assert max(top for _, top in delta.getextrema()) <= 4
    image = Image.new("RGBA", (35, 21), (0, 24, 84, 128))
    image.putpixel((0, 0), (25, 40, 80, 0))
    info = PngImagePlugin.PngInfo()
    info.add_text("private", "remove me")
    data = save(image, "PNG", pnginfo=info)
    (png,) = doctwill.to_png(data)
    assert doctwill.to_png(data, dpi=144) == [png]
    assert b"remove me" not in png
    actual = rgb(png)
    assert actual.getpixel((0, 0)) == (255, 255, 255)
    assert actual.getpixel((1, 0)) == (127, 139, 169)


def test_first_frame_and_every_tiff_page(tmp_path):
    first = scan()
    last = Image.new("RGB", first.size, "blue")
    for kind in ("GIF", "PNG"):
        (png,) = sources(tmp_path, save(first, kind, save_all=True, append_images=[last]))
        assert rgb(png).tobytes() == first.tobytes()
    middle = Image.new("RGB", (117, 75), "green")
    data = save(first, "TIFF", save_all=True, append_images=[middle, last])
    pages = sources(tmp_path, data)
    for png, expected in zip(pages, (first, middle, last), strict=True):
        actual = rgb(png)
        assert actual.size == expected.size
        assert actual.tobytes() == expected.tobytes()
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        doctwill.Loader(max_entries=2).to_png(data)
    total = sum(map(len, pages))
    assert doctwill.Loader(max_output_bytes=total).to_png(data) == pages
    with pytest.raises(doctwill.LimitError, match=r"Loader\(max_output_bytes="):
        doctwill.Loader(max_output_bytes=total - 1).to_png(data)


@pytest.mark.parametrize("kind", ["PNG", "JPEG", "TIFF", "BMP", "WEBP", "PDF"])
def test_same_bytes_as_a_recognizer_receives(tmp_path, kind):
    source = tmp_path / ("scan." + kind.lower())
    source.write_bytes(scanned([scan()]) if kind == "PDF" else save(scan(), kind))
    reader = Reader()
    doctwill.load(source, ocr=reader)
    assert len(reader.pages) == 1
    assert doctwill.to_png(source) == reader.pages
    assert doctwill.Loader(ocr=reader).to_png(source) == reader.pages
    assert len(reader.pages) == 1


def three_pages():
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R 5 0 R 7 0 R]/Count 3>>",
    ]
    for angle, color in [(0, "1 0 0"), (90, "0 1 0"), (0, "0 0 1")]:
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 144 72]/Rotate {angle}"
            f"/Resources<<>>/Contents {len(objects) + 2} 0 R>>"
        )
        objects.append(stream("", f"{color} rg 0 0 72 36 re f".encode()))
    return document(objects)


def test_pdf_page_order_rotation_and_resolution(tmp_path):
    data = three_pages()
    pages = sources(tmp_path, data)
    assert pages == doctwill.to_png(data, dpi=200)
    for dpi in (72, 144):
        a, b, c = map(rgb, doctwill.to_png(data, dpi=dpi))
        assert a.size == c.size == (2 * dpi, dpi)
        assert b.size == (dpi, 2 * dpi)
        assert a.getpixel((10, dpi - 10)) == (255, 0, 0)
        assert b.getpixel((10, 10)) == (0, 255, 0)
        assert b.getpixel((10, 2 * dpi - 10)) == (255, 255, 255)
        assert c.getpixel((10, dpi - 10)) == (0, 0, 255)
    for page in doctwill.Loader(max_pixels=10_000).to_png(data, dpi=600):
        image = rgb(page)
        assert image.width * image.height <= 10_000


def _overprinted_stamps(grouped):
    stamps = [f"{x} {y} 7 5 re" for y in range(10, 500, 25) for x in range(10, 410, 40)]
    marks = " ".join(stamps) + " f" if grouped else " ".join(f"{stamp} f" for stamp in stamps)
    commands = f"1 0 0 0 k 0 0 419 507 re f /G gs 0 0 1 0 k {marks}"
    return document(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 419 507]/Contents 4 0 R"
                "/Resources<</ExtGState<</G<</op true/OPM 1>>>>>>>>"
            ),
            stream("", commands.encode()),
        ]
    )


def test_small_overprints_only_visit_the_rows_they_paint():
    """Two hundred separate stamps must give the pixels of one path at comparable cost."""

    def draw(grouped):
        data = _overprinted_stamps(grouped)
        times = []
        for _ in range(3):
            start = time.process_time()
            (png,) = doctwill.to_png(data, dpi=72)
            times.append(time.process_time() - start)
        return png, min(times)

    one, grouped = draw(True)
    many, separate = draw(False)
    assert many == one
    image = rgb(many)
    # Yellow over cyan leaves green ink inside the stamp and cyan outside.
    red, green, blue = image.getpixel((11, 494))
    assert green > max(red, blue)
    red, green, blue = image.getpixel((15, 480))
    assert min(green, blue) > red
    assert separate < 12 * grouped + 0.02


def test_pdf_export_rejects_a_page_that_omits_the_last_picture():
    def layered(red_layers):
        image = "/Type/XObject/Subtype/Image/Width 10/Height 10/ColorSpace/DeviceRGB/BitsPerComponent 8"
        return document(
            [
                "<</Type/Catalog/Pages 2 0 R>>",
                "<</Type/Pages/Kids[3 0 R]/Count 1>>",
                (
                    "<</Type/Page/Parent 2 0 R/MediaBox[0 0 20 10]/Contents 4 0 R"
                    "/Resources<</XObject<</Red 5 0 R/Blue 6 0 R>>>>>>"
                ),
                stream("", b"20 0 0 10 0 0 cm " + b"/Red Do " * red_layers + b"/Blue Do"),
                stream(image, b"\xff\0\0" * 100),
                stream(image, b"\0\0\xff" * 100),
            ]
        )

    # The page budget allows 64 filtered full-page images, including the blue one.
    (png,) = doctwill.to_png(layered(63), dpi=72)
    assert rgb(png).getpixel((10, 5)) == (0, 0, 255)
    with pytest.raises(doctwill.DocumentError, match=r"page 1\. Omitted 1 .*drawing limit"):
        doctwill.to_png(layered(64), dpi=72)


def test_wrong_formats_are_named_even_when_the_suffix_says_png(tmp_path):
    path = tmp_path / "page.png"
    sheet = tmp_path / "data.xlsx"
    workbook(sheet)
    for data, format_name in [
        (b"A text file.\n", "plain text"),
        (word(paragraph(run("Hello"))), "DOCX"),
        (sheet.read_bytes(), "XLSX"),
        (b"From: a@example.org\nSubject: Test\nTo: b@example.org\n\nLetter\n", "EML"),
    ]:
        path.write_bytes(data)
        with pytest.raises(doctwill.UnsupportedFormatError) as exc:
            doctwill.to_png(str(path))
        assert format_name in str(exc.value)
        assert "to_png takes pictures and PDF files" in str(exc.value)


def test_damaged_and_protected_pdfs_use_the_load_diagnostic(tmp_path):
    broken = tmp_path / "broken.pdf"
    broken.write_bytes(b"%PDF-1.7\n" + bytes(range(256)) * 8)
    for path in (broken, locked_pdf(tmp_path)):
        with pytest.raises(doctwill.DocumentError) as exc:
            doctwill.load(path)
        with pytest.raises(type(exc.value)) as exported:
            doctwill.to_png(path)
        assert str(exported.value) == str(exc.value)
    assert doctwill.to_png(locked_pdf(tmp_path, "", owner="owner"))


def test_bad_pictures_and_expansion_limits():
    data = save(scan(), "PNG")
    header = struct.pack(">IIBBBBB", 60_000, 60_000, 8, 2, 0, 0, 0)
    huge = data[:8] + chunk(b"IHDR", header) + data[33:]
    with pytest.raises(doctwill.LimitError, match="max_pixels"):
        doctwill.to_png(huge)
    for bad in [b"", data[:40]]:
        with pytest.raises(doctwill.DocumentError):
            doctwill.to_png(bad)
    with pytest.raises(doctwill.LimitError, match="max_media_bytes"):
        doctwill.Loader(max_media_bytes=len(data) - 1).to_png(data)
    with pytest.raises(doctwill.LimitError, match="max_media_bytes"):
        doctwill.Loader(max_media_bytes=100).to_png(three_pages())


def test_bounded_short_reads_and_file_errors(tmp_path):
    class ShortReads(io.BytesIO):
        def read(self, n):
            return super().read(min(n, 11))

    data = save(scan(), "PNG")
    file = ShortReads(b"skip" + data)
    file.seek(4)
    loader = doctwill.Loader(max_input_bytes=len(data))
    assert loader.to_png(file) == doctwill.to_png(data)
    for source in (data + b"x", io.BytesIO(data + b"x")):
        with pytest.raises(doctwill.LimitError, match="max_input_bytes"):
            loader.to_png(source)
    file.close()
    for source in (file, tmp_path / "missing", io.StringIO("text"), None):
        with pytest.raises(doctwill.DocumentError):
            doctwill.to_png(source)
    for dpi in (0, -1, 2**32, 4.5, "72", True):
        with pytest.raises(doctwill.DocumentError, match="dpi"):
            doctwill.to_png(three_pages(), dpi=dpi)
