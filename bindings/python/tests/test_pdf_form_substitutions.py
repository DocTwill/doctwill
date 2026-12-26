"""A form's cached spans and its font diagnostics belong to every visible use."""

import re

import doctwill
import pytest
from test_pdf_form_text import pdf, stream


def deck(*, pages=12, cropped=(), mode=0, encoding="substitute", calls=1):
    if encoding == "substitute":
        font = (
            "<</Type/Font/Subtype/TrueType/BaseFont/Orchid/FirstChar 32/LastChar 126/Widths["
            + "500 " * 95
            + "]>>"
        )
        label = "Local text"
    else:
        font = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"
        label = "First"
        if encoding == "UTF-8":
            label = "日本語".encode().decode("latin-1")
    body = f"BT /F 11 Tf {mode} Tr 70 700 Td ({label}) Tj ET"
    form = "/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>"
    children = " ".join(f"{6 + n * 2} 0 R" for n in range(pages))
    parts = [
        "<</Type/Catalog/Pages 2 0 R>>",
        f"<</Type/Pages/Kids[{children}]/Count {pages}>>",
        font,
        stream(body, form),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    ]
    for n in range(pages):
        crop = "/CropBox[0 0 612 400]" if n + 1 in cropped else ""
        resources = "/Resources<</Font<</T 5 0 R>>/XObject<</Stamp 4 0 R>>>>"
        page = f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]{crop}{resources}/Contents {7 + n * 2} 0 R>>"
        content = "q /Stamp Do Q\n" * calls + f"BT /T 10 Tf 72 250 Td (Number {n + 1} with other words) Tj ET"
        parts += [page, stream(content)]
    return pdf(parts)


def pages_with_warning(document):
    return [
        int(m[1])
        for warning in document.warnings
        if (m := re.match(r"Page (\d+) used a substitute encoding", warning))
    ]


@pytest.mark.parametrize("calls", [1, 3])
@pytest.mark.parametrize("encoding", ["substitute", "UTF-8"])
def test_shared_forms_preserve_the_page_of_an_encoding_warning(encoding, calls):
    data = deck(calls=calls, encoding=encoding)
    for _ in range(3):
        doc = doctwill.load_bytes("forms.pdf", data)
        assert pages_with_warning(doc) == list(range(1, 13))
        assert all(f"({encoding})" in w for w in doc.warnings if "substitute encoding" in w)


@pytest.mark.parametrize("cropped", [{1, 3, 5}, {2, 4, 6}])
def test_another_pages_crop_does_not_decide_the_warning(cropped):
    data = deck(pages=6, cropped=cropped)
    doc = doctwill.load_bytes("cropped.pdf", data)
    assert pages_with_warning(doc) == sorted(set(range(1, 7)) - cropped)


@pytest.mark.parametrize("case", [{"encoding": "normal"}, {"mode": 3}, {"cropped": set(range(1, 13))}])
def test_unaffected_or_unpainted_forms_stay_quiet(case):
    doc = doctwill.load_bytes("plain.pdf", deck(**case))
    assert not pages_with_warning(doc)
