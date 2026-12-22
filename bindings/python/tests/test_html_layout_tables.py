"""Tables that only place the parts of a web page or a mail are read as text, and data stays a table."""

import doctwill
import pytest


def load(body):
    return doctwill.load_bytes("page.html", f"<!DOCTYPE html><html><body>{body}</body></html>".encode())


def rows(*cells):
    return "<table>" + "".join(f"<tr>{row}</tr>" for row in cells) + "</table>"


SPACE = '<td width="20">&nbsp;</td>'
LINK = '<a href="https://example.org/a">Read more</a>'
BOX = f"<td>{rows(f'<td>{LINK}</td>')}</td>"


@pytest.mark.parametrize(
    "body",
    [
        # A box, also one with a line around it or in the cell of a header, as some mails have it
        rows(f"<td><h2>News</h2>{LINK}</td>"),
        f'<table border="1"><tr><td><h2>News</h2>{LINK}</td></tr></table>',
        rows(f"<th><h2>News</h2>{LINK}</th>"),
        # The parts below each other, with cells and rows that only keep a distance
        rows("<td><h2>News</h2></td>", "<td></td>", f"<td>{LINK}</td>"),
        rows(
            f"{SPACE}<td><h2>News</h2></td>{SPACE}",
            f'{SPACE}<td>{LINK}</td>{SPACE}<td><img src="dot.gif" width="1" height="1"></td>',
        ),
        rows(f'<th><h2>News</h2>{LINK}</th><th class="expander"></th>'),
        # Boxes in boxes
        rows(f"{SPACE}<td>{rows('<td><h2>News</h2></td>', BOX)}</td>{SPACE}"),
    ],
)
def test_a_table_where_nothing_stands_beside_anything_is_text(body):
    doc = load(f"<p>Before</p>{body}<p>After</p>")
    assert doc.content == "Before\n\n## News\n\n[Read more](https://example.org/a)\n\nAfter"
    assert not doc.tables
    assert [b["kind"] for b in doc.blocks] == ["text", "heading", "text", "text"]


@pytest.mark.parametrize(
    ("body", "table"),
    [
        (rows("<td>Total</td><td>12</td>"), ["| Total | 12 |"]),
        (rows("<td>Name</td><td></td>", "<td>a</td><td>1</td>"), ["| Name |  |", "| a | 1 |"]),
        # What a header names stays below it.
        (rows("<th>Name</th>", "<td>a</td>", "<td>b</td>"), ["| Name |", "| a |", "| b |"]),
        (rows("<th>Name</th><td></td>", "<th>Date</th><td></td>"), ["| Name |  |", "| Date |  |"]),
        ("<table><caption>Names</caption><tr><td>a</td></tr><tr><td>b</td></tr></table>", ["| a |", "| b |"]),
        ('<table border="1"><tr><td>a</td></tr><tr><td>b</td></tr></table>', ["| a |", "| b |"]),
        # A picture with words, a field and a table are something beside the text.
        (rows('<td><img src="a.png" alt="Logo"></td><td>Shop</td>'), ["| Logo | Shop |"]),
        (rows('<td>Name</td><td><input value="Kim"></td>'), ["| Name | Kim |"]),
    ],
)
def test_data_stays_a_table(body, table):
    doc = load(body)
    assert len(doc.tables) == 1
    lines = [line for line in doc.content.split("\n") if line.startswith("|") and "---" not in line]
    assert lines == table


def test_a_column_that_the_page_hides_stays_out():
    hidden = '<col><col style="visibility:collapse">'
    body = f"<table>{hidden}<tr><td>SEEN 1</td><td>LEAK</td></tr><tr><td>SEEN 2</td><td></td></tr></table>"
    body += f"<table>{hidden}<tr><td><p>SEEN 3</p><p>SEEN 4</p></td><td>LEAK</td></tr></table>"
    body += f'<table role="presentation">{hidden}<tr><td>SEEN 5</td><td>LEAK</td></tr></table>'
    body += rows("<td>SEEN 6</td><td hidden>LEAK</td>", '<td style="display:none">LEAK</td><td>SEEN 7</td>')
    doc = load(body)
    assert "LEAK" not in doc.content
    assert [doc.content.count(f"SEEN {n}") for n in range(1, 8)] == [1] * 7
