"""Many programs store what they count as texts. A row of such amounts in a worksheet names no columns, and no
table begins with it, also where it is in bold type."""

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
@pytest.mark.parametrize("bold", [(), (1,)])
def test_a_first_row_of_amounts_names_nothing(tmp_path, form, bold):
    counted = [[f"{n} costs of kind {n}", 900 + n, 800 + n, 700 + n] for n in range(9)]
    found, _ = tables(book(tmp_path / "a.xlsx", [*stored(form, 1), *counted], bold))
    assert found == {"A1:D10": None}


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


@pytest.mark.parametrize(
    "names",
    [
        ["Load", "0.25", "0.50", "0.75", "1.00"],
        ["Loan up to", "1,000", "5,000", "10,000", "50,000"],
        ["Depot", "2024", "2025", "2026", "2027"],
        ["Question", "1.1", "1.2", "2.1", "2.2"],
        ["Depot", "3", "1", "2", "12"],
    ],
)
def test_numbers_can_be_names(tmp_path, names):
    values = [[f"Depot {n}", 5 + n, 8.5 + n, 11 + n, 12.5 + n] for n in range(9)]
    found, chunks = tables(book(tmp_path / "a.xlsx", [names, *values], (1,)))
    assert found == {"A1:E10": [1]}
    assert " | ".join(names) in chunks[0]["text"]
