"""Tables whose upright rules are interrupted by the titles of their parts."""

from itertools import pairwise

import pytest
from test_pdf_crowded import BODY, NAMES, SIDES, STEP, WALLS, cells, draw, line, load
from test_pdf_paint import canvas, rows


@pytest.mark.parametrize("walls", [[130], WALLS])
def test_a_title_over_all_columns_parts_no_table(tmp_path, walls):
    # Every level rule goes over the whole width, a double one stands above each title, and the upright
    # rules leave out the titles.
    lines = [line(NAMES), [(183, "Trained alone")], *map(line, BODY[:2]), [(183, "Trained together")]]
    lines += map(line, BODY[2:])
    double = [n + 2 / STEP for n in (1, 4)]
    level = [(n, *SIDES) for n in [*range(8), *double]]
    upright = [(x, first, last) for x in walls for first, last in [(0, 1), (2, 4), (5, 7)]]
    doc = load(draw(tmp_path / "titles.pdf", lines, level, upright))
    assert [r for r in rows(doc.content) if len(r) == 5] == [NAMES, *BODY]
    assert {(2, 1, 1, 5, "Trained alone"), (5, 1, 1, 5, "Trained together")} <= cells(doc)


def test_the_rows_between_shaded_rows_are_no_titles(tmp_path):
    # Each field of every other row has its own shape, and the title of a part stands between two of them.
    lines = [line(NAMES), *map(line, BODY[:3]), [(-62, "All together")], line(BODY[3])]

    def shades(page):
        page.setFillColorRGB(0.8, 0.9, 1)
        sides = [SIDES[0], WALLS[0], 170, WALLS[1], 270, SIDES[1]]
        for n in (1, 3, 5):
            for x0, x1 in pairwise(sides):
                shape = page.beginPath()
                shape.moveTo(x0, 700 - STEP * n)
                for x, y in [(x1, n), (x1, n + 1), (x0, n + 1), (x0, n)]:
                    shape.lineTo(x, 700 - STEP * y)
                page.drawPath(shape, stroke=0, fill=1)
        page.setFillColorRGB(0, 0, 0)

    doc = load(draw(tmp_path / "shades.pdf", lines, [], [], before=shades))
    assert [r for r in rows(doc.content) if r[1]] == [NAMES, *BODY]


def test_upright_rules_that_end_before_the_level_ones_part_no_table(tmp_path):
    # Office draws borders of three lines like this. The outer sides end at every other row.
    fields = [
        ["Sample", "Place", "How often"],
        ["Blue mussel", "At the mouth of the|river, inner part", "Once a year"],
        ["Sediment", "Outlet of the works|below the bridge", "Once a year"],
        ["Flatfish", "Food chain of the|inner fjord", "Twice a year"],
        ["Storm water", "Four places in the|streets of the town", "Twice a year"],
    ]
    lines = []
    for left, middle, right in fields:
        lines.append([(-62, left), (-136, middle.split("|")[0]), (-226, right)])
        lines.append([(-136, text) for text in middle.split("|")[1:]])
    end, start = 0.5 / STEP, 2.4 / STEP
    upright = [(x, a + start, b - end) for x in SIDES for a, b in [(0, 2), (2, 6), (6, 10)]]
    upright += [(x, n + start * 1.4, n + 2 - end) for x in WALLS for n in range(0, 10, 2)]
    level = [(n, *SIDES) for n in range(0, 11, 2)]
    doc = load(draw(tmp_path / "borders.pdf", lines, level, upright))
    assert rows(doc.content) == [[text.replace("|", " ") for text in row] for row in fields]
    assert len(doc.tables) == 1


