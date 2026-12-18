"""A neighbouring table, unit or result is not evidence of a row name."""

import zipfile

import doctwill
import pytest
import xlsxwriter
from xlsxwriter.utility import xl_col_to_name


def read(path):
    (doc,) = doctwill.ingest(path)
    packets = [p for p in doc.chunks if p["kind"] == "formula"]
    return {e["cell"]: e["words"] for p in packets for e in p["program"]["formulas"]}, "\n".join(
        u["text"] for p in packets for u in p.units
    )


@pytest.mark.parametrize("merged", [False, True])
def test_a_group_is_not_a_row_key(tmp_path, merged):
    path = tmp_path / "pairs.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Parc")
        s.write_row("A1", ["Site", "Fleur", "Nombre", "Prix"], book.add_format({"bold": True}))
        for i, region in enumerate(["Nord", "Sud", "Est"]):
            if merged:
                s.merge_range(2 * i + 1, 0, 2 * i + 2, 0, region)
            else:
                s.write_column(2 * i + 1, 0, [region, region])
            for j, name in enumerate(["Iris", "Rose"]):
                r = 2 * i + j + 2
                s.write_row(r - 1, 1, [name, r])
                s.write_formula(r - 1, 3, f"=C{r}*{r}", None, r * r)
    words, _ = read(path)
    assert len(words) == 6
    assert "Sud · Rose" in words["D5"]
    assert "Est · Iris" in words["D6"]


def test_an_empty_check_column_is_named_by_the_records_it_checks(tmp_path):
    path = tmp_path / "control.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Tareas")
        s.write_row("A1", ["Tarea", "Días", "Estado"], book.add_format({"bold": True}))
        for r, name in enumerate(["Cortar", "Pintar", "Pegar"], 2):
            s.write_row(r - 1, 0, [name, r, "hecho" if r % 2 else "abierto"])
            s.write_formula(r - 1, 3, f'=IF(B{r}>20,"!","")', None, "")
    with zipfile.ZipFile(path) as f:
        parts = {p: f.read(p) for p in f.namelist()}
    with zipfile.ZipFile(path, "w") as f:
        for p, data in parts.items():
            f.writestr(p, data.replace(b'<c r="D', b'<c t="str" r="D'))
    words, search = read(path)
    for text in (words["D2"], search):
        assert "Cortar, Pintar, Pegar" in text and "abierto" not in text


@pytest.mark.parametrize("gap", [0, 1])
@pytest.mark.parametrize("expression", ["=B2+B3", "=$B$2+$B$3"])
def test_a_summary_has_no_borrowed_row_name(tmp_path, gap, expression):
    path = tmp_path / "summary.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Values")
        s.write_row(
            "A1", ["Metal", "Mass", "Units"] + [None] * gap + ["Combined"], book.add_format({"bold": True})
        )
        for r, metal in enumerate(["Gold", "Silver", "Copper"], 1):
            s.write_row(r, 0, [metal, r, "kg"])
        s.write_formula(1, 3 + gap, expression, None, 3)
    words, search = read(path)
    name, body = next(iter(words.values())).split(" = ")
    assert "Gold" not in name and "Combined" in name
    assert "Gold" in body and "Silver" in body
    assert "Mass + Mass" not in search


@pytest.mark.parametrize("gap", [0, 2])
def test_nearer_header_for_a_second_list_at_the_right(tmp_path, gap):
    path = tmp_path / "lists.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Lists")
        bold = book.add_format({"bold": True})
        s.write_row("A1", ["Month", "Cars", "Bikes", "Total"], bold)
        for i, m in enumerate(["Jan", "Feb", "Mar", "Apr", "May", "Jun"], 1):
            s.write_row(i, 0, [m, i, i + 1])
            s.write_formula(i, 3, f"=B{i + 1}+C{i + 1}", None, i * 2 + 1)
        n = 4 + gap
        s.write_row(0, n, ["Product", "Units", "Price"], bold)
        s.write_row(1, n, ["Pencil", 2, 4])
        s.write_row(2, n, ["Ink", 3, 9])
        s.write_row(4, n, ["City", "Stores", "Tax"], bold)
        s.write_row(5, n, ["Rome", 5, 120])
        s.write_row(6, n, ["Pisa", 2])
        s.write_formula(6, n + 2, f"={xl_col_to_name(n + 1)}7*24", None, 48)
    words, _ = read(path)
    said = words[xl_col_to_name(n + 2) + "7"]
    assert "Jun" not in said and "Price" not in said and "Units" not in said
    assert "Pisa" in said and "Stores" in said


