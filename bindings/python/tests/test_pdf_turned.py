"""Text along the side of a PDF page is read like any other text."""

import hashlib
import time
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"
FONTS = b"/Resources<</Font<</F 5 0 R>>%s>>"
DISTRICTS = ["Boston", "New York", "Cleveland", "Atlanta", "Chicago", "St. Louis", "Dallas"]
# Neighbouring rows share most of their values.
ROWS = [(name, "2.80", "3.10", f"{4 + i}.15") for i, name in enumerate(DISTRICTS)]
BODY = [
    "Growth will slow steadily from 3 percent in 2018 to 2 percent in 2020.",
    "The projection rests on accommodative financial conditions.",
    "Investment rises in the first half of the year.",
]


def turned(text, x, y, way):
    """Show text that runs up or down the page."""
    b, c = (1, -1) if way == "up" else (-1, 1)
    return b"0 %d %d 0 %d %d Tm (%s) Tj" % (b, c, x, y, text.encode())


def table(way):
    """A landscape table on a tall page. Its first line lies along the left or right edge."""
    cells = [("Table 4. Nowcasts by district", 0, 0)]
    cells += [(text, i + 2, j) for i, row in enumerate(ROWS) for j, text in enumerate(row)]
    lines = []
    for text, line, column in cells:
        if way == "up":
            lines.append(turned(text, 90 + 14 * line, 60 + 130 * column, way))
        else:
            lines.append(turned(text, 520 - 14 * line, 730 - 130 * column, way))
    return b"BT /F 10 Tf\n%s\nET" % b"\n".join(lines)


def body(lines=BODY):
    lines = [b"1 0 0 1 72 %d Tm (%s) Tj" % (700 - 14 * i, t.encode()) for i, t in enumerate(lines)]
    return b"BT /F 10 Tf\n%s\nET" % b"\n".join(lines)


def document(path, content, *, page=b"", names=b"", extra=None, **options):
    head = b"/Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<<%s%s%s>>" % (head, FONTS % names, page),
        4: stream(content),
        5: FONT,
    }
    return write(path, objects | (extra or {}), **options)


def form(content, box, entries=FONTS % b""):
    return stream(content, b"/Type/XObject/Subtype/Form/BBox[%s]%s" % (box, entries))


def words(doc):
    """The text of a document without the signs of a table."""
    return " ".join(doc.content.replace("|", " ").replace("---", " ").split())


@pytest.mark.parametrize(
    "way,rotate,options",
    [
        ("up", 0, {}),
        ("up", 90, {}),
        ("down", 0, {}),
        ("down", 270, {}),
        ("up", 90, {"xref": "stream"}),
        ("up", 90, {"xref": "none"}),
    ],
)
def test_turned_tables_keep_equal_cells(tmp_path: Path, way, rotate, options):
    page = b"/Rotate %d" % rotate
    path = document(tmp_path / "table.pdf", table(way), page=page, **options)
    doc = doctwill.load(path)
    text = " ".join(" ".join(row) for row in ROWS)
    assert words(doc) == f"Table 4. Nowcasts by district {text}"
    rows = [line for line in doc.content.splitlines() if line.startswith("|") and "---" not in line]
    assert rows == [f"| {' | '.join(row)} |" for row in ROWS]
    assert doc.metadata["sha256"] == hashlib.sha256(path.read_bytes()).hexdigest()


@pytest.mark.parametrize("way,left", [("up", 80), ("down", 520)])
def test_boxes_refer_to_the_page_as_shown(tmp_path: Path, way, left):
    title = "Table 4. Nowcasts by district"
    for rotate in (0, 90 if way == "up" else 270):
        path = document(tmp_path / f"{rotate}.pdf", table(way), page=b"/Rotate %d" % rotate)
        doc = doctwill.load(path)
        blocks = [doc.content.encode()[b["start"] : b["end"]].decode() for b in doc.blocks]
        index = next(i for i, text in enumerate(blocks) if title in text)
        x1, y1, x2, y2 = doc.metadata["block_boxes"][str(index)]
        if rotate:  # The title is the first line of the page shown.
            assert (x1, y1) == pytest.approx((60, 80) if way == "up" else (62, 82), abs=3)
            assert x2 - x1 > 100 and y2 - y1 < 15
        else:
            assert x1 == pytest.approx(left, abs=3)
            assert x2 - x1 < 15 and y2 - y1 > 100


