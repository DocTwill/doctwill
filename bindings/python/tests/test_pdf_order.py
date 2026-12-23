"""The words of a printed line stay together, whatever order the producer painted them in.

Producers paint note marks after their text, lines from right to left, the cells of a table column
by column and two columns of prose line by line across the page. A reading in paint order may set
the words of one line apart only where the page divides them, and a mark belongs to the word it
touches. Each case has a near miss where the reading in paint order is right and stays.
"""

import re
import unicodedata

import doctwill
import pytest
from test_pdf_characters import stream, write

H = 792
# Every letter half as wide as the size of the font, so that the places of the words are known.
WIDTHS = b"/FirstChar 32/LastChar 255/Widths[%s]/Encoding/WinAnsiEncoding" % b" ".join([b"500"] * 224)
FONTS = {
    5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica%s>>" % WIDTHS,
    6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold%s>>" % WIDTHS,
}


def width(words, size=9):
    return 0.5 * size * len(words)


def page(path, content):
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R"
            b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>" % H,
            4: stream(content),
            **FONTS,
        },
    )


def t(x, top, words, size=9, font=b"F1"):
    return b"BT /%s %.1f Tf 1 0 0 1 %.2f %.2f Tm (%s) Tj ET\n" % (
        font,
        size,
        x,
        H - top,
        words.encode("cp1252"),
    )


def grid(x0, top, widths, rows, height):
    """A table with a rule around every cell."""
    xs = [x0]
    for w in widths:
        xs.append(xs[-1] + w)
    out = b"0.5 w\n"
    for r in range(len(rows) + 1):
        y = H - (top + r * height)
        out += b"%.2f %.2f m %.2f %.2f l S\n" % (xs[0], y, xs[-1], y)
    for x in xs:
        out += b"%.2f %.2f m %.2f %.2f l S\n" % (x, H - top, x, H - (top + len(rows) * height))
    for r, row in enumerate(rows):
        for x, value in zip(xs, row):
            out += t(x + 4, top + r * height + 13, value)
    return out


def key(text):
    """Letters and digits, as a reader of the text sees the words one after the other, without the
    tags of tables written in HTML."""
    text = unicodedata.normalize("NFKC", re.sub(r"<[^>]*>", " ", text)).casefold()
    return "".join(c for c in text if c.isalnum())


def read(path, content):
    doc = doctwill.load(page(path, content))
    return doc.content, doc.metadata.get("reflowed_pages")


ROWS = [
    ("Long-term contracts in progress", "$582", "$872"),
    ("Commercial aircraft programs", "67,702", "68,106"),
    ("Capitalized precontract costs", "794", "648"),
    ("Commercial spare parts and other", "9,073", "9,197"),
    ("Total", "$78,151", "$78,823"),
]


def inventory(last, ruled, marked=True):
    """A table of inventories whose third row carries the raised note mark (1), and the note below it.
    Some producers add the marks at the end of the page."""
    content = t(36, 60, "Note 7 - Inventories", 10, b"F2")
    if ruled:
        rows = [("Region", "2022", "2021"), ("North", "12", "14"), ("South", "30", "28")]
        content += grid(36, 80, [200, 120, 120], rows, 18)
    content += t(36, 170, "Inventories at December 31 consisted of the following:")
    content += t(400, 190, "2022", font=b"F2") + t(520, 190, "2021", font=b"F2")
    marks = b""
    for i, (label, a, b) in enumerate(ROWS):
        top = 205 + 14 * i
        content += t(36, top, label) + t(440 - 5 * len(a), top, a) + t(560 - 5 * len(b), top, b)
        if label.startswith("Capitalized") and marked:
            mark = t(36 + width(label) + 1, top - 3, "(1)", 5.8)
            content, marks = (content, marks + mark) if last else (content + mark, marks)
    note = t(36, 290, "(1)", 5.8) if marked else b""
    body = t(
        46,
        293,
        "Capitalized precontract costs at December 31, 2022 include amounts related to tanker programs.",
    )
    body += t(36, 320, "Commercial aircraft programs inventory includes deferred production costs.")
    return content + (body + marks + note if last else note + body)


def test_a_note_mark_stays_at_its_word_wherever_it_is_painted(tmp_path):
    for last in (False, True):
        for ruled in (False, True):
            text, _ = read(tmp_path / f"marks-{last}-{ruled}.pdf", inventory(last, ruled))
            assert key("Capitalized precontract costs (1) 794 648") in key(text), (last, ruled, text)
            assert key("(1) Capitalized precontract costs at December 31") in key(text), (last, ruled, text)


