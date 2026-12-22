"""Formulas of a workbook say in words what is calculated from what, and nothing of what it hides."""

import json

import doctwill
import pytest
from doctwill._native import count_tokens

writer = pytest.importorskip("xlsxwriter")


def read(tmp_path, build, size=4096):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    (doc,) = doctwill.ingest(f, chunk_size=size)
    return doc


def passages(doc):
    return [p for p in doc.chunks if p["kind"] == "formula"]


def entries(doc):
    """The formulas of all passages by sheet and first cell."""
    found = {}
    for packet in passages(doc):
        program = packet["program"]
        assert program["mode"] == "static" and program["executed"] is False
        for entry, evidence in zip(program["formulas"], packet["evidence"], strict=True):
            assert (entry["sheet"], entry["cell"]) == (evidence["sheet"], evidence["cell"])
            assert entry["words"] in packet["text"].splitlines()
            found[entry["sheet"], entry["cell"]] = entry
    return found


def order(book, bold):
    """A German order: quantity, price and discount give a total."""
    sheet = book.add_worksheet("Bestellung")
    money = book.add_format({"num_format": "#,##0.00"})
    sheet.write("A1", "Bestellung Werk Nord", bold)
    sheet.write_row("A3", ["Artikel", "Menge", "Einzelpreis", "Rabatt", "Gesamt"], bold)
    for i, name in enumerate(["Schraube", "Mutter", "Scheibe", "Dübel", "Haken", "Öse"]):
        row = i + 4
        sheet.write_row(row - 1, 0, [name, i + 2, 1.5, 0.1])
        # One article has no discount, so that its formula is another one.
        formula = f"=B{row}*C{row}" if name == "Dübel" else f"=B{row}*C{row}*(1-D{row})"
        sheet.write_formula(row - 1, 4, formula, money, 100 + i)
    sheet.write("A10", "Summe", bold)
    sheet.write_formula("E10", "=SUM(E4:E9)", money, 615)


def test_equal_formulas_share_one_sentence_that_holds_for_each_of_them(tmp_path):
    doc = read(tmp_path, order)
    assert doc.status == "ok"
    (packet,) = passages(doc)
    assert packet["category"] == "program"
    assert packet["context"] == ["Bestellung", "Bestellung Werk Nord"]
    total = (
        "E10: =SUM(E4:E9) → 615.00, from E4 = 100.00, E5 = 101.00, E6 = 102.00, E7 = 103.00,"
        " E8 = 104.00, E9 = 105.00"
    )
    product = "Menge (column B) × Einzelpreis (column C) × (1 − Rabatt (column D))"
    assert packet["text"].splitlines() == [
        "Bestellung › Bestellung Werk Nord › Formulas",
        f"Gesamt (E4:E6: Schraube, Mutter, Scheibe) = {product}",
        "E4: =B4*C4*(1-D4) → 100.00, from B4 = 2, C4 = 1.5, D4 = 0.1",
        "E6: =B6*C6*(1-D6) → 102.00",
        "Dübel · Gesamt (E7) = Menge (B7) × Einzelpreis (C7)",
        "E7: =B7*C7 → 103.00, from B7 = 5, C7 = 1.5",
        f"Gesamt (E8:E9: Haken, Öse) = {product}",
        "E8: =B8*C8*(1-D8) → 104.00, from B8 = 6, C8 = 1.5, D8 = 0.1",
        "E9: =B9*C9*(1-D9) → 105.00",
        "Summe · Gesamt (E10) = sum of Gesamt (E4:E9: Schraube, Mutter, Scheibe, Dübel, Haken, Öse)",
        total,
    ]
    # Every cell with a formula is cited, alone or within a range.
    cited = [e.get("range", e["cell"]) for e in packet["evidence"]]
    assert cited == ["E4:E6", "E7", "E8:E9", "E10"]
    entry = entries(doc)["Bestellung", "E4"]
    assert entry["expression"] == "=B4*C4*(1-D4)" and entry["cached"] == "100" and entry["shown"] == "100.00"
    assert [(i["reference"], i["name"], i["value"]) for i in entry["inputs"]] == [
        ("B4", "Menge", "2"),
        ("C4", "Einzelpreis", "1.5"),
        ("D4", "Rabatt", "0.1"),
    ]


