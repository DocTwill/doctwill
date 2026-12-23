"""A row of names on grey names the columns of a table in a file of Word 97 to 2003."""

import struct

import doctwill
import pytest
from test_header_look import NAMES, PEOPLE
from test_uneven_rows import doc, row_end

GREY, WHITE, AUTO = (204, 204, 204, 0), (255, 255, 255, 0), (0, 0, 0, 255)
CLEAR, SOLID, TENTH = 0, 1, 3


def fills(front, back, pattern, code=0xD612):
    """The fill of each cell of a row, as Word 2000 and later write it."""
    one = struct.pack("<8BH", *front, *back, pattern)
    return lambda count: struct.pack("<HB", code, len(one) * count) + one * count


def numbered(front, back, pattern):
    """The same with the numbers that colours have in Word 97."""
    one = struct.pack("<H", front | back << 5 | pattern << 10)
    return lambda count: struct.pack("<HB", 0xD609, len(one) * count) + one * count


def header(tmp_path, rows, looks, end=row_end):
    """The rows of names in a table of which each row has the fill that one of `looks` writes."""
    looks = iter(looks)
    ends = [20 * (n + 1) for n in range(len(rows[0]))]
    data = doc(
        [(ends, row) for row in rows], lambda ends, texts: (*end(ends, texts), next(looks)(len(texts)))
    )
    (tmp_path / "t.doc").write_bytes(data)
    (table,) = doctwill.load(tmp_path / "t.doc").tables
    assert table["rows"] == len(rows) and table["columns"] == len(rows[0])
    return table["header_rows"]


@pytest.mark.parametrize(
    "grey, white",
    [
        (fills(AUTO, GREY, CLEAR), fills(AUTO, WHITE, CLEAR)),
        (fills(GREY, AUTO, SOLID), fills(AUTO, AUTO, CLEAR)),
        (fills(AUTO, AUTO, TENTH), fills(AUTO, AUTO, CLEAR)),
        (numbered(0, 16, CLEAR), numbered(0, 8, CLEAR)),
        (numbered(0, 0, TENTH), numbered(0, 0, CLEAR)),
        # Later versions write the numbers beside the colours.
        (lambda n: fills(AUTO, GREY, CLEAR)(n) + numbered(0, 8, CLEAR)(n), numbered(0, 8, CLEAR)),
        (lambda n: numbered(0, 8, CLEAR)(n) + fills(AUTO, GREY, CLEAR)(n), lambda _: b""),
    ],
)
def test_names_on_grey(tmp_path, grey, white):
    rows = [NAMES, *PEOPLE]
    assert header(tmp_path, rows, [grey] + [white] * 5) == [1]
    # The same people all on white, all on grey, and every second one on grey
    assert header(tmp_path, PEOPLE, [white] * 5) == []
    assert header(tmp_path, PEOPLE, [grey] * 5) == []
    assert header(tmp_path, PEOPLE, [grey, white, grey, white, grey]) == []


@pytest.mark.parametrize("empty, code", [(22, 0xD616), (44, 0xD60C)])
def test_the_columns_from_the_23rd_on_have_lists_of_their_own(tmp_path, empty, code):
    rows = [[""] * empty + names[1:] for names in [NAMES, *PEOPLE]]

    def end(ends, texts):
        # Without the twenty bytes for each cell, which would not fit into a page of properties
        return row_end(ends, texts)[0], b""

    grey = fills(AUTO, GREY, CLEAR, code)
    assert header(tmp_path, rows, [lambda _: grey(2)] + [lambda _: b""] * 5, end) == [1]
    assert header(tmp_path, rows, [lambda _: b""] * 6, end) == []
