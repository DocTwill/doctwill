"""Tables that a page paints one column at a time.

Some programs paint all names of a list first and all of its figures after them. Read in the order
of the paint, the names lose their figures, and these follow in a heap. The place on the page tells
which figure belongs to which name.
"""

import html
import re
import time

import doctwill
import pytest
from test_pdf_order import FONTS, H, column, grid, key, page, stream, t, write
from test_pdf_order import width as wide

CONTENTS = [
    ("Beauty in ceramics", "6"),
    ("A superior product", "8"),
    ("Intended uses", "12"),
    ("Green mission", "14"),
    ("Protected surfaces", "126"),
    ("Opera house in Florence", "130"),
    ("Primary school", "132"),
]
STOCK = [
    ("Ball valve", "3/4", "Brass", "1,204"),
    ("Check valve", "1", "Steel", "987"),
    ("Gate valve", "1 1/2", "Brass", "2,310"),
    ("Needle valve", "2", "Steel", "655"),
    ("Relief valve", "2 1/2", "Bronze", "48"),
]


def rows(text):
    """The rows of all tables of a text, in either form that a table can have, and the lines of contents."""
    found = [
        line.strip("|").split("|") for line in text.splitlines() if line.startswith("|") and "---" not in line
    ]
    for row in re.findall(r"<tr>(.*?)</tr>", text, re.DOTALL):
        found.append(
            [html.unescape(cell) for cell in re.findall(r"<t[hd][^>]*>(.*?)</t[hd]>", row, re.DOTALL)]
        )
    found += [line.split("\t") for line in text.splitlines() if "\t" in line]
    return [[cell.strip().replace("\\", "") for cell in row] for row in found]


def right(x, top, text, size=9):
    """A text that ends at a place."""
    return t(x - wide(text) * size / 9, top, text, size)


def by_column(table, places, top=150, step=16, size=9):
    """The columns of a table, one painted after the other. The figures end at their places."""
    out = b""
    for c, x in enumerate(places):
        for r, row in enumerate(table):
            paint = right if row[c][:1].isdigit() else t
            out += paint(x, top + step * r, row[c], size) if row[c] else b""
    return out


def prose(seed, count, room):
    """Lines of running text at the top of a page."""
    return b"".join(t(44, 100 + 12 * i, line) for i, line in enumerate(column(seed, count, room)))


def load(tmp_path, content, name="stacks.pdf"):
    return doctwill.load(page(tmp_path / name, content)).content


@pytest.mark.parametrize("x", [230, 330, 520])
@pytest.mark.parametrize("size", [7, 9, 12])
def test_contents_painted_as_two_stacks_have_their_pages(tmp_path, x, size):
    text = load(tmp_path, t(44, 100, "Contents", 18) + by_column(CONTENTS, [44, x], 150, 1.8 * size, size))
    assert rows(text) == [list(row) for row in CONTENTS], text


def test_a_table_painted_by_columns_is_read_by_rows(tmp_path):
    heads = [("Article", "Size", "Metal", "Stock"), *STOCK]
    text = load(tmp_path, t(44, 100, "Valves in the store", 16) + by_column(heads, [44, 200, 260, 380]))
    assert [row for row in rows(text) if row[0].endswith("valve")] == [list(row) for row in STOCK], text


def test_a_column_with_one_figure_and_a_sum_without_a_name(tmp_path):
    bill = [
        ("Seeds", "120", ""),
        ("Soil", "64", ""),
        ("Pots", "35", ""),
        ("Garden", "219", "219"),
        ("Paint", "80", ""),
        ("Brushes", "17", ""),
        ("Shed", "97", "97"),
        ("", "", "316"),
    ]
    text = load(tmp_path, t(44, 100, "What the spring cost", 16) + by_column(bill, [44, 260, 340]))
    assert rows(text)[: len(bill) - 1] == [list(row) for row in bill[:-1]], text
    assert text.index("97 |") < text.index("316"), text


def test_two_lists_side_by_side_keep_their_own_figures(tmp_path):
    west = [("Biology", "12"), ("English", "6"), ("History", "4"), ("Music", "8"), ("Physics", "30")]
    east = [("Chemistry", "3"), ("Drawing", "15"), ("French", "9"), ("German", "10"), ("Swimming", "2")]
    both = [(a, b, c, d) for (a, b), (c, d) in zip(west, east, strict=True)]
    names = by_column([(a, c) for a, _, c, _ in both], [44, 320])
    figures = by_column([(b, d) for _, b, _, d in both], [220, 500])
    found = rows(load(tmp_path, t(44, 100, "Hours of a year", 16) + names + figures))
    for name, hours in west + east:
        (row,) = [row for row in found if name in row]
        assert row[row.index(name) + 1] == hours, found