def test_a_table_without_marks_keeps_its_reading_in_paint_order(tmp_path):
    # Near miss: nothing breaks a line, and the page keeps its reading in paint order, with the
    # inventory as a table. A page with a ruled table is listed as well.
    for ruled in (False, True):
        text, reflowed = read(tmp_path / f"plain-{ruled}.pdf", inventory(False, ruled, marked=False))
        assert "| Commercial aircraft programs | 67,702 | 68,106 |" in text, (ruled, text)
        assert reflowed == [1], (ruled, text)


ITEMS = [
    "Annual report of the board",
    "Statement of the auditors",
    "Accounts of the year",
    "Notes to the accounts",
]


def listed(last, indent):
    """The inventory, then a numbered list whose numbers some producers paint after their items."""
    items = [t(36 + indent, 350 + 16 * i, item) for i, item in enumerate(ITEMS)]
    numbers = [t(36, 350 + 16 * i, f"{i + 1}.") for i in range(len(ITEMS))]
    content = inventory(False, False, marked=False) + t(36, 334, "The board put before the meeting:")
    if last:
        return content + b"".join(items) + b"".join(numbers)
    return content + b"".join(n + i for n, i in zip(numbers, items))


def test_a_list_number_painted_after_its_item_stays_before_it(tmp_path):
    # Near miss: the numbers painted with their items. The items stand right behind their numbers,
    # or at an indent of their own. The numbers painted late do not cost the page the table that
    # its reading in paint order finds.
    for last in (False, True):
        for indent in (16, 24):
            text, reflowed = read(tmp_path / f"list-{last}-{indent}.pdf", listed(last, indent))
            for n, item in enumerate(ITEMS, 1):
                assert key(f"{n}. {item}") in key(text), (last, indent, text)
            assert "| Commercial aircraft programs | 67,702 | 68,106 |" in text, (last, indent, text)
            assert reflowed == [1], (last, indent, text)


def drawn(ops):
    """Words of (bold, size, x, baseline, text), painted in this order on a page 842 points high."""
    return b"".join(t(x, 842 - y, word, size, b"F2" if bold else b"F1") for bold, size, x, y, word in ops)


# A line with a raised note mark in it, and a raised mark of a line further down that the page lacks.
# Below them a caption and a small table.
WORDS_OF_LINE = (
    "straße dannye façade año mean survey rate données period mañana report données 2019 dose lodz dose"
)


def marked_line():
    ops, x = [], 50.0
    for word in WORDS_OF_LINE.split():
        ops.append((False, 9, x, 782, word))
        x += width(word) + 2.5
        if word == "survey":
            ops.append((False, 5.4, x - 2, 785.15, "4"))
            x += width("4", 5.4) + 1
    return ops


LINE = marked_line()
BELOW = [(False, 5.4, 164.007, 761.75, "9")]
CAPTION = [
    (True, 9, 50.0, 192.9, "Fig."),
    (True, 9, 72.228, 192.9, "25."),
    (False, 9, 91.304, 192.9, "1,234"),
    (True, 9, 122.905, 192.9, "(12)"),
    (False, 9, 146.79, 192.9, "rate"),
    (True, 9, 170.841, 192.9, "straße"),
    (True, 9, 206.722, 192.9, "über"),
    (False, 9, 233.248, 192.9, "søster"),
    (True, 9, 268.123, 192.9, "median"),
    (True, 9, 308.746, 192.9, "rate"),
    (True, 9, 332.797, 192.9, "result"),
    (True, 9, 365.624, 192.9, "straße"),
    (True, 9, 401.505, 192.9, "share"),
    (True, 9, 433.019, 192.9, "sample"),
    (True, 9, 472.591, 192.9, "budget"),
    (True, 9, 511.865, 192.9, "lodz"),
    (True, 8, 53.0, 174.18, "income"),
    (True, 8, 176.75, 174.18, "survey"),
    (True, 8, 206.211, 174.18, "données"),
    (True, 8, 300.5, 174.18, "method"),
    (True, 8, 333.938, 174.18, "survey"),
    (True, 8, 424.25, 174.18, "budget"),
    (True, 8, 455.156, 174.18, "über"),
    (False, 8, 53.0, 158.98, "façade"),
    (False, 8, 176.75, 158.98, "2019"),
    (False, 8, 300.5, 158.98, "7.25%"),
]


def test_a_line_painted_from_right_to_left_stays_whole_with_its_mark(tmp_path):
    text, _ = read(tmp_path / "backwards.pdf", drawn(LINE[::-1] + BELOW + CAPTION))
    assert WORDS_OF_LINE.replace("survey", "survey<sup>4</sup>") in text, text


def test_a_line_painted_from_left_to_right_stays_whole_with_its_mark(tmp_path):
    text, _ = read(tmp_path / "forwards.pdf", drawn(LINE + BELOW + CAPTION))
    assert WORDS_OF_LINE.replace("survey", "survey<sup>4</sup>") in text, text


