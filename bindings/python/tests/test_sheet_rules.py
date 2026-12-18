"""Notes on cells and rules for what may be entered, as passages of their own."""

import datetime as dt
import zipfile

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def read(tmp_path, build, size=4096):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    (doc,) = doctwill.ingest(f, chunk_size=size)
    assert doc.status == "ok", doc.warnings
    return doc


def of(doc, kind):
    return [p for p in doc.chunks if p["kind"] == kind]


def form(book, bold):
    sheet = book.add_worksheet("Antrag")
    sheet.write_row("A1", ["Name", "Region", "Menge", "Beginn", "Kürzel", "Faktor"], bold)
    for row in range(2, 6):
        sheet.write_row(row - 1, 0, [f"Nr. {row}", "Nord", row])
    sheet.write("H1", "Höchstmenge")
    sheet.write("I1", 250)
    return sheet


def test_rules_say_what_may_be_entered(tmp_path):
    def build(book, bold):
        sheet = form(book, bold)
        lists = book.add_worksheet("Listen")
        lists.write_column("A1", ["Gebiet", "Nord", "Süd", "", "Ost & West"])
        sheet.data_validation("B2:B5", {"validate": "list", "source": "=Listen!$A$2:$A$5"})
        sheet.data_validation(
            "C2:C5",
            {
                "validate": "integer",
                "criteria": "between",
                "minimum": 1,
                "maximum": "=$I$1",
                "input_title": "Menge",
                "input_message": "Nur ganze Kisten,\nkeine Stücke",
                "error_title": "Zu viel",
                "error_message": "So viel passt nicht auf den Wagen.",
            },
        )
        sheet.data_validation("D2:D5", {"validate": "date", "criteria": ">=", "value": dt.date(2026, 3, 1)})
        sheet.data_validation("E2", {"validate": "list", "source": ["ja", "nein", "offen"]})
        sheet.data_validation("F2:F5", {"validate": "custom", "value": "=F2<>B2"})
        sheet.data_validation("A2:A5", {"validate": "any", "input_message": "Wie auf dem Ausweis"})

    (packet,) = of(read(tmp_path, build), "rule")
    assert packet["category"] == "prose" and packet["context"] == ["Antrag"]
    assert packet["text"].split("\n") == [
        "Antrag › Rules for input",
        "Region (B2:B5): one of the values in Listen!A2:A5: Nord, Süd, Ost & West",
        "",
        "Menge (C2:C5): a whole number from 1 to Höchstmenge (I1, now 250)",
        "Hint: Menge: Nur ganze Kisten, keine Stücke",
        "Otherwise: Zu viel: So viel passt nicht auf den Wagen.",
        "",
        "Beginn (D2:D5): a date not before 2026-03-01",
        "",
        "Nr. 2 · Kürzel (E2): one of ja, nein, offen",
        "",
        "Faktor (F2:F5): only what makes =F2<>B2 (written for F2) true",
        "",
        "Name (A2:A5)",
        "Hint: Wie auf dem Ausweis",
    ]
    cited = [(e["sheet"], e.get("range", e.get("cell"))) for e in packet["evidence"]]
    assert cited == [("Antrag", cells) for cells in ("B2:B5", "C2:C5", "D2:D5", "E2", "F2:F5", "A2:A5")]


def test_rules_that_say_the_same_are_told_once(tmp_path):
    def build(book, bold):
        sheet = form(book, bold)
        for row in (2, 3, 4):
            sheet.data_validation(f"E{row}", {"validate": "list", "source": ["ja", "nein"]})
            sheet.data_validation(f"F{row}", {"validate": "length", "criteria": "<=", "value": 9})
        sheet.data_validation("B5", {"validate": "list", "source": ["ja", "nein"]})
        sheet.data_validation("D5", {"validate": "list", "source": "=Blatt9!$A$1:$A$2"})
        sheet.data_validation("F5", {"validate": "list", "source": "=#REF!$A$1:$A$2"})

    (packet,) = of(read(tmp_path, build), "rule")
    assert [line for line in packet["text"].split("\n")[1:] if line] == [
        "Kürzel (E2:E4), Region (B5): one of ja, nein",
        "Faktor (F2:F4): a text with a length of at most 9",
        "Nr. 5 · Beginn (D5): one of the values that =Blatt9!$A$1:$A$2 gives",
        "Nr. 5 · Faktor (F5): one of a list that is gone",
    ]
    cited = [e.get("range", e.get("cell")) for e in packet["evidence"]]
    assert cited == ["E2:E4", "B5", "F2:F4", "D5", "F5"]