@pytest.mark.parametrize(
    ("x", "room", "walls", "sides"),
    [
        pytest.param(-40, 1, WALLS, [], id="it begins beside the table"),
        pytest.param(183, 2.6, WALLS, [], id="it has room around it"),
        pytest.param(183, 1, [170, 270], [], id="the columns below it are others"),
        pytest.param(183, 1, WALLS, SIDES, id="the sides do not go on beside it"),
    ],
)
def test_a_heading_between_two_tables_is_no_title(tmp_path, x, room, walls, sides):
    first = [line(NAMES), *map(line, BODY[:2])]
    at = 3 + room
    level = [(n, *SIDES) for n in (0, 1, 2, 3, at, at + 1, at + 2)]
    upright = [(x, 0, 3) for x in sides + WALLS] + [(x, at, at + 2) for x in sides + walls]

    def rest(page):
        page.setFont("Helvetica", 9)
        height = 700 - STEP * (3 + room / 2) - 3
        if x < 0:
            page.drawString(-x, height, "What the second round gave")
        else:
            page.drawCentredString(x, height, "What the second round gave")
        for n, fields in enumerate(BODY[2:]):
            for middle, text in line(fields):
                draw = page.drawString if middle < 0 else page.drawCentredString
                draw(abs(middle), 700 - STEP * (at + n) - 9, text)

    doc = load(draw(tmp_path / "heading.pdf", first, level, upright, before=rest))
    assert len(doc.tables) == 2
    assert "What the second round gave" in doc.content.splitlines()


def test_thick_bars_are_no_columns(tmp_path):
    # Two rules around each bar between the columns and between the rows. The last column has no text.
    fields = [("Karl Lauer", "1952 - 1965"), ("Guido Kern", "1965 - 1981"), ("Ernst Rabe", "1981 - 2001")]
    lines = [row for a, b in fields for row in ([(96, a), (180, b)], [])]
    level = [(n, *SIDES) for n in (0, 1.6, 2, 3.6, 4, 5.6, 6)]
    upright = [(x, 0, 6) for x in (SIDES[0], 62, 130, 136, 220, 226, SIDES[1])]
    doc = load(draw(tmp_path / "bars.pdf", lines, level, upright))
    assert {(2 * n + 1, 2, 1, 1, a) for n, (a, _) in enumerate(fields)} <= cells(doc)
    assert {(2 * n + 1, 4, 1, 1, b) for n, (_, b) in enumerate(fields)} <= cells(doc)


def test_a_head_without_upright_rules_belongs_to_its_grid(tmp_path):
    # Its upper rule is as wide as the others and touches no upright one.
    fields = [
        ["Part of the plan", "To be at hand"],
        ["3D", "Within 24 hours"],
        ["6D", "< 10 days"],
        ["8D", "< 60 days"],
    ]
    lines = [list(zip([90, 220], row, strict=True)) for row in fields]
    level = [(n, *SIDES) for n in range(5)]
    doc = load(draw(tmp_path / "head.pdf", lines, level, [(130, 1.05, 4)]))
    assert rows(doc.content) == fields


def test_the_note_below_a_grid_is_no_row(tmp_path):
    # It stands between two level rules, and its words go on where an upright rule would be.
    lines = [line(NAMES), *map(line, BODY), [(-62, "Source:"), (-104, "what the makers answered")]]
    level = [(n, *SIDES) for n in range(7)]
    doc = load(draw(tmp_path / "note.pdf", lines, level, [(x, 0, 5) for x in WALLS]))
    assert len(rows(doc.content)) == 5


@pytest.mark.parametrize("sides", [[], [(SIDES[0], 0), (SIDES[1], 1)]])
def test_the_last_name_of_a_row_needs_no_rule_behind_it(tmp_path, sides):
    # Names over two columns, as LaTeX sets them right below a caption. The rules between these columns
    # begin below the names. The outer sides are not drawn at all, or the right one is missing beside the
    # last name.
    lines = [[(175, "Strong"), (265, "Weak")], line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in range(7)]
    upright = [(x, first, 6) for x, first in [(130, 0), (170, 1), (220, 0), (270, 1), *sides]]

    def caption(page):
        page.setFont("Helvetica", 9)
        page.drawCentredString(
            183, 703, "Table 1: How well all parts of the brain were found in the first year of the trial"
        )

    doc = load(draw(tmp_path / "names.pdf", lines, level, upright, before=caption))
    assert rows(doc.content)[1:] == [NAMES, *BODY]
    assert {(1, 2, 1, 2, "Strong"), (1, 4, 1, 2, "Weak")} <= cells(doc)


