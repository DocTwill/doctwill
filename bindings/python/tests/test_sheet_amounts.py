"""Many programs store what they count as texts. A row of such amounts in a worksheet names no columns, and no
table begins with it, also where it is in bold type. Names can look the same, but no such amounts stand beside them."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

NAMES = ["Programme", "Actual 2025", "Plan 2026", "Plan 2027"]
FORMS = ["{},00", "{}.250,00", "{},500.00", "{} 750,50", "{}.25%", "€ {},900"]


def book(path, rows, bold):
    """A workbook with these rows. `bold` are those in bold type, counted from 1."""
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Budget")
        heavy = workbook.add_format({"bold": True})
        for at, row in enumerate(rows):
            sheet.write_row(at, 0, row, heavy if at + 1 in bold else None)
    return path


def tables(path):
    """The rows with the names for each table of the passages, and the passages."""
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    chunks = [chunk for chunk in doc.chunks if chunk["kind"] == "row"]
    cites = [cite for chunk in chunks for cite in chunk["evidence"] if cite.get("table")]
    return {cite["table"]: cite.get("header_rows") for cite in cites}, chunks


def stored(form, count, first=11):
    """Rows of amounts that are texts. In every fourth one the first amount is a number."""
    rows = []
    for n in range(count):
        texts = [form.format(1 + (first + 7 * n * k) % 90) for k in range(1, 4)]
        rows.append([f"{first + n} income of kind {n}", *texts])
        if n % 4 == 3:
            rows[-1][1] = 2500 + n
    return rows


@pytest.mark.parametrize("form", FORMS)
def test_bold_amounts_begin_no_table(tmp_path, form):
    counted = [[f"{n} costs of kind {n}", 900 + n, 800 + n, 700 + n] for n in range(300)]
    rows = [NAMES, *stored(form, 20), *counted]
    found, chunks = tables(book(tmp_path / "a.xlsx", rows, range(1, 22)))
    assert found == {"A1:D321": [1]}
    assert len(chunks) > 1
    for chunk in chunks:
        assert chunk["text"].splitlines()[1] == " | ".join(NAMES)
        assert all(" | ".join(NAMES) in unit["text"] for unit in chunk.units)


@pytest.mark.parametrize("form", FORMS)
@pytest.mark.parametrize("bold", [(), (1,), (1, 2)])
def test_first_rows_of_amounts_name_nothing(tmp_path, form, bold):
    counted = [[f"{n} costs of kind {n}", 900 + n, 800 + n, 700 + n] for n in range(9)]
    found, _ = tables(book(tmp_path / "a.xlsx", [*stored(form, 2), *counted], bold))
    assert found == {"A1:D11": None}


def test_a_total_that_is_a_text_begins_no_table(tmp_path):
    rows = [
        ["Item", "Price"],
        ["Rope", 12.5],
        ["Oars", 80.5],
        ["Total", "93,00"],
        ["Sail", 410],
        ["Mast", 620],
    ]
    found, _ = tables(book(tmp_path / "a.xlsx", rows, (1, 4)))
    assert found == {"A1:B6": [1]}


def test_amounts_above_real_numbers_begin_no_table_in_the_middle_of_one(tmp_path):
    """Their row is in bold type, and a label opens a part of the table above it."""
    real = [[f"{n} costs of kind {n}", 900 + n, 800 + n, 700 + n] for n in range(9)]
    rows = [NAMES, *real, ["By source"], ["11 Taxes", "15.531,69", "64.600,00", "43.600,00"], *real]
    found, _ = tables(book(tmp_path / "a.xlsx", rows, (1, 12)))
    assert found == {"A1:D21": [1]}


def test_amounts_below_other_numbers_are_no_second_line_of_names(tmp_path):
    """Zeros alone say too little about the first row, but the second one stands below them."""
    real = [[f"{n} costs of kind {n}", 900 + n, 800 + n, 700 + n, 600 + n] for n in range(9)]
    rows = [["53 Aid", "0,00", "0", "0", "0"], ["55 Work", "0,00", "7.020,30", "0,00", "0,00"], *real]
    for bold in [(), (1, 2)]:
        found, _ = tables(book(tmp_path / "a.xlsx", rows, bold))
        assert [2 in (names or []) for names in found.values()] == [False]


WORDS = [[f"Tool {n}", "yes", "no", "partly"] for n in range(9)]
NUMBERS = [[f"Depot {n}", 5 + n, 8.5 + n, 11 + n] for n in range(9)]


@pytest.mark.parametrize(
    "names",
    [
        ["Load", "0.25", "0.50", "0.75"],
        ["Years", "25,000", "10,000", "5,000"],
        ["Feature", "3.12", "3.11", "3.10"],
        ["Yard", "16.01", "23.01", "06.02"],
        ["Rate", "12.50%", "10.25%", "8.75%"],
        ["Room", "22.00", "23.30", "01.00"],
        ["Depot", "2024", "2025", "2026"],
        ["Question", "1.1", "2.2", "2.1"],
        ["Depot", "3", "1", "12"],
    ],
)
@pytest.mark.parametrize("values", [NUMBERS, WORDS])
def test_numbers_can_be_names(tmp_path, names, values):
    found, chunks = tables(book(tmp_path / "a.xlsx", [names, *values], (1,)))
    assert found == {"A1:D10": [1]}
    assert " | ".join(names) in chunks[0]["text"]
    # Without bold type the kind of the cells below tells them.
    if values is NUMBERS:
        assert tables(book(tmp_path / "b.xlsx", [names, *values], ()))[0] == {"A1:D10": [1]}


def test_two_columns_of_amounts_can_have_such_names(tmp_path):
    values = [[f"Loan {n}", 12.5 + n, 21.25 + n] for n in range(9)]
    for names in (["Years", "5,000", "10,000"], ["Alloy", "100.00", "50.00"]):
        found, _ = tables(book(tmp_path / "a.xlsx", [names, *values], (1,)))
        assert found == {"A1:C10": [1]}


@pytest.mark.parametrize("above", [[2024, 2024, 2025], ["2024", "2024", "2025"], ["North", "North", "South"]])
@pytest.mark.parametrize("values", [NUMBERS, WORDS])
def test_such_names_can_stand_below_others(tmp_path, above, values):
    names = ["Depot", "1.50", "2.50", "1.50"]
    found, _ = tables(book(tmp_path / "a.xlsx", [[None, *above], names, *values], (1, 2)))
    assert found == {"A1:D11": [1, 2]}


@pytest.mark.parametrize("years", [["2023", "2024", "2023", "2024"], ["2020", "2025", "2020", "2025"]])
def test_years_below_groups_are_names_where_all_is_stored_as_texts(tmp_path, years):
    groups = [None, "Income", "Income", "Costs", "Costs"]
    values = [[f"Yard {n}", *[f"{n + 2}.{k}57,79" for k in range(4)]] for n in range(9)]
    found, _ = tables(book(tmp_path / "a.xlsx", [groups, ["Yard", *years], *values], (1, 2)))
    assert found == {"A1:E11": [1, 2]}
