"""The columns of a page that is read from the right begin at the right. The halves of a verse, the cells of a table and a
label with its value are no columns: they are read row by row."""

import subprocess
import sys
from types import SimpleNamespace

import doctwill
import pytest
from test_pdf_rtl_line import letters, read

SIGNS = "אבגדהוזחטילמנסעפקרשת"
COLUMN, ROWS, SIZE = 54, 13, 5


def words(first, count):
    """Made-up words, none of them twice."""
    out = []
    for i in range(first, first + count):
        a, b, c = i % 20, i // 20 % 20, (3 * i + 7) % 20
        out.append(SIGNS[a] + SIGNS[c] + SIGNS[b] + "לם"[: 1 + i % 2])
    return out


def wrapped(text, width=COLUMN):
    lines, line = [], ""
    for word in text:
        if len(line) + len(word) + 1 > width:
            lines.append(line)
            line = ""
        line = f"{line} {word}".strip()
    return [*lines, line]


def column(first, width=COLUMN):
    lines = wrapped(words(first, 180), width)[:ROWS]
    lines[-1] = lines[-1][: width - 1] + "."
    return lines


def shown(chars, text, right, y, size=SIZE):
    code = bytes(chars.index(c) + 65 for c in text[::-1]).hex().encode()
    return b"BT /R %d Tf %.2f %d Td <%s> Tj ET" % (size, right - 0.6 * size * len(text), y, code)


def beside(tmp_path, first, second, *, order="columns", head=None, lower=0, more=(), blank=None):
    """Two columns of lines, the second one `lower` than the first. `more` holds other lines: text, right end and height.
    `blank` is the matrix of a blank."""
    chars = letters([[("R", text)] for text in [*first, *second, head or "", *(line[0] for line in more)]])
    places = [(380, 1, line, y) for y, line in enumerate(first)]
    places += [(196, 2, line, y + lower) for y, line in enumerate(second)]
    if order == "lines":
        places.sort(key=lambda place: (place[3], place[1]))
    elif order == "left":
        places.sort(key=lambda place: -place[1])
    draws = [shown(chars, line, right, round(240 - 9 * y)) for right, _, line, y in places]
    draws += [shown(chars, *line) for line in more]
    if blank:
        draws.append(b"BT /R 5 Tf %s 150 Tm <%02x> Tj ET" % (blank.encode(), chars.index(" ") + 65))
    if head:
        draws.insert(0, shown(chars, head, 380, 262, 9))
    return " ".join(read(tmp_path, chars, draws))


@pytest.mark.parametrize("order", ["columns", "lines", "left"])
@pytest.mark.parametrize("title", [True, False], ids=["title", "bare"])
def test_the_right_column_comes_first(tmp_path, order, title):
    first, second = column(0), column(180)
    head = " ".join(words(360, 12)) if title else ""
    found = beside(tmp_path, first, second, order=order, head=head)
    want = [head] * title + [" ".join(first), " ".join(second)]
    assert [text for text in want if text not in found] == []
    assert sorted(want, key=found.index) == want


def in_a_row(tmp_path, columns, *, order="columns", head=None, more=()):
    """Columns of lines from the right, as wide as the page together."""
    step = 372 / len(columns)
    chars = letters(
        [[("R", x)] for x in [*(line for c in columns for line in c), head or "", *(m[0] for m in more)]]
    )
    places = [(380 - step * k, k, line, y) for k, lines in enumerate(columns) for y, line in enumerate(lines)]
    if order == "lines":
        places.sort(key=lambda place: (place[3], place[1]))
    elif order == "left":
        places.sort(key=lambda place: -place[1])
    draws = [shown(chars, line, right, 240 - 9 * y) for right, _, line, y in places if line]
    draws += [shown(chars, *line) for line in more]
    if head:
        draws.insert(0, shown(chars, head, 380, 262, 9))
    found = " ".join(read(tmp_path, chars, draws)).replace("|", " ").replace("---", " ")
    return " ".join(found.split())


