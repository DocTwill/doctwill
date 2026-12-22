"""Word spaces that a page makes by character spacing stay spaces.

Some producers (Ghostscript's ps2pdf among them) write a line in pieces and
make the space between two words by the character spacing of a piece of two
letters (ISO 32000-1, 9.3.2): `3.967 Tc (nq) Tj` for the space of `seven
quick`, then place the next piece where the second letter ends. The letter
after such a space is then drawn with that spacing wherever it stands.
"""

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


def width(code):
    c = chr(code)
    if c == " ":
        return 250
    if c in "ijlt":
        return 278
    if c in "fr":
        return 333
    if c in "mw":
        return 722
    return 667 if c.isupper() else 500


WIDTHS = b" ".join(b"%d" % width(c) for c in range(32, 256))
FONT = (
    b"<</Type/Font/Subtype/Type1/BaseFont/Plain/Encoding/WinAnsiEncoding"
    b"/FirstChar 32/LastChar 255/Widths[" + WIDTHS + b"]/FontDescriptor 6 0 R>>"
)
DESCRIPTOR = (
    b"<</Type/FontDescriptor/FontName/Plain/Flags 34/FontBBox[-100 -200 1000 900]"
    b"/ItalicAngle 0/Ascent 900/Descent -200/CapHeight 700/StemV 80>>"
)
SIZE = 12


def advance(text, tc, tw):
    return sum(width(b) * SIZE / 1000 + tc + (tw if b == 32 else 0) for b in text)


def pieces(parts, y=700):
    """A line written piece by piece, each placed where the glyphs of the one before end."""
    out = b"BT /F1 %d Tf 72 %d Td " % (SIZE, y)
    move = 0.0
    for text, tc, tw in parts:
        esc = text.replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")
        out += b"%g Tc %g Tw %.4f 0 Td (%s) Tj " % (tc, tw, move, esc)
        move = advance(text, tc, tw) - tc
    return out + b"ET "


def justified(line, spaced, tw=0.968):
    """A line whose spaces after the words in `spaced` are made by the character
    spacing of a piece of the two letters around them, as Ghostscript does."""
    parts, rest = [], line
    for word in spaced:
        at = rest.index(word + b" ") + len(word)
        parts.append((rest[: at - 1], 0, tw))
        parts.append((rest[at - 1 : at] + rest[at + 1 : at + 2], width(32) * SIZE / 1000 + tw, tw))
        rest = rest[at + 2 :]
    parts.append((rest, 0, tw))
    return parts


def read(tmp_path, content):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(content),
        5: FONT,
        6: DESCRIPTOR,
    }
    return " ".join(doctwill.load(str(write(tmp_path / "spacing.pdf", objects))).content.split())


# A paragraph whose lines break at other words, as set by a justifying producer.
PARAGRAPH = [
    (b"Once upon a time there were seven quick foxes in the green valley", [b"seven", b"green"]),
    (b"near the river. The office staff filed fluent reports on the", [b"staff"]),
    (b"affinity of seven lakes, and a small boat carried twelve people", [b"of", b"twelve"]),
]


def test_spaces_made_by_character_spacing_part_words(tmp_path):
    content = b"".join(
        pieces(justified(line, spaced), 700 - 15 * k) for k, (line, spaced) in enumerate(PARAGRAPH)
    )
    text = read(tmp_path, content)
    for line, _ in PARAGRAPH:
        assert line.decode() in text, text


def test_tracked_words_stay_whole(tmp_path):
    # every letter spaced by the character spacing, the words by a space
    line, spaced = PARAGRAPH[0]
    content = pieces([(b"Annual report of the board", 2.0, 0)], 715) + pieces(justified(line, spaced))
    text = read(tmp_path, content)
    assert "Annual report of the board" in text, text


@pytest.mark.parametrize("tc", [0.6, -0.4])
def test_spacing_inside_a_word_parts_nothing(tmp_path, tc):
    # a pair drawn a little apart or together, far less than a space
    line = [(b"The office was ", 0, 0), (b"op", tc, 0), (b"en today.", 0, 0)]
    first, spaced = PARAGRAPH[0]
    content = pieces(line, 715) + pieces(justified(first, spaced))
    text = read(tmp_path, content)
    assert "The office was open today." in text, text