# A header row painted column by column together with a row far below it, beside a small table
# painted the same way.
HEADER = [
    (True, 8, 53.0, 643.94, "region"),
    (False, 8, 53.0, 552.74, "analysis"),
    (True, 8, 112.625, 643.94, "dose"),
    (False, 8, 112.625, 552.74, "45%"),
    (True, 8, 172.25, 643.94, "straße"),
    (False, 8, 172.25, 552.74, "1,234"),
    (True, 8, 231.875, 643.94, "share"),
]
BESIDE = [
    (True, 8, 53.0, 497.12, "résumé"),
    (False, 8, 53.0, 481.92, "quarter"),
    (False, 8, 53.0, 466.72, "mañana"),
    (True, 8, 100.7, 497.12, "median"),
    (False, 8, 100.7, 481.92, "2019"),
    (False, 8, 100.7, 466.72, "(12)"),
    (True, 8, 148.4, 497.12, "trial"),
    (False, 8, 148.4, 481.92, "(12)"),
    (False, 8, 148.4, 466.72, "0.05"),
    (False, 8, 196.1, 466.72, "0.05"),
    (False, 8, 243.8, 466.72, "0.05"),
    (False, 8, 389.0, 509.4, "7.25%"),
    (False, 8, 468.5, 509.4, "0.05"),
    (False, 9, 372.916, 408.2, "budget"),
    (False, 9, 407.686, 408.2, "survey"),
    (False, 9, 440.829, 408.2, "county"),
    (True, 9, 474.408, 408.2, "budget"),
]


def by_rows(ops):
    return sorted(ops, key=lambda op: (-op[3], op[2]))


def test_a_header_painted_column_by_column_keeps_its_order(tmp_path):
    text, _ = read(tmp_path / "columns.pdf", drawn(HEADER + BESIDE))
    assert key("region dose straße share") in key(text), text


def test_a_header_painted_row_by_row_keeps_its_order(tmp_path):
    text, _ = read(tmp_path / "rows.pdf", drawn(by_rows(HEADER) + by_rows(BESIDE)))
    assert key("region dose straße share") in key(text), text


WORDS = [
    "the",
    "committee",
    "reviewed",
    "the",
    "annual",
    "budget",
    "and",
    "asked",
    "for",
    "a",
    "second",
    "reading",
    "of",
    "the",
    "proposal",
    "before",
    "the",
    "final",
    "vote",
    "members",
    "noted",
    "that",
    "costs",
    "rose",
    "in",
    "every",
    "region",
    "while",
    "income",
    "fell",
    "in",
    "two",
    "of",
    "them",
    "staff",
    "will",
    "report",
    "on",
    "the",
    "causes",
    "at",
    "the",
    "next",
    "meeting",
    "together",
    "with",
    "a",
    "plan",
    "to",
    "reduce",
    "spending",
]


def column(seed, lines=12, room=230):
    out, i = [], seed
    for _ in range(lines):
        line, used = [], 0.0
        while True:
            word = WORDS[i % len(WORDS)]
            step = width(word + " ")
            if used + step > room and line:
                break
            line.append(word)
            used += step
            i += 1
        out.append(" ".join(line))
    return out


def two_columns(across, room=230):
    """Two columns of prose on the same baselines, painted line by line across the page or column by
    column."""
    left, right = column(0, room=room), column(17, room=room)
    ops = {0: [], 1: []}
    for c, lines in enumerate((left, right)):
        for i, line in enumerate(lines):
            ops[c].append(t(60 + 260 * c, 80 + 11.5 * i, line))
    order = [op for pair in zip(ops[0], ops[1]) for op in pair] if across else ops[0] + ops[1]
    return b"".join(order), left, right


def test_two_columns_painted_across_the_page_are_read_one_after_the_other(tmp_path):
    content, left, right = two_columns(across=True)
    text, _ = read(tmp_path / "across.pdf", content)
    assert "|" not in text, text
    assert key(" ".join(left)) + key(" ".join(right)) in key(text), text


def test_two_narrow_columns_painted_across_the_page_are_read_one_after_the_other(tmp_path):
    # Near miss of the codes below: lines of two or three words show the right edge of their column.
    content, left, right = two_columns(across=True, room=75)
    assert all(" " in line for line in left + right)
    text, _ = read(tmp_path / "narrow.pdf", content)
    assert "|" not in text, text
    assert key(" ".join(left)) + key(" ".join(right)) in key(text), text


