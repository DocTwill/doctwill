"""Words of PDF pages: the text says what the glyphs on the page show."""

import re

import doctwill
import pytest
from test_pdf_characters import scan


def stream(data, entries=b""):
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (entries, len(data), data)


def write(path, objects):
    """Write numbered objects. The first one is the catalog."""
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


FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"


def page(path, contents, objects=None, resources=b"", fonts=b""):
    """One page that shows `contents` (one stream, or several in a row)."""
    if isinstance(contents, bytes):
        contents = [contents]
    first = 10
    refs = b" ".join(b"%d 0 R" % (first + i) for i in range(len(contents)))
    all_objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents[%s]"
        b"/Resources<</Font<</F1 5 0 R%s>>%s>>>>" % (refs, fonts, resources),
        5: FONT,
    }
    all_objects |= {first + i: stream(c) for i, c in enumerate(contents)}
    all_objects |= objects or {}
    return write(path, dict(sorted(all_objects.items())))


def text(x, y, s, size=9):
    return b"BT /F1 %d Tf %d %d Td (%s) Tj ET\n" % (size, x, y, s)


INTRO = text(72, 700, b"Rainfall stayed low through the dry months of the year.", 10)
CHART = (
    text(72, 640, b"Rainfall by Month")
    + b"0 0 1 RG 80 540 m 300 600 l S\n"
    + text(80, 520, b"2021", 7)
    + text(300, 520, b"2022", 7)
    + text(72, 500, b"Note: Values are monthly means.", 7)
    + text(72, 490, b"Source: Harbor Weather Office", 7)
)
CHART_WORDS = [
    "Rainfall by Month",
    "2021",
    "2022",
    "Note: Values are monthly means.",
    "Source: Harbor Weather Office",
]


def content(path):
    return " ".join(doctwill.load(path).content.split())


@pytest.mark.parametrize(
    "mark",
    [
        b"/Figure <</ActualText ( )/MCID 1>> BDC",
        b"/Figure<</ActualText()/MCID 1>>BDC",
        b"/Span <</ActualText <FEFF200B>>> BDC",
        b"/Span <</ActualText (\\376\\377\\000\\011)>> BDC",
        b"/Span <</Lang (en)/ActualText <FEFF00A0 0020>/E (x)>> BDC",
        b"/Span <</ActualText (\\000)>> BDC",
    ],
)
def test_blank_replacement_text_does_not_hide_glyphs_that_show(tmp_path, mark):
    path = page(tmp_path / "chart.pdf", INTRO + mark + b"\n" + CHART + b"EMC\n")
    got = content(path)
    for words in CHART_WORDS:
        assert words in got, (mark, got)
    assert "Rainfall stayed low" in got


def test_blank_replacement_text_in_a_form_and_over_several_streams(tmp_path):
    form = stream(
        b"/Figure <</ActualText ( )>> BDC\n" + CHART + b"EMC",
        b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 5 0 R>>>>",
    )
    path = page(tmp_path / "form.pdf", INTRO + b"/X Do\n", {7: form}, b"/XObject<</X 7 0 R>>")
    assert all(words in content(path) for words in CHART_WORDS)
    # The marked sequence opens in one content stream and closes in the next.
    path = page(tmp_path / "split.pdf", [INTRO + b"/Figure <</ActualText ( )>> BDC\n", CHART + b"EMC\n"])
    assert all(words in content(path) for words in CHART_WORDS)


def test_replacement_text_that_says_something_stays(tmp_path):
    # A real replacement, however short, is the author's reading of the glyphs.
    path = page(
        tmp_path / "real.pdf", INTRO + b"/Span <</ActualText (fi)>> BDC\n" + text(72, 600, b"X") + b"EMC\n"
    )
    got = content(path)
    assert "fi" in got and " X" not in got
    # A blank replacement over a space is still a space.
    space = b"BT /F1 9 Tf 72 600 Td (word) Tj /Span <</ActualText <FEFF2002>>> BDC ( ) Tj EMC (next) Tj ET\n"
    assert "word next" in content(page(tmp_path / "space.pdf", INTRO + space))


