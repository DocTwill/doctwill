"""Tables whose rules stand around the head, the body and some groups of columns only."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from test_pdf_paint import canvas, rows, width

BODY = [
    ["Cortex", "0.57", "0.39", "0.49", "0.33"],
    ["Artex", "0.67", "0.32", "0.21", "0.18"],
    ["Enertex", "0.62", "0.24", "0.25", "0.16"],
    ["Fresa", "0.28", "0.39", "0.41", "0.35"],
]
NAMES = ["Method", "P", "R", "P", "R"]
MIDDLES = [150, 190, 250, 290]
SIDES = [56, 310]
WALLS = [130, 220]
STEP = 12


def line(fields, middles=MIDDLES):
    """A label at the left end of its column and values in the middle of theirs."""
    return [(-62, fields[0]), *zip(middles, fields[1:], strict=True)]


def draw(path, lines, level, upright, *, top=700, before=None):
    """Lines of (x, text), painted from the top down. `x` is the middle of the text, or its left end if
    it is negative. `level` has (line, x0, x1) for a rule above a line, `upright` (x, first line, last line)."""
    page = canvas(path)
    page.setLineWidth(0.4)
    height = lambda n: top - STEP * n
    for n, x0, x1 in level:
        page.line(x0, height(n), x1, height(n))
    for x, first, last in upright:
        page.line(x, height(first), x, height(last))
    page.setFont("Helvetica", 9)
    if before:
        before(page)
    for n, texts in enumerate(lines):
        for x, text in texts:
            if x < 0:
                page.drawString(-x, height(n) - 9, text)
            else:
                page.drawCentredString(x, height(n) - 9, text)
    page.save()
    return path


def cells(doc):
    (table,) = doc.tables
    return {
        (c["row"], c["column"], c.get("rowspan", 1), c.get("colspan", 1), c["text"])
        for c in table["cells"]
        if c["text"]
    }


def load(path):
    return doctwill.load(path, include_table_cells=True)


def test_rows_and_columns_inside_the_drawn_cells(tmp_path):
    lines = [[(170, "Strong"), (270, "Weak")], line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in (0, 2, 6)]
    path = draw(tmp_path / "groups.pdf", lines, level, [(x, 0, 6) for x in SIDES + WALLS])
    doc = load(path)
    assert rows(doc.content)[1:] == [NAMES, *BODY]
    assert {(1, 2, 1, 2, "Strong"), (1, 4, 1, 2, "Weak")} <= cells(doc)


def test_the_label_of_the_first_values_is_no_name_of_its_column(tmp_path):
    # No rule stands between the names and these values, so the drawn cell of the label goes up to the top.
    lines = [[(170, "Strong"), (270, "Weak")], line(NAMES)[1:], *map(line, BODY)]
    level = [(0, *SIDES), (1, WALLS[0], SIDES[1]), (3, *SIDES), (6, *SIDES)]
    doc = load(draw(tmp_path / "first.pdf", lines, level, [(x, 0, 6) for x in SIDES + WALLS]))
    assert rows(doc.content)[1:] == [["", *NAMES[1:]], *BODY]
    assert {(1, 2, 1, 2, "Strong"), (1, 4, 1, 2, "Weak"), (3, 1, 1, 1, "Cortex")} <= cells(doc)


def test_a_field_of_two_lines_hides_no_column_in_its_drawn_cell(tmp_path):
    # One upright rule parts the labels from all values. The second line of the last field is a row of
    # its own to the rules.
    fields = [
        ["Name", "Images", "Queries", "Content"],
        ["Holidays", "1,491", "500", "scenes"],
        ["Ukbench", "10,200", "10,200", "common things"],
        ["Paris", "6,412", "55", "buildings"],
        ["Flickr", "99,782", "-", "from the tags|that many use"],
    ]
    middles = [160, 205, 265]
    lines = [line([text.split("|")[0] for text in row], middles) for row in fields]
    lines.append([(265, fields[-1][-1].split("|")[1])])
    level = [(n, *SIDES) for n in (0, 1, 6)]
    doc = load(draw(tmp_path / "wrapped.pdf", lines, level, [(130, 0, 6)]))
    assert rows(doc.content) == [[text.replace("|", " ") for text in row] for row in fields]


@pytest.mark.parametrize("count", [1, 2])
def test_values_below_names_show_that_these_are_no_line_of_the_heading(tmp_path, count):
    # The headings fill their drawn cells, so the names below them could be the next line of the same text.
    # There are too few rows of values to show how the page is painted.
    heads = [(175, "First set of all pages"), (265, "Last set of all pages")]
    lines = [heads, line(NAMES), *map(line, BODY[:count])]
    level = [(n, *SIDES) for n in (0, 2, 2 + count)]
    path = draw(tmp_path / "few.pdf", lines, level, [(x, 0, 2 + count) for x in SIDES + WALLS])
    doc = load(path)
    assert rows(doc.content)[1:] == [NAMES, *BODY[:count]]
    assert {(1, 2, 1, 2, heads[0][1]), (1, 4, 1, 2, heads[1][1])} <= cells(doc)


def test_a_heading_in_the_middle_of_its_drawn_cell(tmp_path):
    # Its columns begin at the left end of the cell, so it does not stand in the middle of their
    # texts.
    middles = [140, 170, 280]
    lines = [
        [(187.5, "Strong"), (280, "Weak")],
        line(["Method", "P", "R", "P"], middles),
        *(line(row[:4], middles) for row in BODY),
    ]
    level = [(n, *SIDES) for n in (0, 2, 6)]
    path = draw(tmp_path / "middle.pdf", lines, level, [(x, 0, 6) for x in [56, 125, 250, 310]])
    assert (1, 2, 1, 2, "Strong") in cells(load(path))


@pytest.mark.parametrize("gap", [1.6, 2.8])
def test_double_rules_make_no_empty_rows_and_columns(tmp_path, gap):
    lines = [line(NAMES), *map(line, BODY)]
    level = [(n + d / STEP, *SIDES) for n in range(1, 5) for d in (0, gap)]
    level += [(0, *SIDES), (5, *SIDES)]
    upright = [(x + d, 0, 5) for x in WALLS for d in (0, gap)] + [(x, 0, 5) for x in [*SIDES, 170, 270]]
    doc = load(draw(tmp_path / "double.pdf", lines, level, upright))
    assert rows(doc.content) == [NAMES, *BODY]


# Labels and values that stand so close to the rule between them that only the rule parts them.
CLOSE = [
    ["Place", "Rain", "Wind"],
    ["Tarn valley", "812 mm", "west"],
    ["Orb coast", "640 mm", "north"],
    ["Lys plain", "715 mm", "south"],
]


def close(path, count, level, upright):
    start = 70 - 1 - 9 * 0.001 * width("Tarn valley", 1000)
    lines = [[(-x, text) for x, text in zip([start, 71, 111], row)][:count] for row in CLOSE]
    end = [70, 110, 150][count - 1]
    return draw(path, lines, [(n, 15, end) for n in level], [(x, 0, 4) for x in upright])


@pytest.mark.parametrize("walls", [[70], [70, 110]])
def test_the_outer_sides_need_no_rules(tmp_path, walls):
    count = len(walls) + 1
    doc = load(close(tmp_path / "open.pdf", count, range(5), walls))
    assert rows(doc.content) == [row[:count] for row in CLOSE]


@pytest.mark.parametrize("end", ["later east 14", "and later east, and then still 1420"])
def test_a_line_that_runs_over_an_open_side_keeps_its_end(tmp_path, end):
    # The last value goes on in another font, and the middle of this part is behind the end of the rules.
    # The second one goes on for so long that the rules say too little about the column.
    start = 111 + width("south ", 9)

    def rest(page):
        page.setFont("Helvetica-Oblique", 9)
        page.drawString(start, 700 - 3 * STEP - 9, end)
        page.setFont("Helvetica", 9)

    lines = [[(-16, row[0]), (-71, row[1]), (-111, row[2])] for row in CLOSE]
    upright = [(x, 0, 4) for x in [15, 70, 110]]
    doc = load(draw(tmp_path / "over.pdf", lines, [(n, 15, 150) for n in range(5)], upright, before=rest))
    assert doc.content.count(end) == 1
    if end == "later east 14":
        assert rows(doc.content) == [*CLOSE[:-1], [*CLOSE[-1][:2], f"south {end}"]]


@pytest.mark.parametrize("inside", [False, True])
def test_a_grid_without_sides_leaves_the_accents_on_their_letters(tmp_path, inside):
    # TeX paints an accent as a letter of its own, and the letter below it at the same place.
    def rest(page):
        x, y = (16, 700 - 4 * STEP - 9) if inside else (72, 740)
        page.drawString(x, y, "Universit\u00a8")
        page.drawString(x + width("Universit", 9), y, "at")

    count = len(CLOSE) + inside
    lines = [[(-16, row[0]), (-82, row[1])] for row in CLOSE] + [[(-82, "730 mm")]] * inside
    level = [(n, 15, 130) for n in range(count + 1)]
    doc = load(draw(tmp_path / "accents.pdf", lines, level, [(81, 0, count)], before=rest))
    assert "Universit\u00e4t" in doc.content
    assert rows(doc.content)[: len(CLOSE)] == [row[:2] for row in CLOSE]
    if inside:
        assert rows(doc.content)[-1] == ["Universit\u00e4t", "730 mm"]


def test_the_ends_need_no_rule(tmp_path):
    doc = load(close(tmp_path / "ends.pdf", 3, [1, 2, 3], [15, 70, 110, 150]))
    assert rows(doc.content) == CLOSE


def test_one_upright_rule_is_no_grid_of_a_part_of_the_table(tmp_path):
    # The upright rule stands beside the values only. The names above it belong to the table.
    lines = [line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in (0, 1, 3, 5)]
    doc = load(draw(tmp_path / "part.pdf", lines, level, [(130, 1, 5)]))
    assert rows(doc.content) == [NAMES, *BODY]


def test_a_label_covers_the_rows_that_are_drawn_beside_it(tmp_path):
    middles = [170, 250, 290]
    lines = [
        line(["Corpus", "Method", "P", "R"], middles),
        *(line(["", *row[:3]], middles)[1:] for row in BODY),
    ]
    lines[2] = [(-62, "Pistes"), *lines[2]]
    level = [(0, *SIDES), (1, *SIDES), (3, 130, 310), (5, *SIDES)]
    doc = load(draw(tmp_path / "label.pdf", lines, level, [(x, 0, 5) for x in SIDES + WALLS]))
    assert (2, 1, 4, 1, "Pistes") in cells(doc)
    assert [row[-3:] for row in rows(doc.content)[1:]] == [row[:3] for row in BODY]


def test_the_lines_of_the_names_are_one_row(tmp_path):
    lines = [
        [(150, "Mean"), (190, "Mean"), (250, "Best"), (290, "Best")],
        line(["Method", "loss", "score", "loss", "score"]),
        *map(line, BODY),
    ]
    level = [(n, *SIDES) for n in (0, 2, 6)]
    doc = load(draw(tmp_path / "names.pdf", lines, level, [(x, 0, 6) for x in SIDES + WALLS]))
    names = ["Method", "Mean loss", "Mean score", "Best loss", "Best score"]
    assert rows(doc.content) == [names, *BODY]


def test_the_items_in_a_drawn_cell_are_one_field(tmp_path):
    lines = [
        [(-62, "Yard"), (-135, "Work"), (-225, "Owner")],
        [(-62, "North"), (-135, "1."), (-152, "Paint the"), (-225, "Ann Miller")],
        [(-152, "gate")],
        [(-135, "2."), (-152, "Mend it")],
        [(-62, "South"), (-135, "1."), (-152, "Clean the whole"), (-225, "Ben Carter and his")],
        [(-152, "yard again"), (-225, "two sons")],
    ]
    level = [(n, *SIDES) for n in (0, 1, 4, 6)]
    doc = load(draw(tmp_path / "items.pdf", lines, level, [(x, 0, 6) for x in SIDES + WALLS]))
    assert rows(doc.content) == [
        ["Yard", "Work", "Owner"],
        ["North", "1. Paint the gate 2. Mend it", "Ann Miller"],
        ["South", "1. Clean the whole yard again", "Ben Carter and his two sons"],
    ]


def test_fields_at_different_heights_are_one_row(tmp_path):
    lines = [
        [(-62, "Yard"), (-135, "Work"), (-225, "Owner")],
        [(-135, "Paint the whole gate")],
        [(-62, "North"), (-225, "Ann Miller")],
        [(-135, "of the lower yard")],
        [(-62, "South"), (-135, "Clean the lower wall"), (-225, "Ben Carter and his")],
        [(-135, "of the upper yard"), (-225, "two sons")],
    ]
    level = [(n, *SIDES) for n in (0, 1, 4, 6)]
    doc = load(draw(tmp_path / "heights.pdf", lines, level, [(x, 0, 6) for x in [56, 130, 222, 310]]))
    assert rows(doc.content) == [
        ["Yard", "Work", "Owner"],
        ["North", "Paint the whole gate of the lower yard", "Ann Miller"],
        ["South", "Clean the lower wall of the upper yard", "Ben Carter and his two sons"],
    ]


def test_the_number_of_an_item_is_no_column_in_its_drawn_cell(tmp_path):
    lines = [
        [(-62, "Yard"), (-135, "Work"), (-225, "Owner")],
        [(-62, "North"), (-135, "1."), (-152, "Paint the gate"), (-225, "Ann Miller")],
        [(-62, "South"), (-135, "2."), (-152, "Mend the wall"), (-225, "Ben Carter")],
        [(-62, "East"), (-135, "All of the above"), (-225, "Dora Evans")],
        [(-62, "West"), (-135, "3."), (-152, "Cut the hedge"), (-225, "Cara Dean")],
    ]
    level = [(n, *SIDES) for n in (0, 1, 5)]
    doc = load(draw(tmp_path / "work.pdf", lines, level, [(x, 0, 5) for x in [56, 130, 220, 310]]))
    assert rows(doc.content) == [
        ["Yard", "Work", "Owner"],
        ["North", "1. Paint the gate", "Ann Miller"],
        ["South", "2. Mend the wall", "Ben Carter"],
        ["East", "All of the above", "Dora Evans"],
        ["West", "3. Cut the hedge", "Cara Dean"],
    ]


def test_values_at_the_right_and_a_sign_in_the_middle_are_one_column(tmp_path):
    # The sign stands clear of the values, but both have the one name of their drawn cell.
    lines = [
        [(-62, "Nodes"), (130, "Time"), (220, "Gain")],
        [(-62, "1"), (130, "989.5"), (220, "-")],
        [(-62, "2"), (130, "539.4"), (-246, "1.83")],
        [(-62, "3"), (130, "402.2"), (-246, "2.46")],
        [(-62, "4"), (130, "345.4"), (-246, "2.86")],
    ]
    level = [(n, 56, 270) for n in (0, 1, 5)]
    doc = load(draw(tmp_path / "gain.pdf", lines, level, [(x, 0, 5) for x in [56, 90, 170, 270]]))
    assert rows(doc.content) == [
        ["Nodes", "Time", "Gain"],
        ["1", "989.5", "-"],
        ["2", "539.4", "1.83"],
        ["3", "402.2", "2.46"],
        ["4", "345.4", "2.86"],
    ]


def test_a_value_over_two_columns_does_not_join_them(tmp_path):
    lines = [
        [(-62, "Batch"), (150, "Sum"), (190, "Mean")],
        [(-62, "First part"), (150, "23.78"), (190, "21.99")],
        [(-62, "Second part"), (150, "29.40"), (190, "34.43")],
        [(-62, "Third part"), (150, "20.01"), (190, "24.48")],
        [(-62, "First part again"), (170, "24.53")],
        [(-62, "Second part again"), (170, "28.73")],
    ]
    level = [(n, 56, 210) for n in (0, 1, 4, 6)]
    upright = [(56, 0, 6), (130, 0, 6), (170, 0, 4), (210, 0, 6)]
    found = rows(load(draw(tmp_path / "parts.pdf", lines, level, upright)).content)
    assert found[:4] == [[text for _, text in line] for line in lines[:4]]
    assert [row[0] for row in found[4:]] == ["First part again", "Second part again"]


def test_a_rule_between_numbers_and_names_makes_a_table(tmp_path):
    names = ["Alder", "Birch", "Cedar", "Elm", "Hazel", "Larch"]
    lines = [[(-62, "No."), (-85, "Tree")], *([(-62, str(n)), (-85, t)] for n, t in enumerate(names, 1))]
    level = [(n, 56, 150) for n in (0, 1, 7)]
    doc = load(draw(tmp_path / "trees.pdf", lines, level, [(80, 0, 7)]))
    assert rows(doc.content) == [[text for _, text in line] for line in lines]


def test_a_grid_without_its_ends_needs_known_rows(tmp_path):
    # Nothing shows that the values of a column are no lines of one text. The words are read as if
    # no rule stood there.
    lines = [
        [(-62, "Model"), (150, "all-fine"), (210, "root-fine")],
        [(-62, "Tree of words"), (150, "83.4 (0.3)"), (210, "50.4 (0.9)")],
        [(-62, "Two sequences"), (150, "83.3 (0.4)"), (210, "49.8 (0.9)")],
        [(-62, "Hier-sequence"), (150, "82.9 (0.3)"), (210, "50.7 (0.8)")],
    ]
    level = [(n, 56, 238) for n in (1, 4)]
    doc = load(draw(tmp_path / "models.pdf", lines, level, [(124, 0, 4), (180, 0, 4)]))
    assert rows(doc.content) == [[text for _, text in line] for line in lines]


@pytest.mark.parametrize("over", [0, 1.2])
def test_a_box_close_to_the_rules_of_its_cell_adds_no_rows(tmp_path, over):
    fields = [["Surname", "Name"], ["Born in", "Date"], ["Street", "Number"]]
    level, upright, lines = [(6, 56, 344)], [(x, 0, 6) for x in (56, 200, 344)], []
    for n, (left, right) in enumerate(fields):
        lines += [[(-60, left), (-204, right)], []]
        a, b = 2 * n + 2.2 / STEP, 2 * n + 2 - 2.2 / STEP
        level += [(2 * n, 56, 344), (a, 110, 199), (b, 110, 199)]
        upright += [(110, a, b), (199, a, b)]
    # A frame around a cell, painted a little above the outer rule.
    level.append((-over / STEP, 200, 344))
    upright += [(200, -over / STEP, 2), (344, -over / STEP, 2)]
    doc = load(draw(tmp_path / "form.pdf", lines, level, upright))
    assert rows(doc.content) == [[left, "", right] for left, right in fields]


def test_a_chart_is_no_table(tmp_path):
    level = [(2 * n, 60, 540) for n in range(9)]
    upright = [(60 + 60 * n, 0, 16) for n in range(9)]
    lines = [[(90, "June 2015"), (150, "145.5")], [], [], [], [(90, "September"), (150, "132.4")]]
    doc = load(draw(tmp_path / "chart.pdf", lines, level, upright))
    assert not doc.tables
    assert "145.5" in doc.content


@pytest.mark.parametrize("where", ["above", "below"])
def test_numbered_lines_beside_a_table_are_no_rows_of_it(tmp_path, where):
    table = [line(NAMES), *map(line, BODY)]
    notes = [
        [(-62, "(1)"), (-90, "Includes the works of the northern coast in both years.")],
        [(-62, "(2)"), (-90, "The works of the southern coast began in the spring.")],
        [(-62, "(3)"), (-90, "Measured on the pages of the first part of the report.")],
        [(-62, "(4)"), (-90, "The mean of seven runs, each of them with other pages.")],
    ]
    lines = notes + table if where == "above" else table + notes
    doc = load(draw(tmp_path / "notes.pdf", lines, [], []))
    assert rows(doc.content) == [NAMES, *BODY]
    assert "Includes the works of the northern coast in both years." in doc.content


def test_a_label_alone_in_its_row_ends_at_the_upright_rule(tmp_path):
    groups = [
        (
            "Eye disorders",
            [("Dry eyes", "2"), ("Red eyes", "2"), ("Loss of sight", "1"), ("Blurred view", "1")],
        ),
        ("Skin disorders", [("Dry skin", "2")]),
    ]
    lines = [[(265, "Patients (%)")]]
    for label, found in groups:
        lines.append([(-60, label)])
        lines += [[(-76, name), (265, value)] for name, value in found]
    level = [(n, *SIDES) for n in (0, 1, 6, 8)]
    doc = load(draw(tmp_path / "labels.pdf", lines, level, [(x, 0, 8) for x in [*SIDES, 220]]))
    assert {(2, 1, 1, 1, "Eye disorders"), (7, 1, 1, 1, "Skin disorders")} <= cells(doc)


def test_the_words_of_a_justified_line_are_no_fields(tmp_path):
    # A form with empty fields. The first line of two labels is stretched to the width of its column.
    label = [(-60, "Share"), (-104, "of"), (-133, "what"), (-172, "each"), (-207, "partner")]
    whole = "Share of what each partner delivers"
    lines = [[(-60, "1. Name of the partner")], label, [(-60, "delivers")]]
    lines += [[(-60, "Address")], label, [(-60, "delivers")]]
    lines += [[(-60, "Size"), (-250, "a) small")], [(-250, "b) medium")], [(-250, "c) large")]]
    level = [(n, *SIDES) for n in (0, 1, 3, 4, 6, 9)]
    path = draw(tmp_path / "form.pdf", lines, level, [(x, 0, 9) for x in [*SIDES, 244]])
    found = [row[0] for row in rows(doctwill.load(path).content)]
    assert found == ["1. Name of the partner", whole, "Address", whole, "Size"]


def test_a_bullet_and_its_words_are_one_field(tmp_path):
    # The name of the column stands in the middle of its drawn cell, above no bullet.
    items = ["Families", "At school", "Work at home", "Friends"]
    lines = [[(93, "Lesson"), (200, "Subject"), (290, "Hours")]]
    for n, item in enumerate(items):
        lines.append([(-60, f"Lesson {n + 1}"), (-136, "\u2022"), (-154, item), (290, str(n + 2))])
    level = [(n, *SIDES) for n in (0, 1, 5)]
    path = draw(tmp_path / "bullets.pdf", lines, level, [(x, 0, 5) for x in [*SIDES, 130, 270]])
    found = rows(doctwill.load(path).content)
    assert found[0] == ["Lesson", "Subject", "Hours"]
    assert [row[1] for row in found[1:]] == ["\u2022 " + item for item in items]


def test_a_blank_of_a_japanese_font_parts_no_fields(tmp_path):
    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiKakuGo-W5"))
    days = ["五日", "六日", "七日", "八日"]
    texts = ["京都から移動", "県庁から説明", "市内を見る", "六ケ所を見る"]

    def words(page):
        page.setFont("HeiseiKakuGo-W5", 9)
        for n, (day, text) in enumerate(zip(days, texts, strict=True)):
            for x, part in [(60, "八月"), (87, day), (136, text), (280, str(n + 1))]:
                page.drawString(x, 700 - STEP * n - 9, part)

    walls = [(x, 0, 4) for x in [*SIDES, 130, 270]]
    path = draw(tmp_path / "days.pdf", [], [(n, *SIDES) for n in (0, 1, 4)], walls, before=words)
    found = rows(doctwill.load(path).content)
    assert [row[0].replace(" ", "") for row in found] == ["八月" + day for day in days]
    assert {len(row) for row in found} == {3}


@pytest.mark.parametrize("room", [0.5, 1.4, 2.0])
def test_a_japanese_word_set_wide_is_one_field(tmp_path, room):
    """The letters of a label can stand as far from each other as fields, but no blank is written between them."""
    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiKakuGo-W5"))
    labels = ["会社名", "所在地", "代表者", "電話"]
    texts = ["川の向こう", "港の入口", "町の人たち", "市の窓口"]

    def words(page):
        for n, (label, text) in enumerate(zip(labels, texts, strict=True)):
            line = page.beginText(60, 700 - STEP * n - 9)
            line.setFont("HeiseiKakuGo-W5", 9)
            line.setCharSpace(9 * room)
            line.textOut(label)
            page.drawText(line)
            page.setFont("HeiseiKakuGo-W5", 9)
            page.drawString(136, 700 - STEP * n - 9, text)
            page.drawString(280, 700 - STEP * n - 9, str(n + 1))

    walls = [(x, 0, 4) for x in [*SIDES, 130, 270]]
    path = draw(tmp_path / "wide.pdf", [], [(n, *SIDES) for n in (0, 1, 4)], walls, before=words)
    found = rows(doctwill.load(path).content)
    assert found == [
        [label, text, str(n + 1)] for n, (label, text) in enumerate(zip(labels, texts, strict=True))
    ]


def test_a_heading_over_two_columns_wraps_in_its_drawn_cell(tmp_path):
    # The name beside it has one line, at the height of its second one.
    values = [["400", "2 l", "4 l", "1 l"], ["100", "2 dl", "4 dl", "1 dl"], ["50", "1 dl", "2 dl", "5 cl"]]
    lines = [
        [(175, "Share of the mixture")],
        [(93, "Volume"), (175, "that is asked for"), (265, "Rest")],
        [(150, "0.5 %"), (190, "1.0 %"), (265, "0.25 %")],
        *[list(zip([93, 150, 190, 265], row, strict=True)) for row in values],
    ]
    level = [(0, *SIDES), (2, 130, 310), (3, *SIDES), (6, *SIDES)]
    upright = [(x, 0, 6) for x in [*SIDES, 130, 220]] + [(170, 2, 6)]
    found = cells(load(draw(tmp_path / "wrap.pdf", lines, level, upright)))
    assert (1, 2, 1, 2, "Share of the mixture that is asked for") in found
    assert (1, 1, 2, 1, "Volume") in found
    assert (1, 4, 1, 1, "Rest") in found


def test_a_colon_between_label_and_text_is_no_bullet(tmp_path):
    # The first row goes on with the label of the page before.
    fields = [
        ["", ":", "Wear gloves"],
        ["Soil", ":", "Keep it from the ground"],
        ["Cleaning up", ":", "Take it up with sand"],
        ["First help", ":", "Rinse the eyes with water"],
        ["Storage", ":", "Cool and dry"],
    ]
    lines = [[(x, text) for x, text in zip([-60, -160, -172], row, strict=True) if text] for row in fields]
    assert rows(doctwill.load(draw(tmp_path / "safety.pdf", lines, [], [])).content) == fields


def test_a_dash_before_words_is_the_sign_of_an_item(tmp_path):
    items = ["Families", "At school", "Work at home", "Friends"]
    lines = [[(93, "Lesson"), (200, "Subject"), (290, "Hours")]]
    for n, item in enumerate(items):
        lines.append([(-60, f"Lesson {n + 1}"), (-136, "\u2013"), (-154, item), (290, str(n + 2))])
    level = [(n, *SIDES) for n in (0, 1, 5)]
    path = draw(tmp_path / "dashes.pdf", lines, level, [(x, 0, 5) for x in [*SIDES, 130, 270]])
    found = rows(doctwill.load(path).content)
    assert found[0] == ["Lesson", "Subject", "Hours"]
    assert [row[1] for row in found[1:]] == ["\u2013 " + item for item in items]


def test_a_dash_in_a_column_with_a_number_is_a_value(tmp_path):
    body = [
        ["Artex", "\u2013", "new"],
        ["Cortex", "\u2013", "closed in May"],
        ["Enertex", "17", "larger"],
        ["Fresa", "\u2013", "not yet open"],
    ]
    lines = [[(93, "Town"), (150, "Sum"), (-185, "Remark")]]
    lines += [[(-60, name), (150, value), (-170, words)] for name, value, words in body]
    level = [(n, *SIDES) for n in (0, 1, 5)]
    path = draw(tmp_path / "values.pdf", lines, level, [(x, 0, 5) for x in [*SIDES, 130]])
    assert rows(doctwill.load(path).content) == [["Town", "Sum", "Remark"], *body]


def test_numbers_in_circles_before_texts_are_a_list(tmp_path):
    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiMin-W3"))
    items = ["駅の前で九時に会う", "古い町をゆっくり歩く", "川で昼を食べる", "船に乗って島へ行く"]

    def words(page):
        page.setFont("HeiseiMin-W3", 10)
        for n, item in enumerate(items):
            page.drawString(60, 700 - 16 * n, "①②③④"[n])
            page.drawString(82, 700 - 16 * n, item)

    doc = doctwill.load(draw(tmp_path / "circles.pdf", [], [], [], before=words))
    assert doc.tables == []
    assert [line for line in doc.content.split("\n") if line] == [
        f"{sign} {item}" for sign, item in zip("①②③④", items, strict=True)
    ]


SHOPS = [
    (1, ["Shops in the north:", "Artex", "Cortex", "Shops in the south:", "Enertex"], ["27.10."]),
    (6, ["Shops in the east:", "Fresa", "Shops in the west:", "Tentex"], ["19.10. to", "27.10."]),
]


def shops(sign, numbers):
    """Places and texts of a table with a list and a date in each row, field by field."""
    middle = lambda first, shops, lines: first + (len(shops) - len(lines)) / 2
    texts = [(0, 93, "Number"), (0, 190, "Shops"), (0, 283, "Until")]
    if len(numbers) == 1:
        texts.append((5, 93, numbers[0]))
    for k, (first, shops, dates) in enumerate(SHOPS):
        if len(numbers) > 1:
            texts.append((middle(first, shops, [""]), 93, numbers[k]))
        for n, shop in enumerate(shops, first):
            texts += [(n, -134, shop)] if shop.endswith(":") else [(n, -134, sign), (n, -148, shop)]
        texts += [(middle(first, shops, dates) + n, 283, date) for n, date in enumerate(dates)]
    fields = [" ".join(s if s.endswith(":") else f"{sign} {s}" for s in shops) for _, shops, _ in SHOPS]
    return texts, fields


def paint(texts):
    def words(page):
        page.setFont("Helvetica", 9)
        for n, x, text in texts:
            place = page.drawString if x < 0 else page.drawCentredString
            place(abs(x), 700 - n * STEP - 9, text)

    return words


def test_two_tables_on_one_frame_keep_the_columns_in_their_drawn_cells(tmp_path):
    left = [
        ["Boats", "Old", "New"],
        ["Nets", "187", "12"],
        ["Buoys", "64", "8"],
        ["Ropes", "410", "33"],
        ["Oars", "76", "5"],
    ]
    right = [["Weather", "Days"], ["Storms", "7"], ["Calm", "118"]]
    lines = [[(-62, "State of the harbour in March")]]
    for n, row in enumerate(left):
        beside = [(-256, right[n][0]), (360, right[n][1])] if n < len(right) else []
        lines.append([*line(row, [160, 205]), *beside])
    level = [(0, 56, 400), (1, 56, 400), (2, 56, 230), (6, 56, 230), (2, 250, 400), (4, 250, 400)]
    upright = [(56, 0, 6), (130, 1, 6), (230, 1, 6), (250, 1, 4), (320, 1, 4), (400, 0, 4)]
    doc = load(draw(tmp_path / "harbour.pdf", lines, level, upright))
    texts = [[c["text"] for c in table["cells"]] for table in doc.tables]
    assert texts == [[v for row in table for v in row] for table in (left, right)], doc.content


@pytest.mark.parametrize("pair", [("0.57", "0.67"), ("(51,240)", "73,118"), ("--", "1,500")])
@pytest.mark.parametrize("count", [1, 2])
def test_two_values_without_a_rule_between_them_stand_in_their_rows(tmp_path, pair, count):
    # The rule below the first row leaves out the cell of its value, which is `count` columns wide. Each
    # value is painted with its row.
    walls = [56, 130, 220, 270, 320]
    middles = [175, 245, 295]
    end = walls[count + 1]
    lines = [line([*NAMES[:3], "F"], middles), *(line(row[:4], middles) for row in BODY)]
    for texts, value in zip(lines[1:], pair, strict=False):
        texts[1 : count + 1] = [((130 + end) / 2, value)]
    level = [(n, 56, 320) for n in (0, 1, 3, 4, 5)] + [(2, 56, 130), (2, end, 320)]
    upright = [(x, first, last) for x in walls for first, last in [(0, 1), (1, 3), (3, 5)]]
    if count == 2:
        upright.remove((220, 1, 3))
    doc = load(draw(tmp_path / "gap.pdf", lines, level, upright))
    assert {(n, 2, 1, count, value) for n, value in enumerate(pair, 2)} <= cells(doc)


def test_labels_without_a_rule_between_them_stand_in_their_rows(tmp_path):
    # Only the rule above the sum passes the label column by, and the other rows have no rules at all.
    texts = [
        ["Held at the end", "", "", "of the period"],
        ["of these in:", "", "", "consisting of"],
        ["Notes", "12,400", "1,950", "paper"],
        ["Coins", "6,100", "87,300", "metal"],
        ["Total", "18,500", "89,250", "all"],
    ]
    walls = [56, 180, 230, 280, 370]
    middles = [205, 255]
    put = lambda row: [(-62, row[0]), *zip(middles, row[1:3], strict=True), (-286, row[3])]
    lines = [put(["Cash", "2017", "2016", "Kind"]), *map(put, texts)]
    lines = [[(x, text) for x, text in row if text] for row in lines]
    level = [(n, 56, 370) for n in (0, 1, 6)] + [(5, 180, 370)]
    doc = load(draw(tmp_path / "labels.pdf", lines, level, [(x, 0, 6) for x in walls]))
    assert rows(doc.content)[1:] == texts


@pytest.mark.parametrize("values", [("64", "88,20%"), ("four weeks", "five weeks")])
def test_a_label_that_is_painted_line_by_line_stays_one(tmp_path, values):
    # The page is painted from the top down, so the lines of the label take turns with the fields beside
    # them. Each of these has a drawn row of its own.
    body = [("Growth", values[0], "86"), ("of weight", values[1], "91"), ("Length", "80", "93")]
    walls = [56, 180, 260, 320]
    lines = [line(fields, [220, 290]) for fields in [("Weeks", "24", "26"), *body]]
    level = [(n, 56, 320) for n in (0, 1, 3, 4)] + [(2, 180, 320)]
    doc = load(draw(tmp_path / "label.pdf", lines, level, [(x, 0, 4) for x in walls]))
    assert (2, 1, 2, 1, "Growth of weight") in cells(doc)


@pytest.mark.parametrize("sign", ["\u2014", "\u2022"])
def test_a_value_painted_behind_a_list_stands_beside_all_of_it(tmp_path, sign):
    # The date stands at the middle of the list and not beside its last line.
    texts, (north, east) = shops(sign, ["B 12"])
    level = [(0, *SIDES), (1, *SIDES), (6, 130, 310), (10, *SIDES)]
    walls = [(x, 0, 10) for x in [*SIDES, 130, 256]]
    found = cells(load(draw(tmp_path / "list.pdf", [], level, walls, before=paint(texts))))
    assert {c for c in found if c[0] > 1} == {
        (2, 1, 2, 1, "B 12"),
        (2, 2, 1, 1, north),
        (2, 3, 1, 1, "27.10."),
        (3, 2, 1, 1, east),
        (3, 3, 1, 1, "19.10. to 27.10."),
    }


@pytest.mark.parametrize("sign", ["\u2014", "\u2022"])
def test_an_item_begins_no_row_where_lines_are_painted_across_the_table(tmp_path, sign):
    texts, (north, east) = shops(sign, ["B 12", "B 13"])
    texts.sort(key=lambda t: t[0])
    level = [(n, *SIDES) for n in (0, 1, 6, 10)]
    walls = [(x, 0, 10) for x in [*SIDES, 130, 256]]
    path = draw(tmp_path / "list.pdf", [], level, walls, before=paint(texts))
    assert rows(doctwill.load(path).content)[1:] == [
        ["B 12", north, "27.10."],
        ["B 13", east, "19.10. to 27.10."],
    ]


def test_rows_of_pictures_leave_the_names_above_them_a_table(tmp_path):
    # Each field has a name, a small box for a sign and a drawing below both. Half of the rows and of the
    # columns have a text.
    names = [["Walk on hands", "Turn and jump", "Long swing"], ["Half turn", "Stand on one leg", "Roll"]]

    def drawings(page):
        for x in (88, 172, 256):
            page.circle(x, 700 - 2 * STEP, 5)
            page.circle(x, 700 - 6 * STEP, 5)

    lines = [[(-x, name) for x, name in zip((60, 144, 228), row, strict=True)] for row in names]
    lines = [lines[0], [], [], [], lines[1]]
    level = [(n, 56, 308) for n in (0, 1, 4, 5, 8)]
    walls = [(x, 0, 8) for x in (56, 140, 224, 308)]
    walls += [(x, first, first + 1) for x in (124, 208, 292) for first in (0, 4)]
    path = draw(tmp_path / "moves.pdf", lines, level, walls, before=drawings)
    found = [cell for *_, cell in sorted(cells(load(path)))]
    assert found == names[0] + names[1]


@pytest.mark.parametrize("extends", [[], [220], [56, 130, 220, 310]])
def test_group_names_above_the_frame_cover_their_columns(tmp_path, extends):
    lines = [[(170, "Fresh"), (270, "Stored")], line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in range(1, 7)]
    upright = [(x, 0 if x in extends else 1, 6) for x in (56, 130, 170, 220, 270, 310)]
    doc = load(draw(tmp_path / "groups.pdf", lines, level, upright))
    assert rows(doc.content)[1:] == [NAMES, *BODY]
    assert {(1, 2, 1, 2, "Fresh"), (1, 4, 1, 2, "Stored")} <= cells(doc)
    assert doc.content.count("Fresh") == doc.content.count("Stored") == 1


@pytest.mark.parametrize(
    "head",
    [
        [(208, "Notes on the experiment")],
        [(170, "First."), (270, "Second.")],
        [(125, "Left"), (252, "Right")],
    ],
)
def test_a_title_sentence_or_misaligned_label_stays_above_the_frame(tmp_path, head):
    lines = [head, line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in range(1, 7)]
    upright = [(x, 1, 6) for x in (56, 130, 170, 220, 270, 310)]
    doc = load(draw(tmp_path / "title.pdf", lines, level, upright))
    assert rows(doc.content) == [NAMES, *BODY]
    assert all(doc.content.count(word) == 1 for _, word in head)


@pytest.mark.parametrize(
    "names", [["Method", "Min", "Max", "Net", "Tax"], ["", "2017", "2018", "2019", "2020"]]
)
def test_column_names_above_the_first_values_join_the_frame(tmp_path, names):
    lines = [[(x, name) for x, name in line(names) if name], *map(line, BODY)]
    level = [(n, *SIDES) for n in range(1, 6)]
    upright = [(x, 1, 5) for x in (56, 130, 170, 220, 270, 310)]
    doc = load(draw(tmp_path / "labels.pdf", lines, level, upright))
    assert rows(doc.content) == [names, *BODY]


@pytest.mark.parametrize("divider", [True, False])
def test_an_extended_divider_distinguishes_groups_with_different_children(tmp_path, divider):
    names = ["Method", "Min", "Max", "Net", "Tax"]
    lines = [[(170, "Fresh"), (270, "Stored")], line(names), *map(line, BODY)]
    level = [(n, *SIDES) for n in range(1, 7)]
    upright = [(x, 0 if divider and x == 220 else 1, 6) for x in (56, 130, 170, 220, 270, 310)]
    doc = load(draw(tmp_path / "different.pdf", lines, level, upright))
    assert doc.content.count("Fresh") == doc.content.count("Stored") == 1
    if divider:
        assert {(1, 2, 1, 2, "Fresh"), (1, 4, 1, 2, "Stored")} <= cells(doc)
    else:
        assert rows(doc.content) == [names, *BODY]


@pytest.mark.parametrize("bounded", [True, False])
def test_one_group_requires_both_sides_above_the_frame(tmp_path, bounded):
    lines = [[(220, "Recorded results")], line(NAMES), *map(line, BODY)]
    level = [(n, *SIDES) for n in range(1, 7)]
    upright = [(x, 0 if x == 130 or bounded and x == 310 else 1, 6) for x in (56, 130, 170, 220, 270, 310)]
    doc = load(draw(tmp_path / "one.pdf", lines, level, upright))
    assert doc.content.count("Recorded results") == 1
    if bounded:
        assert (1, 2, 1, 4, "Recorded results") in cells(doc)
    else:
        assert rows(doc.content) == [NAMES, *BODY]