def test_a_search_gets_the_words_without_the_addresses(tmp_path):
    doc = read(tmp_path, order)
    (packet,) = passages(doc)
    (record,) = [text for text, chunk in doc.records() if chunk["id"] == packet["id"]]
    for text in (record, "\n".join(unit["text"] for unit in packet.units) + "\n"):
        assert "Dübel · Gesamt = Menge × Einzelpreis\n" in text
        assert "Summe · Gesamt = sum of Gesamt (Schraube, Mutter, Scheibe, Dübel, Haken, Öse)" in text
        assert not [c for c in ("E4", "B7", "column", "SUM") if c in text]


def test_formulas_without_a_certain_name_say_what_they_stand_next_to(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Sum")
        sheet.write_column("A1", [1, 2, 3])
        # An empty column parts a figure from its caption, and a hidden one parts them for good.
        sheet.write("C2", "All steps")
        sheet.write_formula("E2", "=SUM(A1:A3)", None, 6)
        sheet.write("G2", "Secret steps")
        sheet.set_column("G:G", None, None, {"hidden": True})
        sheet.write_formula("H2", "=E2*2", None, 12)
        # A card has its caption on top. What a form holds for a label is no caption.
        sheet.write("J5", "Longest way")
        sheet.write_formula("J7", "=MAX(A1:A3)", None, 3)
        sheet.write("L5", "Runner", bold)
        sheet.write("M5", "R-14")
        sheet.write_formula("M7", "=J7/2", None, 1.5)

    doc = read(tmp_path, build)
    found = {cell: entry["words"] for cell, entry in entries(doc).items()}
    assert found == {
        ("Sum", "E2"): "E2 (right of “All steps”) = sum of A1:A3",
        ("Sum", "H2"): "H2 = E2 (right of “All steps”) × 2",
        ("Sum", "J7"): "J7 (below “Longest way”) = largest of A1:A3",
        ("Sum", "M7"): "M7 = J7 (below “Longest way”) ÷ 2",
    }
    texts = [text for text, _ in doc.records()] + [unit["text"] for p in passages(doc) for unit in p.units]
    assert any("“Longest way” = largest of A1:A3" in text for text in texts)
    assert "Secret" not in str([*texts, *map(dict, doc.chunks)])


def test_a_search_names_the_rows_once_and_says_joined_names_in_words(tmp_path):
    names = ["Part_ID", "Monthly_Usage", "LeadTimeDays", "Safety_Stock", "ReorderPoint"]
    parts = "(P-1, P-2, P-3)"

    def build(book, bold):
        sheet = book.add_worksheet("Stock")
        sheet.write_row("A1", [*names, *(f"Limit_{n}" for n in range(40))], bold)
        for row, part in enumerate(["P-1", "P-2", "P-3"], 2):
            sheet.write_row(row - 1, 0, [part, 60, 7])
            sheet.write_formula(row - 1, 3, f"=B{row}*0.5", None, 30)
            sheet.write_formula(row - 1, 4, f"=B{row}/30*C{row}+D{row}", None, 44)
            for n in range(40):
                sheet.write_formula(row - 1, 5 + n, f"=E{row}*{n + 2}", None, 44 * (n + 2))

    doc = read(tmp_path, build)
    packet = passages(doc)[0]
    record = next(text for text, chunk in doc.records() if chunk["id"] == packet["id"])
    for text in (record, packet.units[0]["text"]):
        lines = text.splitlines()
        assert lines[:4] == [
            "Stock › Formulas",
            f"Safety_Stock {parts} = Monthly_Usage × 0.5",
            "ReorderPoint = Monthly_Usage ÷ 30 × LeadTimeDays + Safety_Stock",
            "Limit_0 = ReorderPoint × 2",
        ]
        assert lines[-1].startswith(
            "safety stock, monthly usage, reorder point, lead time days, limit 0, limit 1"
        )
    # Every unit stands alone, and a reader sees the rows of each formula.
    units = [unit["text"] for unit in packet.units]
    assert len(units) > 1 and all(text.count(parts) == 1 for text in units)
    assert "ReorderPoint (E2:E4: P-1, P-2, P-3) = Monthly_Usage (column B) ÷ 30" in packet["text"]


def test_formulas_that_go_to_the_right_are_told_by_rows(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Plan")
        sheet.write_row("A2", ["Poste", "Jan", "Fév", "Mar", "Avr"], bold)
        for row, (name, first) in enumerate([("Recettes", 100), ("Dépenses", 60), ("Impôts", 10)], 2):
            sheet.write_row(row, 0, [name, *range(first, first + 4)])
        for row, name in enumerate(["Résultat", "Cumul", "Variation"], 5):
            sheet.write(row, 0, name)
        for column, letter in enumerate("BCDE", 1):
            sheet.write_formula(5, column, f"={letter}3-SUM({letter}4:{letter}5)", None, 30)
            sheet.write_formula(6, column, f"=SUM($B6:{letter}6)", None, 30 * column)
            if letter != "B":
                before = chr(ord(letter) - 1)
                sheet.write_formula(7, column, f"={letter}6/{before}6-1", None, 0)

    found = {cell: entry["words"] for (_, cell), entry in entries(read(tmp_path, build)).items()}
    assert found == {
        "B6": "Résultat (B6:E6: Jan, Fév, Mar, Avr) = Recettes (row 3)"
        " − sum of rows 4:5 in the same column (Dépenses, Impôts)",
        "B7": "Cumul (B7:E7: Jan, Fév, Mar, Avr) = sum of Résultat (row 6, from column B to this column)",
        "C8": "Variation (C8:E8: Fév, Mar, Avr) = Résultat (row 6)"
        " ÷ Résultat (row 6, 1 column to the left) − 1",
    }


def test_a_row_has_the_name_that_tells_it_from_the_others(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("銷售")
        sheet.write_row("A1", ["地區", "產品", "數量", "單價", "金額"], bold)
        rows = [(area, product) for area in ("北部", "南部") for product in ("茶葉", "咖啡", "果汁")]
        for row, (area, product) in enumerate(rows, 2):
            sheet.write_row(row - 1, 0, [area, product, 10 * row, 5])
            # All rows have a formula of their own.
            sheet.write_formula(row - 1, 4, f"=C{row}*D{row}+{row}", None, 50 * row)
        years = book.add_worksheet("Série")
        years.write_row("A1", ["Année", "Naissances", "Décès", "Solde"], bold)
        for row in range(2, 32):
            years.write_row(row - 1, 0, [1988 + row, 500 + row, 300])
            years.write_formula(row - 1, 3, f"=B{row}-C{row}", None, 200 + row)

    found = entries(read(tmp_path, build))
    # The area alone stands for three rows.
    assert found["銷售", "E3"]["words"] == "北部 · 咖啡 · 金額 (E3) = 數量 (C3) × 單價 (D3) + 3"
    assert found["銷售", "E6"]["words"] == "南部 · 咖啡 · 金額 (E6) = 數量 (C6) × 單價 (D6) + 6"
    assert found["Série", "D2"]["words"] == (
        "Solde (D2:D31: 1990 to 2019) = Naissances (column B) − Décès (column C)"
    )


def sites(book, bold):
    """Two sheets that show, one that does not, and a column that does not."""
    data, report = book.add_worksheet("Data"), book.add_worksheet("Summary of sites")
    rates = book.add_worksheet("Rates")
    rates.write_row("A1", ["X-HIDDEN rate", 77.125])
    rates.hide()
    data.write_row("A1", ["Site", "Visits", "Staff", "X-HIDDEN bonus"], bold)
    report.write_row("A1", ["Site", "Visits per person", "Weighted", "With bonus"], bold)
    data.set_column("D:D", None, None, {"hidden": True})
    for row, name in enumerate(["Ash", "Birch", "Cedar"], 2):
        data.write_row(row - 1, 0, [name, 100 + row, 5, 66.25])
        report.write(row - 1, 0, name)
        report.write_formula(row - 1, 1, f"=Data!B{row}/Data!C{row}", None, 20)
        report.write_formula(row - 1, 2, f"=B{row}*Rates!$B$1", None, 35)
        report.write_formula(row - 1, 3, f"=B{row}+Data!D{row}", None, 40)
    data.write("A6", "All")
    data.write_formula("B6", "=SUM(B2:B4)", None, 309)
    report.write("A7", "Share of the first")
    report.write_formula("B7", "=Data!B2/Data!B6", None, 0.33)


def test_inputs_of_other_sheets_are_followed_and_hidden_ones_are_not(tmp_path):
    doc = read(tmp_path, sites)
    found = {cell: entry["words"] for (_, cell), entry in entries(doc).items()}
    places = "B2:B4: Ash, Birch, Cedar"
    assert found["B2"] == (
        f"Visits per person ({places}) = Visits (column B of Data in the same row)"
        " ÷ Staff (column C of Data in the same row)"
    )
    # The formula names the address. Neither the label nor the value is anywhere.
    assert (
        found["C2"] == f"Weighted ({places.replace('B', 'C', 2)}) = Visits per person (column B)"
        " × Rates!B1 (hidden)"
    )
    assert found["D2"].endswith("= Visits per person (column B) + column D of Data in the same row (hidden)")
    (total,) = [p for p in passages(doc) if p["context"][0] != "Data" and "B7" in p["text"]]
    assert (
        "Share of the first (B7) = Ash · Visits (Data!B2) ÷ All · Visits (Data!B6)\n"
        "B7: =Data!B2/Data!B6 → 0.33, from Data!B2 = 102, Data!B6 = 309\n"
        "All · Visits (Data!B6) = sum of Visits (Data!B2:B4: Ash, Birch, Cedar)"
    ) in total["text"]
    told = json.dumps([dict(p) for p in doc.chunks], ensure_ascii=False)
    for secret in ("X-HIDDEN", "77.125", "66.25"):
        assert secret not in told
    hidden = entries(doc)["Summary of sites", "C2"]["inputs"][1]
    assert hidden == {"relation": "depends_on", "reference": "Rates!$B$1", "hidden": True}


def test_names_files_and_moving_targets(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Kredit")
        for row, (label, value) in enumerate([("Betrag:", 10000), ("Zinssatz:", 0.04), ("Jahre:", 5)], 2):
            sheet.write(f"B{row}", label)
            sheet.write(f"C{row}", value)
        book.define_name("Laufzeit", "=Kredit!$C$4")
        formulas = [
            ("Rate:", "=-PMT(C3/12,Laufzeit*12,C2)", 184.17),
            ("Kurs:", "='[Kurse 2024.xlsx]Tabelle'!$B$7*2", 14),
            ("Wahl:", '=INDIRECT("C"&2)', 10000),
        ]
        for row, (label, formula, value) in enumerate(formulas, 6):
            sheet.write(f"B{row}", label)
            sheet.write_formula(f"C{row}", formula, None, value)

    doc = read(tmp_path, build)
    found = {cell: entry for (_, cell), entry in entries(doc).items()}
    assert found["C6"]["words"] == "Rate (C6) = −PMT(Zinssatz (C3) ÷ 12, Laufzeit (C4) × 12, Betrag (C2))"
    assert found["C7"]["words"].startswith("Kurs (C7) = ") and "Kurse 2024.xlsx" in found["C7"]["words"]
    # A reader is told that the workbook alone does not say which cell this is.
    assert found["C8"]["dynamic"] is True and "dynamic" not in found["C6"]
    (packet,) = passages(doc)
    assert packet["program"]["partial"] is True
    assert "Excel finds some of its cells only when it calculates." in packet["text"]


@pytest.mark.parametrize("size", [64, 384, 4096])
def test_long_formulas_keep_every_limit(tmp_path, size):
    long = "=" + "+".join(f"B{row}*{row}" for row in range(2, 900))

    def build(book, bold):
        sheet = book.add_worksheet("Summen")
        sheet.write_row("A1", ["Posten", "Wert", "Ergebnis"], bold)
        for row in range(2, 40):
            sheet.write_row(row - 1, 0, [f"Posten {row}", row])
        assert len(long) < 8192
        sheet.write_formula("C2", long, None, 1)
        sheet.write_formula("C3", "=B2+B3", None, 2)

    doc = read(tmp_path, build, size)
    parts = passages(doc)
    written = "".join(line for p in parts for line in p["text"].splitlines() if "Formulas" not in line)
    assert long[1:] in written.replace(" ", "")
    for packet in parts:
        assert count_tokens(packet["text"]) <= size
        assert count_tokens(json.dumps(dict(packet), ensure_ascii=False)) <= max(4096, 8 * size)
        assert all(count_tokens(unit["text"]) <= min(size, 384) for unit in packet.units)
        assert packet["evidence"] and {e["cell"] for e in packet["evidence"]} <= {"C2", "C3"}
    assert {e["cell"] for p in parts for e in p["evidence"]} == {"C2", "C3"}


def test_more_formulas_than_anybody_writes_are_not_all_told_in_words(tmp_path):
    most = 100_000
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f, {"constant_memory": True}) as book:
        sheet = book.add_worksheet("Blatt")
        for row in range(most + 3):
            # Constants isolate the group count limit from the separate
            # byte limit on retained dependency evidence.
            sheet.write_formula(row, 1, f"={row}+1", None, row + 1)
    (doc,) = doctwill.ingest(f)
    told = {kind: 0 for kind in ("row", "formula")}
    for packet in doc.chunks:
        told[packet["kind"]] += len(packet["program"]["formulas"])
    # The rows have all of them.
    assert told == {"row": most + 3, "formula": most}
    assert doc.status == "partial"
    assert any(
        w.startswith("3 formula groups lack descriptions") and "100000 different calculations" in w
        for w in doc.warnings
    )


def test_cross_sheet_lookups_keep_sheet_name_in_search_text(tmp_path):
    def build(book, bold):
        grid = book.add_worksheet("RateGrid")
        grid.write_row("A1", ["Tier", 60, 180], bold)
        grid.write_row("A2", ["A", 0.045, 0.05])
        grid.write_row("A3", ["B", 0.055, 0.06])
        model = book.add_worksheet("LoanModel")
        model.write_row("A1", ["Loan", "Tier", "Months", "Rate", "Fallback"], bold)
        model.write_row("A2", ["L1", "A", 180])
        model.write_formula(
            "D2",
            "=INDEX(RateGrid!$B$2:$C$3,MATCH(B2,RateGrid!$A$2:$A$3,0),MATCH(C2,RateGrid!$B$1:$C$1,0))",
            None,
            0.05,
        )
        model.write_formula(
            "E2",
            '=XLOOKUP(B2,RateGrid!$A$2:$A$3,RateGrid!$B$2:$B$3,"Missing",0,1)',
            None,
            0.045,
        )

    doc = read(tmp_path, build)
    (packet,) = [p for p in passages(doc) if p["context"][0] == "LoanModel"]
    assert "at the row where" in packet["text"] and "and the column where" in packet["text"]
    assert "or “Missing” where there is none" in packet["text"]
    assert "RateGrid" in packet["index_text"]
