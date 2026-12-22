"""Text strings of the file are already in reading order (ISO 32000 §7.9.2.2).

Only painted glyphs can stand in visual order. The contents of an annotation,
the value of a form field, a replacement text and the title of the document
are strings of the file, and their right-to-left words must come out as they
are stored.
"""

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_mapping import composite

TEXTS = [
    "نحن نفعل ذلك الآن.",
    "المبلغ 581 درهم في عام 2024",
    "שלום 12.50 עולם",
    "Invoice رقم 7 للعميل",
]


def string(text):
    return b"<FEFF" + text.encode("utf-16-be").hex().encode() + b">"


def plain(content):
    return content.translate(dict.fromkeys([0x200E, 0x200F, *range(0x202A, 0x202F), *range(0x2066, 0x206A)]))


def document(path, annot, *, form=False, info=b""):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R" + (b"/AcroForm<</Fields[5 0 R]>>" if form else b"") + b">>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Contents 4 0 R/Annots[5 0 R]"
            b"/Resources<</Font<</Plain 6 0 R>>>>>>"
        ),
        4: stream(b"BT /Plain 12 Tf 40 450 Td (Report) Tj ET"),
        5: annot,
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    }
    if info:
        objects[7] = info
    path = write(path, objects)
    if info:
        data = path.read_bytes().replace(b"/Root 1 0 R", b"/Root 1 0 R/Info 7 0 R")
        path.write_bytes(data)
    return path


@pytest.mark.parametrize("text", TEXTS)
def test_free_text_contents_without_appearance(tmp_path, text):
    annot = (
        b"<</Type/Annot/Subtype/FreeText/Rect[40 300 360 330]/DA(/Helv 12 Tf 0 g)/Contents "
        + string(text)
        + b">>"
    )
    assert text in plain(doctwill.load(document(tmp_path / "note.pdf", annot)).content)


@pytest.mark.parametrize("text", TEXTS)
def test_value_of_a_text_field(tmp_path, text):
    annot = (
        b"<</Type/Annot/Subtype/Widget/FT/Tx/T(name)/Rect[40 300 360 330]/DA(/Helv 12 Tf 0 g)/V "
        + string(text)
        + b">>"
    )
    path = document(tmp_path / "field.pdf", annot, form=True)
    assert text in plain(doctwill.load(path).content)


@pytest.mark.parametrize("text", TEXTS)
def test_title_of_the_document(tmp_path, text):
    annot = b"<</Type/Annot/Subtype/Square/Rect[40 300 360 330]>>"
    path = document(tmp_path / "title.pdf", annot, info=b"<</Title " + string(text) + b">>")
    assert plain(doctwill.load(path).metadata["properties"]["title"]) == text


@pytest.mark.parametrize("text", TEXTS)
def test_replacement_text_with_numbers(tmp_path, text):
    # The font does not tell what its glyphs show.
    shown = b"<" + b"0001" * len(text) + b"> Tj"
    content = (
        b"/Span <</ActualText " + string(text) + b">> BDC BT /Plain 12 Tf 40 400 Td " + shown + b" ET EMC"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Contents 4 0 R/Resources<</Font<</Plain 5 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font" + composite() + b">>",
    }
    assert plain(doctwill.load(write(tmp_path / "actual.pdf", objects)).content).strip() == text