@pytest.mark.parametrize("across", [True, False], ids=["across", "one after the other"])
@pytest.mark.parametrize("columns", [1, 2])
def test_a_line_that_ends_with_a_space_gets_no_second_one(tmp_path, columns, across):
    texts = [[line + " " for line in column(17 * c)] for c in range(columns)]
    lines = [
        t(60 + 260 * c, 90 + 11 * n, line) for c, text in enumerate(texts) for n, line in enumerate(text)
    ]
    if across:
        lines = [line for n in range(len(texts[0])) for line in lines[n :: len(texts[0])]]
    text, _ = read(tmp_path / "a.pdf", b"".join(lines))
    assert key(" ".join(line for text in texts for line in text)) in key(text), text
    assert "  " not in text


def codes(rows, cols, code, across=True):
    """A table without rules whose fields are painted one by one: row by row, or column by column."""
    cells = [(r, c) for r in range(rows) for c in range(cols)]
    if not across:
        cells.sort(key=lambda rc: (rc[1], rc[0]))
    return b"".join(t(40 + 130 * c, 80 + 16 * r, code(r, c), 10) for r, c in cells)


def fields(text):
    table = [line for line in text.splitlines() if line.startswith("|") and "---" not in line]
    return [[c.strip() for c in line.strip("|").split("|")] for line in table]


def test_a_table_of_short_codes_painted_row_by_row_stays_a_table(tmp_path):
    # Fields of one word each fill their column as far as the widest of them, so that no field fits
    # behind another: that is no paragraph whose lines run on, even where the words start in small
    # letters.
    def code(r, c):
        return f"w{10 * r + c}"

    text, _ = read(tmp_path / "codes.pdf", codes(6, 4, code))
    assert fields(text) == [[code(r, c) for c in range(4)] for r in range(6)], text


def test_two_columns_painted_one_after_the_other_are_read_so(tmp_path):
    content, left, right = two_columns(across=False)
    text, _ = read(tmp_path / "down.pdf", content)
    assert "|" not in text, text
    assert key(" ".join(left)) + key(" ".join(right)) in key(text), text


def cited(dash):
    """A sentence with a raised range of notes, under a ruled table, and an exponent."""
    content = grid(72, 80, [200, 120, 120], [("Region", "2022", "2021"), ("North", "12", "14")], 18)
    start = "The effect was first reported in 2019"
    end = 72 + width(start)
    content += t(72, 160, start) + t(end + 0.5, 156.5, f"1{dash}3", 6)
    content += t(end + width("1-3", 6) + 3, 160, "and confirmed later.")
    start = "The error stayed below 10"
    end = 72 + width(start)
    content += (
        t(72, 175, start) + t(end + 0.5, 171.5, "-3", 6) + t(end + width("-3", 6) + 3, 175, "in all runs.")
    )
    return content


def test_a_raised_range_keeps_its_dash(tmp_path):
    text, _ = read(tmp_path / "range.pdf", cited("\u2013"))
    assert "2019<sup>1\u20133</sup>" in text, text


def test_a_raised_minus_stays_a_minus(tmp_path):
    # Near miss: a hyphen in a raised number is a minus, as in 10 to the minus third.
    text, _ = read(tmp_path / "minus.pdf", cited("-"))
    assert "10<sup>-3</sup>" in text, text


JUSTIFIED = [
    "or apparent active trading in such security or raising or",
    "depressing the price of such security for the purpose of",
    "inducing the purchase or sale of such security by others",
    "the government theory of prosecution in this case is plain",
]


def test_words_of_a_justified_line_with_wide_spaces_stay_a_line(tmp_path):
    # Ten words to a line, spread over the column with spaces of more than an em: equal in each line,
    # as justification sets them, and wider than the space that joins two pieces of a line.
    content = b""
    for n, line in enumerate(JUSTIFIED):
        words = line.split()
        space = (420 - width("".join(words), 12)) / (len(words) - 1)
        x = 72.0
        for w in words:
            content += t(x, 100 + 20 * n, w, 12)
            x += width(w, 12) + space
    text = doctwill.load(page(tmp_path / "justified.pdf", content)).content
    assert "|" not in text
    assert " ".join(JUSTIFIED) in re.sub(r"\s+", " ", text)


def test_numbers_of_a_table_that_stand_evenly_stay_in_their_columns(tmp_path):
    # Near miss: in each row of this table the numbers stand an equal space apart, but they keep to
    # the columns of the rows around them, right-aligned.
    rows = [("North", "12", "13", "14"), ("South", "112", "113", "114"), ("East", "1112", "1113", "1114")]
    content = b""
    for n, (label, *values) in enumerate(rows):
        content += t(72, 100 + 16 * n, label, 12)
        for c, v in enumerate(values):
            content += t(260 + 70 * c - width(v, 12), 100 + 16 * n, v, 12)
    text = doctwill.load(page(tmp_path / "evenly.pdf", content)).content
    table = [line for line in text.splitlines() if line.startswith("|") and "---" not in line]
    assert [[c.strip() for c in line.strip("|").split("|")] for line in table] == [list(r) for r in rows]