DISHES = [
    (["Burger with pineapple", "and a lemon dressing"], "95"),
    (["Spaghetti with prawns"], "108"),
    (["Penne with chicken", "in a sauce of green pesto"], "89"),
    (["Mushrooms on toast"], "76"),
    (["Fettuccine with truffles", "and two kinds of cheese"], "112"),
]


@pytest.mark.parametrize("place", ["first line", "middle"])
def test_a_name_of_two_lines_stays_whole(tmp_path, place):
    names, prices, top = b"", b"", 150
    for lines, price in DISHES:
        names += b"".join(t(44, top + 11 * i, line) for i, line in enumerate(lines))
        prices += right(330, top + (5.5 * (len(lines) - 1) if place == "middle" else 0), price)
        top += 11 * len(lines) + 9
    text = load(tmp_path, t(44, 100, "Lunch", 18) + names + prices)
    assert rows(text) == [[" ".join(lines), price] for lines, price in DISHES], text


def test_a_name_and_its_translation_are_one_field(tmp_path):
    """The second line does not go on with the sentence, but it stands closer to its own dish."""
    menu = [
        ("Hot chocolate", "Heisse Schokolade", "31"),
        ("Milk with honey", "Honigmilch", "37"),
        ("Black tea", "Schwarzer Tee", "28"),
        ("Coffee", "Kaffee", "25"),
    ]
    names = b"".join(t(44, 150 + 30 * i, a) + t(44, 161 + 30 * i, b) for i, (a, b, _) in enumerate(menu))
    prices = b"".join(right(330, 150 + 30 * i, price) for i, (*_, price) in enumerate(menu))
    text = load(tmp_path, t(44, 100, "Drinks", 18) + names + prices)
    assert rows(text) == [[f"{a} {b}", price] for a, b, price in menu], text


def test_stacks_beside_a_table_with_rules(tmp_path):
    ruled = grid(44, 330, [210, 136], [["Zone", "Nets"], ["North", "32"], ["South", "18"]], 18)
    text = load(tmp_path, t(44, 100, "Harbour", 18) + by_column(CONTENTS, [44, 330]) + ruled)
    found = rows(text)
    assert [row for row in found if row in [list(row) for row in CONTENTS]] == [
        list(row) for row in CONTENTS
    ], text
    assert ["North", "32"] in found and ["South", "18"] in found, text


@pytest.mark.parametrize("seed", [0, 7, 17])
def test_the_figures_of_a_chart_do_not_tear_the_text_beside_it(tmp_path, seed):
    lines = column(seed, 16)
    text_beside = b"".join(t(44, 150 + 12 * i, line) for i, line in enumerate(lines))
    apart = [("76.6%", 330, 1), ("25.4%", 352, 4), ("19.3%", 374, 6), ("11.3%", 396, 9), ("90.5%", 418, 12)]
    close = [("76.6%", 330, 4), ("25.4%", 352, 9), ("19.3%", 374, 10), ("11.3%", 396, 11), ("80.7%", 418, 3)]
    for i, bars in enumerate((apart, close)):
        chart = b"".join(t(x, 150 + 12 * line, figure) for figure, x, line in bars)
        for table in (
            b"",
            grid(44, 420, [210, 136], [["Zone", "Nets"], ["North", "32"], ["South", "18"]], 18),
        ):
            content = t(44, 100, "Rain", 18) + text_beside + chart + table
            text = load(tmp_path, content, f"chart-{i}-{bool(table)}.pdf")
            assert key(" ".join(lines)) in key(text), text