def test_replacements_that_name_a_hyphen_or_a_space_stay(tmp_path):
    # A soft hyphen over the hyphen of a broken word, and a no-break space
    # over a space glyph, say what these glyphs are.
    broken = (
        b"BT /F1 9 Tf 72 600 Td (The infor) Tj /Span <</ActualText <FEFF00AD>>> BDC (-) Tj EMC ET\n"
        b"BT /F1 9 Tf 72 589 Td (mation was new.) Tj ET\n"
    )
    got = content(page(tmp_path / "broken.pdf", INTRO + broken))
    assert "information" in got and "infor-" not in got
    nbsp = (
        b"BT /F1 9 Tf 72 560 Td (Total) Tj /Span <</ActualText <FEFF00A0>>> BDC ( ) Tj EMC (assets) Tj ET\n"
    )
    assert "Total assets" in content(page(tmp_path / "nbsp.pdf", INTRO + nbsp))


def test_blank_replacement_around_a_form_counts_its_glyphs(tmp_path):
    resources = b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F1 5 0 R>>>>"
    chart = {7: stream(CHART, resources)}
    marked = INTRO + b"/Figure <</ActualText ( )>> BDC /X Do EMC\n"
    got = content(page(tmp_path / "around.pdf", marked, chart, b"/XObject<</X 7 0 R>>"))
    assert all(words in got for words in CHART_WORDS)
    # A form of nothing but a space shows no words, whatever its replacement says.
    space = {7: stream(b"BT /F1 9 Tf 72 600 Td ( ) Tj ET 72 590 m 300 590 l S", resources)}
    marked = INTRO + b"/Span <</ActualText (wide)>> BDC /X Do EMC\n"
    assert "wide" not in content(page(tmp_path / "space.pdf", marked, space, b"/XObject<</X 7 0 R>>"))


def test_blank_replacement_over_glyphs_that_do_not_show_stays(tmp_path):
    hidden = b"/Span <</ActualText ( )>> BDC\nBT 3 Tr /F1 9 Tf 72 600 Td (Hidden words) Tj ET\nEMC\n"
    assert "Hidden" not in content(page(tmp_path / "hidden.pdf", INTRO + hidden))


def test_a_page_that_shows_pdf_syntax_keeps_it(tmp_path):
    # The same bytes inside a shown string are text, not a marked sequence.
    shown = text(72, 600, b"Write /ActualText ( ) >> BDC to mark it")
    assert "/ActualText ( ) >> BDC" in content(page(tmp_path / "syntax.pdf", INTRO + shown))


# Words that the file writes one by one.

# Advance widths of Helvetica in thousandths of an em, from its metrics.
HELVETICA = {
    **dict.fromkeys("abdeghnopqu0123456789\xe9", 556),
    **dict.fromkeys("ckvxyzJ", 500),
    **dict.fromkeys("fit", 278),
    **dict.fromkeys("ijl", 222),
    **dict.fromkeys("ABEKPSVXY", 667),
    **dict.fromkeys("CDHNRU", 722),
    **dict.fromkeys("FTZ", 611),
    **dict.fromkeys("GOQ", 778),
    "I": 278,
    "(": 333,
    ")": 333,
    "L": 556,
    "M": 833,
    "W": 944,
    "m": 833,
    "r": 333,
    "s": 500,
    "w": 722,
}


def one_by_one(words, y, size=8, gaps=(0.19, 0.22), tc=-0.025, scaled=False):
    """A line whose words are strings of their own, the pen moved on after
    each of them by the next of `gaps` (in em) and no space drawn. The library
    takes a move of 0.22 em for a space and misses one of 0.19 em, as on the
    pages of producers that write words one by one with moves that differ a
    little. Scaled lines set the font at size 1 inside a matrix, as many
    journal front pages do."""
    unit = 1 if scaled else size
    if scaled:
        out = [b"q %d 0 0 %d 72 %d cm BT /F1 1 Tf %.4f Tc 0 0 Td " % (size, size, y, tc)]
    else:
        out = [b"BT /F1 %d Tf %.4f Tc 72 %d Td " % (size, tc * size, y)]
    for i, word in enumerate(words):
        width = sum(HELVETICA[c] for c in word.decode("latin-1")) / 1000
        gap = gaps[i % len(gaps)]
        out.append(b"(%s) Tj %.4f 0 Td " % (word, (width + tc * len(word) + gap) * unit))
    out.append(b"ET Q\n" if scaled else b"ET\n")
    return b"".join(out)


