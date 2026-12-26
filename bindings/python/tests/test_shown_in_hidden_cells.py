"""An element that is only invisible keeps its place, and a part of it that says that it is visible shows
(CSS 2.2, 11.2). In an element that is not displayed nothing does."""

import doctwill
import pytest

OFF, ON, GONE = 'style="visibility:hidden"', 'style="visibility: visible"', 'style="display:none"'


@pytest.mark.parametrize(
    ("cell", "text"),
    [
        (f"<td {OFF}>LEAK <span {ON}>shown words</span></td>", "shown words"),
        (f"<td {OFF}><b {ON}>one</b> LEAK <i {ON}>two</i> LEAK</td>", "one two"),
        (f"<td>a <span {OFF}>LEAK <b {ON}>b</b></span> c</td>", "a b c"),
        (f"<td {OFF}>LEAK <p {ON}>a <i {OFF}>LEAK <b {ON}>b</b></i></p></td>", "a b"),
        (
            f"<td {OFF}>LEAK <a href='https://example.org/' {ON}>site</a></td>",
            (
                "[site](https://example.org/)",
                '<a href="https://example.org/" rel="noopener noreferrer nofollow">site</a>',
            ),
        ),
        (f"<td {OFF}>LEAK <img alt='LEAK' src='a.png'><img alt='plan' src='b.png' {ON}></td>", "plan"),
        (f"<td {OFF}><ul><li>LEAK</li><li {ON}>b</li></ul></td>", "b"),
        (f"<td {OFF}>LEAK</td>", ""),
        # What is not displayed stays out with all that it holds.
        (f"<td {OFF}>LEAK <span {GONE}>LEAK <b {ON}>LEAK</b></span></td>", ""),
        (f"<td><span {GONE}>LEAK <b {ON}>LEAK</b></span></td>", ""),
        (f"<td><span hidden>LEAK <b {ON}>LEAK</b></span></td>", ""),
        (f"<td {OFF}>LEAK <b {ON} hidden>LEAK</b><b class='off' {ON}>LEAK</b></td>", ""),
    ],
)
@pytest.mark.parametrize("merged", [False, True])
def test_the_cell_of_a_table(cell, text, merged):
    rows = f"<tr><th>A</th><th>B</th></tr><tr>{cell}<td>x</td></tr><tr><td>y</td><td>z</td></tr>"
    if merged:
        rows += "<tr><td colspan='2'>end</td></tr>"
    page = f"<style>.off{{display:none}}</style><table>{rows}</table>"
    content = doctwill.load_bytes("page.html", page.encode()).content
    if isinstance(text, tuple):
        markdown, html = text
        text = html if merged else markdown
    row = f"<tr><td>{text}</td><td>x</td></tr>" if merged else f"| {text} | x |"
    assert row in content.split("\n")
    assert "LEAK" not in content + doctwill.convert(page.encode(), to="html")


@pytest.mark.parametrize(
    ("rows", "shown"),
    [
        (f"<tr {OFF}><td>LEAK</td><td {ON}>b</td><td>LEAK <b {ON}>c</b></td></tr>", ["|  | b | c |"]),
        (
            f"<tbody {OFF}><tr><td>LEAK</td></tr><tr {ON}><td>a</td><td>b</td><td {OFF}>LEAK</td></tr></tbody>",
            ["|  |  |  |", "| a | b |  |"],
        ),
        (
            f"<tr {OFF}><td {GONE}>LEAK <b {ON}>LEAK</b></td><td {ON}>b</td><td>LEAK</td><td>LEAK</td></tr>",
            ["| b |  |  |"],
        ),
        (f"<tr {OFF}><td>LEAK</td></tr>", []),
        # A row that collapses is not in the table.
        (f"<tr style='visibility:collapse'><td>LEAK</td><td {ON}>LEAK</td></tr>", []),
        (f"<tr {GONE}><td {ON}>LEAK</td></tr>", []),
        (f"<tbody hidden><tr {ON}><td {ON}>LEAK</td></tr></tbody>", []),
    ],
)
def test_the_rows_of_a_table(rows, shown):
    table = (
        f"<table><tr><th>A</th><th>B</th><th>C</th></tr>{rows}<tr><td>1</td><td>2</td><td>3</td></tr></table>"
    )
    lines = doctwill.load_bytes("page.html", table.encode()).content.split("\n")
    assert lines == ["| A | B | C |", "| --- | --- | --- |", *shown, "| 1 | 2 | 3 |"]


def test_a_table_that_only_places_the_parts_of_a_page():
    cells = [
        f"<td {OFF}>LEAK <p {ON}>one</p> LEAK <p {ON}>two</p></td>",
        "<td><h2>Title</h2></td>",
        f"<td><p>three</p><span {GONE}>LEAK <b {ON}>LEAK</b></span></td>",
    ]
    table = "<table role='presentation'>" + "".join(f"<tr>{cell}</tr>" for cell in cells)
    table += f"<tr {OFF}><td>LEAK</td><td {ON}>four</td></tr></table>"
    content = doctwill.load_bytes("page.html", table.encode()).content
    assert content.split("\n\n") == ["one", "two", "## Title", "three", "four"]