def test_numbers_stay_before_the_names_that_they_count(tmp_path):
    """The numbers of the right list stand nearer to its names than to those of the left one."""
    west = ["Apples", "Pears", "Plums", "Cherries", "Quinces"]
    east = ["Carrots from the field", "Leeks", "Onions", "Beans", "Cabbage for the winter"]
    content = b"".join(t(44, 150 + 16 * i, name) for i, name in enumerate(west))
    content += b"".join(t(300, 150 + 16 * i, f"{7 + i}") for i in range(5))
    content += b"".join(t(318, 150 + 16 * i, name) for i, name in enumerate(east))
    text = load(tmp_path, t(44, 100, "The garden", 18) + content)
    words = " ".join(re.sub(r"[|#]|-{3,}", " ", text).split())
    for i, name in enumerate(east):
        assert f"{7 + i} {name}" in words, text


def test_the_columns_can_be_painted_in_another_order(tmp_path):
    lamps = [
        ("Length", "Finish", "Power", "Article", "Price"),
        ("650 mm", "Nickel", "21 W", "10N03P01", "680"),
        ("650 mm", "Brass", "21 W", "10M03P01", "690"),
        ("1270 mm", "Nickel", "28 W", "10N04P01", "750"),
        ("1270 mm", "Brass", "28 W", "10M04P01", "765"),
        ("1850 mm", "Nickel", "35 W", "10N05P01", "860"),
    ]
    places = [44, 130, 210, 280, 420]
    columns = [
        b"".join(t(x, 330 + 16 * r, row[c]) for r, row in enumerate(lamps)) for c, x in enumerate(places)
    ]
    text = load(tmp_path, prose(5, 12, 480) + b"".join(columns[c] for c in (0, 1, 3, 2, 4)))
    assert rows(text) == [list(row) for row in lamps], text


def test_the_figures_at_the_ends_of_bars_are_one_column(tmp_path):
    """The greater a figure, the farther to the right it stands. In a table the figures stand in columns."""
    bars = [
        ("Painful postures", "35.8"),
        ("Heavy loads", "17.8"),
        ("Lifting persons", "5.5"),
        ("The same movement", "59.0"),
    ]
    names = b"".join(right(200, 330 + 24 * i, name) for i, (name, _) in enumerate(bars))
    figures = b"".join(t(210 + 4 * float(figure), 330 + 24 * i, figure) for i, (_, figure) in enumerate(bars))
    text = load(tmp_path, prose(5, 12, 480) + names + figures)
    assert rows(text) == [list(bar) for bar in bars], text
    bill = [
        ("Seeds", "12.5", ""),
        ("Harvest", "", "84.5"),
        ("Soil", "16.4", ""),
        ("Market", "", "91.0"),
        ("Pots", "11.3", ""),
    ]
    columns = b"".join(
        t(x, 330 + 16 * i, row[c])
        for c, x in enumerate([44, 230, 330])
        for i, row in enumerate(bill)
        if row[c]
    )
    text = load(tmp_path, prose(5, 12, 480) + columns, "bill.pdf")
    assert rows(text) == [list(row) for row in bill], text


RUNS = [
    ("Size", "Trial", "Model", "Error", "Trial", "Model", "Error"),
    ("256", "31.20", "30.96", "0.77", "81.10", "80.85", "0.31"),
    ("512", "42.77", "41.42", "3.16", "87.40", "85.76", "1.88"),
    ("1024", "59.81", "58.73", "1.81", "92.53", "90.14", "2.58"),
]


def halves(table, top, columns=([0], [1, 2, 3], [4, 5, 6])):
    """A table whose keys are painted first, then its left half by rows and then its right half."""
    places = [80, 180, 240, 300, 380, 440, 500]
    return b"".join(
        right(places[c], top + 14 * r, row[c])
        for part in columns
        for r, row in enumerate(table)
        for c in part
    )


@pytest.mark.parametrize("count", [3, 4])
def test_numbers_name_the_rows_of_a_table_in_two_halves(tmp_path, count):
    """The title of the second table is painted right behind the last figures of the first one."""
    second = [[*row[:1], *(cell[::-1] if cell[0].isdigit() else cell for cell in row[1:])] for row in RUNS]
    first, content, top = RUNS[:count], prose(5, 12, 480), 280
    for number, table in enumerate([first, second[:count]], 1):
        content += t(
            44, top, f"Table {number}. Results of the trial and of the model for the sizes of a record"
        )
        content += halves(table, top + 24)
        top += 120
    text = load(tmp_path, content)
    assert rows(text) == [list(row) for row in [*first, *second[:count]]], text


