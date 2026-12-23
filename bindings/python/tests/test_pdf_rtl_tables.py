"""A table in right-to-left letters begins at its right column, if its cells are painted from there. One whose cells are
painted from the left begins at the left, as does every table in other letters."""

import re

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_rtl_line import face, letters

EDGES = (40, 120, 180, 250, 380)
"""The upright rules of the tables, from the left."""
HEAD = ["רבעון", "ספינות", "מטען", "הערות"]
ROWS = [
    ["ראשון", "128", "4310", "סערות בינואר"],
    ["שני", "164", "5275", "רציף חדש"],
    ["שלישי", "201", "6940", "עונת שיא"],
    ["רביעי", "147", "4882", "שיפוץ המזח"],
]
LATER = [
    ["חמישי", "133", "4107", "ערפל בנמל"],
    ["שישי", "152", "5093", "שביתה קצרה"],
    ["שביעי", "188", "6621", "קיץ ארוך"],
]
SEASONS = ["ראשון", "שני", "שלישי", "רביעי", "חמישי", "שישי", "שביעי", "שמיני"]


def grid(rows, *, first, top=250, spans=None):
    """The rules and the texts of a table: font, text, right end, height. The first column stands at the right if `first`
    is right, and the cells are painted in the order of the row. `spans` are the numbers of columns of the first cells."""
    count = len(EDGES) - 1
    rules, shows = [], []
    for r in range(len(rows) + 1):
        rules.append(b"%d %d m %d %d l S" % (EDGES[0], top - 20 * r, EDGES[-1], top - 20 * r))
    for r, row in enumerate(rows):
        y, at = top - 20 * r, 0
        rules += [b"%d %d m %d %d l S" % (x, y, x, y - 20) for x in (EDGES[0], EDGES[-1])]
        for text, span in zip(row, spans if spans and r == 0 else [1] * len(row), strict=True):
            left, right = (count - at - span, count - at) if first == "right" else (at, at + span)
            shows.append((text, EDGES[right] - 4, y - 14))
            at += span
            inner = left if first == "right" else right
            if 0 < inner < count:
                rules.append(b"%d %d m %d %d l S" % (EDGES[inner], y, EDGES[inner], y - 20))
    return rules, shows


def load(tmp_path, *tables):
    chars = letters([[("R", text) for _, shows in tables for text, _, _ in shows]])
    objects = {1: b"<</Type/Catalog/Pages 2 0 R>>", 8: face(chars)}
    font = b"<</Type/Font/Subtype/TrueType/BaseFont/Rose/FirstChar 65/LastChar %d/Widths[" % (64 + len(chars))
    objects[5] = font + b"600 " * len(chars) + b"]/ToUnicode 8 0 R>>"
    pages = []
    for n, (rules, shows) in enumerate(tables):
        draws = [b"0.5 w", *rules]
        for text, right, y in shows:
            painted = text[::-1] if any("\u0590" <= c <= "\u05ff" for c in text) else text
            code = bytes(chars.index(c) + 65 for c in painted).hex().encode()
            draws.append(b"BT /R 9 Tf %.1f %d Td <%s> Tj ET" % (right - 5.4 * len(text), y, code))
        objects[20 + 2 * n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 420 300]/Contents %d 0 R/Resources<</Font<</R 5 0 R>>>>>>"
            % (21 + 2 * n)
        )
        objects[21 + 2 * n] = stream(b"\n".join(draws))
        pages.append(b"%d 0 R" % (20 + 2 * n))
    objects[2] = b"<</Type/Pages/Count %d/Kids[%s]>>" % (len(pages), b" ".join(pages))
    return doctwill.load(write(tmp_path / "table.pdf", objects), include_table_cells=True)


def fields(doc):
    lines = [line.strip("|").split("|") for line in doc.content.splitlines() if line.startswith("|")]
    rows = [[cell.strip() for cell in line] for line in lines]
    return [row for row in rows if not all(set(cell) <= {"-"} for cell in row)]


@pytest.mark.parametrize("first", ["right", "left"])
def test_a_table_begins_where_its_rows_are_begun(tmp_path, first):
    doc = load(tmp_path, grid([HEAD, *ROWS], first=first))
    assert fields(doc) == [HEAD, *ROWS], doc.content
    assert doc.tables[0]["headers"] == HEAD


