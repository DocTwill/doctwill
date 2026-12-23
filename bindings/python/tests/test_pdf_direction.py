"""The direction of a line does not reverse each of its runs."""

import doctwill
import pytest
from test_pdf_characters import scan, stream, to_unicode
from test_pdf_mapping import composite, page, type3


def mapped(tmp_path, parts, *, reverse=False, invisible=False, gaps=False, mirror=False):
    """Each element is the ToUnicode destination of one glyph, in draw order."""
    font = composite(extra=b"/ToUnicode 7 0 R")
    table = [b"%d beginbfchar" % len(parts)]
    for i, part in enumerate(parts, 1):
        table.append(b"<%04x> <%s>" % (i, part.encode("utf-16-be").hex().encode()))
    table.append(b"endbfchar")
    cmap = stream(to_unicode(b"\n".join(table), width=2))
    codes = [b"%04x" % i for i in range(1, len(parts) + 1)]
    if gaps:
        groups = b"".join(b" " if part == " " else code for part, code in zip(parts, codes))
        shown = b"[<" + b"> -500 <".join(groups.split()) + b">] TJ"
    elif reverse:
        shown = b"250 0 Td [" + b" 1200 ".join(b"<" + c + b">" for c in codes) + b"] TJ"
    else:
        shown = b"<" + b"".join(codes) + b"> Tj"
    if invisible:
        shown = b"ET " + scan(400, 500) + b"BT /Ink 14 Tf 40 380 Td 3 Tr " + shown
    if mirror:
        shown = b"-1 0 0 1 220 180 Tm " + shown
    path = page(tmp_path / "line.pdf", font, shown, {7: cmap})
    doc = doctwill.load(path)
    return doc.content.strip().translate(dict.fromkeys(range(0x2066, 0x206A)))


@pytest.mark.parametrize(
    "text, expected",
    [
        ("םלוע םולש", "שלום עולם"),
        ("םלוע delta םולש", "שלום delta עולם"),
        ("םלוע Δέλτα םולש", "שלום Δέλτα עולם"),
        ("םלוע 12.34 םולש", "שלום 12.34 עולם"),
        ("سلام ١٢٣ عالم", "سلام ١٢٣ عالم"),
        ("سلام Oslo عالم", "سلام Oslo عالم"),
        ("prefix םולש suffix", "prefix שלום suffix"),
        ("prefix א suffix", "prefix א suffix"),
        ("םלוע กขค םולש", "שלום กขค עולם"),
        ("םלוע 日本語 םולש", "שלום 日本語 עולם"),
        ("םלוע KLM-24 םולש", "שלום KLM-24 עולם"),
        ("םלוע 2011/12 םולש", "שלום 2011/12 עולם"),
        ("םלוע םוֹלש", "שלוֹם עולם"),
        ("Αθήνα 123", "Αθήνα 123"),
    ],
)
def test_visual_order_preserves_embedded_words_and_numbers(tmp_path, text, expected):
    assert mapped(tmp_path, text) == expected


@pytest.mark.parametrize("middle", ["delta", "Θεός", "12.34", "one two", "日本語"])
def test_words_split_at_painted_gaps_keep_their_relative_order(tmp_path, middle):
    text = mapped(tmp_path, f"םלוע {middle} םולש", gaps=True)
    assert text.split() == f"שלום {middle} עולם".split()


def test_arabic_presentation_forms_supply_shaping_evidence(tmp_path):
    import unicodedata

    text = mapped(tmp_path, "ﻢﻟﺎﻋ Peter ١٢٣ ﻡﻼﺳ")
    assert unicodedata.normalize("NFKC", text) == "سلام ١٢٣ Peter عالم"


def test_a_logical_mapping_is_indivisible(tmp_path):
    text = mapped(tmp_path, ["عربي w", "o", "r", "d"])
    assert "عربي" in text
    assert "word" in text


def test_descending_positions_have_logical_order(tmp_path):
    assert mapped(tmp_path, "שלום", reverse=True) == "שלום"


def test_a_mirrored_text_matrix_advances_to_the_left(tmp_path):
    assert mapped(tmp_path, "שלום", mirror=True) == "שלום"


def test_unshaped_embedded_arabic_has_no_visual_order_signal(tmp_path):
    from test_pdf_mapping import embedded

    word = "سلام"
    gids = bytes.fromhex("0000 0001 0002 0003 0004")
    mapping = sorted((ord(c), i) for i, c in enumerate(word, 1))
    path = embedded(tmp_path / "nominal.pdf", gids, mapping, [b"x"] * 4, b"<0001000200030004> Tj")
    assert doctwill.load(path).content.strip() == word


