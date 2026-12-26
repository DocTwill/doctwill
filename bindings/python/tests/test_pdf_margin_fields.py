"""Only fixed fields can act as running page furniture."""

import doctwill
import pytest
from test_pdf_forms import CROSS, HEAD, drawn, form, said_of, square, stream, text, word


def notice(path, value, *, readonly=True, y=30, pages=6, shared=False):
    words = [
        HEAD,
        *[(72, 690 - 14 * i, 10, f"Item {i} of the request requires a response.") for i in range(12)],
    ]
    more = {}
    if shared:
        children = " ".join(f"{20 + i} 0 R" for i in range(pages))
        more[18] = f"<</FT/Tx/T(Common)/V({value})/Ff {int(readonly)}/DA(/Helv 10 Tf 0 g)/Kids[{children}]>>"
    for i in range(pages):
        opts = f"/Ff {int(readonly)}/T(Note{i})"
        more[20 + i] = text(350, y, 185, value.format(i + 1), opts)
        if shared:
            more[20 + i] = f"<</Type/Annot/Subtype/Widget/Parent 18 0 R/F 4/Rect[350 {y} 535 {y + 16}]>>"
        more[100 + i] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>/Annots[{20 + i} 0 R]>>"
        )
    return form(path, words, [], pages=pages, more=more)


@pytest.mark.parametrize("y", [30, 736])
@pytest.mark.parametrize("readonly", [True, False])
@pytest.mark.parametrize("value", ["Draft for internal review", "Review copy", "Page {} of 6"])
def test_repeated_margin_fields_respect_editability(tmp_path, y, readonly, value):
    path = notice(tmp_path / "notices.pdf", value, readonly=readonly, y=y)
    doc = doctwill.load(path)
    expected = (0 if "{}" in value else 1) if readonly else 6
    assert doc.content.count(value.split()[0]) == expected, doc.content
    (item,) = doctwill.ingest(path)
    passages = " ".join(chunk["text"] for chunk in item.chunks)
    assert passages.count(value.split()[0]) == expected
    excerpts = " ".join(unit["excerpt"] for chunk in item.chunks for unit in chunk.units)
    if not readonly:
        # Search excerpts can repeat a stretch or share it between
        # identical answers. Count each page in the passage evidence.
        pages = {
            e["page"]
            for chunk in item.chunks
            for e in chunk["evidence"]
            if "span" in e and value.format(e["page"]) in chunk["text"][slice(*e["span"])]
        }
        assert pages == set(range(1, 7)), pages
        for n in range(1, 7):
            assert value.format(n) in doc.content and value.format(n) in excerpts
    else:
        assert excerpts.count(value.split()[0]) <= expected


def test_a_repeated_field_in_the_page_body_stays_content(tmp_path):
    path = notice(tmp_path / "body.pdf", "Ordinary answer", readonly=True, y=380)
    assert doctwill.load(path).content.count("Ordinary answer") == 6


@pytest.mark.parametrize("standalone", [True, False])
def test_shadow_boxes_beside_a_question_are_not_bullets(tmp_path, standalone):
    cmap = b"begincmap 1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar <6F> <2751> endbfchar endcmap"
    draws = word(72, 740, "Application", 14)
    if not standalone:
        draws += word(72, 698, "Permission?")
    for i, answer in enumerate(["Yes", "No"]):
        x, y = (72, 698 - 20 * i) if standalone else (164 + 62 * i, 698)
        draws += f"BT /Z 10 Tf {x} {y} Td (o) Tj ET\n" + word(x + 13, y, answer)
    own = {
        4: stream(draws.encode()),
        6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats/ToUnicode 40 0 R>>",
        40: stream(cmap),
    }
    content = doctwill.load(form(tmp_path / "choice.pdf", [], [], more=own)).content
    if standalone:
        assert "☐" not in content
    else:
        assert "☐ Yes" in content and "☐ No" in content, content


def late(path, kind, grid, field):
    cmap = b"begincmap 1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <6F> <2610> <6E> <2612> endbfchar endcmap"
    more = {6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats/ToUnicode 40 0 R>>", 40: stream(cmap)}
    lines = [
        "Include the invitation with this notice",
        "Send an additional message to the office",
        "Contact the other members in advance",
        "Mail one copy to the registrar",
    ]
    if field:
        more[24] = text(230, 451, 95, "Office")
        more[100] = (
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>/Annots[24 0 R]>>"
        )
    questions = ""
    marks = ""
    for i, line in enumerate(lines):
        y = 700 - i * 22
        x = 305 if kind == "trailing" else 72
        questions += word(72 if kind == "trailing" else 90, y, line)
        if kind == "shape":
            sign = square(x, y - 2) + (CROSS.format(x=x + 2, y=y, r=x + 8, t=y + 6) if i == 0 else "")
        else:
            sign = f"BT /Z 11 Tf {x} {y} Td ({'o' if i else 'n'}) Tj ET\n"
        marks += sign
    if grid:
        questions += "0.5 w " + "".join(f"70 {580 - 20 * i} m 360 {580 - 20 * i} l S " for i in range(-1, 4))
        questions += "".join(f"{x} 600 m {x} 520 l S " for x in (70, 220, 290, 360))
        for i, row in enumerate(
            [["Store", "Units", "Cost"], ["Water", "25", "72"], ["Heat", "11", "41"], ["Rent", "16", "534"]]
        ):
            for x, value in zip((78, 228, 298), row, strict=True):
                questions += word(x, 586 - i * 20, value, 10)
    # A column of trailing answers may have a Markdown rule below
    # its first row. Check the printed words and signs in row order.
    lines = drawn(path, questions + marks, more)
    return said_of(line for line in lines if not set(line) <= set("|-: "))


@pytest.mark.parametrize("kind", ["shape", "glyph", "trailing"])
@pytest.mark.parametrize(("grid", "field"), [(True, False), (False, False), (True, True)])
def test_a_late_column_of_boxes_stays_with_the_questions(tmp_path, kind, grid, field):
    found = late(tmp_path / "questions.pdf", kind, grid, field)
    if kind == "trailing":
        expected = "Include the invitation with this notice ☒ Send an additional message to the office ☐ Contact the other members in advance ☐ Mail one copy to the registrar ☐"
    else:
        expected = "☒ Include the invitation with this notice ☐ Send an additional message to the office ☐ Contact the other members in advance ☐ Mail one copy to the registrar"
    assert found.startswith(expected), found
    if field:
        assert "Office" in found
    assert found.count("☐") == 3 and found.count("☒") == 1
    if grid:
        assert "Water 25 72 Heat 11 41 Rent 16 534" in found


def test_widgets_of_one_shared_field_do_not_have_page_specific_answers(tmp_path):
    path = notice(tmp_path / "shared.pdf", "Office copy", shared=True, readonly=False)
    assert doctwill.load(path).content.count("Office copy") == 1
