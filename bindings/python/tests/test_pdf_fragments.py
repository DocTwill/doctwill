"""An interior row with a comparison sign can look like a fresh header."""

import doctwill
import pytest
from test_pdf_order import grid, page, t
from test_pdf_paint import rows

LABELS = ["Lieu", "Hiver", "Été", "Risque"]


def series(path, change=""):
    xs = [52, 212, 324, 439]
    y, data, ink = 97, [], b""

    def line(row, bold=False):
        nonlocal y, ink
        for j, word in enumerate(row):
            shift = 28 if change == "shift" and j == 2 and len(data) >= 3 else 0
            ink += t(xs[j] + shift, y, word, 10, b"F2" if bold else b"F1")
        data.append(row)
        y += 16

    line(["Base", "kg = 40", "kg = 25", "kg = 90"] if change == "amounts" else LABELS, True)
    line(["Port", "33", "26", "0.21"])
    line(["Digue", "53", "41", "0.14"])
    if change == "title":
        ink += t(52, y, "Deuxième bassin", 10, b"F2")
        y += 16
    if change == "gap":
        y += 44
    if change == "form":
        line(["Compte", "Frais", "Taxe", "Taux"], True)
    elif change == "years":
        line(["Compte", "2023", "2024", "2025"])
    elif change == "repeat":
        line(LABELS, True)
    else:
        line(["Canal", "15", "20", "<0.05"], change == "style")
    for i in range(6):
        line([f"Bassin {i}", str(31 + i), str(72 + i), f"0.{23 + i}"])
    # An independently boxed table elsewhere on the page stays separate.
    ink += grid(52, 450, [135, 145], [("Voie", "Zone"), ("Sud", "B")], 18)
    return page(path, ink), data


def test_same_pitched_numeric_rows_keep_one_header(tmp_path):
    path, data = series(tmp_path / "weather.pdf")
    doc = doctwill.load(path, include_table_cells=True)
    table, other = doc.tables
    assert table["headers"] == LABELS and other["headers"] == ["Voie", "Zone"]
    assert table["rows"] == len(data)
    assert [v["text"] for v in table["cells"]] == [s for row in data for s in row]
    assert doc.content.count("Risque") == doc.content.count("Canal") == 1
    assert len(rows(doc.content)) == len(data) + 2
    (result,) = doctwill.ingest(path, chunk_size=85)
    later = [u for packet in result.chunks for u in packet.units if "Bassin 5" in u["excerpt"]]
    assert later and all("Risque" in u["text"] for u in later)


@pytest.mark.parametrize("change", ["repeat", "form", "years", "gap"])
def test_names_of_its_own_or_a_gap_part_a_statement_from_the_one_above(tmp_path, change):
    path, _ = series(tmp_path / "separate.pdf", change)
    doc = doctwill.load(path)
    assert len(doc.tables) >= 3
    assert doc.content.count("Bassin 5") == 1


@pytest.mark.parametrize("change", ["title", "amounts", "shift", "style"])
def test_rows_without_names_of_their_own_stay_below_the_names_above(tmp_path, change):
    path, data = series(tmp_path / "one.pdf", change)
    doc = doctwill.load(path)
    table, _ = doc.tables
    assert [name for name in table["headers"] if name] == data[0]
    found = [[field for field in row if field] for row in rows(doc.content)]
    assert found[: len(found) - 2] == data[:3] + [["Deuxième bassin"]] * (change == "title") + data[3:]


def test_the_two_parts_fit_the_cell_limit_only_separately(tmp_path):
    path, _ = series(tmp_path / "limited.pdf")
    doc = doctwill.load(path, max_cells=32)
    assert [t["rows"] for t in doc.tables] == [3, 7, 2]