def test_an_independently_drawn_mark_belongs_to_the_glyph_at_its_origin(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Orchid/ToUnicode 7 0 R/FirstChar 65/LastChar 68/Widths[600 600 600 0]"
    table = b"4 beginbfchar\n<41><05D2>\n<42><05D1>\n<43><05D0>\n<44><05B0>\nendbfchar"
    shown = b"(ABC) Tj 16.8 2 Td (D) Tj"
    doc = doctwill.load(page(tmp_path / "mark.pdf", font, shown, {7: stream(to_unicode(table))}))
    assert doc.content.strip() == "אְבג"


def test_invisible_ocr_is_not_visual_evidence(tmp_path):
    assert mapped(tmp_path, "שלום", invisible=True) == "שלום"


def test_one_arabic_ligature_among_separately_painted_letters(tmp_path):
    assert mapped(tmp_path, ["م", "لا", "س"]) == "سلام"


def test_empty_tounicode_continuations_do_not_repeat_the_glyph(tmp_path):
    assert mapped(tmp_path, ["", "", "נמל"]) == "נמל"


@pytest.mark.parametrize(
    "draw",
    [b"<000100020003> Tj", b"[<0001> -300 <0002> 200 <0003>] TJ"],
)
def test_explicit_empty_codes_can_continue_a_single_logical_word(tmp_path, draw):
    font = composite(extra=b"/ToUnicode 7 0 R")
    entries = b"3 beginbfchar\n<0001><>\n<0002><>\n<0003><0633064406270645>\nendbfchar"
    table = stream(to_unicode(entries, width=2))
    doc = doctwill.load(page(tmp_path / "whole.pdf", font, draw, {7: table}))
    assert doc.content.strip() == "سلام"
    assert not doc.warnings


def test_a_missing_code_is_not_an_explicit_continuation(tmp_path):
    font = composite(extra=b"/ToUnicode 7 0 R")
    entries = b"2 beginbfchar\n<0001><>\n<0003><0633064406270645>\nendbfchar"
    table = stream(to_unicode(entries, width=2))
    doc = doctwill.load(page(tmp_path / "missing.pdf", font, b"<000100020003> Tj", {7: table}))
    assert "سلام" in doc.content
    assert any("unreadable text" in w for w in doc.warnings)


@pytest.mark.parametrize("operator", [b"<%s%s> Tj", b"[<%s> 15 <%s>] TJ"])
def test_actualtext_is_already_in_logical_order(tmp_path, operator):
    # The font does not tell what its glyphs show.
    operator = operator % (b"0001" * 5, b"0001" * 10)
    replacement = "שלום κόσμε 1978".encode("utf-16-be").hex().encode()
    content = b"/Span <</ActualText <FEFF" + replacement + b">>> BDC " + operator + b" EMC"
    doc = doctwill.load(page(tmp_path / "replacement.pdf", composite(), content))
    assert doc.content.strip().translate(dict.fromkeys(range(0x2066, 0x206A))) == "שלום κόσμε 1978"


def test_a_single_byte_can_stand_for_a_whole_rtl_word(tmp_path):
    font = type3([b"word"]).replace(b"[600 ]", b"[2400]") + b"/ToUnicode 8 0 R"
    shape = stream(b"2400 0 d0 0 0 2300 700 re f")
    table = stream(to_unicode(b"1 beginbfchar\n<41> <05e905dc05d505dd>\nendbfchar"))
    doc = doctwill.load(page(tmp_path / "word.pdf", font, b"(A) Tj", {7: shape, 8: table}))
    # Its letters are large enough for a title.
    assert doc.content.strip("# \n") == "שלום"


def positioned(tmp_path, lines, rotate=0):
    """Show fixed-width runs. Each tuple gives a physical origin and paint-order characters."""
    from test_pdf_characters import array, codes, write

    signs = "".join(sorted({ch for _, _, word in lines for ch in word}))
    shown = b"BT /Ink 10 Tf\n" + b"".join(
        b"1 0 0 1 %d %d Tm " % (x, y) + codes(word, signs=signs, width=2) + b" Tj\n" for x, y, word in lines
    )
    cmap = stream(to_unicode(array(b" ", signs=signs, width=2), width=2))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Contents 4 0 R"
            b"/Rotate %d/Resources<</Font<</Ink 5 0 R>>>>>>" % rotate
        ),
        4: stream(shown + b"ET"),
        5: b"<</Type/Font" + composite(extra=b"/ToUnicode 6 0 R") + b">>",
        6: cmap,
    }
    path = write(tmp_path / "positioned.pdf", objects)
    doc = doctwill.load(path)
    return doc.content.strip().translate(dict.fromkeys(range(0x2066, 0x206A)))


