"""Words that a page places one by one with a text matrix of their own keep their spaces.

Scanners write the text layer of a page so, OCR programs and report writers too:
`1 0 0 1 x y Tm (word) Tj` for each word, and no space glyph at all (ISO 32000-1,
9.4.2). The move from one word to the next is the only space the page has. A
move that `Td` makes ends the run and the merger reads its gap; one that `Tm`
makes must part the words as well, whatever the scale of the matrix. Scripts
written without spaces between their words get none.
"""

import doctwill
import pytest
from test_pdf_actual_text import DESCRIPTOR, USUAL, stream, usual, write

# A face whose codes A to F show Han and kana letters: a ToUnicode map says which.
HAN = "中文字體かな"
HAN_MAP = stream(
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Han def /CMapType 2 def\n"
    b"1 begincodespacerange <00> <FF> endcodespacerange\n6 beginbfchar\n"
    + b"".join(b"<%02X> <%04X>\n" % (0x41 + i, ord(c)) for i, c in enumerate(HAN))
    + b"endbfchar endcmap CMapName currentdict /CMap defineresource pop end end"
)

WORDS = "Lorem ipsum dolor sit amet, consetetur sadipscing elitr"
# The same face with a list of widths that begins behind the blank.
UNLISTED = USUAL.replace(b"/FirstChar 32", b"/FirstChar 33").replace(b"[278 ", b"[", 1)
OTHER = "Fête du vélo à Genève 2025 und Straße"


def page(
    tmp_path,
    text,
    *,
    size=12,
    gap=0.3,
    scale=1.0,
    layer=None,
    rotate=0,
    kern=None,
    tilt=0.0,
    font=USUAL,
    begin=b"",
    late=0,
):
    """One line of `text`, every word with its own `Tm`, `gap` em apart.

    `scale` is the matrix's own scale (the font size shrinks by as much), `layer`
    a `cm` the line is drawn under as a scanner's text layer is, `kern` places
    every letter with its own `Tm` that many em after the one before, and `tilt`
    lowers each word by that share of an em, as a page turned on the glass does.
    `begin` stands before each `Tm`. Every other `Tm` is `late` thousandths of an
    em too far to the right, and a number before the letters takes that back.
    """
    tf = size / scale if scale else size
    ops = [b"BT /Face %g Tf" % tf]
    x, y = 40.0, 300.0
    for word in text.split():
        if kern is None:
            pieces = [(word, sum(usual(c) for c in word.encode("cp1252")) * size / 1000)]
        else:
            pieces = [(c, usual(ord(c.encode("cp1252"))) * size / 1000) for c in word]
        for piece, width in pieces:
            show = b"<%s>" % piece.encode("cp1252").hex().encode()
            back = late * (len(ops) % 2)
            show = b"[%g %s] TJ" % (back, show) if back else show + b" Tj"
            at = x + back * size / 1000
            ops.append(b"%s%g 0 0 %g %.4f %.4f Tm %s" % (begin, scale, scale, at, y, show))
            x += width + (kern or 0) * size
        x += (gap - (kern or 0)) * size
        y -= tilt * size
    ops.append(b"ET")
    body = b" ".join(ops)
    if layer:
        body = b"q %s cm %s Q" % (layer, body)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 3000 600]/Rotate %d/Contents 4 0 R"
        b"/Resources<</Font<</Face 5 0 R>>>>>>" % rotate,
        4: stream(body),
        5: font,
        6: DESCRIPTOR,
    }
    result = doctwill.load(write(tmp_path / "words.pdf", objects))
    return " ".join(result.content.lstrip("# ").split())


@pytest.mark.parametrize("text", [WORDS, OTHER])
@pytest.mark.parametrize("size", [7, 12, 30])
@pytest.mark.parametrize("gap", [0.3, 0.6, 1.5])
def test_words_placed_one_by_one_keep_their_spaces(tmp_path, text, size, gap):
    assert page(tmp_path, text, size=size, gap=gap) == text


@pytest.mark.parametrize("gap", [0.1, 0.15, 0.2])
@pytest.mark.parametrize("font", [USUAL, UNLISTED], ids=["blank listed", "blank not listed"])
def test_words_placed_one_by_one_are_parted_by_a_narrow_gap(tmp_path, font, gap):
    # A line that must fit sets its words closer than half a blank. All of them
    # stand by themselves, so each gap of the line is one between words.
    assert page(tmp_path, WORDS, gap=gap, font=font, begin=b"ET BT ") == WORDS


@pytest.mark.parametrize("scale", [12.0, 0.01, 1 / 400])
def test_the_scale_of_the_text_matrix_does_not_matter(tmp_path, scale):
    # Producers set the size in the matrix (`/F 1 Tf 12 0 0 12 x y Tm`) or,
    # under a `cm` that maps a unit square onto the page, in tiny matrices.
    assert page(tmp_path, WORDS, scale=scale) == WORDS


def test_a_scanned_page_turned_on_its_side_keeps_its_spaces(tmp_path):
    # The text layer of a scan: a quarter turn under the page's own /Rotate,
    # each line a little askew.
    text = page(tmp_path, WORDS, layer=b"0 -1 1 0 0 600", rotate=270, tilt=0.05)
    assert text == WORDS


