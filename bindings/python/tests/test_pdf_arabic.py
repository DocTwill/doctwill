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


@pytest.mark.parametrize("switch", [b"/Ink 9 Tf", b"/Plain 14 Tf", b"2 Tr 0.1 w"])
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


def test_reversed_chars_actual_text_arabic_ligature_and_hebrew_cells(tmp_path):
    """Chrome/Skia wraps visual-order RTL runs in `/ReversedChars BMC ... EMC`
    (ISO 32000-1 §14.8.2.3.2), mixing plain unshaped Arabic glyphs (`ءاد`),
    per-glyph `/Span<</ActualText ...>> BDC`, 2-char Lam-Alef ligatures (`لأ`),
    embedded LTR (`ISO 32000-1`), and glyph-by-glyph Hebrew table cells.
    Unshaped Arabic runs inside `/ReversedChars` must not lock `rtl_keep_order`
    backwards, mixed Arabic+Latin `/ReversedChars` lines must reverse to logical
    order, and Hebrew table cells inside `/ReversedChars` must reverse before
    table extraction reads `base_spans`."""
    cmap_chars = "תלאביפעادءرقتيوعمف206ISO31-.4,5 "
    table = [b"%d beginbfchar" % len(cmap_chars)]
    code_of = {}
    for idx, ch in enumerate(cmap_chars, 65):
        code_of[ch] = b"%02X" % idx
        table.append(b"<%02X><%04X>" % (idx, ord(ch)))
    table.append(b"endbfchar")
    font = (
        b"/Subtype/TrueType/BaseFont/ABCDEF+TestBidi/FirstChar 65/LastChar %d/Widths["
        % (64 + len(cmap_chars))
        + b"570 " * len(cmap_chars)
        + b"]/ToUnicode 7 0 R"
    )
    objects = {
        6: b"<</Type/Font" + font.replace(b"ABCDEF", b"ABCDFG") + b">>",
        7: stream(to_unicode(b"\n".join(table))),
    }

    def hx(s):
        return b"<" + b"".join(code_of[c] for c in s) + b">"

    def actual(text_str, glyph_ch, dx):
        utf16 = ("FEFF" + "".join(f"{ord(c):04X}" for c in text_str)).encode()
        return (
            b"/Span<</ActualText <"
            + utf16
            + b">>> BDC "
            + (b"%g 0 Td " % dx if dx else b"")
            + hx(glyph_ch)
            + b" Tj EMC "
        )

    # Line 1 (y=420): "2026" + /ReversedChars mixing non-ActualText unshaped
    # Arabic ("ءاد") with /ActualText Lam-Alef ("لأ") and per-glyph /ActualText ("ريرقت").
    line1 = (
        b"/Plain 12 Tf 1 0 0 1 60 420 Tm " + hx("2026") + b" Tj "
        b"/ReversedChars BMC 1 0 0 1 88 420 Tm "
        + hx(" ")
        + b" Tj "
        + b"7 0 Td "
        + hx("ء")
        + b" Tj 7 0 Td "
        + hx("ا")
        + b" Tj 7 0 Td "
        + hx("د")
        + b" Tj "
        + actual("لأ", "ا", 7)
        + b"7 0 Td "
        + hx("ا")
        + b" Tj 7 0 Td "
        + hx(" ")
        + b" Tj "
        + actual("ر", "ر", 7)
        + actual("ي", "ي", 7)
        + actual("ر", "ر", 7)
        + actual("ق", "ق", 7)
        + actual("ت", "ت", 7)
        + b"EMC "
    )
    # Line 2 (y=380): Embedded LTR ".ISO 32000-1" + /ReversedChars per-glyph
    # /ActualText Arabic (" رايعم قفو") with NO consecutive unshaped glyphs.
    line2 = (
        b"1 0 0 1 60 380 Tm " + hx(".ISO 32000-1") + b" Tj "
        b"/ReversedChars BMC 1 0 0 1 144 380 Tm "
        + hx(" ")
        + b" Tj "
        + actual("ر", "ر", 7)
        + actual("ا", "ا", 7)
        + actual("ي", "ي", 7)
        + actual("ع", "ع", 7)
        + actual("م", "م", 7)
        + b"7 0 Td "
        + hx(" ")
        + b" Tj "
        + actual("ق", "ق", 7)
        + actual("ف", "ف", 7)
        + actual("و", "و", 7)
        + b"EMC "
    )
    # Ruled 2x3 table (y=260..320, x=40..360) with Hebrew cells painted glyph-by-glyph
    # inside /ReversedChars and a numeric middle column (exact Chrome RTL table shape).
    grid = (
        b"ET q 0.5 w "
        b"40 260 320 60 re S "
        b"40 290 m 360 290 l S "
        b"145 260 m 145 320 l S "
        b"250 260 m 250 320 l S Q "
        b"BT /Plain 12 Tf "
    )
    # Row 1 (header, y=300): "ביבא" | "4,500" | "ליעפ"  (painted right-to-left)
    row1 = (
        b"/ReversedChars BMC 1 0 0 1 280 300 Tm "
        + hx("ב")
        + b" Tj "
        + b"".join(b"7 0 Td " + hx(c) + b" Tj " for c in "יבא לת")
        + b"EMC "
        b"1 0 0 1 175 300 Tm " + hx("4,500") + b" Tj "
        b"/ReversedChars BMC 1 0 0 1 65 300 Tm "
        + hx("ל")
        + b" Tj "
        + b"".join(b"7 0 Td " + hx(c) + b" Tj " for c in "יעפ")
        + b"EMC "
    )
    row2 = (
        b"/ReversedChars BMC 1 0 0 1 280 270 Tm "
        + hx("ב")
        + b" Tj "
        + b"".join(b"7 0 Td " + hx(c) + b" Tj " for c in "יבא")
        + b"EMC "
        b"1 0 0 1 175 270 Tm " + hx("2,150") + b" Tj "
        b"/ReversedChars BMC 1 0 0 1 65 270 Tm "
        + hx("ל")
        + b" Tj "
        + b"".join(b"7 0 Td " + hx(c) + b" Tj " for c in "יעפ")
        + b"EMC "
    )
    doc = doctwill.load(
        page(
            tmp_path / "reversed_chars_bidi.pdf",
            font,
            line1 + line2 + grid + row1 + row2,
            objects,
        )
    )
    out = doc.content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert "تقرير الأداء" in out, out
    assert "ريرقت" not in out, out
    assert "وفق معيار" in out, out
    assert "رايعم" not in out, out
    assert "תל אביב" in out, out
    assert "פעיל" in out, out
    assert "ביבא" not in out and "ליעפ" not in out, out