@pytest.mark.parametrize("rotate", [0, 90, 180])
def test_name_and_decimal_in_a_rotated_hebrew_line(tmp_path, rotate):
    text = positioned(tmp_path, [(60, 150, "םלוע Anna 12.34 םולש")], rotate)
    assert "שלום Anna 12.34 עולם" in text


@pytest.mark.parametrize("rotate", [0, 90, 180, 270])
def test_upright_multi_span_line_on_rotated_page_keeps_order_and_spacing(tmp_path, rotate):
    """Upright (0-degree Tm) spans placed on a /Rotate 180 page must stay in
    their natural upright reading order just like on /Rotate 90 and /Rotate 270,
    rather than having their coordinates mirrored backwards and colliding."""
    text = positioned(
        tmp_path,
        [
            (60, 300, "םולש"),
            (110, 300, "hello"),
            (160, 300, "םלוע"),
            (60, 260, "second line"),
        ],
        rotate,
    )
    assert "שלוםעולם" not in text and "עולםשלום" not in text, text
    assert "hello" in text and "שלום" in text and "עולם" in text, text
    assert text.index("hello") < text.index("second line"), text


def test_numbers_stay_in_their_column_below_hebrew_headers(tmp_path):
    table = [
        (32, 295, "USD ריחמ"),
        (220, 295, "EUR םוכס"),
        (32, 270, "431.29"),
        (220, 270, "582.70"),
        (32, 245, "217.60"),
        (220, 245, "520.45"),
    ]
    text = positioned(tmp_path, table)
    assert all(text.count(word) == 1 for _, _, word in table[2:])
    assert "USD מחיר" in text and "EUR סכום" in text
    assert text.index("מחיר") < text.index("431.29") < text.index("217.60")
    assert text.index("סכום") < text.index("582.70") < text.index("520.45")


def test_right_aligned_list_preserves_the_number_of_each_item(tmp_path):
    rows = ["תלכת 123 .1", "בהז 456 .2", "םודא 789 .3"]
    text = positioned(tmp_path, [(360 - 6 * len(row), 345 - i * 24, row) for i, row in enumerate(rows)])
    assert text.index("תכלת") < text.index("זהב") < text.index("אדום")
    for n, (title, value) in enumerate([("תכלת", "123"), ("זהב", "456"), ("אדום", "789")], 1):
        assert any(line.startswith(f"{n}.") and title in line and value in line for line in text.splitlines())


@pytest.mark.parametrize(
    "visual, expected",
    [
        ("םלוע (Anna) םולש", "שלום (Anna) עולם"),
        ("םלוע 12,345.67 םולש", "שלום 12,345.67 עולם"),
        ("!םלוע ,םולש", "שלום, עולם!"),
        ("2025 םולש", "שלום 2025"),
        ("Score: םולש", "Score: שלום"),
    ],
)
def test_punctuation_and_the_first_strong_direction(tmp_path, visual, expected):
    assert mapped(tmp_path, visual) == expected


