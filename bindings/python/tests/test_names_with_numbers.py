"""The names of columns in a worksheet can hold numbers: a scale, or the weight of what a column says. Words can stand
above names in bold type. The passages of the table begin with all of them."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def tables(path, rows, bold=(), merged=()):
    """The rows with the names for each table of the passages, and the text of all of them. `bold` are rows counted from
    1, and `merged` ranges that begin in a cell and reach over the next ones."""
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Site")
        heavy = workbook.add_format({"bold": True})
        for at, row in enumerate(rows):
            sheet.write_row(at, 0, row, heavy if at + 1 in bold else None)
        for area, text in merged:
            sheet.merge_range(area, text)
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    chunks = [chunk for chunk in doc.chunks if chunk["kind"] == "row"]
    cites = [cite for chunk in chunks for cite in chunk["evidence"] if cite.get("table")]
    return {cite["table"]: cite.get("header_rows") for cite in cites}, chunks


def yields(count, columns, first="field"):
    return [[f"{first} {n}", *[n * 3.5 + k * k + 0.25 for k in range(columns)]] for n in range(count)]


def test_a_scale_above_the_other_names(tmp_path):
    rows = [
        ["Soil", 1, 2, 3, 1, 2, 3],
        ["Crop", "wheat", "wheat", "wheat", "maize", "maize", "maize"],
        ["Grid", *["kg/ha"] * 6],
        *[[4100 + row[1], *row[1:]] for row in yields(200, 6)],
    ]
    found, chunks = tables(tmp_path / "a.xlsx", rows)
    assert found == {"A1:G203": [1, 2, 3]}
    assert len(chunks) > 1
    names = [f"{k} {crop} kg/ha" for crop in ("wheat", "maize") for k in (1, 2, 3)]
    assert all(" | ".join(names) in unit["text"] for chunk in chunks for unit in chunk.units)


def test_a_weight_above_a_name(tmp_path):
    rows = [
        [None, None, None, 1],
        [None, None, None, 4, 0.05, 0.05, "Score", "Rank"],
        [None, "Cost", "Harm", None, "Cost", "Harm"],
        *[[f"cell {n}", 1500.5 + n, 2.5 * n, None, 0.25 * n, 1.75 * n, 0.5 * n, n] for n in range(1, 9)],
    ]
    found, _ = tables(tmp_path / "a.xlsx", rows)
    # The number above the names is none of them.
    assert found == {"D1": None, "A2:H11": [2, 3]}


def test_words_above_names_in_bold_type(tmp_path):
    rows = [
        [None, "Tax return", None, "Table 1", "Table 2", "Table 3"],
        ["Label", "Item", "Code", "By year", "By size", "By branch"],
        ["Residence", None, None, "A"],
        ["Kind of firm", None, None, "A", "X", "X"],
        *[[f"Income {n}", f"{n}", "CDE"[n % 3], "A", "X", None] for n in range(9)],
    ]
    found, (chunk,) = tables(tmp_path / "a.xlsx", rows, bold=[2])
    assert found == {"A1:F13": [1, 2]}
    assert "Income 8 | 8 | E | A | X" in chunk["text"]


@pytest.mark.parametrize(
    "rows",
    [
        # Remarks and marks in place of the values of a row
        [["Ulm", 5, 6, 9], ["Bonn", "n/a", "n/a", "n/a"]],
        [["Ulm", 5.5, 6.5, 9.5], ["Bonn", "closed", "not known"], ["Kiel", "n/a", 3.5, 4.5]],
        [[None, 5, 6, 7], [None, "yes", "no", "yes"], ["Bonn", "yes", 3.5, 4.5]],
        # A part of the table with a label of its own
        [["Ulm", 5, 6, 7], ["South", None, None, None]],
    ],
)
def test_words_below_values_are_no_names(tmp_path, rows):
    found, _ = tables(tmp_path / "a.xlsx", [*rows, *yields(9, 3, "town")])
    assert all(names is None for names in found.values()), found


def test_a_row_of_values_between_names_and_words_is_no_name(tmp_path):
    rows = [
        [None, 2023, 2024, 2025],
        ["Use in petajoules", 13491.5, 13523.25, 13129.75],
        [None, "Share", "Share", "Share"],
        *yields(9, 3, "fuel"),
    ]
    assert tables(tmp_path / "a.xlsx", rows)[0] == {"A1:D12": [1]}


def test_a_bold_first_row_of_data_is_no_name(tmp_path):
    """It stands below names in bold type, and has a fill that they lack. Its amounts are texts in two currencies."""
    rows = [
        [None, "Actual 2025", "Plan 2026", "Plan 2027"],
        *[[f"Income {n}", *[f"{n}.512,31/ {n + k}.536,84" for k in range(3)]] for n in range(1, 8)],
    ]
    with writer.Workbook(tmp_path / "a.xlsx") as workbook:
        sheet = workbook.add_worksheet()
        looks = [workbook.add_format({"bold": True, **more}) for more in ({}, {"bg_color": "#DDEBF7"})]
        for at, row in enumerate(rows):
            sheet.write_row(at, 0, row, looks[at == 1])
    (doc,) = doctwill.ingest(tmp_path / "a.xlsx")
    assert all("Actual 2025 1.512,31" not in chunk["text"] for chunk in doc.chunks)


def test_names_below_the_lines_of_a_form_leave_it_out(tmp_path):
    rows = [["Rate", 5.5], ["Fee", 7.25], ["Item", "Price", "Count", "Sum"], *yields(9, 3, "item")]
    assert tables(tmp_path / "a.xlsx", rows)[0] == {"A1:B2": None, "A3:D12": [3]}


def test_a_table_of_very_many_columns_is_read_in_time(tmp_path):
    """Each of its columns has a number above its name."""
    names = [[k % 40 for k in range(4000)], [f"name {k}" for k in range(4000)]]
    rows = [*names, *[[n * 1.5 + k * k % 7 + 0.25 for k in range(4000)] for n in range(6)]]
    found, _ = tables(tmp_path / "a.xlsx", rows)
    assert all(rows == [1, 2] for rows in found.values()), found


NUMBER = [("A1:C2", "Account"), ("D1:K1", "Number"), ("L1:O1", "Branch"), ("L2:O2", "Mill Lane")]


@pytest.mark.parametrize("gap", [0, 1])
@pytest.mark.parametrize("answers", [["3,735", "2 May"], ["Ada Kent", "2 May"], ["Ada Kent"]])
def test_the_digits_of_a_number_in_cells_of_their_own_name_nothing(tmp_path, answers, gap):
    """A form has a cell for each digit, and its rows further down are cut in other places."""
    digits = [5, 0, 2, "-", 7, 1, 9, 4]
    merged = list(NUMBER)
    for at, answer in enumerate(answers, 3 + gap):
        merged += [(f"A{at}:I{at}", f"Question {at}"), (f"J{at}:O{at}", answer)]
    path = tmp_path / "a.xlsx"
    _, chunks = tables(path, [[], [None] * 3 + digits], merged=merged)
    text = "\n".join(chunk["text"] for chunk in chunks)
    assert "Number 5" not in text and "5 | 0 | 2 | - | 7 | 1 | 9 | 4" in text, text
    assert not any("Number / 5" in table["headers"] for table in doctwill.load(path).tables)


@pytest.mark.parametrize("last", [[], [("A7:I7", "Mean of all"), ("J7:O7", "12.5")]])
def test_numbers_below_a_name_over_all_of_them_stay_names(tmp_path, last):
    """The same lines stand above a table, whose last row can be cut in another way."""
    rows = [[], [None] * 3 + [1, 2, 4, 8, 16, 32, 64, 128]]
    rows += [[f"mill {n}", None, None, *[n + k + 0.5 for k in range(12)]] for n in range(4)]
    merged = [
        ("A1:C2", "Mill"),
        ("D1:K1", "Loss at a distance of"),
        ("L1:O1", "Gain"),
        ("L2:O2", "in June"),
        *last,
    ]
    path = tmp_path / "a.xlsx"
    _, chunks = tables(path, rows, merged=merged)
    names = chunks[0]["text"].split("\n")[1]
    assert all(f"distance of {k}" in names or f" {k} |" in names for k in (2, 4, 16)), names
    (table, *_) = doctwill.load(path).tables
    assert "Loss at a distance of / 16" in table["headers"], table["headers"]
