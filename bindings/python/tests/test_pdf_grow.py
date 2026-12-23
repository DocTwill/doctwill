"""Tables of values that a page shows without lines, and what stands close to them."""

import re

import doctwill
import pytest
from test_pdf_paint import canvas, lines, rows, width

ACCOUNT = [
    ("Harbour dues", "1,204", "988"),
    ("Sale of ice", "77", "81"),
    ("Repairs of boats", "12,310", "9,455"),
    ("Rent of the quay", "640", "—"),
    ("Total income", "14,231", "10,524"),
]

PROSE = [
    "The harbour keeps its accounts in crowns. All amounts are rounded to full crowns, and the",
    "amounts of the year before stand beside them, so that the two years can be compared line by",
    "line. Boats of members pay no dues in the first week of a stay, and half of them after it.",
]


def right(page, x, y, text, size=10):
    page.drawString(x - width(text, size), y, text)


def values(page, top, account=ACCOUNT, label=lambda text: text, step=15):
    page.setFont("Helvetica", 10)
    for i, (name, *amounts) in enumerate(account):
        page.drawString(72, top - step * i, label(name))
        for x, amount in zip([430, 500], amounts):
            right(page, x, top - step * i, amount)
    return top - step * len(account)


def test_the_notes_below_the_values_are_no_rows(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    right(page, 430, 700, "2019")
    right(page, 500, 700, "2018")
    top = values(page, 685)
    notes = [
        ("(1)", "Boats of members pay no dues in the first week of a stay, and half of them after."),
        ("(2)", "The quay was closed for the whole of the year 2018, so that no rent was paid for it."),
    ]
    for i, (sign, note) in enumerate(notes):
        page.drawString(72, top - 14 * i, sign)
        page.drawString(96, top - 14 * i, note)
    page.save()
    text = doctwill.load(path).content
    assert [tuple(row) for row in rows(text) if row[0]] == ACCOUNT
    assert all(note in text for _, note in notes)


def test_a_long_label_below_the_head_stays_in_the_table(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 700, "Harbour")
    right(page, 430, 700, "Decision")
    right(page, 500, 700, "Proposal")
    group = "Income of the harbour and of the boats that belong to its members"
    page.drawString(72, 685, group)
    values(page, 670)
    page.save()
    found = [tuple(row) for row in rows(doctwill.load(path).content)]
    assert found == [("Harbour", "Decision", "Proposal"), (group, "", ""), *ACCOUNT]


def test_the_text_between_the_prices_stays_in_the_table(tmp_path):
    path = tmp_path / "prices.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    offers = [
        ("Trailer 249", "with a cover", "249.00", "list 342.00"),
        ("Trailer 405", "with brakes", "405.00", "list 451.20"),
        ("Roller 209", "", "209.00", "235.20"),
        ("Roller 189", "", "189.00", "211.20"),
    ]
    text = "It carries up to 400 kg, is painted with care and lasts for many years on the quay."
    for i, (name, detail, price, before) in enumerate(offers):
        for x, field in zip([72, 170, 400, 500], (name, detail, price, before)):
            page.drawString(x, 700 - 42 * i, field)
        page.drawString(110, 686 - 42 * i, text)
    page.save()
    found = [[field for field in row if field] for row in rows(doctwill.load(path).content)]
    offered = [[field for field in offer if field] for offer in offers]
    assert found == [row for offer in offered for row in (offer, [text])][:-1]


def dotted(text, end, size=10):
    """A label with dots behind it up to a place on the line, which begins at 72."""
    return text + " " + "." * int((end - 72 - width(text + " ", size)) / width(".", size))


def undotted(found):
    return [(name.split(" .")[0], *amounts) for name, *amounts in found]


