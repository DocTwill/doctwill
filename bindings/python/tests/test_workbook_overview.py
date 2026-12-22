"""The passage that says what a workbook is made of."""

import zipfile

import doctwill
import pytest
from test_macro_passages import macro_book, project
from test_sheet_shapes import control, vml

writer = pytest.importorskip("xlsxwriter")


def read(tmp_path, build, size=4096):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    (doc,) = doctwill.ingest(f, chunk_size=size)
    return doc


def overview(doc):
    return [p for p in doc.chunks if p["kind"] == "workbook"]


def costs(book, bold, hidden=False):
    plan = book.add_worksheet("Plan")
    plan.write("A1", "Kosten der Messe 2026", bold)
    plan.write_row("A3", ["Posten", "Menge", "Preis", "Betrag"], bold)
    for row in range(3, 9):
        plan.write_row(row, 0, [f"Posten {row}", row])
        plan.write_formula(row, 2, f"=VLOOKUP(A{row + 1},'Alle Preise'!$A$2:$B$9,2,FALSE)", None, 4)
        plan.write_formula(row, 3, f"=B{row + 1}*C{row + 1}", None, 4 * row)
    prices = book.add_worksheet("Alle Preise")
    prices.write_row("A1", ["Ware", "Preis"], bold)
    for row in range(1, 9):
        prices.write_row(row, 0, [f"Posten {row + 2}", 4])
    notes = book.add_worksheet("Hinweise")
    notes.write("A1", "Bitte nur die Mengen ändern")
    chart = book.add_chart({"type": "column"})
    chart.add_series({"categories": "=Plan!$A$4:$A$9", "values": "=Plan!$D$4:$D$9"})
    chart.set_title({"name": "Betrag je Posten"})
    notes.insert_chart("C3", chart)
    if hidden:
        secret = book.add_worksheet("X-HIDDEN")
        secret.write_formula("A1", "=Plan!D4")
        secret.hide()
        book.define_name("Geheim", "='X-HIDDEN'!$A$1")
        prices.set_column("B:B", None, None, {"hidden": True})
        book.define_name("Preise", "='Alle Preise'!$B$2:$B$9")
    book.define_name("Waren", "='Alle Preise'!$A$2:$A$9")
    return plan


def test_a_workbook_says_what_it_is_made_of(tmp_path):
    doc = read(tmp_path, costs)
    (packet,) = overview(doc)
    assert doc.chunks[0] is packet
    assert packet["category"] == "prose"
    plan = "Plan › Kosten der Messe 2026: 6 rows with Posten, Menge, Preis, Betrag; formulas in 12 cells with values from Alle Preise"
    assert packet["text"].split("\n") == [
        "Overview of the workbook: 3 sheets",
        plan,
        "",
        "Alle Preise: 8 rows with Ware, Preis; used by formulas of Plan",
        "",
        "Hinweise › Bitte nur die Mengen ändern: 1 chart: Betrag je Posten",
        "",
        "Names of cells: Waren (Alle Preise!A2:A9)",
    ]
    cited = [(e["sheet"], e.get("range")) for e in packet["evidence"]]
    assert cited == [("Plan", None), ("Alle Preise", None), ("Hinweise", None), ("Alle Preise", "A2:A9")]