def glyph_by_glyph(word_gaps, y, size=10):
    """A line drawn one glyph at a time: each glyph is followed by the move in
    em that is given with it (a kern inside a word, a gap after it)."""
    out = [b"BT /F1 %d Tf 72 %d Td " % (size, y)]
    for glyph, move in word_gaps:
        width = HELVETICA[glyph.decode("latin-1")] / 1000
        out.append(b"(%s) Tj %.4f 0 Td " % (glyph, (width + move) * size))
    out.append(b"ET\n")
    return b"".join(out)


def spelled(word, inside, after):
    """The glyphs of a word with the same move after each, and `after` after the last."""
    return [(bytes([c]), inside) for c in word[:-1]] + [(word[-1:], after)]


SENTENCE = b"This research is jointly funded by the regional council"


@pytest.mark.parametrize("scaled", [False, True])
def test_words_written_one_by_one_stay_apart(tmp_path, scaled):
    path = page(tmp_path / "words.pdf", one_by_one(SENTENCE.split(), 700, scaled=scaled))
    assert SENTENCE.decode() in doctwill.load(path).content


def test_words_of_other_languages_written_one_by_one_stay_apart(tmp_path):
    words = b"les fonds viennent de la r\xe9gion et de la commune".split()
    path = page(tmp_path / "fr.pdf", one_by_one(words, 700, size=9, gaps=(0.2, 0.23), tc=0))
    assert "les fonds viennent de la région et de la commune" in doctwill.load(path).content


def test_words_before_numbers_stay_apart(tmp_path):
    line = one_by_one([b"Sales", b"rose", b"in", b"2023", b"and", b"2024"], 700, size=10, tc=0)
    path = page(tmp_path / "year.pdf", line)
    assert "Sales rose in 2023 and 2024" in doctwill.load(path).content


def test_kerned_and_tracked_letters_stay_words(tmp_path):
    # Pairs moved closer or a little apart inside a word, and capitals that
    # all stand the same way apart, are no words of their own.
    kerned = glyph_by_glyph(
        [(b"W", -0.08), (b"a", 0), (b"v", 0), (b"e", 0.278)]
        + [(b"T", -0.07), (b"o", 0), (b"d", 0), (b"a", 0), (b"y", 0.278)]
        + [(b"o", 0.06), (b"f", 0.06), (b"t", 0), (b"e", 0), (b"n", 0)],
        700,
    )
    tracked = glyph_by_glyph(spelled(b"TRACKED", 0.12, 0.6) + spelled(b"HEADING", 0.12, 0), 650)
    content = doctwill.load(page(tmp_path / "kerned.pdf", kerned + tracked)).content
    assert "Wave Today often" in content
    assert "TRACKED HEADING" in content


CJK = (
    b" /F2 6 0 R",
    {
        6: b"<</Type/Font/Subtype/Type0/BaseFont/KozGoPr6N-Regular/Encoding/Identity-H"
        b"/DescendantFonts[7 0 R]/ToUnicode 8 0 R>>",
        7: b"<</Type/Font/Subtype/CIDFontType0/BaseFont/KozGoPr6N-Regular/DW 1000"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>",
        8: stream(
            b"/CIDInit/ProcSet findresource begin 12 dict begin begincmap"
            b" /CMapName/Adobe-Identity-UCS def /CMapType 2 def"
            b" 1 begincodespacerange <0000><FFFF> endcodespacerange"
            b" 4 beginbfchar <0001><7814> <0002><7A76> <0003><8CC7> <0004><91D1> endbfchar"
            b" endcmap CMapName currentdict/CMap defineresource pop end end"
        ),
    },
)