@pytest.mark.parametrize("first", ["right", "left"])
def test_merged_cells_stand_over_their_columns(tmp_path, first):
    doc = load(tmp_path, grid([["פעילות הנמל", HEAD[3]], HEAD, *ROWS], first=first, spans=[3, 1]))
    rows = re.findall(r"<tr>(.*?)</tr>", doc.content)
    assert re.findall(r"<t[hd]([^>]*)>([^<]*)</t[hd]>", rows[0]) == [
        (' colspan="3"', "פעילות הנמל"),
        ("", HEAD[3]),
    ]
    assert [re.findall(r"<t[hd][^>]*>([^<]*)</t[hd]>", row) for row in rows[1:]] == [HEAD, *ROWS]
    (merge,) = doc.tables[0]["merges"]
    assert (merge["row"], merge["column"], merge["rowspan"], merge["colspan"]) == (1, 1, 1, 3)


@pytest.mark.parametrize("around", [True, False], ids=["Hebrew page", "alone"])
def test_a_table_in_latin_letters_is_read_as_the_text_around_it(tmp_path, around):
    """Its cells are painted from the right in both cases."""
    rows = [
        ["Quarter", "Ships", "Cargo", "Notes"],
        ["First", "128", "4310", "Storms"],
        ["Second", "164", "5275", "Quay"],
    ]
    rules, shows = grid(rows, first="right", top=200)
    lines = ["הדוח השנתי של הנמל מציג את הפעילות בשנה", "לפי רבעונים והטבלה מסכמת את מספר הספינות"]
    shows += [(line, 380, 280 - 14 * n) for n, line in enumerate(lines)] * around
    doc = load(tmp_path, (rules, shows))
    assert fields(doc) == (rows if around else [row[::-1] for row in rows]), doc.content


@pytest.mark.parametrize("then", ["right", "left"])
def test_the_names_go_on_with_a_table_that_begins_on_the_same_side(tmp_path, then):
    """The rules of both parts stand at the same places, but only one begins where the first part does."""
    doc = load(tmp_path, grid([HEAD, *ROWS], first="right", top=140), grid(LATER, first=then, top=290))
    links = doc.metadata.get("table_continuations") or []
    if then == "right":
        assert [link["inherited"] for link in links] == [True]
        assert doc.tables[1]["headers"] == HEAD
        assert fields(doc) == [HEAD, *ROWS, HEAD, *LATER], doc.content
    else:
        assert links == []
        assert fields(doc) == [HEAD, *ROWS, *LATER], doc.content


@pytest.mark.parametrize("first", ["right", "left"])
@pytest.mark.parametrize("around", [True, False], ids=["Hebrew page", "alone"])
def test_a_table_without_rules_begins_where_its_rows_are_begun(tmp_path, first, around):
    """Most of its cells are numbers, so that it is found by their places."""
    names = ["רבעון", "ספינות", "מטען", "עובדים"]
    rows = [
        names,
        *([word, str(128 + 37 * n), str(4310 + 91 * n), str(31 + 11 * n)] for n, word in enumerate(SEASONS)),
    ]
    _, shows = grid(rows, first=first, top=240)
    lines = ["הדוח השנתי של הנמל מציג את הפעילות בשנה", "לפי רבעונים והטבלה מסכמת את מספר הספינות"]
    shows += [(line, 380, 282 - 14 * n) for n, line in enumerate(lines)] * around
    doc = load(tmp_path, ([], shows))
    assert fields(doc) == rows, doc.content


@pytest.mark.parametrize("first", ["right", "left"])
@pytest.mark.parametrize("rules", ["columns", "broken"])
def test_a_grid_that_is_not_closed_begins_where_its_rows_are_begun(tmp_path, first, rules):
    """No rules between the rows, or upright ones that do not reach those between the rows."""
    lines, shows = grid([HEAD, *ROWS], first=first)
    level = [line for line in lines if line.split()[1] == line.split()[4]]
    upright = [line for line in lines if line not in level]
    if rules == "columns":
        level = [level[0], level[-1]]
    else:
        ends = [[int(line.split()[k]) for k in (0, 1, 4)] for line in upright]
        upright = [b"%d %d m %d %d l S" % (x, top - 3, x, foot + 3) for x, top, foot in ends]
    doc = load(tmp_path, ([*level, *upright], shows))
    assert fields(doc) == [HEAD, *ROWS], doc.content
