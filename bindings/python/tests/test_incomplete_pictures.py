"""Keep recoverable OCR pixels, but refuse to export an incomplete page as a PNG."""

import doctwill
import pytest
from test_hidden_pictures import drawing, para, run, word
from test_ocr_reading import document, stream
from test_picture_files import Reader, save, scan


def page(contents="4 0 R", objects="/I 5 0 R"):
    return (
        f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 256 128]/Contents {contents}"
        f"/Resources<</XObject<<{objects}>>>>>>"
    )


def pdf(*parts):
    return document(["<</Type/Catalog/Pages 2 0 R>>", "<</Type/Pages/Kids[3 0 R]/Count 1>>", *parts])


PAINT = stream("", b"q 256 0 0 128 0 0 cm /I Do Q")
JPEG = "/Type/XObject/Subtype/Image/Width 256/Height 128/ColorSpace/DeviceRGB/BitsPerComponent 8"
FORM = "/Type/XObject/Subtype/Form/BBox[0 0 1 1]"


def check_ocr(name, data, warning, *, count=1, **options):
    reader = Reader()
    doc = doctwill.load_bytes(name, data, ocr=reader, **options)
    assert len(reader.pages) == count, doc.warnings
    assert any(warning in text for text in doc.warnings), doc.warnings
    assert doc.metadata["incomplete"]


@pytest.mark.parametrize("progressive", [False, True])
def test_a_cut_scan_is_not_just_a_missing_end_marker(progressive):
    jpeg = save(scan(), "JPEG", quality=90, progressive=progressive)
    for complete in (jpeg, jpeg[:-1], jpeg[:-2]):
        assert doctwill.to_png(complete) == doctwill.to_png(jpeg)
        doc = doctwill.load_bytes("picture.jpg", complete, ocr=Reader())
        assert not any("ends early" in warning for warning in doc.warnings)
    cut = jpeg[: len(jpeg) * 9 // 10]
    with pytest.raises(doctwill.DocumentError, match="JPEG.*ends early"):
        doctwill.to_png(cut)
    check_ocr("picture.jpg", cut, "JPEG data ends early")


def test_cut_jpeg_in_word_and_pdf(monkeypatch):
    jpeg = save(scan(), "JPEG", quality=90)
    cut = jpeg[: len(jpeg) * 9 // 10]
    docx = word([para(run(drawing(1, "Pump label")))], {1: cut})
    check_ocr("label.docx", docx, "JPEG data ends early")
    for filters, data in [
        ("/DCTDecode", cut),
        ("[/ASCIIHexDecode/DCTDecode]", cut.hex().encode() + b">"),
    ]:
        data = pdf(page(), PAINT, stream(JPEG + "/Filter" + filters, data))
        with pytest.raises(doctwill.DocumentError, match="Incomplete PDF page 1.*JPEG.*ends early"):
            doctwill.to_png(data)
        check_ocr("label.pdf", data, "Incomplete PDF page 1. JPEG data ends early")
        with monkeypatch.context() as context:
            context.setattr("doctwill.ocr.setting.resolve", lambda reader, lang: (reader, lang, "pictures"))
            check_ocr("label.pdf", data, "JPEG data ends early")


def test_the_progressive_dc_scan_needs_one_bit_per_block_of_each_channel():
    jpeg = save(scan().convert("CMYK"), "JPEG", quality=90, progressive=True)
    # A refinement scan for all four components has no Huffman codes.
    start = jpeg.index(b"\xff\xda\x00\x0e\x04", jpeg.index(b"\xff\xda") + 2)
    cut = jpeg[: start + 16 + 70]
    with pytest.raises(doctwill.DocumentError, match="JPEG.*ends early"):
        doctwill.to_png(cut)
    check_ocr("partial.jpg", cut, "JPEG data ends early")


def test_a_hidden_missing_object_is_not_required_by_a_recovered_pdf():
    data = document(
        [
            "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[5 0 R]/D<</OFF[5 0 R]>>>>>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                "<</Type/Page/Parent 2 0 R/MediaBox[0 0 256 128]/Contents 4 0 R"
                "/Resources<</XObject<</I 6 0 R>>/Properties<</Off 5 0 R>>>>>>"
            ),
            stream("", b"0 0 30 60 re f /OC /Off BDC /I Do EMC"),
            "<</Type/OCG/Name(Hidden)>>",
        ]
    )
    assert len(doctwill.to_png(data[: data.index(b"xref")])) == 1


@pytest.mark.parametrize("absent", [True, False])
def test_a_drawing_requires_its_image_form_and_content_streams(absent):
    form = stream(FORM + "/Resources<</XObject<</Part 6 0 R>>>>", b"/Part Do")
    red = stream("", b"1 0 0 rg 0 0 100 75 re f")
    for data, missing in [
        (pdf(page(), PAINT, f"<<{JPEG}>>"), b"5 0 obj"),
        (pdf(page(), PAINT, f"<<{FORM}>>"), b"5 0 obj"),
        (pdf(page(), PAINT, form, f"<<{JPEG}>>"), b"6 0 obj"),
        (pdf(page(), "<<>>"), b"4 0 obj"),
        (pdf(page("[4 0 R 5 0 R]"), red, "<<>>"), b"5 0 obj"),
        (pdf(page(), "[5 0 R 6 0 R]", red, "<<>>"), b"6 0 obj"),
    ]:
        if absent:
            data = data[: data.index(missing)]
        else:
            data = data[: data.index(b"xref")]
        with pytest.raises(doctwill.DocumentError, match="Incomplete PDF page 1"):
            doctwill.to_png(data, dpi=72)
        reader = Reader()
        doc = doctwill.load_bytes("page.pdf", data, ocr=reader, force_ocr=True)
        assert any("Incomplete PDF page 1" in w for w in doc.warnings), doc.warnings
        assert doc.metadata["incomplete"]


def test_an_unused_resource_or_an_intentionally_blank_page_is_complete():
    for data in [
        pdf(page(), stream("", b"1 0 0 rg 0 0 80 40 re f % /I Do")),
        pdf(page("null")),
        pdf(page("[null 4 0 R]"), stream("", b"")),
        pdf(page(), PAINT, stream(FORM, b"0 0 1 rg 0 0 1 1 re f")),
    ]:
        assert len(doctwill.to_png(data, dpi=72)) == 1
        assert len(doctwill.to_png(data[: data.index(b"xref")], dpi=72)) == 1


def test_a_missing_reference_with_an_intact_index_is_treated_as_null():
    red = stream("", b"1 0 0 rg 0 0 100 75 re f")
    data = pdf(page("[4 0 R 5 0 R]"), red)
    assert doctwill.to_png(data) == doctwill.to_png(pdf(page(), red))


def test_an_omission_on_the_second_page_names_that_page():
    file = document(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>",
            page("null"),
            page("5 0 R", "/I 6 0 R"),
            PAINT,
        ]
    )
    file = file[: file.index(b"xref")]
    with pytest.raises(doctwill.DocumentError, match="Incomplete PDF page 2"):
        doctwill.to_png(file)
    check_ocr("report.pdf", file, "Incomplete PDF page 2", count=0, force_ocr=True)
