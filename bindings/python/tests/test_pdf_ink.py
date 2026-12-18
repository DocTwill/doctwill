"""Unmapped glyphs count where the text could mark the page."""

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_mapping import composite


def pages(tmp_path, operations, *, extra=None, annotation=False, hidden=False):
    catalog = b"/OCProperties<</OCGs[10 0 R]/D<</OFF[10 0 R]>>>>" if hidden else b""
    base = b"/Type/Page/Parent 2 0 R/MediaBox[0 0 500 600]"
    fonts = b"/Font<</A 5 0 R/B 6 0 R/C 7 0 R>>"
    resource = b"/Resources<<%s/ExtGState<</Clear<</ca 0/CA 0>>>>/Properties<</Layer 10 0 R>>>>" % fonts
    appearance = b"/Subtype/FreeText/F 4/Rect[10 120 220 180]/Contents()/AP<</N 9 0 R>>"
    note = b"/Annots[<<%s>>]" % appearance if annotation else b""
    visible = b"BT /A 12 Tf 50 500 Td (Inventory) Tj ET "
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R%s>>" % catalog,
        2: b"<</Type/Pages/Count 2/Kids[3 0 R 4 0 R]>>",
        3: b"<<%s%s/Contents 8 0 R>>" % (base, resource),
        4: b"<<%s%s%s/Contents 11 0 R>>" % (base, resource, note),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font%s>>" % composite(),
        7: b"<</Type/Font/Subtype/Type1/BaseFont/Ink/Encoding/Unknown>>",
        8: stream(visible),
        9: stream(
            b"BT /B 12 Tf 5 10 Td <12341235> Tj ET", b"/Type/XObject/Subtype/Form/BBox[0 0 210 60]" + resource
        ),
        10: b"<</Type/OCG/Name(Section)>>",
        11: stream(visible + operations + (extra or b"")),
    }
    return doctwill.load(write(tmp_path / "ink.pdf", objects), estimate_ocr=True)


RUN = b"BT /B 12 Tf 50 250 Td <1234> Tj ET"


@pytest.mark.parametrize(
    "operations",
    [
        b"BT /B 12 Tf 50 250 Td 3 Tr <1234> Tj ET",
        b"BT /B 0 Tf 50 250 Td <1234> Tj ET",
        b"q /Clear gs " + RUN + b" Q",
        b"0 0 1 1 re W n " + RUN,
        b"q 10 10 40 15 re W n " + RUN + b" Q",
        b"q 10 10 40 15 re W* n " + RUN + b" Q",
        b"/OC /Layer BDC " + RUN + b" EMC",
        b"BT /C 12 Tf 50 250 Td 3 Tr (hidden) Tj ET",
        b"BT /C 12 Tf 900 250 Td (outside) Tj ET",
    ],
)
def test_invisible_marks_are_not_an_ocr_request(tmp_path, operations):
    doc = pages(tmp_path, operations, hidden=b"/OC" in operations)
    assert not doc.warnings
    assert doc.metadata["ocr_candidates"] == 0


@pytest.mark.parametrize("count", [2, 3])
def test_annotation_and_page_diagnostics_are_independent(tmp_path, count):
    doc = pages(tmp_path, RUN if count == 3 else b"", annotation=True)
    assert doc.metadata["ocr_candidates"] == 1
    assert len(doc.warnings) == 1
    warning = doc.warnings[0]
    assert "Page 2" in warning and "Orchid" in warning and f"{count} glyphs" in warning


def test_a_restored_clip_cannot_hide_a_later_warning(tmp_path):
    doc = pages(tmp_path, b"q 10 10 1 1 re W n " + RUN + b" Q ", extra=RUN)
    assert doc.metadata["ocr_candidates"] == 0
    assert any("Page 2" in w and "1 glyph " in w for w in doc.warnings)


def test_the_first_rectangle_in_a_clip_can_contain_the_text(tmp_path):
    doc = pages(tmp_path, b"40 220 200 90 re 0 0 1 1 re W n " + RUN)
    assert any("Page 2" in w and "1 glyph " in w for w in doc.warnings)
