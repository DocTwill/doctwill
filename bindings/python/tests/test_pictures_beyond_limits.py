"""A document stands without a picture that a limit does not allow."""

import io
import random
import zipfile

import doctwill
import pytest
from PIL import Image

FORMATS = ["docx", "pptx", "xlsx", "pdf"]


def photo(width, height, seed=1):
    """Noise: hardly any smaller as a PNG than its pixels."""
    return Image.frombytes("RGB", (width, height), random.Random(seed).randbytes(width * height * 3))


def data(picture, kind="PNG"):
    stream = io.BytesIO()
    picture.save(stream, kind)
    return stream.getvalue()


def docx(files):
    document = pytest.importorskip("docx").Document()
    for i, file in enumerate(files):
        document.add_paragraph(f"Step {i}")
        document.add_picture(io.BytesIO(file), width=914400)
    document.add_paragraph("Last line")
    stream = io.BytesIO()
    document.save(stream)
    return stream.getvalue()


def pptx(files):
    deck = pytest.importorskip("pptx").Presentation()
    for i, file in enumerate([*files, None]):
        slide = deck.slides.add_slide(deck.slide_layouts[5])
        slide.shapes.title.text = f"Step {i}" if file else "Last line"
        if file:
            slide.shapes.add_picture(io.BytesIO(file), 914400, 1828800, 914400, 914400)
    stream = io.BytesIO()
    deck.save(stream)
    return stream.getvalue()


def xlsx(files):
    openpyxl = pytest.importorskip("openpyxl")
    from openpyxl.drawing.image import Image as Drawing

    book = openpyxl.Workbook()
    sheet = book.active
    for i, file in enumerate(files):
        sheet.cell(5 * i + 1, 1, f"Step {i}")
        sheet.add_image(Drawing(io.BytesIO(file)), f"C{5 * i + 1}")
    sheet.cell(5 * len(files) + 1, 1, "Last line")
    stream = io.BytesIO()
    book.save(stream)
    return stream.getvalue()


def pdf(files):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.lib.utils import ImageReader

    stream = io.BytesIO()
    page = canvas.Canvas(stream)
    for i, file in enumerate(files):
        page.drawString(40, 700, f"Step {i}")
        page.drawImage(ImageReader(io.BytesIO(file)), 100, 300, 200, 200)
        page.showPage()
    page.drawString(40, 700, "Last line")
    page.save()
    return stream.getvalue()


def odt(files):
    from test_ocr_objects import frame, opendocument

    names = [f"Pictures/{i}.bmp" for i in range(len(files))]
    text = "".join(f"<text:p>Step {i}</text:p><text:p>{frame(name)}</text:p>" for i, name in enumerate(names))
    return opendocument("odt", text + "<text:p>Last line</text:p>", dict(zip(names, files, strict=True)))


def packed(package):
    """The same package with every part deflated: some writers store the pictures."""
    stream = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(package)) as old,
        zipfile.ZipFile(stream, "w", zipfile.ZIP_DEFLATED) as new,
    ):
        for part in old.infolist():
            new.writestr(part.filename, old.read(part))
    return stream.getvalue()


def whole(document, count):
    return all(f"Step {i}" in document.content for i in range(count)) and "Last line" in document.content


def sizes(document):
    return [(picture["width"], picture["height"]) for picture in document.images]


def left_out(document):
    return [warning for warning in document.warnings if warning.startswith("Left out")]


@pytest.mark.parametrize("fmt", FORMATS)
def test_a_picture_beyond_max_pixels_costs_only_itself(fmt):
    file = globals()[fmt]([data(photo(*size)) for size in [(60, 50), (300, 200), (70, 50), (301, 200)]])
    name = f"steps.{fmt}"
    document = doctwill.load_bytes(name, file, extract_images=True)
    assert len(document.images) == 4 and not left_out(document)
    document = doctwill.load_bytes(name, file, extract_images=True, max_pixels=50_000)
    assert sizes(document) == [(60, 50), (70, 50)]
    assert whole(document, 4) and document.metadata["incomplete"]
    (warning,) = left_out(document)
    places = {
        "docx": "element 5, element 11",
        "pptx": "slide 2, slide 4",
        "xlsx": "sheet Sheet, cell C6, sheet Sheet, cell C16",
        "pdf": "page 2, page 4",
    }
    assert warning.startswith("Left out 2 pictures, larger than max_pixels (50000) allows: ")
    assert fmt == "docx" or warning.endswith(f"{places[fmt]}.")
    # Nobody decodes a picture that nobody asked for.
    document = doctwill.load_bytes(name, file, max_pixels=50_000)
    assert whole(document, 4) and not left_out(document) and "incomplete" not in document.metadata


