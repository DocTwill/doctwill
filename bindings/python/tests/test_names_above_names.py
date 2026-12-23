"""Plain words can stand above the names of the columns of a worksheet, which are in bold type. The passages of the table
begin with both lines, also where all of its values are words."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

ABOVE = [None, "Tax return", None, "Table 1", "Table 2", "Table 3"]
NAMES = ["Label", "Item", "Code", "By year", "By size", "By branch"]


def tables(path, rows, bold):
    """The rows with the names for each table of the passages, and the text of all of them. `bold` is the row in bold
    type, counted from 1."""
    with writer.Workbook(path) as workbook:
        sheet = workbook.add_worksheet("Site")
        heavy = workbook.add_format({"bold": True})
        for at, row in enumerate(rows, start=1):
            sheet.write_row(at - 1, 0, row, heavy if at == bold else None)
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    chunks = [chunk for chunk in doc.chunks if chunk["kind"] == "row"]
    cites = [cite for chunk in chunks for cite in chunk["evidence"] if cite.get("table")]
    return {cite["table"]: cite.get("header_rows") for cite in cites}, "\n".join(c["text"] for c in chunks)


def test_words_above_names_in_bold_type(tmp_path):
    rows = [["Residence", None, None, "A"], [None, "b", None, "A", None, "X"]]
    rows += [[f"Income {n}", "ab"[n % 2], "CDE"[n % 3], "A", "X", None] for n in range(9)]
    found, text = tables(tmp_path / "a.xlsx", [ABOVE, NAMES, *rows], 2)
    assert found == {"A1:F13": [1, 2]}
    assert "Label | Tax return Item | Code | Table 1 By year | Table 2 By size | Table 3 By branch" in text
    assert "Income 8 | a | E | A | X" in text


def test_names_in_two_languages(tmp_path):
    names = [[None, "Hoch", "Tief", "Schluss"], [None, "High", "Low", "Close"]]
    rows = [[None, "-", "-", "-"], ["All shares"], ["Total", "-", "-", "-"]]
    found, text = tables(tmp_path / "a.xlsx", [*names, *rows], 2)
    assert found == {"A1:D5": [1, 2]}
    assert "Hoch High | Tief Low | Schluss Close" in text


@pytest.mark.parametrize("first", ["All towns", None])
def test_a_first_row_of_data_in_bold_type_is_no_name(tmp_path, first):
    """Some of its words come again below."""
    rows = [[None, "poor", "good", "rich"], ["Kiel", "fair", "good", "poor"], [None, "poor", "poor", "good"]]
    rows = [[None, "Q1", "Q2", "Q3"], [first, "good", "poor", "rich"], *rows, ["Ulm", "fair", "fair", "fair"]]
    assert tables(tmp_path / "a.xlsx", rows, 2)[0] == {"A1:D6": None}


def test_names_in_bold_type_above_a_plain_row_stay_alone(tmp_path):
    rows = [[f"Income {n}", "ab"[n % 2], "CDE"[n % 3], "A", "X", None] for n in range(9)]
    assert tables(tmp_path / "a.xlsx", [ABOVE, NAMES, *rows], 1)[0] == {"A1:F11": [1]}