STAMP = "Exhibit 12 sealed"


@pytest.mark.parametrize(
    "content,entries,matrix",
    [
        (turned(STAMP, 11, 2, "up"), FONTS % b"", b"1 0 0 1 30 300"),
        (turned(STAMP, 3, 98, "down"), FONTS % b"", b"1 0 0 1 30 300"),
        (turned(STAMP, 11, 2, "up"), b"", b"1 0 0 1 30 300"),
        (b"1 0 0 1 2 3 Tm (%s) Tj" % STAMP.encode(), FONTS % b"", b"0 1 -1 0 44 300"),
    ],
    ids=["up", "down", "fonts of the page", "turned by the page"],
)
def test_stamps_along_the_side_are_kept(tmp_path: Path, content, entries, matrix):
    level = matrix.startswith(b"1")
    stamp = form(b"BT /F 10 Tf %s ET" % content, b"0 0 14 100" if level else b"0 0 100 14", entries)
    page = body() + b" q %s cm /S Do Q" % matrix
    names = b"/XObject<</S 6 0 R>>"
    path = document(tmp_path / "stamp.pdf", page, names=names, extra={6: stamp})
    doc = doctwill.load(path)
    assert words(doc) == " ".join([*BODY, STAMP])
    x1, y1, x2, y2 = doc.metadata["block_boxes"][str(len(doc.blocks) - 1)]
    assert 30 <= x1 < x2 <= 44
    assert 392 <= y1 < y2 <= 492


def test_upright_stamps_on_turned_pages_are_kept(tmp_path: Path):
    stamp = form(b"BT /F 10 Tf 2 3 Td (%s) Tj ET" % STAMP.encode(), b"0 0 100 14")
    page = table("up") + b" q 1 0 0 1 250 760 cm /S Do Q"
    names = b"/XObject<</S 6 0 R>>"
    for rotate in (0, 90):
        turn = b"/Rotate %d" % rotate
        path = document(tmp_path / "both.pdf", page, page=turn, names=names, extra={6: stamp})
        doc = doctwill.load(path)
        assert words(doc).endswith(f"10.15 {STAMP}")
        assert words(doc).count("2.80") == len(ROWS)
        x1, y1, x2, y2 = doc.metadata["block_boxes"][str(len(doc.blocks) - 1)]
        # The page shown is turned, so the stamp runs along its right edge.
        place = (760, 250, 774, 350) if rotate else (250, 18, 350, 32)
        assert place[0] <= x1 < x2 <= place[2]
        assert place[1] <= y1 < y2 <= place[3]


def test_text_the_page_already_shows_is_not_repeated(tmp_path: Path):
    label = b"BT /F 10 Tf %s ET" % turned("Percent change", 100, 300, "up")
    chart = form(label, b"0 0 400 400")
    number = form(b"BT /F 10 Tf %s ET" % turned("Page 3 of 9", 11, 2, "up"), b"0 0 14 100")
    page = body() + label + b" q 1 0 0 1 20 20 cm /S Do Q q 1 0 0 1 580 300 cm /N Do Q"
    names = b"/XObject<</S 6 0 R/N 7 0 R>>"
    path = document(tmp_path / "chart.pdf", page, names=names, extra={6: chart, 7: number})
    doc = doctwill.load(path)
    assert words(doc).startswith(" ".join(BODY))
    assert 1 <= words(doc).count("Percent change") <= 2
    assert "Page 3 of 9" not in doc.content