@pytest.mark.parametrize("order", ["columns", "lines", "left"])
@pytest.mark.parametrize("title", [True, False], ids=["title", "bare"])
@pytest.mark.parametrize(("count", "width"), [(3, 36), (5, 20)])
def test_more_columns_than_two_are_read_from_the_right(tmp_path, order, title, count, width):
    columns = [column(380 // count * k, width) for k in range(count)]
    head = " ".join(words(1500, 12)) if title else ""
    found = in_a_row(tmp_path, columns, order=order, head=head)
    want = [head] * title + [" ".join(lines) for lines in columns]
    assert [text for text in want if text not in found] == []
    assert sorted(want, key=found.index) == want


@pytest.mark.parametrize("order", ["columns", "lines"])
def test_columns_have_paragraphs_and_titles_of_their_own(tmp_path, order):
    """The first column has two paragraphs, the second one a title, and the last one ends early."""
    columns = [column(120 * k, 36) for k in range(3)]
    columns[0][4] = columns[0][4][:14] + "."
    columns[1][0] = columns[1][0][:12]
    columns[2] = columns[2][:8]
    found = in_a_row(tmp_path, columns, order=order)
    lines = [line for lines in columns for line in lines]
    assert [line for line in lines if line not in found] == []
    assert sorted(lines, key=found.index) == lines


@pytest.mark.parametrize("order", ["columns", "lines"])
def test_the_halves_of_two_verses_in_a_line_stay_in_it(tmp_path, order):
    columns = [wrapped(words(95 * k, 90), 24)[:ROWS] for k in range(4)]
    found = in_a_row(tmp_path, columns, order=order)
    rows = [" ".join(row) for row in zip(*columns, strict=True)]
    assert [row for row in rows if row not in found] == []


@pytest.mark.parametrize("order", ["columns", "lines"])
def test_the_rows_of_a_table_without_lines_are_no_columns(tmp_path, order):
    """Three cells of four to six lines in each of four rows, which begin at one height."""
    columns = [[], [], []]
    for row in range(4):
        for k, lines in enumerate(columns):
            count = 6 - (row + k) % 3
            cell = wrapped(words(130 * k + 30 * row, 60), 36)[:count]
            lines += [*cell[:-1], cell[-1][:14] + ".", *[""] * (6 - count)]
    found = in_a_row(tmp_path, columns, order=order)
    first = [found.index(columns[k][6 * row]) for row in range(4) for k in range(3)]
    assert first == sorted(first)


@pytest.mark.parametrize("order", ["columns", "lines"])
@pytest.mark.parametrize("wide", [20, 60, 200])
def test_a_blank_across_the_gap_hides_no_column(tmp_path, order, wide):
    first, second = column(0), column(180)
    blank = f"{wide / 3:.2f} 0 0 1 {196 - (wide - 20) // 2}"
    found = beside(tmp_path, first, second, order=order, blank=blank)
    want = [" ".join(first), " ".join(second)]
    assert [text for text in want if text not in found] == []
    assert sorted(want, key=found.index) == want


@pytest.mark.parametrize("order", ["columns", "lines"])
def test_the_halves_of_a_verse_stay_together(tmp_path, order):
    first, second = column(0, 30), column(180, 30)
    found = beside(tmp_path, first, second, order=order).replace("|", " ").replace("---", " ")
    verses = [f"{right} {left}" for right, left in zip(first, second, strict=True)]
    found = " ".join(found.split())
    assert [verse for verse in verses if verse not in found] == []


@pytest.mark.parametrize("lower", [0, 0.5], ids=["level", "lower"])
@pytest.mark.parametrize("order", ["columns", "lines"])
def test_a_table_across_the_columns_does_not_hide_them(tmp_path, order, lower):
    first, second = column(0), column(180)
    caption = " ".join(words(361, 18))
    cells = [words(380 + 4 * row, 4) for row in range(5)]
    table = [(caption, 380, 110)]
    # The second and third cell stand on both sides of the gap between the columns, and in it.
    table += [
        (cell, right, 96 - 10 * row)
        for row, line in enumerate(cells)
        for cell, right in zip(line, (360, 270, 214, 110), strict=True)
    ]
    found = beside(tmp_path, first, second, order=order, lower=lower, more=table)
    found = " ".join(found.replace("|", " ").replace("---", " ").split())
    want = [" ".join(first), " ".join(second), caption, *(" ".join(line) for line in cells)]
    assert [text for text in want if text not in found] == []
    assert sorted(want, key=found.index) == want


def within_a_time(path):
    code = "import doctwill, sys; sys.stdout.buffer.write(doctwill.load(sys.argv[1]).content.encode())"
    done = subprocess.run(
        [sys.executable, "-c", code, str(path)], timeout=20, check=True, capture_output=True
    )
    return SimpleNamespace(content=done.stdout.decode())


@pytest.mark.parametrize("matrix", ["1 0 0 1 100000000000", "1 -2147483649 0 1 200", "1 2147483649 0 1 200"])
@pytest.mark.parametrize("order", ["columns", "left"])
def test_a_blank_far_outside_changes_nothing(tmp_path, monkeypatch, order, matrix):
    """So far outside, two numbers stand further apart than the steps of a scan across the page."""
    first, second = column(0), column(180)
    want = beside(tmp_path, first, second, order=order)
    assert want.index(" ".join(first)) < want.index(" ".join(second))
    monkeypatch.setattr(doctwill, "load", within_a_time)
    assert beside(tmp_path, first, second, order=order, blank=matrix) == want


@pytest.mark.parametrize("place", [20_000_000, 100_000_000, 100_000_000_000])
def test_a_page_far_outside_is_read_to_its_end(tmp_path, monkeypatch, place):
    first, second = column(0), column(180)
    chars = letters([[("R", text)] for text in [*first, *second]])
    draws = [b"1 0 0 1 %d 0 cm" % place]
    draws += [shown(chars, line, 380, 240 - 9 * y) for y, line in enumerate(first)]
    draws += [shown(chars, line, 196, 240 - 9 * y) for y, line in enumerate(second)]
    page = b"<</Type/Page/Parent 2 0 R/MediaBox[%d 0 %d 300]/Contents 4 0 R/Resources<</Font<</R 5 0 R>>>>>>"
    monkeypatch.setattr(doctwill, "load", within_a_time)
    read(tmp_path, chars, draws, {3: page % (place, place + 420)})


def test_a_label_stays_with_its_values(tmp_path):
    values = column(40, 30)[:12]
    labels = {row: word for row, word in zip((0, 1, 3, 5, 6, 9), words(0, 6), strict=True)}
    more = [(label, 380, 240 - 9 * row) for row, label in labels.items()]
    found = beside(tmp_path, [], values, more=more).replace("|", " ").replace("---", " ")
    want = " ".join(f"{labels.get(row, '')} {value}" for row, value in enumerate(values))
    assert " ".join(found.split()) == " ".join(want.split())


def test_a_table_of_long_cells_stays_a_table(tmp_path):
    rows = [
        [" ".join(words(first + 60 * n, count)) for n, count in enumerate((3, 9))]
        for first in range(0, 50, 5)
    ]
    chars = letters([[("R", text)] for row in rows for text in row])
    draws = [b"0.8 g"]
    draws += [b"24 %d 372 20 re f" % y for y in range(48, 249, 40)]
    draws += [b"0 g"]
    for n, row in enumerate(rows):
        draws += [
            shown(chars, text, right, 234 - 20 * n) for text, right in zip(row, (390, 220), strict=True)
        ]
    found = [line for line in read(tmp_path, chars, draws) if line.startswith("|") and "--" not in line]
    cells = [[cell.strip() for cell in line.strip("|").split("|")] for line in found]
    assert [sorted(row) for row in cells] == [sorted(row) for row in rows]