def test_scripts_without_spaces_get_none(tmp_path):
    # The middle two characters stand a little further apart than the others.
    moves = (10, 11.2, 10, 10)
    glyphs = b"".join(b"<000%d> Tj %.1f 0 Td " % (i, m) for i, m in zip(range(1, 5), moves))
    content = b"BT /F2 10 Tf 72 700 Td " + glyphs + b"ET\n" + one_by_one(SENTENCE.split(), 650)
    fonts, objects = CJK
    path = page(tmp_path / "cjk.pdf", content, objects, fonts=fonts)
    text = doctwill.load(path).content
    assert "研究資金" in text
    assert SENTENCE.decode() in text


def font_with_space(space):
    """Helvetica whose space glyph is `space` thousandths of an em wide: the
    library takes a move of the pen narrower than half of it for no space."""
    widths = b" ".join(b"%d" % (space if c == 32 else HELVETICA.get(chr(c), 556)) for c in range(32, 123))
    return (
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
        b"/FirstChar 32/LastChar 122/Widths[%s]>>" % widths
    )


def moved_words(words, move, space, y=700):
    """Words in one TJ with a move of `move` em between them, after a line
    whose spaces stand `space` em apart, both set in a font whose space glyph
    is a full em wide."""
    tw = (space - 1) * 10
    line = b"(All dry fields stayed near the year end of months.) Tj ET\n"
    out = b"BT /F2 10 Tf %.2f Tw 72 %d Td " % (tw, y + 40) + line
    out += b"BT /F2 10 Tf 0 Tw 72 %d Td [" % y
    out += (b" -%d " % round(move * 1000)).join(b"(%s)" % w for w in words)
    return out + b"] TJ ET\n"


MOVED = [b"Rainfall", b"stayed", b"near", b"the", b"dry", b"months", b"of", b"the", b"year"]


def test_moves_that_the_library_takes_into_a_width_part_words(tmp_path):
    # The library adds a move narrower than half its space to the width of
    # the glyph before it; the words still stand a space apart on the page.
    content = moved_words(MOVED, 0.2, 0.2)
    path = page(tmp_path / "moved.pdf", content, {6: font_with_space(1000)}, fonts=b"/F2 6 0 R")
    assert "Rainfall stayed near the dry months of the year" in doctwill.load(path).content


def test_moves_wider_than_the_spaces_part_words(tmp_path):
    content = moved_words(MOVED, 0.45, 0.25)
    path = page(tmp_path / "wide.pdf", content, {6: font_with_space(1000)}, fonts=b"/F2 6 0 R")
    assert "Rainfall stayed near the dry months of the year" in doctwill.load(path).content


def test_moves_much_narrower_than_the_spaces_stay(tmp_path):
    # A move of a tenth of an em where the page's spaces are a third: kerning.
    words = [b"Rain", b"fall"]
    content = moved_words(words, 0.1, 0.33)
    path = page(tmp_path / "kern.pdf", content, {6: font_with_space(1000)}, fonts=b"/F2 6 0 R")
    assert "Rainfall" in doctwill.load(path).content


def test_many_or_odd_moves_end_cleanly(tmp_path):
    # Many one-letter strings on one line, and moves that no page makes.
    many = b"BT /F1 6 Tf 20 700 Td " + b"(a) Tj 4.5 0 Td " * 25_000 + b"ET\n"
    odd = b"BT /F1 8 Tf 72 600 Td (ab) Tj 1e38 0 Td (cd) Tj -1e38 0 Td (ef) Tj 0 0 Td (gh) Tj ET\n"
    doctwill.load(page(tmp_path / "odd.pdf", [many, odd]))