def test_two_months_of_a_calendar_stay_two_tables(tmp_path):
    """The dates of the left month are no keys of the right one, which has its own."""
    content = prose(5, 12, 480)
    for x, name, before, days in ((60, "August", 4, 31), (320, "September", 0, 30)):
        content += t(x, 280, name, 12) + b"".join(t(x + 28 * i, 300, day) for i, day in enumerate("MTWTFSS"))
        for day in range(1, days + 1):
            row, place = divmod(before + day - 1, 7)
            content += right(x + 9 + 28 * place, 316 + 14 * row, str(day))
    text = load(tmp_path, content)
    lines = [" ".join(re.findall(r"\w+", line)) for line in text.splitlines()]
    assert "4 5 6 7 8 9 10" in lines and "8 9 10 11 12 13 14" in lines, text


def test_articles_side_by_side_are_no_table(tmp_path):
    """Numbers below a name, but they are no keys: each article has its own ones."""
    articles = [
        ["VASE", "898.651.21", "210 mm / 8.3 in", "651/21"],
        ["VASE", "300.401.29", "290 mm / 11.4 in", "401/29"],
        ["VASE", "300.407.18", "152 mm / 6.0 in", "407/18"],
    ]
    content = b"".join(
        t(x, 300 + 12 * i, line)
        for x, article in zip([80, 240, 400], articles, strict=True)
        for i, line in enumerate(article)
    )
    text = load(tmp_path, prose(5, 12, 480) + content)
    assert not rows(text), text
    for article in articles:
        assert key("".join(article)) in key(text), text


def test_figures_of_a_lower_group_stay_out_of_the_row_above(tmp_path):
    """A plot of studies: two groups, whose sums and shares are painted in several passes."""
    ys = [342, 351, 361, 371, 381, 389, 400]

    def paint(x, tops, texts):
        return b"".join(t(x, top, text, 7) for top, text in zip(tops, texts, strict=True))

    content = prose(5, 12, 480)
    content += paint(70, ys[:5], ["Ants 2009", "Bees 1996", "Flies 1997", "Moths 2011", "Wasps 2002"])
    for x, figures in ((168, "29 19 21 10 11"), (198, "39 31 23 20 17")):
        content += paint(x, ys[:5], figures.split())
    for x, figures in ((258, "42 26 16 13 18 118"), (282, "19.9% 13.4% 27.1% 13.0% 7.2% 80.6%")):
        content += paint(x, ys[:6], figures.split())
    content += paint(228, [*ys, 456], ["18", "9", "14", "8", "4", "57", "54", "12"])
    content += paint(258, [447, 456], ["22", "24"]) + paint(282, [447, 456], ["19.4%", "19.6%"])
    content += paint(228, [447, 504], ["16", "144"])
    content += paint(166, [400], ["90"]) + paint(70, ys[5:], ["Sum of both", "Total events"])
    content += paint(70, [410, 419], ["Heterogeneity: not applicable", "Test for the effect: 1.95"])
    content += paint(70, [504, 515], ["Total of all", "Total of events"])
    content += paint(70, [438, 447, 456, 466], ["High dose", "Gnats 2003", "Sum of these", "Total events"])
    text = load(tmp_path, content)
    found = rows(text)
    assert ["Moths 2011", "10", "20", "8", "13", "13.0%"] in found, text
    assert ["Gnats 2003", "16", "22", "19.4%"] in found and ["Sum of these", "12", "24", "19.6%"] in found, (
        text
    )
    assert not any(
        {"22", "24"} & set(line.split()) for line in text.splitlines() if "Total events" in line
    ), text


def test_the_title_of_a_page_is_no_row_of_the_right_one_of_two_tables(tmp_path):
    """The title is painted right before the names of the right table. As a row of it that table would reach over the
    left one, and come first."""
    east = [
        ("Tugs", "26", "15"),
        ("Ferries", "373", "319"),
        ("Barges", "42", "34"),
        ("Trawlers", "213", "193"),
    ]
    west = [
        ("Yachts", "16", "10"),
        ("Dredgers", "24", "18"),
        ("Tankers", "377", "287"),
        ("Cutters", "81", "250"),
    ]
    titles = t(83, 69, "Ships in the east", 12, b"F2") + t(330, 69, "Ships in the west", 12, b"F2")
    heads = b"".join(
        t(x, 91, text)
        for x, text in (
            (42, "Kind"),
            (233, "2019"),
            (272, "2020"),
            (322, "Class"),
            (497, "2019"),
            (550, "2020"),
        )
    )
    # The rows of the two do not stand on one line.
    left = by_column(east * 3, [42, 252, 291], 114)
    names = b"".join(t(322, 107 + 16 * i, name) for i, (name, *_) in enumerate(west * 4))
    figures = b"".join(
        right(x, 107 + 16 * i, row[c]) for c, x in ((1, 517), (2, 570)) for i, row in enumerate(west * 4)
    )
    content = left + t(255, 47, "Harbour report", 14, b"F2") + names + figures + heads + titles
    text = load(tmp_path, content)
    found = rows(text)
    assert ["Ferries", "373", "319"] in found and ["Tankers", "377", "287"] in found, text
    order = [text.find(word) for word in ("# Harbour report", "# Ships in the east", "Tugs", "Yachts")]
    assert -1 < order[0] < order[1] < order[2] < order[3], text


