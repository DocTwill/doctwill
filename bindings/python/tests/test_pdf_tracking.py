"""Letters that a line spaces by moves of the pen stay one word.

A heading set with tracking may write its letters one by one, each a fifth of an
em after the other, and part its words further, by a space glyph or a wider
move. Two groups of gaps in one line: the smaller one spaces letters.
"""

import time

import doctwill
import pytest


def stream(data):
    return b"<</Length %d>>\nstream\n%s\nendstream" % (len(data), data)


def write(path, objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number, body in objects.items():
        offsets[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    start, size = len(out), max(objects) + 1
    out += b"xref\n0 1\n0000000000 65535 f \n"
    for number, offset in offsets.items():
        out += b"%d 1\n%010d 00000 n \n" % (number, offset)
    out += b"trailer\n<</Root 1 0 R/Size %d>>\nstartxref\n%d\n%%%%EOF\n" % (size, start)
    path.write_bytes(out)
    return path


HELVETICA = {5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"}
UNICODE = (
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap"
    b" /CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def"
    b" /CMapName /Adobe-Identity-UCS def /CMapType 2 def"
    b" 1 begincodespacerange <0000> <FFFF> endcodespacerange"
    b" 1 beginbfrange <0000> <00FF> <0000> endbfrange"
    b" 5 beginbfchar <516C> <516C> <5370> <5370> <7701> <7701> <7565> <7565>"
    b" <8A18> <8A18> endbfchar"
    b" endcmap CMapName currentdict /CMap defineresource pop end end"
)
# Two bytes a glyph, each code the Unicode of its letter.
WIDE = {
    5: b"<</Type/Font/Subtype/Type0/BaseFont/Wide/Encoding/Identity-H"
    b"/DescendantFonts[6 0 R]/ToUnicode 7 0 R>>",
    6: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/Wide/DW 600"
    b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>/FontDescriptor 8 0 R>>",
    7: stream(UNICODE),
    8: b"<</Type/FontDescriptor/FontName/Wide/Flags 32/FontBBox[0 -200 1000 900]"
    b"/ItalicAngle 0/Ascent 900/Descent -200/CapHeight 700/StemV 80>>",
}


def read(tmp_path, array, size=12, font=HELVETICA):
    content = b"BT /F1 %d Tf 72 700 Td [%s] TJ ET" % (size, array)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(content),
        **font,
    }
    return " ".join(doctwill.load(str(write(tmp_path / "line.pdf", objects))).content.split())


def tracked(words, letters, between, wide=False):
    """The words letter by letter, `letters` apart, parted by `between`."""

    def glyph(c):
        return b"<%04X>" % c if wide else b"(%s)" % bytes([c])

    return between.join(b"".join(b"%s-%d" % (glyph(c), letters) for c in word) for word in words)


HEADING = [b"INTRODUCTION", b"AND", b"METHODS"]


@pytest.mark.parametrize("letters", [180, 250, 400])
def test_letters_spaced_by_moves_stay_words_parted_by_spaces(tmp_path, letters):
    text = read(tmp_path, tracked(HEADING, letters, b"( )-850"))
    assert "INTRODUCTION AND METHODS" in text, text


def test_letters_spaced_by_moves_stay_words_parted_by_wider_moves(tmp_path):
    text = read(tmp_path, tracked(HEADING, 180, b" -1030"))
    assert "INTRODUCTION AND METHODS" in text, text


@pytest.mark.parametrize("letters", [120, 160, 200])
@pytest.mark.parametrize("word", [b"PROFILE", b"Wine-list", b"Ypres"])
def test_a_word_alone_in_its_array_can_have_its_letters_set_apart(tmp_path, word, letters):
    assert read(tmp_path, tracked([word], letters, b"")) == word.decode()


@pytest.mark.parametrize(
    ("array", "expected"),
    [(b"(a)-250(b)-250(c)-250(d)", "a b c d"), (b"(1)-160(2)-160(3)-160(4)", "1 2 3 4")],
)
def test_letters_a_blank_apart_and_digits_alone_are_no_word(tmp_path, array, expected):
    assert read(tmp_path, array) == expected


@pytest.mark.parametrize("letters", [120, 180, 250])
def test_a_number_and_its_separator_share_the_letter_spacing(tmp_path, letters):
    words = [b"call", b"555-0134"]
    assert read(tmp_path, tracked(words, letters, b"( )-%d" % letters)) == "call 555-0134"


def test_values_spaced_differently_from_their_label_stay_apart(tmp_path):
    data = tracked([b"Label"], 160, b"") + b"( )-160" + tracked([b"2345"], 400, b"")
    assert "2345" not in read(tmp_path, data)


@pytest.mark.parametrize("letters", [120, 180, 250])
def test_digits_stay_together_in_a_line_that_draws_its_blanks(tmp_path, letters):
    words = [b"Open", b"since", b"1994", b"in", b"Rome"]
    assert read(tmp_path, tracked(words, letters, b"( )-%d" % letters)) == "Open since 1994 in Rome"


def test_a_long_array_of_letters_set_apart_is_read_at_once(tmp_path):
    start = time.process_time()
    text = read(tmp_path, tracked([b"abcdefghij" * 10_000], 160, b""))
    assert time.process_time() - start < 10
    assert "abcdefghij" * 3 in text


def test_letters_of_a_font_with_two_bytes_a_glyph(tmp_path):
    text = read(tmp_path, tracked(HEADING, 180, b"<0020>-850", wide=True), font=WIDE)
    assert "INTRODUCTION AND METHODS" in text, text


@pytest.mark.parametrize(
    ("array", "words"),
    [
        # single letters one move apart may be words
        (b"(a)-250(b)-250(c)-250(d)", "a b c d"),
        # cells of a row in one array
        (b"(Total)-4000(1,234)-4000(5,678)", "Total 1,234 5,678"),
        # words parted by moves alone, as TeX writes them
        (b"(The)-333(office)-334(was)-333(open)-333(today)", "The office was open today"),
        # a kerned line that draws its spaces
        (b"(W)80(ords )-40(are )-30(k)20(erned )-50(here)", "Words are kerned here"),
        # moves of two sizes between letters, none of them clearly a word gap
        (b"(A)-180(B)-300(C)-180(D)-300(E)-180(F)", "A B C D E F"),
        # a leader of dots, signs and no letters
        (b"(Data)-300(.)-300(.)-300(.)-300(.)-300(.)-1500(1.2)", "Data . . . . . 1.2"),
        # a row of a font table: cells of signs at one pitch, a blank cell first
        (b"( )-651(+)-651(=)-651(~)-651(;)-651(:)-651(!)", "+ = ~ ; : !"),
        # cells of a row at one pitch, a space inside two of them
        (b"(1.9)-2000(2.1)-2000(2.1)-2000(1.8 - 2.0)-2000(2.0 - 2.2)", "1.9 2.1 2.1 1.8 - 2.0"),
        # cells of one digit, the last one further apart: numbers stay apart
        (b"(1)-2000(2)-2000(3)-2000(4)-6000(5)", "1 2 3 4 5"),
    ],
)
def test_moves_that_part_words_stay_spaces(tmp_path, array, words):
    assert words in read(tmp_path, array)


def test_letters_of_a_script_without_word_spaces_are_one_word_up_to_a_wider_move(tmp_path):
    # Han parts no words with spaces: letters at one pitch are a word that is set wider, as in
    # the "\u516c \u5370 \u7701 \u7565" of a letter. The heads of narrow columns are set so more rarely.
    heads = b"<516C>-2000<5370>-2000<7701>-2000<7565>-5000<8A18>"
    text = read(tmp_path, heads, font=WIDE)
    assert "\u516c\u5370\u7701\u7565 \u8a18" in text, text


# Helvetica with the widths of its letters a to o written out.
LETTERS = b"abcdefghijklmno"
WIDTHS = (556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556)
MEASURED = {
    5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
    b"/FirstChar 97/LastChar 111/Widths[%s]>>" % b" ".join(b"%d" % w for w in WIDTHS)
}


def test_tracked_letters_of_a_font_with_widths_stay_words(tmp_path):
    text = read(tmp_path, tracked([b"hello", b"ideal", b"model"], 200, b" -1100"), font=MEASURED)
    assert "hello ideal model" in text, text


def test_letters_set_at_one_pitch_are_cells(tmp_path):
    # a row of a table of glyphs: each letter in a cell 1.3 em wide and one
    # cell left blank, so the moves differ as the widths of the letters do
    width = dict(zip(LETTERS, WIDTHS))
    cells = b"abcdefghjklmno"
    array = b""
    for at, letter in enumerate(cells):
        array += b"(%s)" % bytes([letter])
        if at + 1 < len(cells):
            pitch = 2600 if letter == ord("h") else 1300
            array += b"-%d" % (pitch - width[letter])
    text = read(tmp_path, array, font=MEASURED)
    assert "a b c d e f g h j k l m n o" in text, text


def test_negative_tc_cancelled_by_tj_in_single_word_array(tmp_path):
    """InDesign/Acrobat small-caps headlines set negative `Tc` (e.g. `-0.385 Tc`
    at `1 Tf`) and cancel it with matching negative `TJ` moves (`-385`) inside
    single-word glyph-by-glyph arrays that contain no ASCII space glyph. The
    net visual gap is zero, so no intra-word spaces may be inserted, while a
    genuinely larger move (`-720`) still separates words."""
    content = (
        b"BT /F1 1 Tf -0.385 Tc 14.7 0 0 14.7 72 700 Tm "
        b"[(R)-385(A)-385(N)-381(G)-353(E)-385(R)-385(S)] TJ "
        b"14.7 0 0 14.7 72 670 Tm "
        b"[(T)-370(H)-377(E)-720(C)-385(A)-385(T)] TJ ET"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        ),
        4: stream(content),
        **HELVETICA,
    }
    text = " ".join(doctwill.load(str(write(tmp_path / "neg_tc.pdf", objects))).content.split())
    assert "RANGERS" in text, text
    assert "THE CAT" in text, text


@pytest.mark.parametrize("turn", [b"10 0 0 10", b"0 10 -10 0"])
def test_a_number_with_negative_tc_stays_whole_where_two_digits_need_no_move(tmp_path, turn):
    """A producer that moves the pen between the letters writes two of them in one string where the
    move would be the usual one. The others still undo the negative `Tc`, and a wide move parts words."""
    content = (
        b"BT /F1 1 Tf -0.116 Tc %s 72 600 Tm "
        b"[(4)-149(7)-67(22)-46(5)-163(-)-72(1)-75(9)] TJ "
        b"%s 172 600 Tm [(N)-90(o)-66(rt)-80(h)-420(p)-90(i)-67(er)] TJ ET" % (turn, turn)
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        ),
        4: stream(content),
        **HELVETICA,
    }
    text = " ".join(doctwill.load(str(write(tmp_path / "number.pdf", objects))).content.split())
    assert text == "47225-19 North pier", text