def stamped(path, text, *, x=90, line="", lines=BODY):
    """A page with a line above its text and a stamp that runs up the page, with its feet at x."""
    content = body(lines) + (b" BT /F 10 Tf 72 740 Td (%s) Tj ET" % line.encode("latin-1") if line else b"")
    content += b" q 1 0 0 1 %d 300 cm /S Do Q" % (x - 11)
    stamp = form(b"BT /F 10 Tf %s ET" % turned(text, 11, 2, "up"), b"0 0 12 160")
    doc = doctwill.load(document(path, content, names=b"/XObject<</S 6 0 R>>", extra={6: stamp}))
    content = doc.content.encode()
    return [content[block["start"] : block["end"]].decode() for block in doc.blocks]


@pytest.mark.parametrize(
    "said,stamp",
    [
        ("This copy is a draft; it was not approved by the board in 2024.", "NOT APPROVED DRAFT 2024"),
        ("The last draft was sent to all members.", "DRAFT"),
        ("Der Rat hat den Entwurf vom 12. Mai noch nicht gesehen.", "Entwurf 12. Mai"),
        ("La copia del informe queda en el archivo.", "COPIA"),
        ("A draft is confidential until the board has seen it.", "CONFIDENTIAL | DRAFT"),
    ],
)
def test_stamps_in_words_of_the_page_are_kept(tmp_path: Path, said, stamp):
    lines = [BODY[0], said, *BODY[1:]]
    assert stamped(tmp_path / "words.pdf", stamp, lines=lines)[-1] == stamp
    # The page has the same line already, in other letters.
    shown = stamped(tmp_path / "line.pdf", stamp, lines=lines, line=stamp.title())
    assert stamp.title() in "\n".join(shown) and stamp not in shown[1:]


def test_a_label_that_stands_in_pieces_is_not_repeated(tmp_path: Path):
    # The library keeps the text of a large form. Each run begins at another height, so that the
    # words of the label are apart in the text.
    label = [
        turned("Percent ", 100, 300, "up"),
        turned("of all ", 100, 341, "up"),
        turned("loans", 100, 371, "up"),
    ]
    chart = form(b"BT /F 10 Tf %s ET" % b" ".join(label), b"0 0 612 792")
    lines = [b"1 0 0 1 200 %d Tm (Row %d) Tj" % (310 + 12 * i, i) for i in range(8)]
    page = body() + b" BT /F 10 Tf %s ET /S Do" % b" ".join(lines)
    path = document(tmp_path / "pieces.pdf", page, names=b"/XObject<</S 6 0 R>>", extra={6: chart})
    text = words(doctwill.load(path))
    assert "Percent of all loans" not in text
    assert [text.count(word) for word in ("Percent", "of all", "loans")] == [1, 1, 1]


@pytest.mark.parametrize("number", ["3/4", "2024", "12 of 31", "00123", "1"])
def test_numbers_along_the_side_are_kept(tmp_path: Path, number):
    assert stamped(tmp_path / "number.pdf", number)[-1] == number


def test_page_numbers_along_the_side_are_left_out(tmp_path: Path):
    """At the edge of the sheet, where a turned page has its first or last line."""
    for x in (36, 598):
        for number in ("1", "Page 1", "Page 3 of 9", "3/9"):
            assert number not in stamped(tmp_path / "page.pdf", number, x=x)
        # It is neither the number of this page nor a count of pages.
        assert stamped(tmp_path / "year.pdf", "2024", x=x)[-1] == "2024"


def test_nested_forms_do_not_stop_the_reader(tmp_path: Path):
    extra = {
        i: form(b"/S Do /S Do /T Do", b"0 0 612 792", FONTS % (b"/XObject<</S %d 0 R/T 6 0 R>>" % (i + 1)))
        for i in range(6, 40)
    }
    extra[40] = form(b"BT /F 10 Tf %s ET" % turned(STAMP, 11, 2, "up"), b"0 0 14 100")
    page = body() + b" /S Do" * 50
    names = b"/XObject<</S 6 0 R>>"
    doc = doctwill.load(document(tmp_path / "nested.pdf", page, names=names, extra=extra))
    assert words(doc) == " ".join(BODY)