def test_a_form_gives_its_fields_no_names_of_columns(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Bogen")
        sheet.write("A1", "Meldung eines Schadens")
        sheet.write("D4", "Fassung 4")
        for row, what in ((6, "Ort"), (7, "Art des Schadens"), (9, "Dringend")):
            sheet.write(row, 0, what)
        sheet.data_validation("B10", {"validate": "list", "source": ["ja", "nein"]})
        sheet.data_validation("D5:D6", {"validate": "list", "source": ["fertig", "offen"]})

    (packet,) = of(read(tmp_path, build), "rule")
    assert [line for line in packet["text"].split("\n")[1:] if line] == [
        "Dringend (B10): one of ja, nein",
        "D5:D6: one of fertig, offen",
    ]


def test_rules_of_what_is_hidden_stay_out(tmp_path):
    def build(book, bold):
        sheet = form(book, bold)
        secret = book.add_worksheet("Geheim")
        secret.write_column("A1", ["X-HIDDEN one", "X-HIDDEN two"])
        secret.data_validation("A1", {"validate": "list", "source": ["X-HIDDEN"]})
        secret.hide()
        sheet.data_validation("B2:B5", {"validate": "list", "source": "=Geheim!$A$1:$A$2"})
        sheet.data_validation("C2:C5", {"validate": "list", "source": ["X-HIDDEN"]})
        sheet.set_column("C:C", None, None, {"hidden": True})
        sheet.data_validation("D4:E4", {"validate": "list", "source": ["X-HIDDEN"]})
        sheet.set_row(3, None, None, {"hidden": True})
        sheet.write_comment("C1", "X-HIDDEN")
        sheet.write_comment("A4", "X-HIDDEN")
        sheet.write_comment("A5", "Seen by all")

    doc = read(tmp_path, build)
    (packet,) = of(doc, "rule")
    assert packet["text"].split("\n")[1:] == ["Region (B2:B5): one of a list that the workbook hides"]
    (note,) = of(doc, "note")
    assert note["text"] == "Antrag › Notes\nNr. 5 (A5): Seen by all"
    assert "X-HIDDEN" not in repr(doc.chunks) + repr(list(doc.layered_records()))


def test_notes_are_told_with_the_name_of_their_cell(tmp_path):
    def build(book, bold):
        sheet = form(book, bold)
        sheet.write_comment("C1", "In Kisten zu 12 Stück.\nBruch zählt nicht.")
        sheet.write_comment("C3", "geschätzt")
        sheet.write_comment("K20", "allein")
        sheet.write_comment("K21", "  \n ")

    (packet,) = of(read(tmp_path, build), "note")
    assert packet["text"].split("\n") == [
        "Antrag › Notes",
        "Menge (C1): In Kisten zu 12 Stück.",
        "Bruch zählt nicht.",
        "",
        "Nr. 3 · Menge (C3): geschätzt",
        "",
        "K20: allein",
    ]
    assert [(e["sheet"], e["cell"]) for e in packet["evidence"]] == [
        ("Antrag", "C1"),
        ("Antrag", "C3"),
        ("Antrag", "K20"),
    ]


def test_answers_to_a_comment_replace_the_note_for_older_programs(tmp_path):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        sheet = form(book, book.add_format({"bold": True}))
        sheet.write_comment("B1", "[Threaded comment]\n\nYour version of Excel allows you to read this")
        sheet.write_comment("F1", "An old note")
    threads = (
        '<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">'
        '<threadedComment ref="B1" id="{1}"><text>Which regions?</text></threadedComment>'
        '<threadedComment ref="B1" id="{2}" parentId="{1}"><text>Those of 2026 &amp; later</text></threadedComment>'
        "</ThreadedComments>"
    )
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    link = (
        b'<Relationship Id="rId99" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment"'
        b' Target="../threadedComments/threadedComment1.xml"/></Relationships>'
    )
    rels = "xl/worksheets/_rels/sheet1.xml.rels"
    parts[rels] = parts[rels].replace(b"</Relationships>", link)
    parts["xl/threadedComments/threadedComment1.xml"] = threads.encode()
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    (doc,) = doctwill.ingest(f)
    (packet,) = of(doc, "note")
    assert packet["text"].split("\n") == [
        "Antrag › Notes",
        "Region (B1): Which regions?",
        "Those of 2026 & later",
        "",
        "Faktor (F1): An old note",
    ]


@pytest.mark.parametrize(
    "broken",
    [
        b'<dataValidation type="list" sqref="B2"><formula1>"a,b"</formula1>',
        b'<dataValidation type="whole" sqref="ZZZZ9 B2:" operator="so"><formula1>&bad;</formula1></dataValidation>',
        b'<dataValidation type="no" sqref="B2"/><dataValidation sqref="B2" type="list"/>',
        b"<dataValidation/><formula1>1</formula1><dataValidation",
    ],
)
def test_a_broken_rule_costs_no_more_than_itself(tmp_path, broken):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        sheet = form(book, book.add_format({"bold": True}))
        sheet.data_validation("C2", {"validate": "decimal", "criteria": "<", "value": 8})
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    name = "xl/worksheets/sheet1.xml"
    parts[name] = parts[name].replace(b"</dataValidations>", broken + b"</dataValidations>")
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    (doc,) = doctwill.ingest(f)
    text = "\n".join(p["text"] for p in doc.chunks)
    assert "Nr. 2 · Menge (C2, now 2): a number less than 8" in text
    assert "Nr. 5 | Nord | 5" in text


def test_a_rule_for_several_cells_moves_with_them(tmp_path):
    def build(book, bold):
        sheet = book.add_worksheet("Plan")
        sheet.write_row("A1", ["Ware", "Menge", "Grenze", "Beginn", "Ende"], bold)
        for row in range(1, 10):
            sheet.write_row(row, 0, [f"Ware {row}", row, 10 * row, 46000 + row, 46010 + row])
        book.add_worksheet("Listen").write_column("A1", ["ja", "nein", "offen"])
        book.define_name("Fest", "=Listen!$A$1:$A$3")
        book.define_name("Wandert", "=Listen!A1:A2")
        less = {"validate": "integer", "criteria": "<"}
        sheet.data_validation("B2:B10", less | {"value": "=C2"})
        sheet.data_validation("H2", less | {"value": "=C2"})
        sheet.data_validation("I2:J10", less | {"value": "=$C2"})
        sheet.data_validation("K2:L10", less | {"value": "=C2"})
        sheet.data_validation("C3:C10", less | {"value": "=C2"})
        sheet.data_validation("E2:E10", {"validate": "date", "criteria": ">=", "value": "=D$2"})
        sheet.data_validation("D2:D10", {"validate": "date", "criteria": ">=", "value": "=$D$2"})
        sheet.data_validation("A2:A10", {"validate": "custom", "value": "=LEN(A2)<9"})
        sheet.data_validation("M2:M10", {"validate": "list", "source": "=Listen!A1:A2"})
        sheet.data_validation("N2:N10", {"validate": "list", "source": "=Fest"})
        sheet.data_validation("O2:O10", {"validate": "list", "source": "=Wandert"})

    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}))
    (doc,) = doctwill.ingest(f)
    (packet,) = of(doc, "rule")
    assert [line for line in packet["text"].split("\n")[1:] if line] == [
        "Menge (B2:B10), I2:J10: a whole number less than Grenze (column C) in the same row",
        "H2: a whole number less than Ware 1 · Grenze (C2, now 10)",
        "K2:L10: a whole number less than =C2 (written for K2)",
        "Grenze (C3:C10): a whole number less than =C2 (written for C3)",
        "Ende (E2:E10): a date not before =D$2 (written for E2)",
        "Beginn (D2:D10): a date not before Ware 1 · Beginn (D2, now 46001)",
        "Ware (A2:A10): only what makes =LEN(A2)<9 (written for A2) true",
        "M2:M10: one of the values that =Listen!A1:A2 (written for M2) gives",
        "N2:N10: one of the values in Listen!A1:A3: ja, nein, offen",
        "O2:O10: one of the values that =Wandert gives",
    ]


