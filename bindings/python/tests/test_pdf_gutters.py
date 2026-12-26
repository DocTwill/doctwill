"""The columns of a page are read one after the other, however the page paints them and in any script.

A producer can paint a page row by row, so that one run goes over a gutter, and a scan with a text layer often does.
A text in capitals, in Chinese or in Korean has no small letters that would show that a line goes on. The lines of a
column are full there too: they break where the next word has no room. The cells of a table keep their rows.
"""

import itertools
import math
import random
import textwrap

import doctwill
import pytest
from test_pdf_characters import scan, stream, to_unicode, write
from test_pdf_columns import TITLE, order, prose
from test_pdf_order import FONTS, H, key, page, t, width
from test_pdf_tagged_runs import tagged_page


def one_run(top, parts, size=9):
    """Lines side by side as one array, with the white between them as a number in it. A part: x, room, line."""
    array, at = [], parts[0][0]
    for x, room, line in parts:
        space = (room - width(line, size)) / line.count(" ")
        array.append(b"%.1f" % ((at - x) / size * 1000))
        for i, word in enumerate(line.split(" ")):
            if i:
                array.append(b"%.1f" % (-space / size * 1000))
            array.append(b"(%s)" % ((" " if i else "") + word).encode("cp1252"))
        at = x + room
    return b"BT /F1 %.1f Tf 1 0 0 1 %.2f %.2f Tm [%s] TJ ET\n" % (
        size,
        parts[0][0],
        H - top,
        b" ".join(array),
    )


def by_rows(texts, gutter, top=90, size=9, joined=False):
    """Justified columns painted row by row. Joined: each row as one run."""
    room, out = (492 - gutter * (len(texts) - 1)) / len(texts), b""
    for n, row in enumerate(zip(*texts, strict=True)):
        parts = [(60 + c * (room + gutter), room, line) for c, line in enumerate(row)]
        if joined:
            out += one_run(top + 11 * n, parts, size)
            continue
        for x, room, line in parts:
            space = (room - width(line, size)) / line.count(" ")
            out += b"%.3f Tw " % space + t(x, top + 11 * n, line, size)
    return out + b"0 Tw\n"


def sentences(text):
    """The lines in capitals, with a sentence that ends in every fifth of them."""
    return [(line.replace(" ", ". ", 1) if n % 5 == 2 else line).upper() for n, line in enumerate(text)]


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
@pytest.mark.parametrize("gutter", [10, 14, 18])
@pytest.mark.parametrize("count", [2, 3, 4])
def test_columns_in_capitals_painted_row_by_row_are_read_one_after_the_other(tmp_path, count, gutter, joined):
    size = 9 if count < 4 else 7
    texts = [sentences(text) for text in prose(count, gutter, 40, size)]
    content = t(60, 60, TITLE, 18) + by_rows(texts, gutter, size=size, joined=joined)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order([TITLE], *texts) in key(text), text


CJK = {
    "zh": (b"STSong-Light", b"GB1", 2, b"UniGB-UCS2-H", "gb2312", 0x4E00),
    "ja": (b"HeiseiMin-W3", b"Japan1", 2, b"UniJIS-UCS2-H", "shift_jis", 0x4E00),
    "ko": (b"HYSMyeongJo-Medium", b"Korea1", 1, b"UniKS-UCS2-H", "euc_kr", 0xAC00),
}


def signs(script, count, seed):
    """Signs of a script, none of them twice."""
    _, _, _, _, code, first = CJK[script]
    pool = [chr(c) for c in range(first, first + 6000)]
    pool = [c for c in pool if c.encode(code, "ignore")]
    random.Random(seed).shuffle(pool)
    return pool[:count]


def ideographs(path, script, content):
    font, ordering, supplement, cmap, _, _ = CJK[script]
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R/Resources<</Font<</F1 5 0 R/F2 8 0 R>>>>>>"
            % H,
            4: stream(content),
            5: b"<</Type/Font/Subtype/Type0/BaseFont/%s/Encoding/%s/DescendantFonts[6 0 R]>>" % (font, cmap),
            6: b"<</Type/Font/Subtype/CIDFontType0/BaseFont/%s/DW 1000/W[1[500]8094[500]]/FontDescriptor 7 0 R"
            b"/CIDSystemInfo<</Registry(Adobe)/Ordering(%s)/Supplement %d>>>>" % (font, ordering, supplement),
            7: b"<</Type/FontDescriptor/FontName/%s/Flags 6/FontBBox[-25 -254 1000 880]/ItalicAngle 0"
            b"/Ascent 880/Descent -120/CapHeight 880/StemV 93>>" % font,
            8: b"<</Type/Font/Subtype/Type0/BaseFont/%s/Encoding/%sV/DescendantFonts[6 0 R]>>"
            % (font, cmap[:-1]),
        },
    )