def test_two_column_paper_full_width_title_and_authors_stay_together(tmp_path):
    """A full-width centered title, author line with superscript affiliation marks,
    and email line drawn as multiple word spans above a two-column academic body
    must stay intact in reading order above both columns, not be sliced across the
    body gutter."""
    content = b""
    # Full-width centered title drawn as separate TJ/Tj word spans bridging x=306.
    x = 80.0
    for word in ("Trace-based", "Just-in-Time", "Type", "Specialization", "for", "Dynamic"):
        content += t(x, 76, word, 16, b"F2")
        x += width(word, 16) + 5.0
    content += t(265, 98, "Languages", 16, b"F2")

    # Author line with raised affiliation marks bridging x=306.
    x = 82.0
    authors = [
        ("Alice North", "*"),
        (", Bob South", "*"),
        (", Carol East", "+"),
        (", Dave West", "*"),
        (", Eve Center", "+"),
    ]
    for name, mark in authors:
        content += t(x, 134, name, 11)
        x += width(name, 11)
        content += t(x + 0.5, 130.5, mark, 7)
        x += width(mark, 7) + 1.0

    # Centered email line bridging x=306.
    content += t(105, 158, "{alice,bob,carol,dave,eve}", 9)
    content += t(105 + width("{alice,bob,carol,dave,eve}", 9) + 1.0, 158, "@example.org", 9)

    # Dense two-column body below (left col x=54..262, right col x=320..528, gutter=291).
    left_lines = [f"Left column line {n:02d} explains loop tracing." for n in range(1, 26)]
    right_lines = [f"Right column line {n:02d} reports speedups well." for n in range(1, 26)]
    for n, (l_txt, r_txt) in enumerate(zip(left_lines, right_lines, strict=True)):
        y = 220 + n * 14
        content += t(54, y, l_txt, 8.5)
        content += t(320, y, r_txt, 8.5)

    text, _ = read(tmp_path / "two_col_paper.pdf", content)
    flat = key(text)
    title_key = key("Trace-based Just-in-Time Type Specialization for Dynamic Languages")
    authors_key = key("Alice North Bob South Carol East Dave West Eve Center")
    email_key = key("alice bob carol dave eve example org")
    left_key = key(" ".join(left_lines))
    right_key = key(" ".join(right_lines))
    assert title_key in flat, f"title split in:\n{text[:800]}"
    assert authors_key in flat, f"authors split in:\n{text[:800]}"
    assert email_key in flat, f"email split in:\n{text[:800]}"
    assert (
        flat.index(title_key)
        < flat.index(authors_key)
        < flat.index(email_key)
        < flat.index(left_key)
        < flat.index(right_key)
    ), text[:1000]


def told(name, seed, lines, room=230):
    """Prose whose lines each hold a word of their own."""
    out = []
    for n, line in enumerate(column(seed, lines, room - width(name + "00 ")), 1):
        first, _, rest = line.partition(" ")
        out.append(f"{first} {name}{n:02d} {rest}".strip())
    return out


def test_a_quotation_in_large_letters_between_two_columns_cuts_neither(tmp_path):
    """The columns go on beside it with shorter lines. Taken for a title over both of them it would
    part the page in two, and each column would be read in two pieces."""
    left = told("west", 0, 16) + told("mid", 5, 7, 150) + told("low", 9, 17)
    right = told("east", 17, 16) + told("far", 23, 7, 150) + told("end", 31, 17)
    content = b""
    for n in range(40):
        content += t(60, 80 + 11.5 * n, left[n])
        content += t(400 if 16 <= n < 23 else 320, 80 + 11.5 * n, right[n])
    for n, words in enumerate(("Nobody had seen", "the harbour that", "quiet before")):
        content += t(222, 80 + 11.5 * (17.5 + 2 * n), words, 18, b"F2")
    text, _ = read(tmp_path / "quotation.pdf", content)
    names = re.compile(r"\b(?:west|mid|low|east|far|end)\d\d\b")
    assert names.findall(text) == names.findall(" ".join(left + right)), text