def test_an_address_on_a_page_with_joined_columns_is_a_link(tmp_path):
    """The file gives no area for these words. The first view of the page makes links of them, and so does the page."""
    names = [
        ("Entrance", "141"),
        ("Gradual", "30"),
        ("Offertory", "569"),
        ("Communion", "262"),
        ("Final", "300"),
    ]
    content = (
        t(90, 60, "Vicar: Ann Moore", 10, b"F2")
        + t(90, 74, "Tel: 555 0134, Email: ann.moore@harbour.example (Rest day: Friday)", 10)
        + t(90, 104, "Churchwarden: Sue Leaney", 10, b"F2")
        + t(90, 118, "Tel: 555 0171, Email: leaney@harbour.example", 10)
        + t(90, 150, "Hymns this morning", 14, b"F2")
        + by_column(names, [90, 260], 190)
    )
    text = load(tmp_path, content)
    assert ["Gradual", "30"] in rows(text), text
    for address in ("ann.moore@harbour.example", "leaney@harbour.example"):
        assert f"Email: [{address}](mailto:{address})" in text, text


def test_the_name_of_a_section_does_not_part_a_table_from_the_names_of_its_columns(tmp_path):
    """The names of the sections are painted last, and the years are in larger type than the rows."""
    parts = [
        ("Waste (t)", "849,321", "967,988", "1,031,569"),
        ("Share of each", "0.17", "0.19", "0.24"),
        ("Used again", "35.65%", "43.40%", "36.66%"),
        ("Buried", "44.90%", "42.38%", "35.50%"),
        ("In store", "19.45%", "14.22%", "27.85%"),
    ]
    tops = [132, 146, 180, 195, 212]
    years = b"".join(t(x, 102, year, 9) for x, year in ((240, "2013"), (320, "2014"), (400, "2015")))
    figures = b"".join(
        right(x, top, row[c], 8)
        for c, x in ((1, 262), (2, 342), (3, 422))
        for top, row in zip(tops, parts, strict=True)
    )
    names = b"".join(t(72, top, row[0], 8) for top, row in zip(tops, parts, strict=True))
    sections = t(72, 120, "What is made", 8) + t(72, 169, "Where it goes", 8)
    text = load(
        tmp_path, t(150, 64, "Table 7. Waste of the harbour", 9, b"F2") + years + figures + names + sections
    )
    found = rows(text)
    assert found[0] == ["", "2013", "2014", "2015"], text
    kinds = [row[0] for row in found if row[0].strip("- ")]
    assert kinds == [
        "What is made",
        "Waste (t)",
        "Share of each",
        "Where it goes",
        "Used again",
        "Buried",
        "In store",
    ]


def test_a_plot_does_not_change_the_order_of_the_columns_below_it(tmp_path):
    """The text of the page is painted first, then a plot above both columns and the axis of another one in the left
    column. No order of the paint and no order by place fits, so the page keeps the one that it had."""
    left, right = column(7, 23, 230), column(8, 40, 230)
    content = b"".join(t(50, 450 + 12 * i, line) for i, line in enumerate(left))
    content += b"".join(t(309, 257 + 12 * i, line) for i, line in enumerate(right))
    names = ["Ants 2009", "Bees 1996", "Flies 1997", "Moths 2011", "Wasps 2002", "Sum of all"]
    figures = ["29 19 21 10 11 90", "39 31 23 20 17 130", "18 9 14 8 4 53", "42 26 16 13 18 115"]
    tops = [90 + 10 * i for i in range(6)]
    content += b"".join(t(58, top, name, 7) for top, name in zip(tops, names, strict=True))
    for x, texts in zip([150, 220, 290, 360], figures, strict=True):
        content += b"".join(t(x, top, text, 7) for top, text in zip(tops, texts.split(), strict=True))
    content += b"".join(t(66, 286 + 36 * i, f"{i / 10}", 7) for i in range(5)) + t(76, 286, "SE (log)", 7)
    text = key(load(tmp_path, content))
    places = [text.find(key(" ".join(lines[1:3]))) for lines in (left, right)]
    assert 0 < places[0] < places[1], text


