"""What a hit on a workbook hands over: the names that its rows need, and the rows."""

import doctwill
import pytest
from doctwill._native import count_tokens

writer = pytest.importorskip("xlsxwriter")


def packets(tmp_path, build):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    (doc,) = doctwill.ingest(f)
    return doc.chunks


def given(packet, unit):
    """The names above a stretch and the stretch, which is a piece of the passage."""
    names, stretch = unit["excerpt"][: unit["lead"]], unit["excerpt"][unit["lead"] :]
    start, end = unit["excerpt_span"]
    first, last = unit["span"]
    assert start <= first <= last <= end
    assert stretch == packet["text"][start:end]
    assert count_tokens(names) <= 192 + 1
    return names.split("\n")[:-1], packet["text"][first:last]


def test_rows_come_with_their_sheet_their_title_and_the_names_of_their_columns(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Lager Süd")
        sheet.write("A1", "Bestand am Jahresende", bold)
        sheet.write_row("A3", ["Artikel", "Ort", "Menge"], bold)
        for row in range(200):
            sheet.write_row(row + 3, 0, [f"Schraube Nummer {row}", f"Regal {row % 7}", row * 3])

    (packet,) = packets(tmp_path, build)
    units = packet.units
    assert len(units) > 2
    # The first one shows its names itself.
    assert given(packet, units[0])[0] == []
    for unit in units[1:]:
        names, stretch = given(packet, unit)
        assert names == ["Lager Süd › Bestand am Jahresende", "Artikel | Ort | Menge"]
        assert stretch.startswith("Schraube Nummer ")


def test_names_beside_their_values_are_not_repeated_above_them(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Verträge")
        sheet.write("A1", "Alle Verträge", bold)
        sheet.write_row("A3", ["Amt", *(f"Merkmal {i}" for i in range(29))], bold)
        for row in range(40):
            sheet.write_row(row + 3, 0, [f"Amt {row}", *range(row, row + 29)])

    told = [given(p, unit) for p in packets(tmp_path, build) for unit in p.units]
    later = [(names, stretch) for names, stretch in told if stretch.startswith("Amt: ")]
    assert len(later) > 5
    for names, stretch in later:
        assert names == ["Verträge › Alle Verträge"] and " | Merkmal 28: " in stretch


def test_a_row_in_pieces_keeps_its_label(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Daten")
        sheet.write_row("A1", ["Werk", *(f"Messwert der Stelle {i}" for i in range(120))], bold)
        for row, name in enumerate(("Kiel", "Bremen")):
            sheet.write_row(row + 1, 0, [name, *(f"Wert {row} {i}" for i in range(120))])

    cut = 0
    for packet in packets(tmp_path, build):
        for unit in packet.units:
            names, stretch = given(packet, unit)
            for town in ("Kiel", "Bremen"):
                own = {"Kiel": "Wert 0", "Bremen": "Wert 1"}[town]
                if own in stretch and f"Werk: {town}" not in stretch:
                    cut += 1
                    assert names[0] == "Daten" and names[1].split(" | ")[0] == town
    assert cut > 2


def test_a_piece_of_a_row_without_names_beside_its_values_has_them_above(tmp_path):
    words = " ".join(["und dann kommt noch ein Satz, der nichts Neues sagt."] * 60)

    def build(book, bold):
        sheet = book.add_worksheet("Berichte")
        sheet.write_row("A1", ["Fall", "Hergang", "Folgen"], bold)
        for row in range(3):
            sheet.write_row(row + 1, 0, [f"Nr. {row}", f"Zuerst {words}", f"Danach {words}"])

    seen = set()
    for packet in packets(tmp_path, build):
        for unit in packet.units:
            names, stretch = given(packet, unit)
            if names and "Nr." not in stretch:
                assert names[0] == "Berichte" and names[1].startswith("Nr. ")
                seen.add(names[-1])
    assert {"Hergang", "Folgen"} <= seen


def test_a_second_table_of_a_passage_says_its_sheet(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Standorte")
        for at, what in ((0, "Läden"), (60, "Lager")):
            sheet.write(at, 0, f"Alle {what}", bold)
            sheet.write_row(at + 1, 0, ["Name", "Straße und Ort", "Fläche"], bold)
            for row in range(40):
                sheet.write_row(
                    at + 2 + row, 0, [f"{what} {row}", f"Lange Straße {row}, Oldenburg", row + 50]
                )

    (packet,) = packets(tmp_path, build)
    told = [given(packet, unit) for unit in packet.units]
    tops = [names for names, stretch in told if "› Alle Lager\n" in stretch]
    assert tops == [["Standorte"]]
    later = [names for names, stretch in told if stretch.startswith("Lager ")]
    assert later and all(
        names == ["Standorte › Alle Lager", "Name | Straße und Ort | Fläche"] for names in later
    )


def test_names_that_take_too_much_leave_the_nearest(tmp_path):
    title = "Bestand der Lager im Norden und im Süden"
    # So many names that they have no room even where each one is short
    long = [f"{i}. Spalte mit einem sehr langen Namen" for i in range(70)]

    def build(book, bold):
        sheet = book.add_worksheet("Blatt")
        sheet.write("A1", title, bold)
        sheet.write_row("A3", long, bold)
        for row in range(80):
            sheet.write_row(row + 3, 0, [f"Zeile {row} {i}" for i in range(70)])

    found = [given(p, u)[0] for p in packets(tmp_path, build) for u in p.units]
    later = [names for names in found if names]
    # The rest of a row that takes more than one unit also has the start of the row
    assert later and all(names[0] == f"Blatt › {title}" for names in later)
    assert not any("Spalte" in name for names in later for name in names)