def test_a_name_that_several_columns_share_is_told_once(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Verkauf")
        for n, year in enumerate((2024, 2025)):
            sheet.merge_range(0, 3 * n + 1, 0, 3 * n + 3, f"Umsatz {year}", bold)
        for row in range(1, 9):
            sheet.write_row(row, 0, [f"Filiale {row}", *range(row, row + 6)])
        book.add_worksheet("Notizen").write("A1", "Stand: gestern")

    (packet,) = overview(read(tmp_path, build))
    assert "Verkauf: 8 rows with Umsatz 2024, Umsatz 2025" in packet["text"].split("\n")


def test_the_overview_says_nothing_about_what_is_hidden(tmp_path):
    doc = read(tmp_path, lambda book, bold: costs(book, bold, hidden=True))
    (packet,) = overview(doc)
    text = packet["text"]
    assert "X-HIDDEN" not in text and "Geheim" not in text and "Preise (" not in text
    # What is left of the prices is a list, which has no names for its columns.
    assert "3 sheets" in text and "Alle Preise › Ware: used by formulas of Plan" in text.split("\n")
    assert "Waren (Alle Preise!A2:A9)" in text


def test_a_single_sheet_needs_no_overview(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Liste")
        sheet.write_row("A1", ["Ware", "Preis"], bold)
        sheet.write_row("A2", ["Nagel", 4])

    assert overview(read(tmp_path, build)) == []


def test_names_of_sheets_alone_are_no_overview(tmp_path):
    def build(book, bold, title=None):
        for name in ("Blatt1", "Blatt2", "Blatt3"):
            sheet = book.add_worksheet(name)
        if title:
            sheet.write("A1", title)

    assert overview(read(tmp_path, build)) == []
    (packet,) = overview(read(tmp_path, lambda book, bold: build(book, bold, "Umzug im Herbst")))
    assert packet["text"].endswith("Blatt3 › Umzug im Herbst")


def test_the_largest_table_is_the_one_with_the_most_values(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Bogen")
        sheet.write_row("B2", ["Verein der Gärtner", "Fassung 4"], bold)
        for row, words in enumerate(("Teil 1: Angaben", "Bitte vollständig ausfüllen", "Fertig am")):
            sheet.write(row + 2, 1, words)
        sheet.write_row("A9", ["Nr.", "Feld", "Frage", "Antwort"], bold)
        for row in range(9, 12):
            sheet.write_row(row, 0, [row, f"Feld {row}", f"Was steht in Feld {row}?", "bitte eintragen"])
        book.add_worksheet("Notizen").write("A1", "Stand: gestern")

    (packet,) = overview(read(tmp_path, build))
    (line,) = [line for line in packet["text"].split("\n") if line.startswith("Bogen")]
    assert line.endswith(("3 rows of Nr., Feld, Frage, Antwort", "3 rows with Nr., Feld, Frage, Antwort"))


def test_sheets_with_a_quote_in_their_names_are_sources_of_their_own(tmp_path):
    def build(book, bold):
        for n, name in enumerate(("Q1 '24", "Q2 '24")):
            book.add_worksheet(name).write("A1", 5 + n)
        total = book.add_worksheet("Jahr")
        total.write_formula("A1", "='Q1 ''24'!A1", None, 5)
        total.write_formula("A2", "='Q2 ''24'!A1+1", None, 7)

    (packet,) = overview(read(tmp_path, build))
    assert "Jahr: formulas in 2 cells with values from Q1 '24, Q2 '24" in packet["text"].split("\n")


@pytest.mark.parametrize(
    ("titles", "said"),
    [
        (["Umsatz", "Kosten"], "2 charts: Umsatz, Kosten"),
        ([None, None], "2 charts without a title"),
        ([None, "Kosten", None], "3 charts, 2 without a title: Kosten"),
    ],
)
def test_charts_are_told_by_their_titles(tmp_path, titles, said):
    def build(book, bold):
        sheet = book.add_worksheet("Zahlen")
        sheet.write_column("A1", [1, 2, 3])
        for n, title in enumerate(titles):
            chart = book.add_chart({"type": "line"})
            chart.add_series({"values": "=Zahlen!$A$1:$A$3"})
            chart.set_title({"name": title} if title else {"none": True})
            sheet.insert_chart(5, 8 * n, chart)
        book.add_worksheet("Notizen").write("A1", "Stand: gestern")

    (packet,) = overview(read(tmp_path, build))
    (line,) = [line for line in packet["text"].split("\n") if line.startswith("Zahlen")]
    assert line == f"Zahlen: {said}"


def test_only_names_that_stand_for_the_same_cells_everywhere_are_told(tmp_path):
    def build(book, bold):
        costs(book, bold)
        for name, cells in (
            ("Fest", "$B$3"),
            ("Wandert", "B3"),
            ("Halb", "$B3"),
            ("Zahl", None),
            ("Geheim", "$B$4"),
        ):
            book.define_name(name, f"=Plan!{cells}" if cells else "=4711")

    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    name = "xl/workbook.xml"
    parts[name] = parts[name].replace(b'name="Geheim"', b'name="Geheim" hidden="1"')
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    (doc,) = doctwill.ingest(f)
    (packet,) = overview(doc)
    (line,) = [line for line in packet["text"].split("\n") if line.startswith("Names of cells")]
    assert line == "Names of cells: Fest (Plan!B3), Waren (Alle Preise!A2:A9)"


def test_one_formula_can_fill_many_cells(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Reihe")
        sheet.write_dynamic_array_formula("B1:B40", "=SEQUENCE(40)", None, 1)
        for row in range(1, 40):
            sheet.write(row, 1, row + 1)
        book.add_worksheet("Notizen").write("A1", "Stand: gestern")

    (packet,) = overview(read(tmp_path, build))
    assert "Reihe: formulas in 40 cells" in packet["text"].split("\n")


def test_text_that_looks_like_a_sheet_is_no_source(tmp_path):
    def build(book, bold):
        for name in ("Eins", "Zwei", "Drei"):
            book.add_worksheet(name).write_row("A1", ["Wert", "Text"], bold)
        one = book.get_worksheet_by_name("Eins")
        one.write_formula("A2", '="Zwei!A1"&1', None, "Zwei!A11")
        one.write_formula("B2", "=SUM(Drei!A1:A9)+Eins!A1", None, 0)

    (packet,) = overview(read(tmp_path, build))
    lines = packet["text"].split("\n")
    assert "Eins: 1 row with Wert, Text; formulas in 2 cells with values from Drei" in lines
    assert "Drei: 0 rows" not in packet["text"] and "used by formulas of Eins" in lines[-1]


def test_other_files_are_told_by_name_with_the_cell_that_reads_them(tmp_path):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        book.add_worksheet("Eins").write_formula("B7", "=[1]Blatt!$A$1*2", None, 8)
        book.add_worksheet("Zwei").write("A1", "Text")
    rel = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    book, rels = "xl/workbook.xml", "xl/_rels/workbook.xml.rels"
    refs = b'<externalReferences><externalReference r:id="rId77"/></externalReferences><calcPr'
    parts[book] = parts[book].replace(b"<calcPr", refs)
    link = f'<Relationship Id="rId77" Type="{rel}/externalLink" Target="externalLinks/externalLink1.xml"/>'
    parts[rels] = parts[rels].replace(b"</Relationships>", link.encode() + b"</Relationships>")
    parts["xl/externalLinks/externalLink1.xml"] = (
        f'<externalLink xmlns="{main}"><externalBook xmlns:r="{rel}" r:id="rId1"/></externalLink>'
    ).encode()
    parts["xl/externalLinks/_rels/externalLink1.xml.rels"] = (
        '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        f'<Relationship Id="rId1" Type="{rel}/externalLinkPath" Target="Preise%202026.xlsx" TargetMode="External"/>'
        "</Relationships>"
    ).encode()
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    (doc,) = doctwill.ingest(f)
    (packet,) = overview(doc)
    assert packet["text"].endswith("Values from other files: Preise 2026.xlsx")
    assert (packet["evidence"][-1]["sheet"], packet["evidence"][-1]["cell"]) == ("Eins", "B7")


def test_the_overview_of_many_sheets_keeps_the_limit(tmp_path):
    def build(book, bold):
        for n in range(300):
            sheet = book.add_worksheet(f"Blatt {n}")
            sheet.write_row("A1", [f"Spalte {i} von Blatt {n}" for i in range(40)], bold)
            sheet.write_formula("A2", f"='Blatt {(n + 1) % 300}'!B2", None, 1)

    for size in (64, 512):
        doc = read(tmp_path, build, size)
        parts = overview(doc)
        assert parts and all(doctwill._native.count_tokens(p["text"]) <= size for p in parts)
        text = "\n".join(p["text"] for p in parts)
        assert "Blatt 299" in text and "and 28 more" in text


def test_buttons_are_told_with_what_they_start(tmp_path):
    subs = "".join(f'Sub Step{n}()\r\nRange("A{n + 1}").Value = {n}\r\nEnd Sub\r\n' for n in range(12))
    code = 'Sub Auto_Open()\r\nRange("B2").Value = 1\r\nEnd Sub\r\n' + subs
    places = (f"{n}, 0, 1, 0, {n + 1}, 5, 3, 5" for n in range(30))
    buttons = [
        ("Neu rechnen", "Step0"),
        ("", "Step1"),
        ("", "Step1"),
        ("Drucken", "Step2"),
        ("Drucken", "Step2"),
    ]
    buttons += [(f"Schritt {n}", f"Step{n}") for n in range(3, 12)]
    shapes = [
        control("Button", label, place, macro=f"[0]!{macro}", number=1025 + n)
        for n, ((label, macro), place) in enumerate(zip(buttons, places, strict=False))
    ]
    f = tmp_path / "work.xlsm"
    f.write_bytes(macro_book(project(code), controls=vml(*shapes)))
    (doc,) = doctwill.ingest(f)
    (packet,) = overview(doc)
    lines = [line for line in packet["text"].split("\n")[1:] if line]
    starts = [line for line in lines if line.startswith(("Button", "A button", "2 buttons"))]
    sheet = lines[0].split(":")[0].split(" ›")[0]
    assert [line.split(". ")[0] for line in starts] == [
        f"Button “Neu rechnen” on {sheet} starts Step0",
        f"2 buttons without a label on {sheet} start Step1",
        f"2 buttons “Drucken” on {sheet} start Step2",
        *(f"Button “Schritt {n}” on {sheet} starts Step{n}" for n in range(3, 8)),
    ]
    assert (
        f"4 more buttons on {sheet}: “Schritt 8” (Step8), “Schritt 9” (Step9), “Schritt 10” (Step10), "
        in packet["text"]
    )
    # Nobody looks for a macro that starts by itself.
    assert sum(line.startswith("Macro Actions.Auto_Open starts when ") for line in lines) == 1
    assert not any(line.startswith("Macro Actions.Step") for line in lines)
    assert lines[-1] == "13 macros in Actions"


def test_only_a_button_is_called_a_button(tmp_path):
    code = "".join(f'Sub Step{n}()\r\nRange("A{n + 1}").Value = {n}\r\nEnd Sub\r\n' for n in range(5))
    things = [
        ("Drop", ""),
        ("GBox", "Auswahl"),
        ("Checkbox", "Mit Steuer"),
        ("Radio", "Bar"),
        ("Button", "Los"),
    ]
    shapes = [
        control(kind, label, f"{n}, 0, 1, 0, {n + 1}, 5, 3, 5", macro=f"[0]!Step{n}", number=1025 + n)
        for n, (kind, label) in enumerate(things)
    ]
    f = tmp_path / "work.xlsm"
    f.write_bytes(macro_book(project(code), controls=vml(*shapes)))
    (doc,) = doctwill.ingest(f)
    (packet,) = overview(doc)
    told = [line.split(" on ")[0] for line in packet["text"].split("\n") if " starts Step" in line]
    assert told == [
        "Drop-down list without a label",
        "Group box “Auswahl”",
        "Check box “Mit Steuer”",
        "Option button “Bar”",
        "Button “Los”",
    ]


def test_a_single_sheet_tells_what_its_names_stand_for(tmp_path):
    """No cell holds these values, so that no other passage of the only sheet can say them."""

    def build(book, bold):
        sheet = book.add_worksheet("Claims")
        sheet.write_row("A1", ["Claim", "Amount", "Paid", "Payer", "Share"], bold)
        for row in range(1, 6):
            sheet.write_row(row, 0, [f"C-{row}", 900 * row])
            sheet.write_formula(row, 2, f"=MIN(B{row + 1},Fixed_Cap)", None, 900)
            sheet.write_formula(row, 3, "=Supplier&LEAK_name", None, "Nordwind")
            sheet.write_formula(row, 4, f"=B{row + 1}/Total_Claims", None, 0.1)
        sheet.write("H1", "LEAKcell")
        sheet.set_column("H:H", None, None, {"hidden": True})
        book.define_name("Fixed_Cap", "=5000")
        book.define_name("Supplier", '="Nordwind  ""Traders"""')
        book.define_name("Total_Claims", "=SUM(Claims!$B$2:$B$6)")
        book.define_name("With_Tax", "=_xlfn.LAMBDA(_xlpm.net,_xlpm.net*1.21)")
        book.define_name("LEAK_column", "=COUNTA(Claims!$H:$H)")
        book.define_name("LEAK_name", "=LEAK_column+1")

    doc = read(tmp_path, build)
    (packet,) = overview(doc)
    assert doc.chunks[0] is packet
    names = (
        'Named values and formulas: Fixed_Cap (=5000), Supplier (="Nordwind ""Traders"""), '
        "Total_Claims (=SUM(Claims!$B$2:$B$6)), With_Tax (=LAMBDA(net,net*1.21))"
    )
    assert packet["text"] == f"Overview of the workbook: 1 sheet\n{names}"
    (formulas,) = [p["text"] for p in doc.chunks if p["kind"] == "formula"]
    assert "smallest of Amount (column B) and Fixed_Cap (5000)" in formulas
    assert 'Supplier (“Nordwind "Traders"”) & LEAK_name\n' in formulas
    assert "Amount (column B) ÷ Total_Claims (=SUM(Claims!$B$2:$B$6))" in formulas
    whole = "\n".join(p["text"] for p in doc.chunks)
    assert "LEAK_column" not in whole
    assert "LEAKcell" not in whole


def test_a_single_sheet_without_such_names_has_no_overview(tmp_path):
    def build(book, bold):
        book.add_worksheet("Claims").write_row("A1", ["Claim", "Amount"], bold)
        book.define_name("Heads", "=Claims!$A$1:$B$1")

    assert overview(read(tmp_path, build)) == []


def test_named_constants_and_formulas_appear_when_visible_and_stay_out_when_hidden(tmp_path):
    def build(book, bold):
        costs(book, bold, hidden=True)
        book.define_name("FlatHandlingFee", "=25.5")
        book.define_name("CurrencyCode", '="EUR"')
        book.define_name("ActiveRows", "=OFFSET(Plan!$A$4,0,0,COUNTA(Plan!$A:$A)-1,1)")
        book.define_name("SecretFormula", "=OFFSET('X-HIDDEN'!$A$1,0,0,5,1)")
        book.define_name("IndirectSecret", "=Geheim*2")

    doc = read(tmp_path, build)
    (packet,) = overview(doc)
    text = packet["text"]
    assert "Named values and formulas:" in text
    assert "FlatHandlingFee (=25.5)" in text
    assert 'CurrencyCode (="EUR")' in text
    assert "ActiveRows (=OFFSET(Plan!$A$4,0,0,COUNTA(Plan!$A:$A)-1,1))" in text
    assert "SecretFormula" not in text
    assert "IndirectSecret" not in text
    assert "X-HIDDEN" not in text