def test_thousands_of_lines_along_the_side_take_linear_time(tmp_path: Path):
    sides = b" ".join(turned(f"S{i} note", 20 + 3 * i, 20, "up") for i in range(6000))
    level = b" ".join(b"(Level %d alpha beta gamma delta epsilon zeta) '" % i for i in range(3000))
    page = b"/Type/Page/Parent 2 0 R/MediaBox[0 0 18100 13000]/Contents 4 0 R"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<<%s%s>>" % (page, FONTS % b"/XObject<</S 6 0 R>>"),
        5: FONT,
        6: form(b"BT /F 2 Tf %s ET" % sides, b"0 0 18100 13000"),
    }
    seconds = []
    for draw in (b"", b" /S Do"):
        objects[4] = stream(b"BT /F 3 Tf 4 TL 20 12900 Td %s ET%s" % (level, draw))
        path = write(tmp_path / "sides.pdf", dict(sorted(objects.items())))
        start = time.process_time()
        doc = doctwill.load(path)
        seconds.append(time.process_time() - start)
        assert "Level 2999 alpha" in doc.content and ("S5999 note" in doc.content) == bool(draw)
    # The lines cost about as much as the page. When each of them read the
    # words of the page again, they took twenty times as long.
    without, drawn = seconds
    assert drawn < 6 * without + 1, seconds


@pytest.mark.parametrize("way", ["up", "down"])
def test_glyph_by_glyph_rotated_axis_title_stays_one_forward_word(tmp_path: Path, way):
    """A 90-degree rotated chart axis label drawn one glyph per Tm operator on
    an otherwise upright page must batch into a single forward word instead of
    splitting per letter and reversing to '**stt** **a** **w** **a** **g** **e** **M**'."""
    word = "Megawatts"
    advances = [8.247, 5.225, 5.988, 6.016, 8.220, 5.225, 4.519, 3.728, 5.000]
    b, c = (1, -1) if way == "up" else (-1, 1)
    y = 400.0
    ops = [b"BT"]
    for ch, adv in zip(word, advances, strict=True):
        ops.append(b"0 %d %d 0 240 %.3f Tm /F 10 Tf (%s) Tj" % (b, c, y, ch.encode()))
        y += adv if way == "up" else -adv
    ops.append(b"ET")
    lines = [f"Line {i:02d} of the upright quarterly report prose." for i in range(15)]
    content = body(lines) + b"\n" + b"\n".join(ops)
    doc = doctwill.load(document(tmp_path / f"axis_{way}.pdf", content))
    assert word in doc.content, doc.content
    assert "stt" not in doc.content and "wageM" not in doc.content, doc.content


@pytest.mark.parametrize("way", ["up", "down"])
def test_per_glyph_bt_et_rotated_dimension_merges_forward(tmp_path: Path, way):
    """CAD exporters (SolidWorks/AutoCAD) draw each glyph of a 90-degree
    rotated dimension in its own `BT ... Tm (ch) Tj ET` block. Adjacent
    rotated glyph spans on the exact same writing axis must merge forward into
    '40,00' and '10H9' instead of reversing to '00 0 4' / '9 H01'."""
    b, c = (1, -1) if way == "up" else (-1, 1)
    # Helvetica advances at 12pt: digits=6.672, comma=3.336, H=8.664
    widths = {"4": 6.672, "0": 6.672, ",": 3.336, "1": 6.672, "H": 8.664, "9": 6.672}
    ops = []
    for x, token in ((420.0, "40,00"), (460.0, "10H9")):
        y = 400.0
        for ch in token:
            ops.append(b"BT /F 12 Tf 0 %d %d 0 %.1f %.3f Tm (%s) Tj ET" % (b, c, x, y, ch.encode()))
            y += widths[ch] if way == "up" else -widths[ch]
    lines = [f"Drawing specification note {i:02d} on the upright sheet." for i in range(15)]
    content = body(lines) + b"\n" + b"\n".join(ops)
    doc = doctwill.load(document(tmp_path / f"cad_{way}.pdf", content))
    assert "40,00" in doc.content, doc.content
    assert "10H9" in doc.content, doc.content