@pytest.mark.parametrize("gap", [1, 3])
def test_a_column_heading_stops_at_a_local_gap(tmp_path, gap):
    path = tmp_path / "stack.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Values")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["Meal", "Amount", "Net"], b)
        for i in range(1, 5):
            s.write_row(i, 0, [f"Dish {i}", i * 2, i * 3])
        s.write_row("G1", ["Day", "Number"], b)
        for i in range(1, 17):
            s.write_row(i, 6, [f"Day {i}", i])
        for i, name in enumerate(["Km", "Hours", "Fuel"], 6 + gap):
            s.write_row(i - 1, 0, [name, i])
            s.write_formula(i - 1, 2, f"=B{i}*{i}", None, i * i)
        s.write_formula("K2", f"=B{6 + gap}+C{7 + gap}", None, 76)
    words, _ = read(path)
    for said in words.values():
        assert "Amount" not in said and "Net" not in said
    assert "Km" in words["K2"] and "Hours" in words["K2"]


def test_a_copied_calculation_has_no_single_label_across_unlike_tables(tmp_path):
    path = tmp_path / "stacked.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Inputs")
        b = book.add_format({"bold": True})
        for start, title in [(0, "Length"), (4, "Fee"), (8, "Length")]:
            s.write_row(start, 0, ["Model", title], b)
            s.write_row(start + 1, 0, ["Upper", 2])
            s.write_row(start + 2, 0, ["Lower", 3])
        for r in range(2, 12):
            s.write_formula(r - 1, 3, f"=N(B{r})+1", None, 1)
    words, _ = read(path)
    assert "Length (column B)" not in words["D2"]


def test_a_hidden_key_blocks_the_key_of_another_list(tmp_path):
    path = tmp_path / "neighbours.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Costs")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["City", "Units", "Customer", "Price", "Tax"], b)
        for r, city in enumerate(["Geneva", "Davos", "Basel"], 2):
            s.write_row(r - 1, 0, [city, r, f"Account {r}", r + 3])
            s.write_formula(r - 1, 4, f"=D{r}*{r}", None, r * (r + 3))
        s.set_column("C:C", None, None, {"hidden": True})
        s.data_validation("D2:D4", {"validate": "integer", "criteria": ">", "value": 0})
    (doc,) = doctwill.ingest(path)
    assert any("Price" in p["text"] for p in doc.chunks if p["kind"] == "rule")
    words, search = read(path)
    for city in ("Geneva", "Davos", "Basel"):
        assert city not in search
        assert all(city not in said for said in words.values())


@pytest.mark.parametrize("subtotal", [False, True])
def test_a_closed_list_no_longer_supplies_labels(tmp_path, subtotal):
    path = tmp_path / "headings.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Survey")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["Species", "Population", "Area"], b)
        for r, name in enumerate(["Deer", "Fox", "Bear"], 2):
            s.write_row(r - 1, 0, [name, r, 3])
        if subtotal:
            s.write("A5", "All")
            s.write_formula("B5", "=SUM(B2:B4)", None, 9)
        else:
            s.write("A5", "Costs", b)
        s.write_row("A6", ["Fuel", 10])
        s.write_formula("C6", "=B6*8", None, 80)
        s.write_row("A7", ["Food", 30, 90])
    words, _ = read(path)
    assert "Population" not in words["C6"] and "Area" not in words["C6"]


def test_repeated_units_above_subtotals_apply_to_the_same_columns(tmp_path):
    path = tmp_path / "volume.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Volume")
        bold = book.add_format({"bold": True})
        s.write_row("A1", ["Lot", "Litres", "Litres", "Litres"], bold)
        s.write_row("A2", ["Pail", 12, 11, 10])
        s.write_row("A3", ["Can", 3, 5, 6])
        s.write("A4", "Subtotal")
        s.write_formula("B4", "=SUM(B2:B3)", None, 15)
        s.write_row("A5", ["Glass", 1, 2, 3])
        s.write("A6", "Balance")
        s.write_formula("B6", "=B4-B5", None, 14)
    words, _ = read(path)
    assert "Litres" in words["B6"]
