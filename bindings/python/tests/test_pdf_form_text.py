"""Text that a page draws through a form: found whatever stands in the form's dictionary and however the call is written."""

import doctwill
import pytest

FONT = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"


def pdf(objects):
    data, table = "%PDF-1.7\n", ""
    for n, body in enumerate(objects, 1):
        table += f"{len(data):010} 00000 n \n"
        data += f"{n} 0 obj\n{body}\nendobj\n"
    size = len(objects) + 1
    end = f"xref\n0 {size}\n0000000000 65535 f \n{table}trailer\n<</Size {size}/Root 1 0 R>>\nstartxref\n{len(data)}\n%%EOF\n"
    return (data + end).encode("latin-1")


def stream(body, head=""):
    return f"<<{head}/Length {len(body)}>>stream\n{body}\nendstream"


def fill_sign(first="/ADBE_FillSign<</Subtype/page/Type/FillSignData>>"):
    """A date typed with Acrobat Fill & Sign on a turned page: three forms in each other, and before /Subtype/Form
    each dictionary holds one of its own with another /Subtype."""
    box = "/BBox[224.026 460.848 237.676 513.098]"
    inner = "BT /P BMC 0 g /F 10 Tf 1 0 0 1 0 0 Tm (4 May 2021)Tj EMC ET"
    return pdf(
        [
            "<</Type/Catalog/Pages 2 0 R>>",
            "<</Type/Pages/Kids[3 0 R]/Count 1>>",
            (
                "<</Type/Page/Parent 2 0 R/MediaBox[0 -5.52 841.92 589.68]/Rotate 270/Contents 4 0 R"
                "/Resources<</XObject<</Fm0 5 0 R>>>>>>"
            ),
            stream("/ADBE_FillSign BMC q /Fm0 Do Q EMC"),
            stream(
                "q /Fm0 Do Q", f"{first}{box}/Resources<</XObject<</Fm0 6 0 R>>>>/Subtype/Form/Type/XObject"
            ),
            stream(
                "q q /Fm0 Do Q Q",
                f"/ADBE_FillSign<</Subtype/fields/Type/FillSignData>>{box}"
                "/Resources<</XObject<</Fm0 7 0 R>>>>/Subtype/Form/Type/XObject",
            ),
            stream(
                inner,
                "/ADBE_FillSign<</AutoWidth true/Size[52.25 13.65]/Subtype/text/Type/FillSignData>>"
                "/BBox[0 -3.25 52.25 10.4]/Matrix[0 -1 1 0 227.276 513.098]/Resources<</Font<</F 8 0 R>>>>"
                "/Subtype/Form/Type/XObject",
            ),
            FONT,
        ]
    )


def test_text_typed_with_fill_and_sign_is_read():
    assert doctwill.load_bytes("form.pdf", fill_sign()).content == "4 May 2021"
    # A subtype inside a string or an array of the dictionary is no subtype of the object either.
    for first in (
        "/Info(/Subtype/Image)",
        "/Data[<</Subtype/Image>>]",
        "/Note<2F537562747970652F496D616765>",
    ):
        assert doctwill.load_bytes("form.pdf", fill_sign(first)).content == "4 May 2021", first


def test_a_picture_is_still_no_form():
    """The quick check keeps pictures out, also when their dictionary holds a form's subtype first."""
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]/Contents 4 0 R/Resources<</XObject<</Im0 5 0 R>>>>>>",
        stream("q 200 0 0 200 0 0 cm /Im0 Do Q"),
        stream(
            "BT (no text)Tj ET",
            "/PieceInfo<</Subtype/Form>>/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceGray/BitsPerComponent 8",
        ),
    ]
    doc = doctwill.load_bytes("scan.pdf", pdf(objects))
    assert doc.content == "" and doc.warnings == [
        "No text layer on page 1: only pictures. OCR may be required."
    ]


@pytest.mark.parametrize("call", ["0 TL/Fm0 Do", "0 TL /Fm0 Do", "q/Fm0 Do Q", "[]0 d/Fm0\nDo"])
def test_a_form_call_glued_to_the_operator_before_it_is_followed_on_a_large_page(call):
    """A page whose stream passes 256 KB is scanned for its text first; `TL/Fm0 Do` is legal and Adobe writes it."""
    path = "0 0 m 10.5 3.25 22.75 7.125 31 12 c 40 20 50 30 60 40 c f\n" * 4600
    assert len(path) > 256 * 1024
    objects = [
        "<</Type/Catalog/Pages 2 0 R>>",
        "<</Type/Pages/Kids[3 0 R]/Count 1>>",
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</XObject<</Fm0 5 0 R>>>>>>",
        stream(f"q 1 0 0 1 100 200 cm\n{path}Q\nq 0 g 0 G {call} Q"),
        stream(
            "BT /F 16 Tf 242 50 Td (NextPage.example)Tj ET",
            "/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>",
        ),
        FONT,
    ]
    doc = doctwill.load_bytes("drawing.pdf", pdf(objects))
    assert "NextPage.example" in doc.content, (call, doc.warnings)


SPACED = "BT /F 12 Tf 1 0 0 1 72 700 Tm (ga)Tj ET BT /F 12 Tf 1 0 0 1 91.5 700 Tm (te)Tj ET"
ONE = "BT /F 12 Tf 72 700 Td (one)Tj ET"
ONE_TWO = "/X0 Do BT /F 12 Tf 72 650 Td (two)Tj ET"


def showing(forms, pages):
    """Pages that show the same forms, /X0, /X1 and so on."""
    named = "".join(f"/X{n} {4 + n} 0 R" for n in range(len(forms)))
    have = f"/Resources<</Font<</F 3 0 R>>/XObject<<{named}>>>>"
    form = f"/Type/XObject/Subtype/Form/BBox[0 0 612 792]{have}"
    at = 4 + len(forms)
    kids = " ".join(f"{at + 2 * n} 0 R" for n in range(len(pages)))
    objects = ["<</Type/Catalog/Pages 2 0 R>>", f"<</Type/Pages/Kids[{kids}]/Count {len(pages)}>>", FONT]
    objects += [stream(body, form) for body in forms]
    for n, body in enumerate(pages):
        page = f"/Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {at + 2 * n + 1} 0 R{have}"
        objects += [f"<<{page}>>", stream(body)]
    return pdf(objects)


@pytest.mark.parametrize(
    ("forms", "one", "two"),
    [
        ([SPACED], ("/X0 Do", "ga te"), ("3 Tc /X0 Do", "gate")),
        ([SPACED], ("/X0 Do", "ga te"), ("145 Tz /X0 Do", "gate")),
        ([ONE, ONE_TWO], ("/X0 Do /X1 Do", "one two"), ("/X1 Do", "one two")),
    ],
    ids=["letter spacing", "scale", "a form in a form"],
)
def test_a_page_shows_a_form_in_its_own_way(forms, one, two):
    """A form takes the text state of the page that shows it, not of the page that was read before."""
    for pages in ([one], [two], [one, two], [two, one]):
        doc = doctwill.load_bytes("form.pdf", showing(forms, [page for page, _ in pages]))
        assert doc.content.split() == " ".join(text for _, text in pages).split()