def test_touching_td_continuation_between_visual_rtl_tj_arrays_keeps_words_intact(tmp_path):
    """Ghostscript's `pdfwrite` splits long visual-order RTL lines into multiple
    `TJ` arrays separated by a touching same-baseline `tx 0 Td` right inside a
    word (e.g. `[... Horiz] TJ 114 0 Td [on Analytics ...] TJ`). Flushing and
    reordering each `TJ` independently splices Arabic words into the middle of
    `Horizon` (`Horiz ... on Analytics`); keeping the touching continuation in
    one buffer before UAX #9 reordering preserves the full line cleanly."""
    # Shaped Arabic Presentation Forms (visual order) + ASCII Latin "Horizon Analytics"
    # Visual line: "ﻰﻟإ ... ﺔﺒﺴﻨﺑ Horiz" + (touching Td) + "on ﺔﻛﺮﺷ ﺖﻌﻔﺗرا"
    # Logical line: "ارﺗﻔﻌﺖ ﺷﺮﻛﺔ Horizon ﺑﻨﺴﺒﺔ إﻟﻰ"
    cmap_chars = "ﻰﻟإﺔﺒﺴﻨﺑﺔﻛﺮﺷﺖﻌﻔﺗراHorizon "
    # Deduplicate while preserving order
    uniq = "".join(dict.fromkeys(cmap_chars))
    table = [b"%d beginbfchar" % len(uniq)]
    code_of = {}
    for idx, ch in enumerate(uniq, 65):
        code_of[ch] = b"%02X" % idx
        table.append(b"<%02X><%04X>" % (idx, ord(ch)))
    table.append(b"endbfchar")
    font = (
        b"/Subtype/TrueType/BaseFont/ABCDEF+GsBidi/FirstChar 65/LastChar %d/Widths[" % (64 + len(uniq))
        + b"500 " * len(uniq)
        + b"]/ToUnicode 7 0 R"
    )
    objects = {
        6: b"<</Type/Font" + font.replace(b"ABCDEF", b"ABCDFG") + b">>",
        7: stream(to_unicode(b"\n".join(table))),
    }

    def hx(s):
        return b"<" + b"".join(code_of[c] for c in s) + b">"

    part1 = "ﻰﻟإ ﺔﺒﺴﻨﺑ Horiz"  # 15 glyphs * 6.0pt = 90.0pt at 12pt
    part2 = "on ﺔﻛﺮﺷ ﺖﻌﻔﺗرا"
    shown = b"/Plain 12 Tf 1 0 0 1 40 380 Tm [" + hx(part1) + b"] TJ 90 0 Td [" + hx(part2) + b"] TJ"
    doc = doctwill.load(page(tmp_path / "gs_rtl_tj_split.pdf", font, shown, objects))
    out = doc.content.translate(dict.fromkeys(range(0x2066, 0x206A)))
    assert "Horizon" in out, out
    assert "Horiz " not in out and "إﻟﻰon" not in out, out