def digits_without_width(x, y, digits, size=14):
    """Digits as producers draw them that take the width of every glyph back
    with the character spacing and place each glyph by itself: the first by a
    string of its own, the next ones by moves of their width."""
    width = HELVETICA["0"] / 1000 * size
    first, rest = digits[:1], digits[1:]
    out = [b"BT /F1 %d Tf %.3f Tc %d %d Td (%s) Tj %.3f 0 Td [" % (size, -width, x, y, first, width)]
    out.append(b" -556 ".join(b"(%s)" % bytes([d]) for d in rest))
    out.append(b"] TJ 0 Tc ET\n")
    return b"".join(out)


def numbers(words):
    return re.findall(r"\d+(?:\.\d+)?", words)


def test_points_that_the_page_does_not_draw_go(tmp_path):
    # The library sees a run 4 without width and a run 76 half an em after it,
    # and takes them for an amount in two boxes: 4.76. The page draws 476,
    # with no point anywhere.
    lines = text(72, 700, b"Ruling", 14) + digits_without_width(130, 700, b"476")
    lines += text(160, 700, b"of the court", 14)
    lines += text(72, 680, b"Ruling", 14) + digits_without_width(130, 680, b"97")
    lines += text(160, 680, b"was upheld", 14)
    found = numbers(content(page(tmp_path / "ruling.pdf", lines)))
    assert [n for n in found if "." in n] == []
    assert "".join(found) == "47697"


def test_numbers_in_cells_side_by_side_stay_apart(tmp_path):
    # A year, a month and a day in three cells: no decimal number.
    rows = b"".join(
        text(100, y, b"109", 10) + text(126, y, b"01", 10) + text(146, y, b"%02d" % day, 10)
        for y, day in ((700, 6), (680, 17))
    )
    words = content(page(tmp_path / "dates.pdf", rows))
    assert numbers(words) == ["109", "01", "06", "109", "01", "17"]


COURIER = b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>"


def test_points_that_the_page_draws_stay(tmp_path):
    # A point in proportional and in monospaced type, and cents written into
    # a box of their own after a point that the page draws.
    lines = text(72, 700, b"Rate 4.76 percent", 10)
    lines += b"BT /F2 10 Tf 72 680 Td (Rate 4.76 percent) Tj ET\n"
    lines += text(72, 660, b"123", 10) + text(92, 660, b".", 10) + text(98, 660, b"45", 10)
    path = page(tmp_path / "points.pdf", lines, {6: COURIER}, fonts=b"/F2 6 0 R")
    words = content(path)
    assert words.count("Rate 4.76 percent") == 2
    assert re.search(r"123 ?\. ?45", words)


def test_standard14_non_ascii_and_differences_use_afm_widths(tmp_path):
    """Standard-14 fonts omitting /Widths must resolve Adobe Core-14 AFM widths
    for non-ASCII WinAnsi/MacRoman/Standard and /Differences glyphs (such as
    /ellipsis, /Eacute, /Ntilde, /eacute, /iacute, /oacute) so same-line Td
    continuations neither insert spaces nor split words."""
    times_diff_enc = (
        b"<</Type/Encoding/Differences[133/ellipsis 201/Eacute 209/Ntilde 233/eacute 237/iacute 243/oacute]>>"
    )
    times_font = b"<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding 7 0 R>>"
    lines = (
        b"BT /F2 10 Tf 50 700 Td (\x85\x85\x85\x85\x85\x85 domicili) Tj 95.84 0 Td (o actual) Tj ET\n"
        b"BT /F2 10 Tf 50 670 Td (B\xc9JAR PE\xd1ARANDA DE BRAC) Tj 139.17 0 Td (AMONTE) Tj ET\n"
        b"BT /F2 10 Tf 50 640 Td (t\xedtulo est\xe9 a disp) Tj 65.28 0 Td (osici\xf3n) Tj ET\n"
    )
    path = page(
        tmp_path / "std14_diff_widths.pdf",
        lines,
        {6: times_font, 7: times_diff_enc},
        fonts=b"/F2 6 0 R",
    )
    out = doctwill.load(path).content
    assert "domicilio actual" in out, out
    assert "BRACAMONTE" in out, out
    assert "disposición" in out, out


