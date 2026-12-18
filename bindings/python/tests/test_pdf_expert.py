"""Adobe Expert variants with and without an explicit PDF encoding."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import cff_program, page, type3


@pytest.mark.parametrize("differences", [True, False])
@pytest.mark.parametrize(
    "names, expected",
    [
        ((b"sevenoldstyle", b"fiveoldstyle"), "75"),
        ((b"Lsmall", b"AEsmall"), "LÆ"),
        ((b"asuperior", b"onefitted"), "a1"),
        ((b"threesuperior", b"fourinferior"), "³₄"),
        ((b"oneoldstyle", b"commasuperior"), "1,"),
        ((b"registerserif", b"registersans"), "®®"),
        ((b"copyrightserif", b"copyrightsans"), "©©"),
        ((b"trademarkserif", b"trademarksans"), "™™"),
        ((b"dotlessj", b"j"), "ȷj"),
        ((b"Alpha", b"uni0E01"), "Αก"),
        ((b"uni65E5", b"uni672C"), "日本"),
    ],
)
def test_expert_variants_use_their_names_at_arbitrary_slots(tmp_path, differences, names, expected):
    font = b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R"
    if differences:
        font += b"/Encoding<</Differences[80/" + b"/".join(names) + b"]>>"
    data = stream(cff_program(names=names), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    doc = doctwill.load(page(tmp_path / "expert.pdf", font, b"(PQ) Tj", {7: descriptor, 8: data}))
    assert doc.content.strip() == expected
    assert not doc.warnings


@pytest.mark.parametrize("names", [(b"bracelefttp", b"bracerightbt"), (b"uniF761", b"uF0200")])
def test_a_private_code_is_unreadable_without_further_information(tmp_path, names):
    font = type3(names)
    ink = stream(b"600 0 d0 0 0 300 700 re f")
    doc = doctwill.load(page(tmp_path / "parts.pdf", font, b"(AB) Tj", {7: ink}), estimate_ocr=True)
    assert not doc.content.strip()
    assert doc.metadata["ocr_candidates"] == 1
    assert any("Page 1" in w and "Ink" in w and "2 glyphs" in w for w in doc.warnings)


def test_embedded_parts_of_a_delimiter_cannot_be_read_as_letters(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R"
    data = stream(cff_program(names=(b"bracketlefttp", b"bracketleftbt")), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    doc = doctwill.load(page(tmp_path / "pieces.pdf", font, b"(PQ) Tj", {7: descriptor, 8: data}))
    assert not doc.content.strip()
    assert any("Orchid" in w and "2 glyphs" in w for w in doc.warnings)


def test_explicit_unicode_beats_a_private_name_or_an_expert_variant(tmp_path):
    font = type3([b"braceex", b"Asmall"]) + b"/ToUnicode 8 0 R"
    ink = stream(b"600 0 d0 0 0 300 700 re f")
    mapping = stream(to_unicode(b"2 beginbfchar\n<41><03A6>\n<42><03A9>\nendbfchar"))
    doc = doctwill.load(page(tmp_path / "mapped.pdf", font, b"(AB) Tj", {7: ink, 8: mapping}))
    assert doc.content.strip() == "ΦΩ"
    assert not doc.warnings
