"""Joining evidence belongs to a single face, size and paint operation."""

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode
from test_pdf_mapping import page


def simple(tmp_path, shown, letters="ديج قثرةويسنم", extra=b""):
    # B and J both map to yeh. In a joined run B follows dal and
    # J follows tha in reading order. A repeated mapping alone is ambiguous.
    table = [b"%d beginbfchar" % len(letters)]
    for i, c in enumerate(letters, 65):
        table.append(b"<%02X><%04X>" % (i, ord(c)))
    table.append(b"endbfchar")
    font = (
        b"/Subtype/TrueType/BaseFont/ABCDEF+Olive/FirstChar 65/LastChar %d/Widths[" % (64 + len(letters))
        + b"570 " * len(letters)
        + b"]/ToUnicode 7 0 R"
        + extra
    )
    objects = {
        6: b"<</Type/Font" + font.replace(b"ABCDEF", b"ABCDFG") + b">>",
        7: stream(to_unicode(b"\n".join(table))),
    }
    doc = doctwill.load(page(tmp_path / "forms.pdf", font, shown, objects))
    return doc.content.lstrip("# ").translate(dict.fromkeys(range(0x2066, 0x206A))).split()


@pytest.mark.parametrize("operator", [b"(ABACDHEJFI) Tj", b"[(ABACDHEJFI)] TJ"])
def test_forms_in_one_show_also_resolve_an_earlier_word(tmp_path, operator):
    assert simple(tmp_path, b"(LM) Tj 0 -45 Td " + operator) == ["من", "وثيقة", "جديد"]


@pytest.mark.parametrize("gap", [b"-6 (D) 4", b"-700"])
def test_numbers_between_all_letters_do_not_hide_the_forms(tmp_path, gap):
    shown = b"[(A) -8 (B) 9 (A) -8 (C) " + gap + b" (H) -3 (E) 7 (J) -8 (F) 2 (I)] TJ"
    assert simple(tmp_path, b"(LM) Tj 0 -45 Td " + shown) == ["من", "وثيقة", "جديد"]


def test_letters_of_two_words_are_not_neighbours(tmp_path):
    assert simple(tmp_path, b"[(AB) -700 (AJ) -700 (FA)] TJ") == ["دي", "دي", "ثد"]


@pytest.mark.parametrize("switch", [b"/Ink 9 Tf", b"/Plain 14 Tf", b"2 Tr"])
def test_style_variants_in_separate_shows_are_not_joining_evidence(tmp_path, switch):
    assert simple(tmp_path, b"(CABA) Tj 0 -45 Td " + switch + b" (IFJEH) Tj") == ["جديد", "وثيقة"]


@pytest.mark.parametrize("alias", ["ـ", "٢", "ي"])
def test_two_aliases_between_identical_neighbours(tmp_path, alias):
    assert simple(tmp_path, b"(CABADCAJA) Tj", "د" + alias + "ج قثرةو" + alias) == [
        "جد" + alias + "د",
        "جد" + alias + "د",
    ]


def test_explicit_style_names_in_one_face_are_not_joining_forms(tmp_path):
    style = b"/Encoding<</Differences[66/uni064A 74/uni064A.bold]>>"
    assert simple(tmp_path, b"(CABADIFJEH) Tj", extra=style) == ["جديد", "وثيقة"]


@pytest.mark.parametrize("alias", ["ـ", "٢"])
def test_nonletters_do_not_show_joining_even_in_different_contexts(tmp_path, alias):
    assert simple(tmp_path, b"(CABADIFJEH) Tj", "د" + alias + "ج قثرةو" + alias) == [
        "جد" + alias + "د",
        "وث" + alias + "قة",
    ]


def test_invisible_forms_do_not_vote_on_visible_text(tmp_path):
    assert simple(tmp_path, b"(CABA) Tj 0 -45 Td 3 Tr (ABACDHEJFI) Tj")[0] == "جديد"


def test_painted_words_decrease_but_letters_advance_inside_each_word(tmp_path):
    shown = (
        b"1 0 0 1 120 380 Tm (DLM) Tj "
        b"1 0 0 1 96 380 Tm (NOP) Tj "
        b"1 0 0 1 56 380 Tm (ABACD) Tj "
        b"1 0 0 1 56 320 Tm (ABACDHEJFI) Tj"
    )
    assert simple(tmp_path, shown, "ديج قثرةويسنمOak")[:3] == ["من", "Oak", "جديد"]