def test_tall_stretched_brace_and_display_numeral_do_not_pull_adjacent_prose_lines(tmp_path):
    """A vertically stretched grouping brace or oversized display numeral standing
    beside multiple lines of body prose must not pull those prose lines (or their
    leading glyphs) onto its baseline as if they were raised superscripts, while
    genuine superscripts on the same page still stay inline."""
    content = b""
    # Stretched left curly brace (14pt font * 9x vertical Tm = 126pt tall) at y_pdf=540 (top=252).
    content += b"BT /F1 14.0 Tf 1.0 0 0 9.0 30.00 540.00 Tm ({) Tj ET\n"

    # Four prose lines painted glyph-by-glyph beside the stretched brace (y_pdf=596..554).
    brace_lines = [
        "alpha chamber pressure sensor reading forty bar",
        "beta manifold intake valve clearance seven mm",
        "gamma coolant pump impeller speed twelve rpm",
        "delta exhaust baffle bracket torque nine nm",
    ]
    for idx, line in enumerate(brace_lines):
        y_top = 196 + idx * 14
        x = 56.0
        for ch in line:
            content += t(x, y_top, ch, 9.0)
            x += width(ch, 9.0)

    # Oversized 36pt display numeral beside a 3-line 10pt callout ending in a short 1-word line,
    # all slightly above the numeral's baseline (so none share its baseline by coincidence).
    content += t(40.0, 344.0, "01", 36.0, b"F2")
    callout_lines = [
        "Inspect every gasket before reassembly.",
        "Record serial numbers in the ledger.",
        "Done.",
    ]
    for idx, line in enumerate(callout_lines):
        content += t(86.0, 314.0 + idx * 12.0, line, 10.0)

    # Real raised superscripts on the same page must remain attached to their bases.
    content += t(40.0, 400.0, "Check the 3", 10.0)
    sx = 40.0 + width("Check the 3", 10.0)
    for ch in "rd":
        content += t(sx, 396.0, ch, 6.5)
        sx += width(ch, 6.5)
    content += t(sx + 2.0, 400.0, "valve now.", 10.0)

    doc = doctwill.load(page(tmp_path / "tall_brace.pdf", content))
    flat = key(doc.content)
    for line in brace_lines:
        assert key(line) in flat, f"line shredded: {line!r}\n{doc.content}"
    for line in callout_lines:
        assert key(line) in flat, f"callout line broken: {line!r}\n{doc.content}"
    assert key(" ".join(callout_lines)) in flat, f"callout split by numeral:\n{doc.content}"
    assert key("Check the 3rd valve now.") in flat, doc.content


def test_two_columns_of_runs_whose_letters_go_from_right_to_left(tmp_path):
    """Quartz writes Hebrew so: the spacing takes back more than a letter is wide.

    The box of such a run has a negative width. The page was refused when the run also ended with a blank.
    """
    words = ["drawkcab", "sdrow owt", "enil a", "txet fo", "sdrow", "erom", "dna", "tsal"]
    runs = [(x, 200 + 14 * row, word + " ") for row, word in enumerate(words) for x in (250, 520)]
    painted = b"-9 Tc\n" + b"".join(t(x, top, word) for x, top, word in runs)
    doc = doctwill.load(page(tmp_path / "backwards.pdf", painted))
    assert sorted(re.findall(r"[a-z]+", doc.content)) == sorted(" ".join(words * 2).split())


INVITATION = [
    ("Date:", ["Tuesday, the seventh of April"]),
    ("Time:", ["half past five: social hour", "half past six: dinner", "half past seven: talk"]),
    ("Place:", ["Colarusso in Moosic", "4500 Birney Avenue, at the second light"]),
    ("Speaker:", ["George Roberts, engineer of the district", "Department of Transportation, Dunmore"]),
    ("Program:", ["State of the district and its bridges"]),
    ("Price:", ["25 dollars for each person", "Guests who do not come may be charged"]),
]


@pytest.mark.parametrize("font", [b"F1", b"F2"])
def test_labels_stay_with_their_texts_in_letters_of_every_weight(tmp_path, font):
    """Labels in a column of their own are no column of text, and bold letters change no order."""
    labels, texts, top = b"", b"", 200
    for label, lines in INVITATION:
        labels += t(43, top, label, 10, font)
        for line in lines:
            texts += t(151, top, line, 10)
            top += 12
        top += 10
    text = doctwill.load(page(tmp_path / "invitation.pdf", labels + texts)).content
    told = " ".join(" ".join([label, *lines]) for label, lines in INVITATION)
    assert re.findall(r"\w+", text) == re.findall(r"\w+", told)


TITLES = [
    [
        "Creation of a division for the south and of a division",
        "for the east of Europe",
        "and for the north of Asia",
    ],
    [
        "Return of the division of the countries in Latin America",
        "to the group of experts",
        "of the United Nations",
    ],
    [
        "Declaration on the aims and on the work of the group",
        "of experts on geographical",
        "names in all languages",
    ],
]
BODY = [
    "The Conference,",
    "Noting that the group of experts has done the work that it was given,",
    "Noting also that the names of many places are written in several ways,",
    "Recalling what it said on the names of places in its first resolution,",
    "Recommends as follows.",
    "The group meets again before the next conference, in the same place,",
    "and tells the conference what it has found.",
]