def test_negative_word_spacing_space_as_kern_does_not_split_words(tmp_path):
    """Distiller/Ghostscript/Troff PDFs compress intra-word kerning by setting a
    negative `Tw` that cancels almost all of ASCII 0x20's advance (e.g.
    `space=3.0pt, Tw=-2.7pt -> net=0.30pt = 0.025em`) and emitting `(pi l) Tj`
    or `(gu ag) Tj`. Such collapsed 0x20 bytes are micro-kerns, not word spaces,
    while normal/tight word spaces (`Tw=0` or `Tw=-0.5`) remain spaces."""
    line = [
        (b"Go ", 0, 0),
        (b"is a ", 0, -0.5),
        (b"com", 0, 0),
        (b"pi l", 0, -2.7),
        (b"ed lan", 0, 0),
        (b"gu ag", 0, -2.95),
        (b"e ", 0, 0),
        (b"func tion", 0, -2.6),
    ]
    text = read(tmp_path, pieces(line, 700))
    assert text == "Go is a compiled language function", text


def test_punctuation_adjacent_character_spacing_restores_spaces(tmp_path):
    """Ghostscript/LaTeX/Distiller PDFs also encode word spaces via positive `Tc`
    across punctuation boundaries (`,s`, `.I`, `)i`, `o(`). Normalizing non-space
    punctuation widths prevents a `+Tc` punctuation glyph from poisoning the whole
    line as overlapping, and restores spaces after closing punctuation and before
    opening punctuation without splitting tight code/decimals (`flag.Value`, `3.14`,
    `len(s)`)."""
    space_tc = width(32) * SIZE / 1000 + 0.968
    line1 = [
        (b"On", 0, 0.968),
        (b"eo", space_tc, 0.968),
        (b"ft", space_tc, 0.968),
        (b"he most usefu", 0, 0.968),
        (b"la", space_tc, 0.968),
        (b"spects of G", 0, 0.968),
        (b"o(", space_tc, 0.968),
        (b"and a paper", 0, 0.968),
    ]
    line2 = [
        (b"error", 0, 0.968),
        (b",s", space_tc, 0.968),
        (b"killed today", 0, 0.968),
        (b".I", space_tc, 0.968),
        (b"n flag.Value 3.14 len(s) book", 0, 0.968),
        (b")i", space_tc, 0.968),
        (b"s open.", 0, 0.968),
    ]
    content = pieces(line1, 700) + pieces(line2, 685) + pieces(justified(*PARAGRAPH[0]), 670)
    text = read(tmp_path, content)
    assert "One of the most useful aspects of Go (and a paper" in text, text
    assert "error, skilled today. In flag.Value 3.14 len(s) book) is open." in text, text


def page(path, content, signs="", size=(612, 792)):
    """One page with a standard font, and a font /G whose letters A, B, C ... stand for `signs`."""
    pairs = " ".join(f"<{65 + i:02X}> <{ord(sign):04X}>" for i, sign in enumerate(signs))
    names = f"begincmap 1 begincodespacerange <00> <FF> endcodespacerange {len(signs)} beginbfchar {pairs} endbfchar endcmap"
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 %d %d]/Contents 4 0 R/Resources<</Font<</F 5 0 R/G 6 0 R>>>>>>"
            % size,
            4: stream(content.encode()),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
            6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/ToUnicode 7 0 R>>",
            7: stream(names.encode()),
        },
    )


@pytest.mark.parametrize("ems", [1.2, 2.4, 4.75])
def test_spacing_of_more_than_an_em_parts_the_cells_of_a_row(tmp_path, ems):
    """Distiller writes a row whose values have one digit as one string: the spacing parts them, and moves take
    it back between the letters of the label."""
    rows = [("Bonds", "00040091"), ("Loans", "12034050"), ("Grants", "00000000"), ("Leases", "70000300")]
    lines = []
    for i, (name, values) in enumerate(rows):
        label = f"){1000 * ems:g}(".join(name)
        lines.append(f"8 0 0 8 60 {700 - 12 * i} Tm {ems} Tc [({label})-6000({values})] TJ 0 Tc")
    text = doctwill.load(page(tmp_path / "row.pdf", f"BT /F 1 Tf {' '.join(lines)} ET")).content
    shown = [" ".join(line.replace("|", " ").split()) for line in text.split("\n")]
    for name, values in rows:
        assert " ".join([name, *values]) in shown