def test_negative_tc_tj_array_preserves_last_glyph_ink_edge(tmp_path):
    """When negative `Tc` is cancelled by `TJ` moves between interior glyphs,
    the final glyph has no following `TJ` offset, so its advance is shortened
    by `Tc`. The emitted span's right edge must still reach the final glyph's
    ink edge so an immediately following run (`R` after `ANGE`) is not split
    into `'RANGE RS'` by a phantom gap."""
    content = (
        b"BT /F1 1 Tf "
        b"21 0 0 21 72 700 Tm (R) Tj "
        b"-0.385 Tc 14.7 0 0 14.7 87.162 700 Tm [(A)-385(N)-385(G)-385(E)] TJ "
        b"0 Tc 14.7 0 0 14.7 128.822 700 Tm (R) Tj "
        b"14.7 0 0 14.7 139.435 700 Tm (S) Tj ET"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R>>>>>>"
        ),
        4: stream(content),
        **HELVETICA,
    }
    text = " ".join(doctwill.load(str(write(tmp_path / "neg_tc_edge.pdf", objects))).content.split())
    assert "RANGERS" in text, text


@pytest.mark.parametrize("mark, count, gap", [(b"V", 6, 180), (b"o", 11, 200), (b"T", 5, 160)])
def test_an_array_of_repeated_marks_alone_does_not_establish_word_tracking(tmp_path, mark, count, gap):
    """A run of identical marks is also a row of labels at fixed pitch. It has
    no second glyph width or word boundary to establish a tracked word."""
    text = read(tmp_path, tracked([mark * count], gap, b""))
    assert text.split() == [mark.decode()] * count


@pytest.mark.parametrize("word", [b"BOOKKEEPER", b"ILLNESS", b"FREE", b"ooooh"])
def test_repeated_letters_within_a_tracked_word_stay_together(tmp_path, word):
    assert read(tmp_path, tracked([word], 180, b"")) == word.decode()