@pytest.mark.parametrize("way", ["up", "down"])
def test_parallel_rotated_lines_starting_at_same_y_do_not_glue_together(tmp_path: Path, way):
    """Two parallel 90-degree rotated lines at different X baselines that start
    at the same Y coordinate must not concatenate without whitespace into
    'NorthsideMap' when markdown conversion checks baseline alignment."""
    b, c = (1, -1) if way == "up" else (-1, 1)
    y0 = 200.0 if way == "up" else 550.0
    ops = [
        b"BT /F 20 Tf 0 %d %d 0 500 %.1f Tm (Northside) Tj ET" % (b, c, y0),
        b"BT /F 20 Tf 0 %d %d 0 472 %.1f Tm (Map 12 - Flood Zones) Tj ET" % (b, c, y0),
        b"BT /F 12 Tf 0 %d %d 0 420 %.1f Tm (16,00) Tj ET" % (b, c, y0),
        b"BT /F 12 Tf 0 %d %d 0 420 %.1f Tm (mm) Tj ET" % (b, c, y0 + (40.0 if way == "up" else -40.0)),
    ]
    lines = [f"Cartographic survey legend entry {i:02d}." for i in range(12)]
    content = body(lines) + b"\n" + b"\n".join(ops)
    doc = doctwill.load(document(tmp_path / f"parallel_rot_{way}.pdf", content))
    assert "NorthsideMap" not in doc.content, doc.content
    assert "ZonesNorthside" not in doc.content, doc.content
    assert "Northside" in doc.content and "Map 12 - Flood Zones" in doc.content, doc.content
    assert "16,00mm" not in doc.content and "mm16,00" not in doc.content, doc.content
    assert "16,00" in doc.content and "mm" in doc.content, doc.content


@pytest.mark.parametrize("way", ["up", "down"])
def test_the_matrix_that_turns_a_text_makes_no_difference(tmp_path, way):
    """A page can be flipped first and its text flipped back, as many producers do, and turned in between."""

    def plain(x, y):
        return b"0 1 -1 0 %d %.2f Tm" % (x, y) if way == "up" else b"0 -1 1 0 %d %.2f Tm" % (x, y)

    def flipped(x, y):
        return b"1 0 0 -1 %.2f %d Tm" % ((y - 792, x) if way == "up" else (792 - y, -x))

    heads = [("M", "ISANO", 8.33), ("N", "AVARRA", 7.22), ("E", "STORIL", 6.67), ("V", "ILLICUM", 6.67)]
    rules = [b"60 %d m 540 %d l S" % (y, y) for y in (400, 420, 440, 460, 560)]
    rules += [b"%d 400 m %d 560 l S" % (x, x) for x in range(60, 541, 120)]
    values = [
        b"1 0 0 1 %d %d Tm (%d) Tj" % (110 + 120 * column, 446 - 20 * row, 10 * row + column)
        for row in range(3)
        for column in range(4)
    ]
    texts = []
    for name, (before, tm) in {
        "plain": (b"", plain),
        "flipped": (b"1 0 0 -1 0 792 cm 0 %d %d 0 0 0 cm" % ((-1, 1) if way == "up" else (1, -1)), flipped),
    }.items():
        shows = []
        for column, (first, rest, width) in enumerate(heads):
            x, y = 125 + 120 * column, 480 if way == "up" else 540
            after = y + width if way == "up" else y - width
            shows += [tm(x, y) + b" (%s) Tj" % first.encode(), tm(x, after) + b" (%s) Tj" % rest.encode()]
        turned_heads = b"q %s BT /F 10 Tf %s ET Q" % (before, b"\n".join(shows))
        body = b"\n".join([*rules, turned_heads, b"BT /F 10 Tf", *values, b"ET"])
        texts.append(doctwill.load(document(tmp_path / f"{name}.pdf", body)).content)
    assert texts[0] == texts[1]
    assert "MISANO" in texts[1] and "NAVARRA" in texts[1] and "ESTORIL" in texts[1] and "VILLICUM" in texts[1]