def test_dots_lead_from_a_label_to_the_values_of_two_years(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    right(page, 430, 700, "2019")
    right(page, 500, 700, "2018")
    values(page, 685, label=lambda text: dotted(text, 395))
    page.save()
    found = undotted(rows(doctwill.load(path).content))
    assert found == [("", "2019", "2018"), *ACCOUNT]


def test_a_value_painted_with_its_dots_is_a_field_of_its_own(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, (name, first, second) in enumerate(ACCOUNT):
        page.drawString(72, 700 - 15 * i, dotted(name, 428 - width(first)) + " " + first)
        right(page, 500, 700 - 15 * i, second)
    page.save()
    assert undotted(rows(doctwill.load(path).content)) == ACCOUNT


def test_dots_that_lead_to_a_page_make_no_table(tmp_path):
    titles = ["Boats", "Harbours", "Crews", "Ice", "Nets", "Weather", "Tides", "Lights"]
    for sides in [1, 2]:
        path = tmp_path / f"contents-{sides}.pdf"
        page = canvas(path)
        page.setFont("Helvetica", 10)
        for i, title in enumerate(titles):
            for side in range(sides):
                left = 72 + 250 * side
                text = title + " " + "." * int((200 - width(title)) / width("."))
                page.drawString(left, 700 - 15 * i, text)
                right(page, left + 225, 700 - 15 * i, str(3 + 4 * i + 40 * side))
        page.save()
        assert doctwill.load(path).tables == [], sides


def test_a_page_keeps_both_tables_if_each_reading_of_it_finds_one(tmp_path):
    boats = [
        ("Boat", "Home", "Length", "Crew"),
        ("Anna", "Husum", "12.5", "3"),
        ("Berta", "Esbjerg", "14.0", "4"),
        ("Clara", "Ystad and Visby, by season", "9.5", "2"),
        ("Dora", "Visby", "11.2", "3"),
    ]
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    top = lines(page, 72, 740, PROSE) - 13
    for i, boat in enumerate(boats):
        for x, field in zip([72, 200, 330, 450], boat):
            page.drawString(x, top - 15 * i, field)
    top = lines(page, 72, top - 15 * len(boats) - 13, PROSE[:2]) - 13
    right(page, 430, top, "2019")
    right(page, 500, top, "2018")
    top = values(page, top - 15) - 13
    lines(page, 72, top, PROSE[:1])
    page.save()
    text = doctwill.load(path).content
    account = [("", "2019", "2018"), *ACCOUNT]
    assert [tuple(row) for row in rows(text)] == [*boats, *account]
    assert text.count(PROSE[0]) == 3


def test_a_table_of_words_above_the_prose_before_the_values_is_one(tmp_path):
    boats = [
        ("Boat", "Home", "Colour", "Drive"),
        ("Anna", "Husum", "blue", "sail"),
        ("Berta", "Esbjerg", "red", "oars"),
        ("Clara", "Ystad", "green", "sail"),
    ]
    path = tmp_path / "account.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    top = lines(page, 72, 740, PROSE) - 13
    for i, boat in enumerate(boats):
        for x, field in zip([72, 200, 330, 450], boat):
            page.drawString(x, top - 15 * i, field)
    top = lines(page, 72, top - 15 * len(boats) - 13, PROSE[:1]) - 13
    values(page, top)
    page.save()
    content = doctwill.load(path)
    assert [tuple(row) for row in rows(content.content)] == [*boats, *ACCOUNT]
    assert len(content.tables) == 2


def fields(page, y, row, ends):
    """A row whose first field stands at the margin and whose others end at these places. A percent sign
    and a bracket hang out to the right."""
    page.drawString(72, y, row[0])
    for x, text in zip(ends, row[1:]):
        hang = width(text[-1]) if text[-1:] in ("%", ")") else 0
        right(page, x + hang, y, text)


def test_a_table_with_its_years_takes_the_place_of_one_without(tmp_path):
    path = tmp_path / "account.pdf"
    page = canvas(path)
    years = ("", "2018", "2017")
    group = "Income of the harbour and of its boats"
    page.setFont("Helvetica", 10)
    fields(page, 700, years, [430, 500])
    page.drawString(72, 685, group)
    values(page, 670)
    page.save()
    content = doctwill.load(path)
    assert [tuple(row) for row in rows(content.content)] == [years, (group, "", ""), *ACCOUNT]
    assert len(content.tables) == 1


def test_a_sign_that_hangs_into_the_next_column_does_not_join_the_two(tmp_path):
    shares = [
        ("In the fourth quarter", "2016", "2015"),
        ("Average of the dues in a day", "$5,779", "$5,756"),
        ("Average of the rent in a day", "6.9%", "6.8%"),
    ]
    path = tmp_path / "shares.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    # The percent sign ends one point before the dollar sign of the next column.
    end = 470 + width("$5,756") + width("%") + 1
    for i, (row, years) in enumerate(zip(shares, (3, 0, 0))):
        fields(page, 700 - 15 * i, row, [470 - years, end - years])
    page.save()
    assert [tuple(row) for row in rows(doctwill.load(path).content)] == shares


def test_a_form_with_two_days_stays_text(tmp_path):
    form = [
        [(27, "(vii) Year of the harbour from"), (171, "01/04/2020"), (279, "(DD/MM/YYYY) To date")],
        [(27, "(viii) Whether a meeting of the members was held"), (343, "Yes"), (408, "No")],
        [(49, "(a) If yes, on which day")],
        [(49, "(b) Day on which it is due"), (199, "30/09/2021")],
        [(49, "(c) Whether more time was given for it"), (361, "Yes"), (427, "No")],
    ]
    form[0] += [(407, "31/03/2021"), (502, "(DD/MM/YYYY)")]
    path = tmp_path / "form.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    for i, row in enumerate(form):
        for x, text in row:
            page.drawString(x, 700 - 22 * i, text)
    page.save()
    text = doctwill.load(path).content
    assert not rows(text)
    assert all(field in text for row in form for _, field in row)


@pytest.mark.parametrize("note", ["", " (1)"])
def test_a_second_head_begins_another_table(tmp_path, note):
    dues = [
        ("", "2019", "2018", "2017"),
        ("Harbour dues", "(30,408)", "(26,000)", "(36,300)"),
        ("Sale of ice", "30,238", "25,800", "36,200"),
        ("Rent of the quay", "170", "200", "(452)"),
    ]
    boats = [
        ("", "2019" + note, "2018" + note),
        ("Boats of members", "327,000", "303,000"),
        ("Boats of the town", "37,000", "35,000"),
        ("Other boats", "76,000", "52,000"),
    ]
    path = tmp_path / "statements.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, row in enumerate(dues):
        fields(page, 700 - 14 * i, row, [388, 437, 485])
    for i, row in enumerate(boats):
        fields(page, 644 - 14 * i, row, [432, 485])
    page.save()
    content = doctwill.load(path)
    assert [tuple(row) for row in rows(content.content)] == [*dues, *boats]
    assert len(content.tables) == 2


LOANS = [("Loans", "1,500", "327", "77"), ("Paid", "640", "81", "12"), ("Left", "860", "246", "65")]
CATCH = [("Herring", "318", "290", "271"), ("Cod", "57", "64", "80"), ("Eel", "9", "11", "15")]


@pytest.mark.parametrize(
    ("first", "second", "font"),
    [
        (["Dues", "Spring", "Summer", "Autumn"], ["Catch", "Spring", "Summer", "Autumn"], "Helvetica"),
        (["Dues", "Quay", "Ice", "Boats"], ["Catch", "Town", "Island", "Guests"], "Helvetica-Bold"),
        (["Dues", "Quay", "Ice", "Boats"], ["Catch in tons", "2019", "2018", "2017"], "Helvetica"),
    ],
)
def test_a_head_with_a_name_for_the_labels_begins_another_table(tmp_path, first, second, font):
    path = tmp_path / "heads.pdf"
    page = canvas(path)
    data = [first, *map(list, LOANS), second, *map(list, CATCH)]
    for i, row in enumerate(data):
        page.setFont(font if row in (first, second) else "Helvetica", 10)
        fields(page, 700 - 14 * i, row, [330, 410, 485])
    page.save()
    document = doctwill.load(path)
    assert rows(document.content) == data
    assert [table["headers"] for table in document.tables] == [first, second]


def test_years_among_the_values_begin_no_other_table(tmp_path):
    path = tmp_path / "loans.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    data = [("", "Quay", "Ice house", "Boats"), *LOANS, ("Last year", "2029", "2038", "2029"), *CATCH]
    for i, row in enumerate(data):
        fields(page, 700 - 14 * i, row, [330, 410, 485])
    page.save()
    document = doctwill.load(path)
    assert [tuple(row) for row in rows(document.content)] == data
    assert len(document.tables) == 1


PLATES = [("At 1 kHz", "6.03", "6.03"), ("At 8 GHz", "5.67", "5.67")]
RODS = [("Strength of plates", "9.4 kV/mm", "785 V/mil"), ("Strength of rods", "62.4 kV/mm", "5,206 V/mil")]


def test_rows_go_on_in_their_columns_behind_a_line_above_the_next_head(tmp_path):
    path = tmp_path / "ceramics.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    head = ("", "Metric", "Imperial")
    solid = [("Density", "2.52", "157"), ("Porosity", "0%", "0%"), ("Hardness", "250", "250")]
    lines = [
        head,
        ("Constant",),
        *PLATES,
        ("At 25 degrees",),
        *RODS,
        ("Mechanical properties",),
        head,
        *solid,
    ]
    for i, (name, *amounts) in enumerate(lines):
        page.drawString(72, 700 - 14 * i, name)
        for x, amount in zip([380, 470], amounts):
            page.drawCentredString(x, 700 - 14 * i, amount)
    page.save()
    text = doctwill.load(path).content
    found = [tuple(row) for row in rows(text)]
    assert all(row in found for row in [*PLATES, *RODS, *solid])
    assert "Mechanical properties" in text and not any("Mechanical" in row[0] for row in found)


def test_the_second_line_of_the_last_row_stays_above_the_next_head(tmp_path):
    path = tmp_path / "race.pdf"
    page = canvas(path)
    head = ("Place", "Boat", "Crew", "Miles", "Speed")
    first = [
        ("1", "Herring", "R. Summer", "2,954", "123.0"),
        ("", "", "L. Kinney", "", ""),
        ("2", "Cod", "Cortes", "2,927", "121.9"),
        ("", "", "Guido", "", ""),
        ("3", "Eel", "Lewis", "2,441", "101.7"),
        ("", "", "Rose", "", ""),
    ]
    late = [("A", "Perch", "Cairns", "428", "88.1"), ("B", "Pike", "Vernon", "497", "85.2")]
    for i, row in enumerate([head, *first, ("Did not arrive",), head, *late]):
        page.setFont("Helvetica-Bold" if row == head else "Helvetica", 10)
        for x, text in zip([72, 140, 240, 360, 440], row):
            page.drawString(x, 700 - 14 * i, text)
    page.save()
    document = doctwill.load(path)
    assert [tuple(row) for row in rows(document.content)] == [head, *first, head, *late]
    assert len(document.tables) == 2 and "Did not arrive" in document.content


def test_a_part_without_the_names_of_the_groups_above_begins_no_other_table(tmp_path):
    path = tmp_path / "groups.pdf"
    page = canvas(path)
    page.setFont("Helvetica-Bold", 10)
    for x, name in ((285, "Members"), (415, "Guests")):
        page.drawString(x, 714, name)
    head = ("Before", "After", "Before", "After")
    data = [("A", *head), *((*row, "4") for row in LOANS), ("B", *head), *((*row, "4") for row in CATCH)]
    for i, row in enumerate(data):
        page.setFont("Helvetica-Bold" if head == row[1:] else "Helvetica", 10)
        fields(page, 700 - 14 * i, row, [300, 360, 430, 490])
    page.save()
    document = doctwill.load(path)
    assert [tuple(row) for row in rows(document.content)][1:] == data
    assert len(document.tables) == 1


@pytest.mark.parametrize("shift", [0, 15])
def test_the_names_of_groups_above_another_table_take_nothing_from_it(tmp_path, shift):
    """They stand over the first column of each group (0) or over its middle (15)."""
    debts = [
        ("Debt", "Maturity", "Notional", "Fixed Rate", "Variable Rate"),
        ("(crowns)", "Date", "Amount", "Paid", "Received"),
        ("1994 Series A", "2014", "$55", "6.09%", "bond rate"),
        ("Loans of the quay", "2008", "$67", "6.68%", "LIBOR"),
    ]
    gains = [
        ("Twelve months", "Members", "Guests"),
        ("(crowns)", "2003", "2002", "2003", "2002"),
        ("net of taxes", "$2", "$(9)", "$3", "$(4)"),
        ("net income", "(1)", "(4)", "1", "(1)"),
        ("for the period", "$3", "$(5)", "$2", "$(3)"),
    ]
    path = tmp_path / "gains.pdf"
    page = canvas(path)
    y = 700
    for row in debts + gains:
        head = row in debts[:2] + gains[:2]
        # The labels of the values go over three lines.
        for text in [] if head else ["Gains and losses of the", "loans for the ships and"]:
            page.setFont("Helvetica", 7.5)
            page.drawString(72, y, text)
            y -= 9.5
        page.setFont("Helvetica-Bold" if head else "Helvetica", 7.5)
        page.drawString(72, y, row[0])
        ends = [280 + shift, 345 + shift] if len(row) == 3 else [250, 285, 320, 355]
        for x, text in zip(ends, row[1:]):
            right(page, x, y, text, 7.5)
        y -= 9.5
    page.save()
    document = doctwill.load(path)
    table = document.tables[-1]
    years = [name.split(" / ")[-1] for name in table["headers"]]
    assert years == list(gains[1])
    found = [tuple(row) for row in rows(document.content)]
    assert [row for row in gains[2:] if row in found] == gains[2:]


def test_new_names_for_some_of_the_columns_begin_no_other_table(tmp_path):
    dues = [
        ("Dues of all boats", "$ 2,147.9", "22.0%", "$ (22.1)", "1.0%"),
        ("Other dues", "50.1", "3.3%", "4.0", "8.0%"),
        ("", "", "in Points", "", "in Points"),
        ("Share of the members", "25.3%", "(1.3)", "", "(2.8)"),
        ("Share of the town", "2.5%", "(0.1)", "", "0.1"),
    ]
    path = tmp_path / "dues.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 7.5)
    for i, row in enumerate(dues):
        for x, field in zip([78, 344, 439, 486, 531], row):
            if x == 78:
                page.drawString(x, 700 - 10.5 * i, field)
            else:
                right(page, x, 700 - 10.5 * i, field, 7.5)
    page.save()
    content = doctwill.load(path)
    assert [field for row in rows(content.content) for field in row if field] == [
        field for row in dues for field in row if field
    ]
    assert len(content.tables) == 1


def test_a_row_of_words_begins_no_other_table(tmp_path):
    runs = [
        ("", "Husum and the north", "Esbjerg", "Ystad"),
        ("Length in metres", "300", "310", "290"),
        ("Depth in metres", "20", "21", "20"),
        ("Owner of the quay", "The town of Husum", "The state", "The town"),
        ("Berths for boats", "41", "44", "41"),
        ("Berths for ships", "12", "13", "11"),
    ]
    path = tmp_path / "quays.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, row in enumerate(runs):
        for x, field in zip([72, 200, 320, 420], row):
            page.drawString(x, 700 - 15 * i, field)
    page.save()
    content = doctwill.load(path)
    assert [tuple(row) for row in rows(content.content)] == runs
    assert len(content.tables) == 1


def test_rows_of_words_at_its_end_stay_in_a_table_that_another_one_follows(tmp_path):
    catch = [
        ("Catch", "With ice", "Without ice"),
        ("Herring", "–", "yes"),
        ("Cod", "yes", "–"),
        ("Eel", "yes", "no"),
        ("Crab", "yes", "yes"),
        ("Perch", "no", "yes"),
    ]
    account = [("", "2021", "2020", "2019"), *((*row, row[-1]) for row in ACCOUNT)]
    path = tmp_path / "catch.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for i, row in enumerate(catch):
        for x, field in zip([72, 250, 370], row):
            page.drawString(x, 700 - 15 * i, field)
    for i, row in enumerate(account):
        fields(page, 600 - 15 * i, row, [330, 430, 520])
    page.save()
    content = doctwill.load(path)
    assert [tuple(row) for row in rows(content.content)] == [*catch, *account]
    assert len(content.tables) == 2


def test_names_over_groups_of_columns_stand_in_a_short_table(tmp_path):
    names = [(72, "Place"), (148, "Town"), (225, "Place on the map"), (320, "Height")]
    names += [(380, "Warmth in degrees"), (470, "Water in the air")]
    starts = [72, 148, 232, 278, 330, 375, 408, 437, 466, 499, 528]
    below = ["Lat", "Long", "m", "Mean", "Min", "Max", "Mean", "Min", "Max"]
    towns = [
        ["Old quay", "Husum", "5.07", "75.51", "3.67", "10.3", "9.1", "11.9", "77", "70", "83"],
        ["New quay", "Esbjerg", "11.24", "74.21", "18", "28.4", "26.9", "30.6", "80", "50", "92"],
        ["Ice house", "Ystad", "4.59", "75.35", "1.36", "11.3", "10.3", "12.2", "72", "60", "90"],
    ]
    path = tmp_path / "quays.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 9)
    for x, name in names:
        page.drawString(x, 700, name)
    for i, row in enumerate([["", "", *below], *towns]):
        for x, field in zip(starts, row):
            page.drawString(x, 687 - 13 * i, field)
    page.save()
    found = rows(doctwill.load(path).content)
    assert [name for name in found[0] if name] == [name for _, name in names]
    assert found[1:] == [["", "", *below], *towns]


def test_days_above_the_values_are_the_head(tmp_path):
    debts = [
        ("Money in the box", "330,00", "1.989,93"),
        ("Money in the bank", "233.794,94", "159.889,13"),
        ("Dues not yet paid", "15.600,69", "55.581,44"),
        ("Other debts of the harbour", "123.164,02", "72.127,55"),
    ]
    days = ("On the day of", "1. January 2020", "31. December 2020")
    path = tmp_path / "debts.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(130, 700, days[0])
    right(page, 383, 700, days[1])
    right(page, 540, 700, days[2])
    for i, row in enumerate(debts):
        fields(page, 682 - 15 * i, row, [383, 540])
    page.save()
    assert [tuple(row) for row in rows(doctwill.load(path).content)] == [days, *debts]


def test_a_running_head_that_hangs_low_is_no_row_of_the_table_below(tmp_path):
    path = tmp_path / "dues.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 700, "90")
    right(page, 520, 700, "Chapter 5. Harbours of the north")
    account = [("", "2020", "2019"), *ACCOUNT]
    for i, row in enumerate(account):
        fields(page, 664 - 15 * i, row, [430, 520])
    page.save()
    content = doctwill.load(path).content
    assert [tuple(row) for row in rows(content)] == account
    assert "90 Chapter 5. Harbours of the north" in content


@pytest.mark.parametrize("step", [20, 32])
def test_a_title_in_large_letters_is_no_row_of_the_table_below(tmp_path, step):
    days = [
        ("BOATS", "FIRST DAY", "LAST DAY"),
        ("Members", "03.05.2021.", "14.05.2021."),
        ("Guests of a year", "18.05.2021.", "19.05.2021. (36h)"),
        ("Guests of a day", "20.05.2021.", "21.05.2021. (36h)"),
        ("All others", "22.05.2021.", "29.05.2021. (8 days)"),
    ]
    path = tmp_path / "days.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 36)
    page.drawString(40, 429, "HARBOURS")
    page.drawString(340, 429, "02 - 4 - 4")
    page.setFont("Helvetica", 11)
    for i, row in enumerate(days):
        for x, field in zip([40, 224, 412], row):
            page.drawString(x, 360 - step * i, field)
    page.save()
    content = doctwill.load(path).content
    assert [tuple(row) for row in rows(content)] == days
    assert "# HARBOURS 02 - 4 - 4" in content


def test_names_in_large_letters_are_the_head_of_the_table_below(tmp_path):
    names = ("Fund", "Dues", "Ice", "Boats", "Nets")
    funds = [
        ("Up to 10 boats", "91%", "5%", "2%", "2%"),
        ("Up to 15 boats", "76%", "10%", "5%", "9%"),
        ("Up to 22 boats", "71%", "15%", "5%", "9%"),
        ("Up to 29 boats", "66%", "20%", "5%", "9%"),
    ]
    path = tmp_path / "funds.pdf"
    page = canvas(path)
    for i, (size, row) in enumerate([(18, names), *((9, row) for row in funds)]):
        page.setFont("Helvetica", size)
        for x, field in zip([72, 220, 310, 400, 490], row):
            page.drawString(x, 700 - 24 * i, field)
    page.save()
    assert [tuple(row) for row in rows(doctwill.load(path).content)] == [names, *funds]


def test_the_end_of_a_sentence_is_no_row_of_the_table_below(tmp_path):
    path = tmp_path / "note.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    page.drawString(72, 716, "(9)")
    said = "The dues that all harbours of the north had from their members in these two years"
    page.drawString(100, 716, said)
    page.drawString(72, 702, "were as follows:")
    account = [("", "2020", "2019"), *ACCOUNT]
    for i, row in enumerate(account):
        fields(page, 688 - 14 * i, row, [430, 520])
    page.save()
    content = doctwill.load(path).content
    assert [tuple(row) for row in rows(content)] == account
    assert f"{said} were as follows:" in content


def framed(page, top, caption, table):
    """A table within lines whose first row holds the caption."""
    xs, step = [72, 200, 320, 440], 18
    page.setLineWidth(0.5)
    page.setFont("Helvetica", 9)
    for i in range(len(table) + 2):
        page.line(xs[0], top - step * i, xs[-1], top - step * i)
    for i, x in enumerate(xs):
        page.line(x, top if i in (0, len(xs) - 1) else top - step, x, top - step * (len(table) + 1))
    page.drawString(xs[0] + 4, top - 13, caption)
    for i, row in enumerate(table, 1):
        for x, value in zip(xs, row):
            page.drawString(x + 4, top - step * i - 13, value)


def test_a_caption_within_the_lines_of_a_table_stands_above_it(tmp_path):
    path = tmp_path / "captions.pdf"
    page = canvas(path)
    goods = [["Harbour", "Goods", "Owner"], ["Aldby", "Wood", "Town"], ["Barrow", "Iron", "Crown"]]
    ships = [["Harbour", "Ships", "Crew"], ["Aldby", "Three", "Sixty"], ["Barrow", "Four", "Ninety"]]
    framed(page, 720, "Table 1: goods of the harbours", goods)
    framed(page, 600, "Table 2: ships of the harbours", ships)
    page.save()
    text = doctwill.load(path).content
    parts = [part for part in text.split("\n\n") if part.strip()]
    assert parts[0::2] == ["Table 1: goods of the harbours", "Table 2: ships of the harbours"]
    assert [rows(part) for part in parts[1::2]] == [goods, ships]
    # Each passage shows its own caption, not that of the table below.
    (document,) = doctwill.ingest(path)
    texts = [chunk["text"] for chunk in document.chunks]
    for caption, field, other in (("Table 1", "Wood", "Table 2"), ("Table 2", "Sixty", "Table 1")):
        found = [t for t in texts if field in t]
        assert found
        for t in found:
            lines_of = t.splitlines()
            at = next(i for i, line in enumerate(lines_of) if field in line)
            above = [line for line in lines_of[:at] if line.startswith("Table ")]
            assert above[-1].startswith(caption), (caption, other, t)


def test_the_years_painted_after_the_page_stand_above_their_columns(tmp_path):
    path = tmp_path / "years.pdf"
    page = canvas(path)
    # A producer can paint the rows of all tables first, and the names of their columns last.
    tops = [700, 480]
    for top in tops:
        values(page, top)
        for i, line in enumerate(PROSE):
            page.drawString(72, top - 100 - 14 * i, line)
    for i, top in enumerate(tops):
        right(page, 430, top + 15, str(2019 - i))
        right(page, 500, top + 15, str(2018 - i))
        page.drawString(418, top + 29, "Year ended")
    page.save()
    text = doctwill.load(path).content
    # The words over the two years are a merged cell, which only HTML can show.
    tables = [part for part in text.split("\n\n") if part.startswith("<table>")]
    assert len(tables) == 2
    for i, table in enumerate(tables):
        found = [re.findall(r"<t[hd][^>]*>(.*?)</t[hd]>", row) for row in table.split("<tr>")[1:]]
        assert found[0] == ["", "Year ended"]
        assert found[1] == ["", str(2019 - i), str(2018 - i)]
        assert [tuple(row) for row in found[2:]] == ACCOUNT


@pytest.mark.parametrize(("lines", "gap", "group"), [(2, 0, False), (1, 14, False), (2, 14, True)])
def test_the_amounts_of_a_table_are_no_table_of_their_own(tmp_path, lines, gap, group):
    path = tmp_path / "prices.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    names = [("", "Highest", "Lowest"), ("", "price", "price")][-lines:]
    weeks = [
        ("First week", "31.06", "18.40"),
        ("Second week", "23.46", "18.35"),
        ("Third week", "22.37", "15.92"),
        ("Fourth week", "17.61", "11.40"),
    ]
    summer, winter = (([(year, "", "")] if group else []) + weeks for year in ("2017", "2016"))
    winter = [(name, "—", "—") if name == "First week" else (name, *rest) for name, *rest in winter]
    y = 700
    for part in (names, summer, winter):
        for label, high, low in part:
            page.drawString(72, y, label)
            right(page, 400, y, high)
            right(page, 470, y, low)
            y -= 12
        y -= gap if part is summer else 0
    page.save()
    text = doctwill.load(path).content
    assert [tuple(row) for row in rows(text)] == [*names, *summer, *winter]
    assert text.count("---") == 3