@pytest.mark.parametrize("kern", [0.0, 0.05, -0.05, 0.1])
@pytest.mark.parametrize("font", [USUAL, UNLISTED], ids=["blank listed", "blank not listed"])
def test_letters_placed_one_by_one_stay_one_word(tmp_path, font, kern):
    # Kerning moves a pair by far less than a space: such a word stays whole,
    # and its words are still parted where the page leaves a space.
    assert page(tmp_path, WORDS, kern=kern, font=font) == WORDS
    assert page(tmp_path, WORDS, kern=kern, font=font, begin=b"ET BT ") == WORDS


@pytest.mark.parametrize("late", [250, 120, -80])
def test_a_number_before_the_first_letter_moves_it(tmp_path, late):
    # `[250 (word)] TJ` begins a quarter of an em before the place of its matrix.
    assert page(tmp_path, WORDS, late=late) == WORDS
    assert page(tmp_path, WORDS, late=late, kern=0.0) == WORDS


def test_two_names_far_apart_do_not_part_each_other(tmp_path):
    # One narrow gap each: two of them on a line are no line of words.
    ops = [b"BT /Face 12 Tf"]
    for start in (40.0, 400.0):
        x = start
        for piece in (b"Tr", b"ust"):
            ops.append(b"ET BT %.4f 300 Td (%s) Tj" % (x, piece))
            x += sum(usual(c) for c in piece) * 12 / 1000 + 0.1 * 12
    ops.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 600]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b" ".join(ops)),
        5: USUAL,
        6: DESCRIPTOR,
    }
    assert doctwill.load(write(tmp_path / "names.pdf", objects)).content.split() == ["Trust", "Trust"]


@pytest.mark.parametrize("scale", [0.0, 1e-30, 1e30])
def test_a_degenerate_matrix_reads_without_harm(tmp_path, scale):
    text = page(tmp_path, WORDS, scale=scale)
    assert isinstance(text, str)


@pytest.mark.parametrize("gap", [0.3, 0.6])
def test_letters_of_a_script_without_spaces_get_none(tmp_path, gap):
    # Chinese and Japanese leave room between letters, never between words.
    ops = [b"BT /Face 12 Tf"]
    x = 40.0
    for code in range(0x41, 0x41 + len(HAN)):
        ops.append(b"1 0 0 1 %.4f 300 Tm <%02x> Tj" % (x, code))
        x += usual(code) * 12 / 1000 + gap * 12
    ops.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 600]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b" ".join(ops)),
        5: USUAL[:-2] + b"/ToUnicode 7 0 R>>",
        6: DESCRIPTOR,
        7: HAN_MAP,
    }
    result = doctwill.load(write(tmp_path / "han.pdf", objects))
    assert "".join(result.content.split()) == HAN
    assert result.content.strip() == HAN


QUOTED = "中文”“字體"
QUOTED_MAP = stream(
    b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Quoted def /CMapType 2 def\n"
    b"1 begincodespacerange <00> <FF> endcodespacerange\n6 beginbfchar\n"
    + b"".join(b"<%02X> <%04X>\n" % (0x41 + i, ord(c)) for i, c in enumerate(QUOTED))
    + b"endbfchar endcmap CMapName currentdict /CMap defineresource pop end end"
)


@pytest.mark.parametrize("gap", [0.3, 0.6])
def test_signs_beside_letters_of_a_script_without_spaces_get_none(tmp_path, gap):
    # A closing and an opening quote between two Chinese words: the letters on
    # either side decide, and they are written without spaces.
    ops = [b"BT /Face 12 Tf"]
    x = 40.0
    for piece in (b"ABC", b"DEF"):
        ops.append(b"1 0 0 1 %.4f 300 Tm <%s> Tj" % (x, piece.hex().encode()))
        x += sum(usual(c) for c in piece) * 12 / 1000 + gap * 12
    ops.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 600]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b" ".join(ops)),
        5: USUAL[:-2] + b"/ToUnicode 7 0 R>>",
        6: DESCRIPTOR,
        7: QUOTED_MAP,
    }
    result = doctwill.load(write(tmp_path / "quoted.pdf", objects))
    assert result.content.strip() == QUOTED


def test_no_space_is_set_inside_brackets(tmp_path):
    # A gap inside brackets is where a producer paints the words of another
    # face (Chinese inside Latin brackets, for one) after the brackets
    # themselves: it is no word space, and the text stays as it was read.
    size, x, ops = 12, 40.0, [b"BT /Face 12 Tf"]
    for piece in ["(", "amet", ")"]:
        ops.append(b"1 0 0 1 %.4f 300 Tm <%s> Tj" % (x, piece.encode().hex().encode()))
        x += sum(usual(ord(c)) for c in piece) * size / 1000 + 0.6 * size
    ops.append(b"ET")
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 600 600]/Contents 4 0 R/Resources<</Font<</Face 5 0 R>>>>>>",
        4: stream(b" ".join(ops)),
        5: USUAL,
        6: DESCRIPTOR,
    }
    assert doctwill.load(write(tmp_path / "brackets.pdf", objects)).content.strip() == "(amet)"
