"""The cells of web pages and mails stand where a browser puts them."""

import doctwill
import pytest

PAGE = "<!DOCTYPE html><html><head><style>.off{{display:none}}</style></head><body>{}</body></html>"
XHTML = (
    '<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><title>T</title></head>'
    "<body>{}</body></html>"
)


def cells(data, name="page.html"):
    """The document, and its first table as (row, column, rows, columns, text) of each cell with text."""
    doc = doctwill.load_bytes(name, data.encode(), include_table_cells=True)
    table = doc.tables[0]
    found = [
        (c["row"], c["column"], c["rowspan"], c["colspan"], c["text"]) for c in table["cells"] if c["text"]
    ]
    return doc, (table["rows"], table["columns"]), found


def merged_by_script(hides):
    """A table whose cells a script has merged: it hides the cells that the merged ones cover."""
    return (
        f'<table><tr><th>Region</th><th colspan="2">Sales</th><th {hides}>LEAK 1</th><th rowspan="2">Note</th></tr>'
        f"<tr><th></th><th>Spring</th><th>Summer</th><th {hides}>LEAK 2</th></tr>"
        '<tr><td rowspan="2">North</td><td>11</td><td>12</td><td>good</td></tr>'
        f"<tr><td {hides}>LEAK 3</td><td>21</td><td>22</td><td>fair</td></tr></table>"
    )


@pytest.mark.parametrize(
    ("page", "name", "hides"),
    [
        (PAGE, "page.html", 'style="display:none"'),
        (PAGE, "page.html", "hidden"),
        (PAGE, "page.html", 'class="off"'),
        (XHTML, "page.xhtml", 'style="display: none"'),
    ],
)
def test_a_cell_that_is_not_displayed_takes_no_place(page, name, hides):
    doc, size, found = cells(page.format(merged_by_script(hides)), name)
    assert "LEAK" not in doc.content
    assert size == (4, 4)
    assert found == [
        (1, 1, 1, 1, "Region"),
        (1, 2, 1, 2, "Sales"),
        (1, 4, 2, 1, "Note"),
        (2, 2, 1, 1, "Spring"),
        (2, 3, 1, 1, "Summer"),
        (3, 1, 2, 1, "North"),
        (3, 2, 1, 1, "11"),
        (3, 3, 1, 1, "12"),
        (3, 4, 1, 1, "good"),
        (4, 2, 1, 1, "21"),
        (4, 3, 1, 1, "22"),
        (4, 4, 1, 1, "fair"),
    ]


def test_a_cell_that_is_only_invisible_keeps_its_place():
    body = (
        "<table><tr><th>Name</th><th>Size</th><th>Price</th></tr>"
        '<tr><td>Anchor</td><td style="visibility:hidden">LEAK</td><td>40</td></tr></table>'
    )
    doc, size, found = cells(PAGE.format(body))
    assert "LEAK" not in doc.content
    assert size == (2, 3)
    assert found[3:] == [(2, 1, 1, 1, "Anchor"), (2, 3, 1, 1, "40")]