def test_the_labels_of_a_drawing_do_not_tear_the_items_of_a_list(tmp_path):
    items = [
        ["Solid case for strength in all kinds of weather"],
        ["Hardened shackle that resists the cutter"],
        ["Number 176 with a key for the supervisor"],
        ["Numbers 878 and 975 have a dead bolt that", "protects the lock against prying and picks"],
    ]
    content, top = b"", 150
    for lines in items:
        content += t(44, top, "- " + lines[0]) + b"".join(
            t(52, top + 11 * i, l) for i, l in enumerate(lines) if i
        )
        top += 11 * len(lines)
    labels = b"".join(
        t(x, 172 + 11 * i, text) for i, (x, text) in enumerate([(330, "176"), (331, "878"), (332, "975")])
    )
    text = load(tmp_path, t(44, 100, "Padlocks", 18) + content + labels)
    assert key(" ".join(items[-1])) in key(text) and not rows(text), text


def test_hidden_words_stay_out_of_the_rows(tmp_path):
    names, prices, leaks, top = b"", b"", b"", 150
    for i, (lines, price) in enumerate(DISHES):
        names += b"".join(t(44, top + 11 * k, f"SEEN {line}") for k, line in enumerate(lines))
        prices += right(330, top, price)
        leaks += t(250, top, f"LEAK {i}") + t(350, top, f"{i} LEAK") + t(200, top + 11, f"LEAK {i}")
        top += 11 * len(lines) + 9
    title = t(44, 100, "SEEN Lunch", 18)
    invisible, white = b"3 Tr\n" + leaks + b"0 Tr\n", b"1 g\n" + leaks + b"0 g\n"
    for i, content in enumerate(
        [invisible + names + prices, names + white + prices, names + prices + invisible]
    ):
        path = page(tmp_path / f"hidden-{i}.pdf", title + content)
        text = doctwill.load(path).content
        assert "LEAK" not in text, text
        assert rows(text) == [
            [" ".join(f"SEEN {line}" for line in lines), price] for lines, price in DISHES
        ], text
        passages = [chunk["text"] for part in doctwill.ingest(path) for chunk in part.chunks]
        assert "LEAK" not in " ".join(passages) and " ".join(passages).count("SEEN") >= 9, passages


def long_page(path, content, height):
    box = b"/MediaBox[0 0 612 %d]" % height
    return write(
        path,
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
            3: b"<</Type/Page/Parent 2 0 R"
            + box
            + b"/Contents 4 0 R/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>",
            4: stream(content),
            **FONTS,
        },
    )


def test_ten_thousand_names_and_figures_are_read_in_a_moment(tmp_path):
    """One long column, nine columns of which each begins above the end of the one before it, and columns of three
    figures anywhere on the page."""
    count, taken = 9000, []
    height = 12 * count + 200
    top = H - height
    names = b"".join(t(44, top + 100 + 12 * i, f"Name {i}") for i in range(count))
    long = [(i, 200) for i in range(count)]
    nine = [(i, 200 + 40 * (i * 9 // count)) for i in range(count)]
    short = [(i // 3 * 7919 % (count // 3) * 3 + i % 3, 200 + 40 * (i // 3 % 2)) for i in range(count)]
    for name, places in (("long", long), ("nine", nine), ("short", short)):
        figures = b"".join(t(x, top + 100 + 12 * i, f"{i}.5") for i, x in places)
        path = long_page(tmp_path / f"{name}.pdf", names + figures, height)
        start = time.process_time()
        text = doctwill.load(path).content
        taken.append(time.process_time() - start)
        assert "Name 8999" in text and "8999.5" in text
    assert taken[0] < 20 and max(taken) < 4 * taken[0] + 0.5, taken