def test_the_labels_stay_in_a_table_whose_names_show_its_other_side(tmp_path):
    # Only the rules at the top and at the bottom go on over the labels, which are painted before all values,
    # and no side is drawn.
    names = ["", *NAMES[1:]]
    values = [[(175, "Strong"), (265, "Weak")], *(line(row)[1:] for row in [names, *BODY])]
    level = [(0, *SIDES), (1, 130, SIDES[1]), (2, 130, SIDES[1]), (6, *SIDES)]
    upright = [(x, first, 6) for x, first in [(130, 0), (170, 1), (220, 0), (270, 1)]]

    def labels(page):
        for n, row in enumerate(BODY, 2):
            page.drawString(62, 700 - STEP * n - 9, row[0])

    doc = load(draw(tmp_path / "labels.pdf", values, level, upright, before=labels))
    assert rows(doc.content)[1:] == [names, *BODY]
    assert {(1, 2, 1, 2, "Strong"), (1, 4, 1, 2, "Weak")} <= cells(doc)


def test_values_beside_each_other_in_a_drawn_cell_are_no_field(tmp_path):
    # Upright rules stand behind the labels only, and a name over both of them shows the side of the table.
    # Each drawn row has two printed ones, the second of them with dashes.
    path = tmp_path / "chains.pdf"
    page = canvas(path, (595, 842))
    heights = [465, 436, 399, 362, 324]
    for y in heights:
        page.line(119, y, 508, y)
    page.line(190, heights[0], 190, heights[-1])
    page.line(159, heights[1], 159, heights[-1])
    page.setFont("Helvetica", 8)
    places = [196 + 39.5 * k for k in range(8)]
    page.drawString(121, 446, "Alternative chains")
    for k, x in enumerate(places):
        page.drawString(x + 3, 446, f"Set {k + 1}")
    body = [[f"1.{n}{k}375" for k in range(8)] for n in (4, 5, 6)]
    for n, (y, values) in enumerate(zip([418, 381, 344], body, strict=True), 1):
        page.drawString(144, y - 9, f"A{n}")
        page.drawString(165, y, f"Lot{n}")
        for x, value in zip(places, values, strict=True):
            page.drawString(x, y, value)
        page.drawString(165, y - 18, f"Cost{n}")
        for x in places:
            page.drawString(x + 11, y - 18, "-")
    page.save()
    found = [row[-9:] for row in rows(load(path).content)]
    lots = [[f"Lot{n}", *values] for n, values in enumerate(body, 1)]
    assert [row for row in found if row[0].startswith("Lot")] == lots


def test_a_triple_rule_parts_no_table(tmp_path):
    # The upright rules are interrupted by it, and those between the columns begin below the names of
    # each part.
    names = [(-62, "Method"), (175, "Strong"), (265, "Weak")]
    lines = [names, *map(line, BODY[:2]), [], names, *map(line, BODY[2:])]
    level = [(n, *SIDES) for n in (0, 1, 2, 3.6, 3.6 + 2 / STEP, 3.6 + 4 / STEP, 5, 6, 7)]
    ends = [(0, 3.6), (3.6 + 4 / STEP, 7)]
    upright = [(x, *own) for x in [130, 220] for own in ends]
    upright += [(x, *own) for x in [170, 270] for own in [(1, 3.6), (5, 7)]]
    doc = load(draw(tmp_path / "triple.pdf", lines, level, upright))
    assert [r for r in rows(doc.content) if r[0] != "Method"] == BODY
    assert {(n, *at) for n in (1, 4) for at in [(2, 1, 2, "Strong"), (4, 1, 2, "Weak")]} <= cells(doc)