@pytest.mark.parametrize("fmt", FORMATS)
def test_pictures_end_where_max_media_bytes_is_reached(fmt):
    # The third one has no room at all, and behind the fifth there is none for any.
    shapes = [(60, 50), (60, 50), (200, 200), (60, 50), (60, 50), (60, 50), (2, 2)]
    files = [data(photo(*shape, seed)) for seed, shape in enumerate(shapes)]
    room = sum(map(len, [files[0], files[1], files[3]])) + 3000
    document = doctwill.load_bytes(
        f"steps.{fmt}", globals()[fmt](files), extract_images=True, max_media_bytes=room
    )
    assert sizes(document) == [(60, 50)] * 3
    assert whole(document, 7) and document.metadata["incomplete"]
    first, second = left_out(document)
    assert first.startswith(f"Left out 1 picture, larger than max_media_bytes ({room}) allows: ")
    assert second.startswith("Left out 3 pictures from ")
    assert second.endswith(f" on: max_media_bytes ({room}) is reached.")


def test_one_picture_at_many_places_counts_once():
    file = docx([data(photo(70, 60))] * 9)
    document = doctwill.load_bytes("steps.docx", file, extract_images=True, max_media_bytes=14_000)
    (picture,) = document.images
    assert len(picture["places"]) == 9 and whole(document, 9) and not left_out(document)
    assert document.content.count(f"({picture['id']}.png)") == 9
    document = doctwill.load_bytes("steps.docx", file, extract_images=True, max_media_bytes=5_000)
    assert not document.images and whole(document, 9)


def test_behind_the_end_no_picture_comes_again():
    # The one that ended them is larger than the first one, which would still fit.
    small, large = data(photo(60, 50)), data(photo(200, 200, 2))
    file = xlsx([small, large, small, large])
    document = doctwill.load_bytes("steps.xlsx", file, extract_images=True, max_media_bytes=len(large) + 100)
    assert sizes(document) == [(60, 50)] and whole(document, 4)
    (warning,) = left_out(document)
    assert warning.startswith("Left out 3 pictures from sheet Sheet, cell C6 on: ")


def test_a_limit_of_the_text_still_ends_the_reading():
    file = docx([data(photo(60, 50))] * 9)
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.load_bytes("steps.docx", file, extract_images=True, max_blocks=5)


@pytest.mark.parametrize("fmt", ["docx", "pptx", "xlsx", "odt"])
def test_pictures_that_nobody_reads_do_not_count_as_unpacked(tmp_path, fmt):
    # Three pictures of 2.7 MB each. One is a white sheet, which packs to next to nothing.
    files = [data(photo(1000, 900, seed), "BMP") for seed in (1, 2)]
    files.append(data(Image.new("RGB", (1000, 900), "white"), "BMP"))
    path = tmp_path / f"steps.{fmt}"
    path.write_bytes(packed(globals()[fmt](files)))
    with zipfile.ZipFile(path) as package:
        folders = ("word/media/", "ppt/media/", "xl/media/", "Pictures/")
        pictures = sum(part.file_size for part in package.infolist() if part.filename.startswith(folders))
    plain = doctwill.load(path)
    for most in (pictures // 2, pictures // 4 + 1):
        document = doctwill.load(path, max_archive_bytes=most)
        assert document.content == plain.content and document.warnings == plain.warnings
        assert whole(document, 3) and "incomplete" not in document.metadata
        (item,) = doctwill.ingest(path, limits={"max_archive_bytes": most})
        assert item.status == "ok" and "Last line" in str(item.chunks)
    # Somebody may look at each of them, so there is an end.
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load(path, max_archive_bytes=pictures // 4 - 1)


@pytest.mark.parametrize("fmt", ["docx", "pptx"])
def test_the_first_pictures_that_are_read_get_the_room(fmt):
    from test_ocr_objects import Reader

    file = packed(globals()[fmt]([data(photo(1000, 900, seed), "BMP") for seed in range(4)]))
    most = 7_000_000
    document = doctwill.load_bytes(f"steps.{fmt}", file, extract_images=True, max_archive_bytes=most)
    assert len(document.images) == 2 and whole(document, 4) and document.metadata["incomplete"]
    (warning,) = left_out(document)
    assert warning.startswith(f"Left out 2 pictures, for which max_archive_bytes ({most}) leaves no room: ")
    document = doctwill.load_bytes(f"steps.{fmt}", file, ocr=Reader(), max_archive_bytes=most)
    readings = document.to_dict()["readings"]
    assert whole(document, 4) and [r["status"] for r in readings] == ["read", "read", "failed", "failed"]
    reason = f"the pictures are larger than max_archive_bytes ({most}) allows"
    assert reason in str(readings[2]) and reason in str(document.warnings)


def test_a_workbook_reads_its_pictures_one_by_one():
    file = packed(xlsx([data(photo(1000, 900, seed), "BMP") for seed in range(4)]))
    document = doctwill.load_bytes("steps.xlsx", file, extract_images=True, max_archive_bytes=3_000_000)
    assert len(document.images) == 4 and whole(document, 4) and not left_out(document)