@pytest.mark.parametrize("operator", ["Tj", "'", '"', "TJ"])
def test_every_operator_parts_the_cells_of_a_row(tmp_path, operator):
    show = {"Tj": "T* ({}) Tj", "TJ": "T* [({})] TJ", "'": "({}) '", '"': '0 20 ({}) "'}[operator]
    rows = " ".join(show.format(row) for row in ("LMMJVSD", "1234567", "8901234"))
    text = doctwill.load(page(tmp_path / "days.pdf", f"BT /F 10 Tf 20 Tc 14 TL 60 700 Td {rows} ET")).content
    assert "| L | M | M | J | V | S | D |" in text
    assert "| 8 | 9 | 0 | 1 | 2 | 3 | 4 |" in text


@pytest.mark.parametrize("ems", [0.2, 0.5, 0.9, 1.4, 1.9])
def test_the_letters_of_a_spaced_heading_stay_together(tmp_path, ems):
    text = doctwill.load(
        page(tmp_path / "heading.pdf", f"BT /F 14 Tf {14 * ems:g} Tc 60 700 Td (SUMMARY TABLES) Tj ET")
    ).content
    assert "SUMMARY TABLES" in text


@pytest.mark.parametrize("ems", [1.3, 2.9, 7.2, 10.5])
@pytest.mark.parametrize("label", ["現金股利", "ご住所", "유형자산", "106年度"])
def test_a_label_spread_over_the_width_of_its_cell_is_one_word(tmp_path, label, ems):
    codes = "".join(chr(65 + i) for i in range(len(label)))
    content = (
        f"BT /G 10 Tf {10 * ems:g} Tc 60 700 Td ({codes}) Tj ET BT /F 10 Tf 0 Tc 60 660 Td (Total 480) Tj ET"
    )
    assert label in doctwill.load(page(tmp_path / "label.pdf", content, label)).content


TALE = (
    "the rain fell on the quiet harbour while old boats waited for a wind that never came and men sat by their "
    "doors mending nets or telling stories about winters when ice had closed the bay for weeks so that nobody could "
    "leave before spring had opened it again"
)
STORY = TALE.split()


def newspaper(columns, wide, size=9):
    """Justified columns, each line written by itself. Returns the content and the words of each column."""
    measured = pytest.importorskip("reportlab.pdfbase.pdfmetrics").stringWidth
    room, lines, texts, at = (wide - 2 * 32 - 14 * (columns - 1)) / columns, [], [], 0
    for column in range(columns):
        x, words = 32 + column * (room + 14), []
        for row in range(57):
            line = []
            while measured(" ".join([*line, STORY[at % len(STORY)]]), "Helvetica", size) < room - 4:
                line.append(STORY[at % len(STORY)])
                at += 1
            blank = (room - measured(" ".join(line), "Helvetica", size)) / (len(line) - 1) / size
            place = f"{size} 0 0 {size} {x:.2f} {660 - 11 * row} Tm"
            lines.append(f"BT /F 1 Tf 0 Tc {blank:.4f} Tw {place} ({' '.join(line)}) Tj ET")
            words += line
        texts.append(" ".join(words))
    return lines, texts


@pytest.mark.parametrize("signs", ["\ue044\ue064", "Hh"])
@pytest.mark.parametrize("columns", [3, 4])
def test_ornaments_at_both_ends_of_a_page_are_no_cells(tmp_path, columns, signs):
    """A newspaper prints two ornaments in the lower corners of a page as one string whose spacing is nearly the
    width of the page. Its columns are read one after the other."""
    lines, texts = newspaper(columns, 702)
    lines.append("q BT /G 1 Tf 72.9 Tc -72.9 Tw 9 0 0 9 18 0.2 Tm (AB) Tj ET Q")
    path = page(tmp_path / "news.pdf", "\n".join(lines), signs, size=(702, 720))
    text = " ".join(doctwill.load(path).content.split())
    assert [column in text for column in texts] == [True] * columns