@pytest.mark.parametrize("across", [False, True], ids=["by-columns", "by-rows"])
@pytest.mark.parametrize("count", [2, 3, 4])
@pytest.mark.parametrize("script", sorted(CJK))
def test_columns_of_ideographs_are_read_one_after_the_other(tmp_path, script, count, across):
    per, lines, size = 44 // count, 24, 10
    all_signs = iter(signs(script, count * lines * per, count))

    def line(row):
        # Korean has blanks between its words, and the words of two lines do not end at the same places.
        blanks = range(3 - row % 4, per - 1, 4) if script == "ko" else ()
        return "".join(" " if n and n in blanks else next(all_signs) for n in range(per))

    texts = [[line(row) for row in range(lines)] for _ in range(count)]
    # There is a comma in every third line. Each paragraph ends inside a line, at another height in each column.
    comma, stop = (",", ".") if script == "ko" else ("，", "。")
    for c, text in enumerate(texts):
        text[::3] = [line[:2] + comma + line[3:] for line in text[::3]]
        for n in range(4 + 2 * c, lines, 7):
            text[n] = text[n][: per // 2] + stop
    room = 492 / count
    cells = [
        (60 + c * room, 80 + 14 * n, line) for c, text in enumerate(texts) for n, line in enumerate(text)
    ]
    if across:
        cells.sort(key=lambda cell: (cell[1], cell[0]))
    content = b"".join(
        b"BT /F1 %d Tf 1 0 0 1 %.2f %.2f Tm <%s> Tj ET\n"
        % (size, x, H - top, line.encode("utf-16-be").hex().encode())
        for x, top, line in cells
    )
    text = doctwill.load(ideographs(tmp_path / "a.pdf", script, content)).content
    assert order(*texts) in key(text), text


def test_the_cells_of_a_table_in_capitals_keep_their_rows(tmp_path):
    texts = [[line.upper() for line in text] for text in prose(3, 24, 24)]
    rows = [[text[n : n + 3] for text in texts] for n in range(0, 24, 3)]
    content = b""
    for r, row in enumerate(rows):
        for c, cell in enumerate(row):
            for n, line in enumerate(cell[: 2 + (r + c) % 2]):
                last = n == 1 + (r + c) % 2
                content += t(60 + c * 172, 90 + 40 * r + 11 * n, " ".join(line.split()[:2]) if last else line)
    text = key(doctwill.load(page(tmp_path / "a.pdf", content)).content)
    at = [[text.find(key(cell[0])) for cell in row] for row in rows]
    assert all(max(above) < min(below) for above, below in itertools.pairwise(at)), at


def test_wide_spaces_that_stand_below_each_other_are_no_gutter(tmp_path):
    pick, lines = random.Random(3), []
    words = " ".join(line for text in prose(2, 18, 40) for line in text).split()
    while len(lines) < 24 and len(words) > 14:
        lines.append(" ".join(words.pop(pick.randrange(len(words))) for _ in range(9)))
    out = b""
    for n, line in enumerate(lines):
        space = (400 - width(line)) / line.count(" ")
        out += b"%.3f Tw " % space + t(60, 90 + 11 * n, line)
    text = key(doctwill.load(page(tmp_path / "a.pdf", out + b"0 Tw\n")).content)
    assert order(lines) in text


def test_wide_spaces_below_each_other_in_one_of_two_columns_are_no_gutter(tmp_path):
    """Some lines set to both edges have wider spaces than the ones beside them, as few words fit into them."""
    left, right = prose(2, 28, 36)
    right[24:30] = [
        "council south road closed report spring",
        "second from winter rose council budget",
        "budget behind year report wrote spring",
        "spring closed road bridge built budget",
        "before small south council budget opened",
        "spring plan before before council found",
    ]
    text = key(doctwill.load(page(tmp_path / "a.pdf", by_rows([left, right], 28))).content)
    assert order(left, right) in text


def test_a_vertical_line_in_the_margin_leaves_the_columns(tmp_path):
    pool = iter(signs("zh", 3 * 24 * 14 + 12, 5))
    texts = [["".join(next(pool) for _ in range(14)) for _ in range(24)] for _ in range(3)]
    margin = "".join(next(pool) for _ in range(12))
    for text in texts:
        text[::3] = [line[:2] + "，" + line[3:] for line in text[::3]]
    lines = [(b"F1", 60 + 164 * c, 80 + 14 * n, text[n]) for n in range(24) for c, text in enumerate(texts)]
    show = b"BT /%s 10 Tf 1 0 0 1 %.2f %.2f Tm <%s> Tj ET\n"
    content = b"".join(
        show % (font, x, H - top, line.encode("utf-16-be").hex().encode())
        for font, x, top, line in [*lines, (b"F2", 580, 90, margin)]
    )
    text = doctwill.load(ideographs(tmp_path / "a.pdf", "zh", content)).content
    assert order(*texts) in key(text), text
    assert margin in key(text), text


@pytest.mark.parametrize("gap", [1, 3, 5])
@pytest.mark.parametrize("drawing", ["one-show", "separate", "spaces", "frame"])
def test_a_recurring_gap_in_a_display_quotation_does_not_cut_the_lines(tmp_path, gap, drawing):
    rows = [
        ("We had never", "seen the rain"),
        ("fall so hard", "in early June"),
        ("that the old", "water channel"),
        ("could barely", "drain it all."),
    ]
    content = t(60, 76, "The following message came from our local reporter.", 11)
    size = 10 if drawing == "frame" else 16
    if drawing == "frame":
        content += b"48 480 470 180 re S\n"
    for i, (first, last) in enumerate(rows):
        top = 160 + i * (13 if size == 10 else 21)
        if drawing == "one-show":
            content += b"BT /F1 16 Tf 72 %d Td [(%s) %d (%s)] TJ ET\n" % (
                H - top,
                first.encode(),
                -1000 * gap,
                last.encode(),
            )
        elif drawing == "spaces":
            content += t(72, top, first + " " * (2 * gap) + last, size)
        else:
            content += t(72, top, first, size) + t(72 + size * (6 + gap), top, last, size)
    content += t(60, 385, "The council considered it at its next regular meeting.", 11)
    doc = doctwill.load(page(tmp_path / "quotation.pdf", content))
    expected = " ".join(word for row in rows for word in row)
    assert " ".join(doc.content.split()).count(expected) == 1
    assert "The council considered it at its next regular meeting." in doc.content
    assert not doc.tables


def test_two_short_columns_keep_their_own_sentences(tmp_path):
    left = ["We work in", "the morning", "and go home", "at midday."]
    right = ["They arrive", "by bicycle", "and stay", "until dark."]
    runs = t(60, 76, "Report from the district office", 11)
    for i, (a, b) in enumerate(zip(left, right, strict=True)):
        runs += t(72, 160 + i * 21, a, 16) + t(216, 160 + i * 21, b, 16)
    runs += t(60, 385, "The following week the teams switched places.", 11)
    doc = doctwill.load(page(tmp_path / "columns.pdf", runs))
    assert order(left, right) in key(doc.content)


def test_an_unbroken_sentence_can_still_run_over_two_columns(tmp_path):
    left = ["The harbour", "opened early", "on weekdays", "during the"]
    right = ["first summer", "and the fish", "arrived at", "first light."]
    runs = b"".join(
        t(72, 120 + 13 * i, a, 10) + t(163, 120 + 13 * i, b, 10)
        for i, (a, b) in enumerate(zip(left, right, strict=True))
    )
    doc = doctwill.load(page(tmp_path / "paragraph.pdf", runs))
    assert order(left, right) == key(doc.content)


@pytest.mark.parametrize("down", [False, True])
@pytest.mark.parametrize("right_edge", [167, 187])
def test_a_framed_inset_respects_the_direction_of_the_runs(tmp_path, down, right_edge):
    left = ["The harbour", "opened early", "on weekdays", "during the"]
    right = ["first summer", "and the fish", "arrived at", "first light."]
    across = [
        ("The river was", "once a small"),
        ("thread which", "ran between"),
        ("two villages", "before the"),
        ("workers dug", "a new canal."),
    ]
    lines = list(zip(left, right, strict=True)) if down else across
    runs = [
        (t(72, 160 + 13 * i, a, 10), t(right_edge, 160 + 13 * i, b, 10)) for i, (a, b) in enumerate(lines)
    ]
    if down:
        data = b"".join(a for a, b in runs) + b"".join(b for a, b in runs)
    else:
        data = b"".join(a + b for a, b in runs)
    doc = doctwill.load(page(tmp_path / "inset.pdf", b"48 480 470 180 re S\n" + data))
    assert key(doc.content) == (order(left, right) if down else order(*across))


def test_the_words_of_a_drawing_stay_out_of_the_text_beside_it(tmp_path):
    text, pick = prose(2, 18, 36)[0], random.Random(4)
    rows = [(90 + 11 * n, 60, line) for n, line in enumerate(text)]
    names = [
        f"{word} valve {n}"
        for n, word in enumerate(["inner", "outer", "upper", "lower", "main", "spare"] * 4)
    ]
    rows += [(94.5 + 15.4 * n, 330 + 15 * pick.randrange(8), name) for n, name in enumerate(names)]
    content = b"".join(t(x, top, line) for top, x, line in sorted(rows))
    found = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(text) in key(found), found


POEM = [
    "The boats came home",
    "Before the light was gone",
    "The town was still",
    "And nobody was on",
    "The bridge above the river",
    "Where the lanterns shone",
    "Then someone sang",
    "A quiet winter song",
    "The water heard",
    "And carried it along",
]


def test_a_poem_in_a_box_beside_the_text_is_read_on_its_own(tmp_path):
    text = prose(2, 18, 36)[0]
    rows = [(90 + 11 * n, 60, line, (237 - width(line)) / line.count(" ")) for n, line in enumerate(text)]
    rows += [(178 + 14 * n, 330, line, 0) for n, line in enumerate(POEM)]
    content = b"".join(b"%.3f Tw " % space + t(x, top, line) for top, x, line, space in sorted(rows))
    found = doctwill.load(page(tmp_path / "a.pdf", content + b"0 Tw\n")).content
    assert order(text) in key(found), found
    assert order(POEM) in key(found), found


def test_the_choices_of_a_question_stay_in_their_row(tmp_path):
    pick = random.Random(8)
    nouns = ["bridge", "winter", "harbour", "lantern", "river", "council", "budget", "garden", "window"]
    rows = [[f"{n}. a) the {pick.choice(nouns)}"] for n in range(1, 13)]
    rows = [row + [f"{mark}) a {pick.choice(nouns)} {n}" for mark in "bcd"] for n, row in enumerate(rows)]
    cells = [(60 + 125 * c, 90 + 11 * r, cell) for r, row in enumerate(rows) for c, cell in enumerate(row)]
    content = b"".join(t(x, top, cell.replace(")", "\\)")) for x, top, cell in cells)
    text = key(doctwill.load(page(tmp_path / "a.pdf", content)).content)
    for row in rows:
        assert order(row) in text, text


@pytest.mark.parametrize("degrees", [-1.5, -1.2, -1.0, -0.7, 0.7, 1.0, 1.2, 1.5])
def test_columns_of_a_scan_that_lies_aslant(tmp_path, degrees):
    texts, climb = prose(3, 14, 40), math.tan(math.radians(degrees))
    content = scan(612, 792) + b"3 Tr\n"
    for n in range(40):
        for c, text in enumerate(texts):
            at = 60.0 + c * (155 + 14)
            space = (155 - width(text[n])) / text[n].count(" ")
            for word in text[n].split():
                content += t(at, 90 + 11 * n - climb * (at - 60), word)
                at += width(word) + 4.5 + space
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(*texts) in key(text), text


def test_a_table_in_a_column_keeps_its_rows(tmp_path):
    texts = [sentences(text) for text in prose(2, 14, 44)]
    rows = [["Year", "Boats", "Nets"]] + [
        [str(1990 + n), str(37 * n + 11), str(91 * n + 7)] for n in range(6)
    ]
    cells = [
        (60 + 80 * c, 249.5 + 22 * n, cell, 0) for n, row in enumerate(rows) for c, cell in enumerate(row)
    ]
    for c, text in enumerate(texts):
        lines = [(n, line) for n, line in enumerate(text) if c or not 14 <= n < 28]
        cells += [
            (60 + 253 * c, 90 + 11 * n, line, (239 - width(line)) / line.count(" ")) for n, line in lines
        ]
    content = b"".join(
        b"%.3f Tw " % space + t(x, top, words)
        for x, top, words, space in sorted(cells, key=lambda cell: (cell[1], cell[0]))
    )
    text = doctwill.load(page(tmp_path / "a.pdf", content + b"0 Tw\n")).content
    assert order(texts[0][:14], *rows, texts[0][28:], texts[1]) in key(text), text


WORDLIST = [
    ("das alte haus", "la casa vieja"),
    ("der kleine hafen", "el puerto chico"),
    ("die stadt", "la ciudad"),
    ("das wasser", "el agua"),
    ("der lange winter", "el invierno largo"),
    ("die frau des lehrers", "la mujer del maestro"),
    ("das boot", "el barco"),
    ("der rat", "el consejo"),
    ("die enge strasse", "la calle estrecha"),
    ("das licht", "la luz"),
]


def test_a_list_of_words_below_two_columns_keeps_its_pairs(tmp_path):
    texts = prose(2, 14, 30)
    pairs = b"".join(
        t(x, 450 + 13 * n, word) for n, pair in enumerate(WORDLIST) for x, word in zip((60, 313), pair)
    )
    text = doctwill.load(page(tmp_path / "a.pdf", by_rows(texts, 14) + pairs)).content
    assert order(*texts) in key(text), text
    for pair in WORDLIST:
        assert order(pair) in key(text), text


def test_the_remarks_of_a_program_stay_at_their_lines(tmp_path):
    names = ["path", "mode", "scale", "layer", "width", "depth"]
    names += ["limit", "order", "state", "color", "shape", "count"]
    rows = [
        (f"{name.upper()} = value {n}", f"; the {name} of the drawing, as set before")
        for n, name in enumerate(names)
    ]
    content = b"".join(
        t(x, 90 + 11 * n, part) for n, row in enumerate(rows) for x, part in zip((60, 200), row)
    )
    text = key(doctwill.load(page(tmp_path / "a.pdf", content)).content)
    for row in rows:
        assert order(row) in text, text


def test_amounts_with_the_sign_of_their_money_stay_in_their_rows(tmp_path):
    rows = [[f"kr. {n + 11 * c} {100 + 7 * n + c}" for c in range(4)] for n in range(11, 27)]
    content = b"".join(
        t(60 + 125 * c, 90 + 11 * r, cell) for r, row in enumerate(rows) for c, cell in enumerate(row)
    )
    text = key(doctwill.load(page(tmp_path / "a.pdf", content)).content)
    for row in rows:
        assert order(row) in text, text


def test_a_blank_that_is_painted_by_itself_parts_two_words(tmp_path):
    texts, content = prose(2, 14, 40), b""
    names, left = zip(*(line.upper().split(" ", 1) for line in texts[0]), strict=True)
    names = [f"{n}{name}" for n, name in enumerate(names)]
    for n, parts in enumerate(zip(names, sentences(left), sentences(texts[1]), strict=True)):
        name, first, second = parts
        blank, top = 60 + width(name), 90 + 11 * n
        content += t(60, top, name) + t(blank, top, " ", 1.6)
        content += one_run(top, [(blank + 0.8, 298.2 - blank, first)]) + one_run(top, [(313, 239, second)])
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert set(names) <= set(text.replace("*", "").split()), text


def test_a_line_that_runs_into_the_next_column_ends_with_a_word(tmp_path):
    texts, content = [sentences(text) for text in prose(2, 10, 40)], b""
    for n, (left, right) in enumerate(zip(*texts, strict=True)):
        parts = [(60, 241, left), (311, 241, right)]
        if n == 12:
            parts = [(60, 255, left + " LIGHTHOUSE"), (311, 241, "KEEPERS " + right)]
        for part in parts:
            content += one_run(90 + 11 * n, [part])
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert {"LIGHTHOUSE", "KEEPERS"} <= set(text.split()), text


@pytest.mark.parametrize("same", [1, 3], ids=["each-row-once", "rows-that-are-there-again"])
def test_a_table_of_words_with_their_weights_keeps_its_rows(tmp_path, same):
    said = ["well, yes", "good evening", "harbour", "on the way", "see you"]
    said += ["river", "so, then", "lantern", "not now", "winter"]
    rows = [
        [said[n % 10], f"-{1.24 - 0.041 * n:.3f}", said[(3 * n + 6) % 10], f"{1.05 - 0.037 * n:.3f}"]
        for n in [*(n % (15 // same) for n in range(15)), *range(15, 21)]
    ]
    content = b"".join(
        t(x - width(cell, 10), 230 + 12 * n, cell, 10)
        for n, row in enumerate(rows)
        for x, cell in zip((256, 298, 371, 412), row, strict=True)
    )
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    for row in rows:
        assert order(row) in key(text), text


NAME = "Report by Ekstro"
IN_THE_WORD = b"BT /F1 18 Tf 1 0 0 1 60 %d Tm [(%s) 500 (\xa8) (m)] TJ ET\n" % (H - 60, NAME.encode())
BY_ITSELF = t(60, 60, f"{NAME}m", 18) + t(60 + width(NAME[:-1], 18), 60, "\u00a8", 18)


@pytest.mark.parametrize(
    ("name", "joined"), [(IN_THE_WORD, True), (BY_ITSELF, False)], ids=["in-the-word", "by-itself"]
)
def test_a_page_with_an_accent_over_its_letter_is_read_by_columns(tmp_path, name, joined):
    texts = [sentences(text) for text in prose(2, 14, 40)]
    text = doctwill.load(page(tmp_path / "a.pdf", name + by_rows(texts, 14, joined=joined))).content
    assert order(*texts) in key(text), text
    assert "Ekström" in text


def test_signs_with_a_font_of_their_own_stay_in_their_lines(tmp_path):
    texts, content = [sentences(text) for text in prose(2, 14, 40)], b""
    for n, (left, right) in enumerate(zip(*texts, strict=True)):
        top = 90 + 11 * n
        content += one_run(top, [(60, 230, left)]) + one_run(top, [(313, 239, right)])
        content += t(290.5, top, "\u20ac", font=b"F2") + t(295, top, ".") if n % 5 == 4 else b""
    text = "".join(doctwill.load(page(tmp_path / "a.pdf", content)).content.replace("*", "").split())
    for line in texts[0][4::5]:
        assert "".join(f"{line}\u20ac.".split()) in text, text


def test_the_small_numbers_of_verses_stay_beside_their_verses(tmp_path):
    verses, below = sentences(prose(1, 160, 21, 11)[0]), prose(1, 14, 12, 11)[0]
    content = b"".join(t(92, 90 + 13.4 * n, line, 11) for n, line in enumerate(verses))
    content += b"".join(t(74, 88 + 13.4 * n, str(n // 3 + 1), 7) for n in range(0, 21, 3))
    content += b"".join(t(57, 100 + 13.4 * n, line, 11) for n, line in enumerate(below, 21))
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    for n in range(3, 21, 3):
        assert key(f"{n // 3 + 1}{verses[n]}") in key(text), text


NAMES = [["homepage"], ["head of the house"], ["short description"], ["teaching and research", "staff"]]
NAMES += [["courses of study and", "degrees"], ["areas"], ["focus of the scientific", "research"]]
NAMES += [["special resources, like", "collections"], ["journal"], ["prizes and awards"]]


@pytest.mark.parametrize(("left", "sign"), [(170, ":"), (202, "")], ids=["with-a-colon", "without-a-sign"])
def test_names_stay_with_the_texts_beside_them(tmp_path, left, sign):
    lines = iter(textwrap.wrap(" ".join(prose(1, 0, 90)[0]), (552 - left) * 2 // 9))
    entries, names, texts, top = [], b"", b"", 90
    for n, (name, count) in enumerate(zip(NAMES, [1, 1, 8, 5, 5, 1, 3, 4, 1, 1], strict=True)):
        text = [next(lines) for _ in range(count)]
        text = [*text[:-1], " ".join(text[-1].split()[: 3 + n % 4]) + "."]
        text[0] = text[0].capitalize()
        entries.append([*name[:-1], name[-1] + sign, *text])
        names += b"".join(t(60, top + 11 * i, line) for i, line in enumerate(entries[-1][: len(name)]))
        texts += b"".join(t(left, top + 11 * i, line) for i, line in enumerate(text))
        top += 11 * max(count, len(name)) + 5
    text = doctwill.load(page(tmp_path / "a.pdf", names + texts)).content
    for entry in entries:
        assert order(entry) in key(text), text


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
@pytest.mark.parametrize("sign", ["{}.", "{}"], ids=["with-a-point", "bare"])
def test_the_numbers_of_a_list_stay_at_their_items_in_the_second_column(tmp_path, sign, joined):
    left, right = prose(2, 32, 33)[0], prose(2, 60, 33)[1]
    content, numbered = b"", []
    for n, (a, b) in enumerate(zip(left, right, strict=True)):
        top, parts = 90 + 11 * n, [(60, 230, a), (318, 216, b)]
        content += b"".join(one_run(top, run) for run in ([parts] if joined else [[part] for part in parts]))
        if n % 3 == 0:
            content += t(304, top, sign.format(n // 3 + 1))
            numbered.append(str(n // 3 + 1))
        numbered.append(b)
    text = doctwill.load(page(tmp_path / "a.pdf", content)).content
    assert order(left, numbered) in key(text), text


def spaced(x, top, room, line):
    """A line set to both edges, or only to the left one if a sentence ends in it."""
    space = 0 if line.endswith(".") else (room - width(line)) / line.count(" ")
    return b"%.3f Tw " % space + t(x, top, line)


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
@pytest.mark.parametrize("white", [0, 3])
@pytest.mark.parametrize("count", [3, 5])
def test_paragraphs_of_two_columns_that_start_beside_each_other_are_no_cells(tmp_path, count, white, joined):
    texts, content = prose(2, 40, 30), b""
    for c, text in enumerate(texts):
        text[::count] = [line.capitalize() for line in text[::count]]
        ends = [" ".join(line.split()[: 3 + (n + c) % 3]) for n, line in enumerate(text[count - 1 :: count])]
        text[count - 1 :: count] = [f"{line}." for line in ends]
    for n, row in enumerate(zip(*texts, strict=True)):
        top, indent = 90 + 11 * n + white * (n // count), 0 if n % count else 12
        parts = [(60 + 253 * c + indent, 239 - indent, line) for c, line in enumerate(row)]
        if joined:
            parts = [(x, width(line) if line.endswith(".") else room, line) for x, room, line in parts]
            content += one_run(top, parts)
        else:
            content += b"".join(spaced(x, top, room, line) for x, room, line in parts)
    text = doctwill.load(page(tmp_path / "a.pdf", content + b"0 Tw\n")).content
    assert order(*texts) in key(text), text


NOUNS = "Rat Brücke Winter Fluss Straße Haus Stadt Hafen Jahr Bericht Schule Kirche Markt Garten Wasser Licht Wald Berg"
WORDS = "der die das und im am von mit über nach neue alte kleine große vor bei"


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
@pytest.mark.parametrize("nouns", [0.6, 0.7])
def test_columns_with_many_nouns_in_capitals_are_text(tmp_path, nouns, joined):
    pick, texts = random.Random(7), []
    for _ in range(2):
        text, line = [], pick.choice(NOUNS.split())
        while len(text) < 40:
            word = pick.choice((NOUNS if pick.random() < nouns else WORDS).split())
            word += "," if pick.random() < 0.12 else ""
            if width(f"{line} {word}") > 239:
                text.append(line)
                line = word
            else:
                line += f" {word}"
        texts.append(text)
    text = doctwill.load(page(tmp_path / "a.pdf", by_rows(texts, 14, joined=joined))).content
    assert order(*texts) in key(text), text


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
@pytest.mark.parametrize("lower", [0, 5.5], ids=["at-one-height", "between-the-lines"])
def test_a_title_above_two_columns_comes_behind_the_column_beside_it(tmp_path, lower, joined):
    title, texts, room = "The council built a bridge before the winter closed", prose(3, 14, 48), 464 / 3
    beside, texts = texts[0], [text[:38] for text in texts[1:]]
    for text, end in [(beside, True), (texts[0], False), (texts[1], True)]:
        text[0] = text[0].capitalize()
        text[-1] = " ".join(text[-1].split()[:3]) + "." if end else text[-1]
    content = b"".join(spaced(60, 90 + lower + 11 * n, room, line) for n, line in enumerate(beside))
    content += b"0 Tw " + t(74 + room, 180, title, 11)
    for n, row in enumerate(zip(*texts, strict=True)):
        parts = [(60 + (c + 1) * (room + 14), room, line) for c, line in enumerate(row)]
        if joined:
            parts = [(x, width(line) if line.endswith(".") else room, line) for x, room, line in parts]
            content += b"0 Tw " + one_run(200 + 11 * n, parts)
        else:
            content += b"".join(spaced(x, 200 + 11 * n, room, line) for x, room, line in parts)
    text = doctwill.load(page(tmp_path / "a.pdf", content + b"0 Tw\n")).content
    assert order(beside, [title], *texts) in key(text), text


@pytest.mark.parametrize("count", [2, 3])
def test_tags_that_follow_the_rows_do_not_tear_the_columns(tmp_path, count):
    texts = prose(count, 14, 40)
    rows = by_rows(texts, 14, joined=True).splitlines(keepends=True)
    data = b"".join(b"/P <</MCID %d>> BDC %sEMC\n" % (n, row) for n, row in enumerate(rows[:40]))
    text = doctwill.load(tagged_page(tmp_path / "a.pdf", data, range(40))).content
    assert order(*texts) in key(text), text


def test_tags_keep_the_numbers_of_a_list_at_its_lines(tmp_path):
    titles = [" ".join(line.split()[:5]).capitalize() for line in prose(1, 200, 24)[0]]
    data, tag = b"", 0
    for n, title in enumerate(titles):
        for x, part in [(60, f"II/{n + 1} :"), (130, title)]:
            data += b"/P <</MCID %d>> BDC %sEMC\n" % (tag, t(x, 90 + 13 * n, part))
            tag += 1
    text = doctwill.load(tagged_page(tmp_path / "a.pdf", data, range(tag))).content
    for n, title in enumerate(titles):
        assert key(f"II/{n + 1} : {title}") in key(text), text


def test_a_date_from_the_right_in_the_running_head_leaves_the_columns(tmp_path):
    date = "\u05d9\u05d5\u05dd \u05e8\u05d0\u05e9\u05d5\u05df"
    signs = sorted(set(date))
    cmap = b"\n".join(
        [b"%d beginbfchar" % len(signs)]
        + [b"<%02x><%s>" % (65 + n, c.encode("utf-16-be").hex().encode()) for n, c in enumerate(signs)]
        + [b"endbfchar"]
    )
    shown = bytes(65 + signs.index(c) for c in reversed(date)).hex().encode()
    texts = [sentences(text) for text in prose(3, 14, 40)]
    content = t(60, 50, "Page 35") + b"BT /R 9 Tf 1 0 0 1 480 %d Tm <%s> Tj ET\n" % (H - 50, shown)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R/R 7 0 R>>>>>>" % H,
        4: stream(content + by_rows(texts, 14)),
        **FONTS,
        7: b"<</Type/Font/Subtype/TrueType/BaseFont/Rose/FirstChar 65/LastChar %d/Widths[%s]/ToUnicode 8 0 R>>"
        % (64 + len(signs), b"600 " * len(signs)),
        8: stream(to_unicode(cmap)),
    }
    text = doctwill.load(write(tmp_path / "a.pdf", objects)).content
    assert order(*texts) in key(text), text
    assert date in text, text


@pytest.mark.parametrize("count", [3, 4, 5])
def test_paragraphs_beside_each_other_in_two_of_three_columns_are_no_cells(tmp_path, count):
    texts, room, parts = prose(3, 14, 40), 464 / 3, []
    for c, text in enumerate(texts):
        size = count if c else count + 3
        for n, line in enumerate(text):
            line = line if n % size else line.capitalize()
            line = line if (n + 1) % size else " ".join(line.split()[:2]) + "."
            text[n] = line
            parts.append((90 + 11 * n + (6 * (n // size) if c else 0), 60 + c * (room + 14), line))
    content = b"".join(spaced(x, top, room, line) for top, x, line in sorted(parts))
    text = doctwill.load(page(tmp_path / "a.pdf", content + b"0 Tw\n")).content
    assert order(*texts) in key(text), text


def test_a_label_before_its_paragraph_is_no_heading_though_a_tag_calls_it_one(tmp_path):
    names, (left, right) = ["Aims:", "Methods:", "Results:"], prose(2, 14, 30)
    data, tag, roles = b"", 0, {}
    for n, (a, b) in enumerate(zip(left, right, strict=True)):
        start, top, runs = 60, 90 + 11 * n, []
        if n % 10 == 0:
            name, a = names[n // 10], " ".join(a.split()[:-2])
            left[n], start, roles[tag] = f"{name} {a}", 66 + width(name), b"H2"
            runs.append(t(60, top, name, 9, b"F2"))
        for run in [*runs, one_run(top, [(start, 299 - start, a), (313, 239, b)])]:
            data += b"/P <</MCID %d>> BDC %sEMC\n" % (tag, run)
            tag += 1
    doc = doctwill.load(tagged_page(tmp_path / "a.pdf", data, range(tag), roles=roles))
    assert order(left, right) in key(doc.content), doc.content
    assert not [line for line in doc.content.splitlines() if line.startswith("#")], doc.content