def test_a_rule_without_its_limits_gives_only_the_kind(tmp_path):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        sheet = form(book, book.add_format({"bold": True}))
        sheet.data_validation("C2", {"validate": "decimal", "criteria": "<", "value": 8})
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    rules = (
        b'<dataValidation type="whole" sqref="C3"/><dataValidation type="list" sqref="C4"/>'
        b'<dataValidation type="date" sqref="D4"><formula1>46000</formula1></dataValidation>'
        b'<dataValidation type="custom" sqref="C5"><formula1></formula1></dataValidation>'
    )
    name = "xl/worksheets/sheet1.xml"
    parts[name] = parts[name].replace(b"</dataValidations>", rules + b"</dataValidations>")
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data)
    (doc,) = doctwill.ingest(f)
    (packet,) = of(doc, "rule")
    told = [line.split("): ")[1] for line in packet["text"].split("\n")[1:] if line]
    assert told == [
        "a number less than 8",
        "suggests a whole number. Other entries are allowed",
        "suggests a date. Other entries are allowed",
    ]


def test_long_lists_and_long_notes_keep_the_limit(tmp_path):
    def build(book, bold):
        sheet = form(book, bold)
        lists = book.add_worksheet("Listen")
        for row in range(3000):
            lists.write(row, 0, f"Wert {row}")
        sheet.data_validation("B2:B5", {"validate": "list", "source": "=Listen!$A$1:$A$3000"})
        for row in range(200):
            sheet.data_validation(
                row + 10, 1, row + 10, 1, {"validate": "list", "source": ["ja", f"nein {row}"]}
            )
            sheet.write_comment(row + 10, 2, "Ein langer Satz über die Menge. " * 40)

    for size in (64, 512):
        doc = read(tmp_path, build, size)
        for packet in of(doc, "rule") + of(doc, "note"):
            assert doctwill._native.count_tokens(packet["text"]) <= size
        rules = " ".join(p["text"] for p in of(doc, "rule"))
        assert "Wert 47, …" in rules and "Wert 48" not in rules and "nein 199" in rules