@pytest.mark.parametrize("alternate", [True, False])
def test_alternate_slots_are_not_evidence_of_arabic_shaping(tmp_path, alternate):
    from test_pdf_mapping import program

    font = composite(extra=b"/ToUnicode 10 0 R", descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap 9 0 R")
    desc = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>"
    glyphs = bytes.fromhex("0000 0001 0002 0003" if alternate else "0000 0001 0002 0002")
    table = b"3 beginbfchar\n<0001><0645>\n<0002><0628>\n<0003><0628>\nendbfchar"
    objects = {
        7: desc,
        8: stream(program([], [b"g1", b"g2", b"g3"])),
        9: stream(glyphs),
        10: stream(to_unicode(table, width=2)),
    }
    doc = doctwill.load(page(tmp_path / "forms.pdf", font, b"<000100020003> Tj", objects))
    assert doc.content.strip() == "مبب"


@pytest.mark.parametrize("label", ["AB 321-10", "日本語 555", "กรุงเทพ", "Αθήνα 12.345"])
def test_a_line_without_rtl_letters_does_not_change(tmp_path, label):
    assert mapped(tmp_path, label) == label


def test_arabic_indic_digits_inside_a_hebrew_line(tmp_path):
    assert mapped(tmp_path, "םלוע ١٢٣ םולש") == "שלום ١٢٣ עולם"


def test_each_arabic_letter_has_a_measured_origin(tmp_path):
    text = positioned(tmp_path, [(50, 140, "م"), (56, 140, "ا"), (62, 140, "ل"), (68, 140, "س")])
    assert text == "سلام"


def test_a_second_operand_does_not_prove_the_first_word_was_shaped(tmp_path):
    text = positioned(tmp_path, [(50, 140, "سلام"), (74, 140, " عالم")])
    assert text == "سلام عالم"


def test_zero_width_marks_before_their_bases_follow_the_glyph_origins(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Orchid/ToUnicode 7 0 R/FirstChar 65/LastChar 68/Widths[600 600 600 0]"
    table = b"4 beginbfchar\n<41><05D2>\n<42><05D1>\n<43><05D0>\n<44><05B0>\nendbfchar"
    doc = doctwill.load(page(tmp_path / "marked.pdf", font, b"(ABDC) Tj", {7: stream(to_unicode(table))}))
    assert doc.content.strip() == "אְבג"


@pytest.mark.parametrize("text", ["سلام عالم", "سلام Sarah عالم"])
def test_a_word_gap_does_not_prove_arabic_shaping(tmp_path, text):
    assert mapped(tmp_path, text, gaps=True) == text


def test_invisible_ocr_words_are_not_reordered_by_tj_advances(tmp_path):
    assert mapped(tmp_path, "שלום עולם", invisible=True, gaps=True) == "שלום עולם"


@pytest.mark.parametrize(
    "text, expected",
    [
        # Segoe UI has one glyph for both kinds of parentheses.
        (
            "mens \ufd3eDBA\ufd3f je nach Art \ufd3ez. B. Italien\ufd3f",
            "mens (DBA) je nach Art (z. B. Italien)",
        ),
        ("A rate of 5\u066a a year", "A rate of 5\u066a a year"),
        ("Pages \u0663\u0664 and 35", "Pages \u0663\u0664 and 35"),
    ],
)
def test_signs_of_arabic_do_not_turn_the_words_of_another_script(tmp_path, text, expected):
    assert mapped(tmp_path, text) == expected


def test_ornate_parentheses_stay_beside_arabic(tmp_path):
    text = mapped(tmp_path, "\ufd3eمالس\ufd3f")
    assert "سلام" in text and {"\ufd3e", "\ufd3f"} <= set(text)


def test_hebrew_lines_as_word_writes_them(tmp_path):
    """Pieces from right to left, each marked by itself. Some hold a few words, with a move after each blank."""
    line = "נגיפים| |(וירוסים)| |הינם |ממחוללי| |המחלה החקלאיים החשובים| |לנזקים קשים "
    letters = sorted(set(line) - {"|"})
    table = [b"%d beginbfchar" % len(letters)]
    table += [b"<%04x> <%04x>" % (i, ord(c)) for i, c in enumerate(letters, 1)] + [b"endbfchar"]
    blank, shown, x = b"%04x" % (letters.index(" ") + 1), b"ET ", 380
    for number, piece in enumerate(line.split("|")):
        x -= 4.8 * len(piece) + (1.1 * piece.count(" ") if len(piece) > 1 else 0)
        seen = piece[::-1].translate(str.maketrans("()", ")("))
        codes = b"".join(b"%04x" % (letters.index(c) + 1) for c in seen)
        if len(piece) > 1:
            codes = codes.replace(blank, blank + b">-137<")
        place = b"BT /Ink 8 Tf 1 0 0 1 %.2f 100 Tm [<%s>] TJ ET" % (x, codes)
        shown += b"/P <</MCID %d>> BDC %s EMC " % (number, place)
    font, cmap = composite(extra=b"/ToUnicode 7 0 R"), to_unicode(b"\n".join(table), width=2)
    text = doctwill.load(page(tmp_path / "word.pdf", font, shown + b"BT", {7: stream(cmap)})).content
    assert text.translate(dict.fromkeys(range(0x2066, 0x206A))).split() == line.replace("|", "").split()