def tagged(path, paragraphs):
    """A page whose tags say no more than which of its texts are one paragraph."""
    kids = b" ".join(b"%d 0 R" % (9 + at) for at in range(len(paragraphs)))
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 %d]/Contents 4 0 R/StructParents 0"
            b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>" % H,
            4: stream(b"".join(b"/P<</MCID %d>>BDC\n%sEMC\n" % each for each in enumerate(paragraphs))),
            7: b"<</Type/StructTreeRoot/K 8 0 R/ParentTree<</Nums[0[%s]]>>>>" % kids,
            8: b"<</Type/StructElem/S/Document/P 7 0 R/K[%s]>>" % kids,
            **{
                9 + at: b"<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K %d>>" % at
                for at in range(len(paragraphs))
            },
            **FONTS,
        },
    )


@pytest.mark.parametrize("lines", [1, 2, 3])
def test_a_title_that_hangs_beside_its_number_stays_whole(tmp_path, lines):
    """Its second line stands between the numbers, as the label of several table rows does."""
    content, top, expected = b"", 80, ""
    for number, title in enumerate(TITLES, 1):
        content += t(90, top, f"VI/{number}", font=b"F2")
        for line in title[:lines]:
            content += t(135, top, line, font=b"F2")
            top += 12
        expected += f"VI/{number}" + "".join(title[:lines])
        for line in BODY:
            top += 12
            content += t(90, top, line)
            expected += line
        top += 30
    text = doctwill.load(tagged(tmp_path / "hang.pdf", [content])).content
    assert key(text) == key(expected), text


@pytest.mark.parametrize("mark", ["", "3"], ids=["bare", "with-a-note"])
def test_the_words_of_a_scanned_line_stay_on_it_beside_a_large_title(tmp_path, mark):
    """Text recognition gives every word a baseline of its own, so each stood there like a sign."""
    lines = [
        "de costume, bring a lamp with you",
        "for the way home is dark and long",
        "and the bridge has not been lit",
    ]
    content = t(60, 200, "MUSIC", size=29)
    left = 60 + width("MUSIC", 29) + 1.5
    for number, line in enumerate(lines):
        x, words = left, line.split()
        for at, word in enumerate(words):
            top = 184.4 + 7.6 * number + (0.0, 0.4, 0.15, 0.55)[(number + at) % 4]
            last = at == len(words) - 1
            content += t(x, top, word + " " * (not last), size=8.7)
            x += width(word + " " * (not last), 8.7)
            if last and mark:
                content += t(x + 0.2, top - 3.4, mark, size=5.6)
                x += 5
    text, _ = read(tmp_path / "scan.pdf", content)
    words = " ".join(re.sub(r"</?sup>", "", text).replace("*", " ").replace("#", " ").split())
    for line in lines:
        assert line + mark in words, text


def test_a_letter_that_reaches_below_a_scanned_line_stays_in_it(tmp_path):
    """Text recognition gives each word the place and the size of its box. That of a "/" is larger
    than those of the words beside it, and lower."""
    boxes = [
        (72.0, 200.1, 16.5, 10.1, "http"),
        (88.2, 199.8, 3.0, 9.1, ":"),
        (91.3, 201.6, 4.0, 12.2, "/"),
        (96.5, 201.6, 4.0, 12.2, "/"),
        (101.8, 200.1, 15.0, 10.0, "our"),
        (116.6, 199.7, 2.2, 8.9, "."),
        (118.6, 200.0, 9.3, 9.6, "eu"),
        (128.2, 201.6, 4.0, 12.2, "/"),
        (133.2, 200.0, 12.6, 9.9, "the"),
        (145.6, 200.6, 3.5, 13.2, "-"),
        (148.8, 200.0, 33.4, 9.5, "meeting"),
        (188.4, 200.0, 14.0, 9.5, "last"),
    ]
    content = b""
    for x, top, wide, size, word in boxes:
        content += b"%.1f Tz " % (100 * wide / width(word, size)) + t(x, top, word, size=size)
    text, _ = read(tmp_path / "scan.pdf", content)
    assert text.strip() == "http://our.eu/the-meeting last"


def test_the_words_of_a_scanned_line_keep_their_order_at_uneven_heights(tmp_path):
    """Each word has a baseline of its own. One that is larger and hardly lower than the next word went up to it, and
    a word behind both stood ahead of them."""
    boxes = [
        (179.28, 347.28, 9.0, "The founders "),
        (238.80, 345.60, 8.5, "of the bank "),
        (227.52, 314.16, 10.5, "notice, "),
        (270.80, 314.40, 8.5, "served on "),
        (315.20, 314.64, 9.0, "the debtor "),
        (367.70, 314.64, 10.5, "and/or "),
        (404.90, 314.88, 11.0, "others "),
    ]
    content = b"".join(t(x, H - y, word, size=size) for x, y, size, word in boxes)
    text, _ = read(tmp_path / "scan.pdf", content)
    assert " ".join(text.split()) == "".join(box[-1] for box in boxes).strip()