def test_scaled_1tf_glyph_by_glyph_td_batches_upright_rotated_and_shadow(tmp_path):
    """Producers like ArcGIS/Illustrator/Cairo set `/F 1 Tf` with a scaled `Tm`
    and step each glyph with `tx 0 Td`. Intra-word `Td` moves must batch into
    intact spans so upright words, 90-degree rotated labels, and drop-shadow
    duplicates do not shatter into 1-char spans or leave `i`/`l`/`t` ghosts."""

    def td_word(text_bytes, tm, kerns=None):
        kerns = kerns or {}
        extra_widths = {"-": 333, " ": 278}
        ops = [b"BT /F1 1 Tf %b Tm" % tm]
        for i, byte in enumerate(text_bytes):
            ch = chr(byte)
            ops.append(b"(%b) Tj" % bytes([byte]))
            if i + 1 < len(text_bytes):
                w = HELVETICA.get(ch, extra_widths.get(ch, 556)) / 1000.0 + kerns.get(i, 0.0)
                ops.append(b"%.5f 0 Td" % w)
        ops.append(b"ET\n")
        return b" ".join(ops)

    # 1. Upright 1 Tf scaled title with slight kerning before final 't' + number '250'.
    title = td_word(b"d\xe9veloppement", b"14.16 0 0 14.16 80 700", kerns={11: 0.017})
    num = td_word(b"250", b"9.84 0 0 9.84 400 700", kerns={0: -0.024, 1: 0.005})
    # 2. Drop-shadow duplicated label at (-0.96, +0.96) pt offset.
    shadow1 = td_word(b"Municipalit\xe9 de Saint-Sauveur", b"10.08 0 0 10.08 80 620")
    shadow2 = td_word(b"Municipalit\xe9 de Saint-Sauveur", b"10.08 0 0 10.08 79.04 620.96")
    # 3. 90-degree rotated labels drawn glyph-by-glyph with Td on an upright page.
    rot1 = td_word(b"Zones inondables", b"0 14 -14 0 520 200")
    rot2 = td_word(b"Saint-Sauveur", b"0 14 -14 0 545 200")
    filler = b"".join(
        b"BT /F1 10 Tf 80 %d Td (Upright map legend description line %02d.) Tj ET\n" % (580 - i * 18, i)
        for i in range(25)
    )
    out = doctwill.load(
        page(tmp_path / "td_glyphs.pdf", [title, num, shadow1, shadow2, rot1, rot2, filler])
    ).content
    assert "développement" in out, out
    assert "250" in out, out
    assert "Zones inondables" in out, out
    assert "Saint-Sauveur" in out, out
    assert "i i" not in out and "lit" not in out.replace("Municipalité", ""), out


def test_invisible_ocr_courier_with_horizontal_scaling_preserves_word_spaces(tmp_path):
    """Scanned OCR text layers (PubMed Central / Archive.org / ABBYY) emit
    invisible (`3 Tr`) Courier words compressed with `Tz` (~50-65%) and positioned
    word-by-word with `Td`. Space detection must scale by `Tz` and must not apply
    visible monospace's 1.2x Courier cell-width margin to invisible OCR text."""
    ocr = scan(612, 792) + (
        b"BT 3 Tr 50 700 Td /F2 9.90 Tf 58.00 Tz (an) Tj "
        b"59.90 Tz -0.36 Ts 10.20 0 Td (adjustable) Tj "
        b"62.40 Tz -0.42 Ts 37.86 0 Td (pressure) Tj "
        b"63.47 Tz -0.48 Ts 31.80 0 Td (timing) Tj "
        b"49.49 Tz -0.54 Ts 24.72 0 Td (circuit,) Tj "
        b"/F2 9.80 Tf 63.27 Tz 25.86 0 Td (the) Tj "
        b"58.00 Tz 13.50 0 Td (valve) Tj ET\n"
    )
    path = page(tmp_path / "ocr_courier_tz.pdf", ocr, {6: COURIER}, fonts=b"/F2 6 0 R")
    out = doctwill.load(path).content
    assert "an adjustable pressure timing circuit, the valve" in out, out