def test_an_open_corner_is_an_empty_cell(tmp_path):
    # Word leaves out the pieces of the upright rules beside each level rule, and the rules around the
    # corner above the labels.
    fields = [
        ["", "Girls and boys"],
        ["U8", "Sprint, high jump"],
        ["U10", "Hurdles, shot"],
        ["U12", "60 m, 1000 m, disc"],
    ]
    lines = [[(-62, label), (-136, what)] for label, what in fields]
    level = [(0, 130, 310), *((n, *SIDES) for n in range(1, 5))]
    upright = [(x, n + 2.6 / STEP, n + 1) for n in range(4) for x in [SIDES[0], 130, SIDES[1]][n == 0 :]]
    doc = load(draw(tmp_path / "corner.pdf", lines, level, upright))
    assert rows(doc.content) == fields


@pytest.mark.parametrize("walls", [[130], [130, 170, 220]])
def test_a_title_in_a_box_over_the_first_columns_leaves_its_line_open(tmp_path, walls):
    # Forms draw the name of a table like a tab. Its line has no upper rule and no side behind the box.
    names = ["Name", "Size", "Pieces", "Price"]
    boxes = [[f"Box {n}", str(n), str(4 * n), str(n + 0.5)] for n in range(1, 5)]
    places = [-62, 150, 195, 265]
    lines = [list(zip(places, row)) for row in [["Goods"], names, *boxes]]
    level = [(0, SIDES[0], walls[0]), *((n, *SIDES) for n in range(1, 7))]
    upright = [(SIDES[0], 0, 6), (walls[0], 0, 6), *((x, 1, 6) for x in [*walls[1:], SIDES[1]])]
    doc = load(draw(tmp_path / "tab.pdf", lines, level, upright))
    assert [[f for f in r if f] for r in rows(doc.content)] == [["Goods"], names, *boxes]
    assert len(doc.tables) == 1


def test_a_narrower_table_above_leaves_no_corner(tmp_path):
    # Both have their own names. The upper one begins further right.
    lines = [line(NAMES), *map(line, BODY[:3])]
    lines += [[(-50, "Method"), *line(NAMES)[1:]], *([(-50, row[0]), *line(row)[1:]] for row in BODY[:3])]
    level = [*((n, *SIDES) for n in range(5)), *((n, 44, SIDES[1]) for n in range(4, 9))]
    upright = [(x, 0, 8) for x in [*WALLS, SIDES[1]]] + [(SIDES[0], 0, 4), (44, 4, 8)]
    doc = load(draw(tmp_path / "two.pdf", lines, level, upright))
    assert not [c for table in doc.tables for c in table["cells"] if c.get("rowspan", 1) > 1]


def test_a_small_grid_leaves_the_list_below_it_a_table(tmp_path):
    # The fields of each line of the list are painted in an order of their own.
    small = [["", "Birds", "Places"], ["North", "10", "115"], ["South", "3", "26"], ["Total", "13", "141"]]
    race = []
    for n in range(1, 25):
        ring, time, speed = 249039 - 17 * n, f"08.{54 - n}.06", f"{1187 - 9.25 * n:.2f}"
        race.append(
            [str(n), f"Owner {n % 7}", f"{7 + n}/{11 + n % 5}", str(ring), time, f"A{n % 6 + 1}", speed]
        )

    def rest(page):
        page.setFont("Helvetica", 8)
        ends, end = [], 56
        for column in zip(*race, strict=True):
            end += 16 + max(page.stringWidth(text) for text in column)
            ends.append(end)
        for n, row in enumerate(race):
            for k in (2, 5, 3, 4, 6, 0, 1):
                page.drawRightString(ends[k], 620 - 9 * n, row[k])
        page.setFont("Helvetica", 9)

    lines = [[(x, text) for x, text in zip([90, 175, 265], row) if text] for row in small]
    level = [(0, 130, 310), *((n, *SIDES) for n in range(1, 5))]
    upright = [(SIDES[0], 1, 4), *((x, 0, 4) for x in [130, 220, SIDES[1]])]
    doc = load(draw(tmp_path / "race.pdf", lines, level, upright, before=rest))
    assert [r for r in rows(doc.content) if len(r) == 7] == race
    assert [r for r in rows(doc.content) if len(r) == 3] == small