def table_of_numbers(x, top, seed, rows):
    """Labels of different lengths with two numbers each, painted one column after the other."""
    told, painted = [], [b"", b"", b""]
    for k in range(rows):
        y = top + 15 * k
        label = [WORDS[(seed + 3 * k + n) % len(WORDS)] for n in range(1 + k % 3)]
        numbers = [str(seed * 10 + 7 * k), str(seed * 20 + 3 * k)]
        told += label + numbers
        painted[0] += t(x, y, " ".join(label))
        for column, number in enumerate(numbers, 1):
            painted[column] += t(x + 170 + 40 * column - width(number), y, number)
    return told, b"".join(painted)


def test_two_tables_beside_each_other_are_read_one_after_the_other(tmp_path):
    """No line parts the cells. The numbers of the first table would stand beside the labels of the second."""
    west, first = table_of_numbers(40, 120, 11, 20)
    east, second = table_of_numbers(325, 120.5, 53, 26)
    text = doctwill.load(page(tmp_path / "tables.pdf", first + second)).content
    words = re.findall(r"\w+", text)
    assert sorted(words[: len(west)]) == sorted(west)
    assert sorted(words[len(west) :]) == sorted(east)


def test_the_words_behind_a_raised_ending_stay_in_their_line(tmp_path):
    """They stand beside nothing at the left edge, as the label of several rows does, and went to
    the top of the page. Most pieces at that edge are blanks, as word processors write them."""

    def line(x, top, words):
        content = b""
        for at, piece in enumerate(words.split("^")):
            size = (9, 6)[at % 2]
            content += t(x, top - 3 * (at % 2), piece, size=size)
            x += width(piece, size)
        return content

    notice = [
        "After twelve days of work in a row nobody has to work on the next one,",
        "unless the producer asks for it in writing before that day begins",
        "and the technicians agree.",
    ]
    clauses = [
        [
            "A technician who is called after the first day of the week may not",
            "claim the 6^th^ day or the 7^th^ one, unless the work goes on without a day off.",
        ],
        ["A technician who is called before that day may claim both of them."],
    ]
    blank = line(63, 90, " ")
    painted = [blank, b"".join(line(61, 101 + 11 * at, words) for at, words in enumerate(notice))]
    painted += [line(63, 134, " "), line(76, 145, "Technicians who are called later")]
    expected, top = [*notice, "Technicians who are called later"], 167
    for clause in clauses:
        content = line(63, top - 11, " ") + line(74, top, " ")
        for words in clause:
            content += line(99, top, words)
            top += 11
        painted.append(content)
        expected += clause
        top += 11
    painted.append(line(63, top - 11, " "))
    text = doctwill.load(tagged(tmp_path / "clauses.pdf", painted)).content
    assert key(text) == key(" ".join(expected)), text


CHOSEN = [
    ("Dataset", "CIFAR-10", "CIFAR-100"),
    ("ensemble size", "4"),
    ("base learning rate", "0.1"),
    ("prior mean", "1.0"),
    ("batch size", "64"),
    ("number of cores", "8"),
    ("train epochs", "250"),
    ("Method", "Normal", "Cauchy"),
    ("alpha initializer", "trainable normal", "trainable cauchy"),
    ("alpha regularizer", "normal divergence", "cauchy divergence"),
    ("gamma initializer", "trainable normal", "trainable cauchy"),
    ("gamma regularizer", "normal divergence", "cauchy divergence"),
    ("prior deviation", "0.1", "0.01"),
    ("dropout rate", "0.001", "0.002"),
    ("random sign", "0.5", "1.0"),
]


def test_a_table_with_amounts_in_its_last_rows_only_stays_whole(tmp_path):
    # Those rows with the one above them look like a table of their own.
    ops = [t(72, 60, "The values that were chosen for each of the two data sets are given here.")]
    for i, (label, *values) in enumerate(CHOSEN):
        ops.append(t(72, 90 + 11 * i, label))
        for middle, words in zip([325] if len(values) == 1 else [250, 400], values, strict=True):
            ops.append(t(middle - width(words) / 2, 90 + 11 * i, words))
    text = doctwill.load(page(tmp_path / "values.pdf", b"".join(ops))).content
    head, line, *rows = [row for row in text.splitlines() if row.startswith("|")]
    assert set(line) == set("| -")
    cells = [re.findall(r"[^|]*[^| ][^|]*", row) for row in [head, *rows]]
    assert [tuple(cell.strip() for cell in row) for row in cells] == CHOSEN
