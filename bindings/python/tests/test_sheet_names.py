"""What the cells of a sheet are called that is laid out in other ways than one plain table."""

import datetime as dt
import zipfile

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")

FILLED = {"bold": True, "bg_color": "#DDEEFF"}


def read(tmp_path, build, empty=b""):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        build(book, book.add_format({"bold": True}), book.add_format(FILLED))
    if empty:
        without_result(f, empty)
    (doc,) = doctwill.ingest(f)
    assert doc.status == "ok"
    return doc


def without_result(f, cell):
    """Excel writes an empty text as the result of a formula, which xlsxwriter does not."""
    with zipfile.ZipFile(f) as source:
        parts = {name: source.read(name) for name in source.namelist()}
    with zipfile.ZipFile(f, "w") as target:
        for name, data in parts.items():
            target.writestr(name, data.replace(b'<c r="%s">' % cell, b'<c r="%s" t="str">' % cell))


def fields(doc, sheet=None):
    """The name of the column of each cell in the passages of rows."""
    packets = [p for p in doc.chunks if p["kind"] == "row" and sheet in (None, p["context"][0])]
    return {c["cell"]: c.get("field") for p in packets for c in p["data"]["cells"]}


def words(doc):
    """What is calculated from what, by the first cell."""
    programs = [p["program"] for p in doc.chunks if p["kind"] == "formula"]
    return {entry["cell"]: entry["words"] for program in programs for entry in program["formulas"]}


# ------------------------------------------------------------ names in the middle of a table


def neighbour(sheet, left, rows):
    """A list at the right, so that no row of the sheet is empty."""
    sheet.write_row(0, left, ["Kennzahl", "Wert"])
    for row in range(1, rows):
        sheet.write_row(row, left, [f"Zahl {row}", 3 * row])


@pytest.mark.parametrize("beside", [False, True])
def test_names_below_an_empty_row_hold_for_the_rows_below_them(tmp_path, beside):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Almacén")
        sheet.write_row("A1", ["Artículo", "Unidades", "Precio", "Valor"], filled)
        for row, name in enumerate(["Tornillo", "Tuerca", "Arandela"], 2):
            sheet.write_row(row - 1, 0, [name, row * 10, 2])
            sheet.write_formula(row - 1, 3, f"=B{row}*C{row}", None, row * 20)
        # Other names for the same columns, over words first.
        sheet.write_row("A6", ["Proveedor", "Ciudad", "Plazo", "Retraso"], filled)
        for row, (name, city) in enumerate([("Norte", "Lugo"), ("Sur", "Cádiz"), ("Este", "Teruel")], 7):
            sheet.write_row(row - 1, 0, [name, city, f"{row} días"])
            sheet.write_formula(row - 1, 3, f'=IF(C{row}="7 días","no","sí")', None, "no")
        if beside:
            neighbour(sheet, 5, 12)

    doc = read(tmp_path, build)
    found = fields(doc)
    names = [found[c] for c in ("B2", "D4", "B7", "C8", "D9")]
    assert names == ["Unidades", "Valor", "Ciudad", "Plazo", "Retraso"]
    said = words(doc)
    assert said["D2"] == "Valor (D2:D4: Tornillo, Tuerca, Arandela) = Unidades (column B) × Precio (column C)"
    assert said["D7"].startswith("Retraso (D7:D9: Norte, Sur, Este) = if Plazo (column C) is “7 días”: ")


@pytest.mark.parametrize("shape", ["striped", "section", "title"])
def test_rows_below_an_empty_row_that_only_look_like_names(tmp_path, shape):
    names = ["Ort", "Straße", "Länge"]

    def build(book, bold, filled):
        sheet = book.add_worksheet("Brücken")
        sheet.write_row("A1", names, bold if shape == "striped" else filled)
        rows = [
            ["Essen", "Ruhrallee", 412.5],
            ["Hagen", "Volmestraße", 96.25],
            ["Siegen", "Siegstraße", 150.75],
        ]
        row = 1
        for group in range(3):
            row += group > 0
            if group and shape != "striped":
                # One or two bold words over rows with three columns open a section.
                sheet.write_row(row, 0, ["Bezirk", f"Süd {group}"][: 1 + (shape == "section")], filled)
                row += 1
            for i, values in enumerate(rows):
                # Every second row of a list can have a colour, also the first one below a gap.
                sheet.write_row(row, 0, values, filled if shape == "striped" and i % 2 == 0 else None)
                row += 1
        neighbour(sheet, 4, row)

    found = fields(read(tmp_path, build))
    last = max(int(cell[1:]) for cell in found)
    assert {found[f"{c}{row}"] for c in "ABC" for row in range(2, last + 1) if f"{c}{row}" in found} <= {
        *names
    }
    assert [found[f"{c}{last}"] for c in "ABC"] == names


def test_short_words_over_names_belong_to_them(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Wards")
        sheet.write_row("B2", ["Number", None, "Average"], bold)
        sheet.write_row("B3", ["of beds", "Patients", "stay"], bold)
        for row, name in enumerate(["North", "South", "East", "West"], 4):
            sheet.write_row(row - 1, 0, [name, 10 + row, 50 * row, 3.5])

    found = fields(read(tmp_path, build))
    assert [found[c] for c in ("B4", "C5", "D7")] == ["Number of beds", "Patients", "Average stay"]


# ------------------------------------------------------------ headers of several lines


def quarters(top, names, values=3):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Umsatz")
        sheet.write_row("A1", [top[0], *top[1:]], bold)
        sheet.write_row("A2", names, bold)
        for row in range(3, 3 + values):
            sheet.write_row(row - 1, 0, [f"Filiale {row}", *range(row, row + len(names) - 1)])

    return build


def test_a_label_reaches_over_equal_names_that_it_tells_apart(tmp_path):
    found = fields(
        read(tmp_path, quarters(["", 2024, None, 2025, None], ["Filiale", "Q1", "Q2", "Q1", "Q2"]))
    )
    assert [found[f"{c}3"] for c in "BCDE"] == ["2024 Q1", "2024 Q2", "2025 Q1", "2025 Q2"]


def test_a_label_stays_over_its_own_column_where_equal_names_have_their_own(tmp_path):
    top = ["Standorte", None, "Anteil", "Ziel", "Anteil"]
    found = fields(read(tmp_path, quarters(top, ["Filiale", "Frauen", "in Prozent", "Männer", "in Prozent"])))
    # Nothing reaches from `Standorte` to `Frauen`.
    assert found["B3"] == "Frauen" and found["C3"] == "Anteil in Prozent"


def test_a_label_stays_over_its_own_column_where_the_names_have_several_lines(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Balans")
        sheet.write_row("B1", ["Begin", "Stand", None, None, "Verschil"], bold)
        sheet.write_row("B2", ["saldo", "op", "Mutatie", "Begroting", "begroting"], bold)
        sheet.write_row("B3", ["1 aug", "31 jan", "tot nu", "31 juli", "heel jaar"], bold)
        sheet.write_row("B4", ["€"] * 5, bold)
        for row, name in enumerate(["Gebouwen", "Inventaris", "Debiteuren"], 5):
            sheet.write_row(row - 1, 0, [name, 10 * row, 11 * row, row, 12 * row, 3])

    found = fields(read(tmp_path, build))
    assert [found[f"{c}5"] for c in "BCDEF"] == [
        "Begin saldo 1 aug €",
        "Stand op 31 jan €",
        "Mutatie tot nu €",
        "Begroting 31 juli €",
        "Verschil begroting heel jaar €",
    ]


def test_years_and_dates_are_names_of_columns(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Ernte")
        sheet.write_row("B1", ["Weizen", None, None, "Roggen"], bold)
        sheet.write_row("A2", ["Kreis", 2022, 2023, 2024, 2023, 2024], bold)
        for row, name in enumerate(["Uelzen", "Celle", "Gifhorn"], 3):
            sheet.write_row(row - 1, 0, [name, 7.5, 7.25, 8.5, 5.5, 6.25])
        months = book.add_worksheet("Monate")
        day = book.add_format({"num_format": "mmm yyyy", "bold": True})
        months.write("A1", "Werk", bold)
        for column in range(3):
            months.write_datetime(0, column + 1, dt.datetime(2025, column + 1, 1), day)
        for row in range(1, 4):
            months.write_row(row, 0, [f"Werk {row}", 11 * row, 12 * row, 13 * row])

    doc = read(tmp_path, build)
    found = fields(doc, "Ernte")
    assert [found[f"{c}4"].split()[-1] for c in "BCDEF"] == ["2022", "2023", "2024", "2023", "2024"]
    assert [fields(doc, "Monate")[f"{c}3"] for c in "ABCD"] == ["Werk", "Jan 2025", "Feb 2025", "Mar 2025"]


def test_a_first_row_with_years_in_the_look_of_the_others_is_data(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Baujahre")
        for row, name in enumerate(["Halle", "Turm", "Brücke", "Schleuse"]):
            sheet.write_row(row, 0, [name, 1954 + row, 2001 + row, 12.5 * row])

    assert set(fields(read(tmp_path, build)).values()) == {None}


def test_a_list_of_filters_has_no_header(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Blad1")
        day = book.add_format({"num_format": "yyyy-mm-dd"})
        for row, (name, value) in enumerate(
            [("Datum", None), ("Regio", "(Alle)"), ("Type", "(Alle)"), ("Status", "Open")]
        ):
            sheet.write_row(row, 0, [name, value, "wijzigen"])
        sheet.write_datetime("B1", dt.datetime(2026, 3, 1), day)
        sheet.write_formula(
            "E1", '="Meldingen "&B2&" tot "&TEXT(B1,"d-m-yyyy")', None, "Meldingen (Alle) tot 1-3-2026"
        )

    doc = read(tmp_path, build)
    assert not any(fields(doc).values())
    assert "Regio (B2)" in words(doc)["E1"] and "Datum (B1)" in words(doc)["E1"]


# ------------------------------------------------------------ lists side by side


def test_the_second_list_of_a_table_has_its_own_rows_and_names(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Patients")
        sheet.write_row("A1", ["By age", "Men", "Women", "By language"], filled)
        ages = [("0 to 17", 40, 41), ("18 to 64", 90, 92), ("65 and over", 30, 37), ("All ages", 160, 170)]
        for row, values in enumerate(ages, 2):
            sheet.write_row(row - 1, 0, values)
        # The names of the second list stand one row further down.
        sheet.write_row("D2", ["Language", "Persons", "Share"], bold)
        for row, (name, count) in enumerate([("Welsh", 110), ("English", 200), ("Other", 20)], 3):
            sheet.write_row(row - 1, 3, [name, count])
            sheet.write_formula(row - 1, 5, f"=E{row}/SUM(E$3:E$5)", None, 0.3)

    said = words(read(tmp_path, build))
    assert said["F3"] == (
        "Share (F3:F5: Welsh, English, Other) = Persons (column E) ÷ sum of Persons (E3:E5: Welsh, English, Other)"
    )


# ------------------------------------------------------------ names of single cells


def test_a_label_names_one_value_and_not_the_next_text(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Formulier")
        sheet.write_row("B3", ["Aantal:", 12])
        sheet.write_row("B5", ["Soort:", "Eik", "Grof"])
        sheet.write_row("B7", ["Prijs:", 30])
        sheet.write_row("B9", ["Som:"])
        sheet.write_formula("C9", "=C3*C7", None, 360)
        sheet.write_row("B11", ["Code:"])
        sheet.write_formula("C11", '=C5&"-"&D5', None, "Eik-Grof")
        # Two labels with their texts in one row, with a gap between them or with colons.
        sheet.write_row("B13", ["Land", "Frankrijk", None, "Streek"])
        sheet.write_formula("F13", "=UPPER(C5)", None, "EIK")
        sheet.write_row("B14", ["Land:", "Spanje", "Streek:"])
        sheet.write_formula("E14", "=UPPER(D5)", None, "GROF")

    said = words(read(tmp_path, build))
    assert said["F13"].startswith("Streek (F13) = ") and said["E14"].startswith("Streek (E14) = ")
    assert said["C9"] == "Som (C9) = Aantal (C3) × Prijs (C7)"
    # `Eik` is the value of `Soort`, not the name of `Grof`.
    assert said["C11"] == "Code (C11) = Soort (C5) & “-” & D5"


def test_figures_below_a_table_do_not_belong_to_its_columns(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Kosten")
        sheet.write_row("A1", ["Stelle", "Miete", "Strom", "Wasser"], bold)
        for row, name in enumerate(["Lager", "Büro", "Laden"], 2):
            sheet.write_row(row - 1, 0, [name, 100 * row, 10 * row, row])
        sheet.write("A6", "Summe")
        sheet.write_formula("C6", "=SUM(C2:C4)", None, 90)
        sheet.write("A7", "Miete je Stelle")
        sheet.write_formula("C7", "=SUM(B2:B4)/3", None, 300)

    said = words(read(tmp_path, build))
    # The sum of a column is still about this column. The other figure only stands below it.
    assert said["C6"] == "Summe · Strom (C6) = sum of Strom (C2:C4: Lager, Büro, Laden)"
    assert said["C7"] == "Miete je Stelle (C7) = sum of Miete (B2:B4: Lager, Büro, Laden) ÷ 3"


def test_a_value_is_not_the_name_of_equal_ones_beside_it(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Visits")
        sheet.write_row("A1", ["Site", "Nurses", "Doctors", "Rate"], bold)
        for row in range(2, 6):
            sheet.write_row(row - 1, 1, [4 * row, 2])
            sheet.write_formula(row - 1, 3, f"=B{row}/C{row}", None, 2 * row)
            sheet.write(row - 1, 0, f"Site {row}")
        # Rows without data and without a name, the second one below an empty row.
        for row in (6, 8):
            sheet.write_row(row - 1, 0, ["N/A", "N/A", "N/A"])
            sheet.write_formula(row - 1, 3, f'=IF(C{row}="N/A","N/A",B{row}/C{row})', None, "N/A")

    said = words(read(tmp_path, build))
    assert said["D6"] == "Rate (D6) = if Doctors (C6) is “N/A”: “N/A”; otherwise Nurses (B6) ÷ Doctors (C6)"
    assert "N/A (" not in said["D8"]


def test_a_title_beside_a_formula(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Cities")
        sheet.write("A1", "Population by city", bold)
        sheet.write_formula("D1", '="As of "&2025', None, "As of 2025")
        sheet.write_row("A2", ["City", "Persons"], bold)
        for row, (name, count) in enumerate([("Arles", 50), ("Nîmes", 150), ("Sète", 44)], 3):
            sheet.write_row(row - 1, 0, [name, count])
        form = book.add_worksheet("Form")
        # An empty result is asked for by the text beside it.
        form.write("A1", "Chosen city")
        form.write_formula("B1", '=IF(Cities!D9="","",Cities!D9)', None, "")
        form.write_row("A2", ["Chosen year", 2025])

    doc = read(tmp_path, build, b"B1")
    (first, *_) = [p for p in doc.chunks if p["kind"] == "row" and p["context"][0] == "Cities"]
    assert first["context"] == ["Cities", "Population by city"]
    assert words(doc)["B1"].startswith("Chosen city (B1) = ")


# ------------------------------------------------------------ what a formula reads


def test_an_input_that_shows_nothing_and_cells_that_are_read_twice(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Invoer")
        sheet.write_row("A1", ["Uren", 8])
        sheet.write("A2", "Toeslag")
        sheet.write("A3", "Loon")
        sheet.write_formula("B3", "=B1*20+IF(B1>7,B2,0)", None, 160)

    (packet,) = [p for p in read(tmp_path, build).chunks if p["kind"] == "formula"]
    assert packet["text"].splitlines()[-1] == "B3: =B1*20+IF(B1>7,B2,0) → 160, from B1 = 8, B2 shows nothing"


def test_the_cell_that_marks_a_pivot_table_is_no_input(tmp_path):
    def build(book, bold, filled):
        pivot = book.add_worksheet("Draaitabel")
        pivot.write_row("A3", ["Rijlabels", "Som van Bedrag"], bold)
        pivot.write_row("A4", ["Noord", 700])
        report = book.add_worksheet("Rapport")
        report.write("A1", "Omzet Noord")
        report.write_formula(
            "B1", '=GETPIVOTDATA("Som van Bedrag",Draaitabel!$A$3,"Regio","Noord")', None, 700
        )

    doc = read(tmp_path, build)
    assert words(doc)["B1"] == (
        "Omzet Noord (B1) = “Som van Bedrag” in the pivot table at Draaitabel!A3 for “Regio” = “Noord”"
    )
    (packet,) = [p for p in doc.chunks if p["kind"] == "formula"]
    assert "Rijlabels" not in packet["text"]


@pytest.mark.parametrize(
    ("formula", "said"),
    [
        # Short enough for all names.
        ("=B2+B3+B4", "Sum (D2) = Salt · Weight (B2) + Pepper · Weight (B3) + Cumin · Weight (B4)"),
        # Too long for them: neighbours in one column are a range.
        ("=" + "+".join(f"B{r}" for r in range(2, 42)), "sum of Weight (B2:B41"),
        # The other way round, or with a gap, they are none.
        ("=" + "+".join(f"B{r}" for r in range(41, 1, -1)), None),
        ("=" + "+".join(f"B{r}" for r in range(2, 42, 2)), None),
    ],
)
def test_a_long_addition_is_a_range(tmp_path, formula, said):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Spices")
        sheet.write_row("A1", ["Spice", "Weight", "Shelf", "Sum"], bold)
        names = ["Salt", "Pepper", "Cumin", *(f"Mixture number {n} from the market" for n in range(4, 41))]
        for row, name in enumerate(names, 2):
            sheet.write_row(row - 1, 0, [name, row, 1])
        sheet.write_formula("D2", formula, None, 9)

    found = words(read(tmp_path, build))["D2"]
    if said is None:
        assert "sum of" not in found
    else:
        assert said in found


def test_dates_that_go_on_are_told_by_their_ends(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Kurse")
        day = book.add_format({"num_format": "dd.mm.yyyy"})
        for left, days in ((0, range(0, 70, 7)), (5, (0, 9, 3, 12))):
            sheet.write_row(0, left, ["Tag", "Kurs", "Doppelt"], bold)
            for row, n in enumerate(days, 2):
                sheet.write_datetime(row - 1, left, dt.datetime(2026, 1, 5) + dt.timedelta(n), day)
                sheet.write(row - 1, left + 1, n + 1)
                letter = "BG"[left > 0]
                sheet.write_formula(row - 1, left + 2, f"={letter}{row}*2", None, 2 * n + 2)

    said = words(read(tmp_path, build))
    assert said["C2"] == "Doppelt (C2:C11: 05.01.2026 to 09.03.2026) = Kurs (column B) × 2"
    # These jump back and forth, so that each of them is told.
    assert said["H2"].startswith("Doppelt (H2:H5: 05.01.2026, 14.01.2026, 08.01.2026, 17.01.2026) = ")


# ------------------------------------------------------------ what stands apart from the header


def test_a_merged_name_takes_the_lines_beside_it_into_the_header(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Flotte")
        sheet.merge_range("A2:A4", "Schiff", filled)
        sheet.merge_range(
            "B2:D2", "Ladung in einem gewöhnlichen Jahr ohne Reparaturen und ohne Streik", filled
        )
        sheet.merge_range("B3:C3", "Nordsee und angrenzende Gewässer", filled)
        sheet.write("D3", "Ostsee", filled)
        sheet.write_row("B4", ["Januar", "Juni", "Januar"], filled)
        for row, name in enumerate(["Emma", "Frieda", "Gesine", "Hanne"], 5):
            sheet.write_row(row - 1, 0, [name, 11 * row, 13 * row, 17 * row])
            sheet.write_formula(row - 1, 4, f"=SUM(B{row}:D{row})", None, 41 * row)
        # Only the first of the three lines is marked.
        sheet.autofilter("A2:D8")

    doc = read(tmp_path, build)
    found = fields(doc)
    assert found["B5"].endswith("Gewässer Januar") and found["C5"].endswith("Gewässer Juni")
    assert found["D8"].endswith("Streik Ostsee Januar")
    # Cut short, the names still tell their columns apart, and no label reaches past its range.
    text = next(p["text"] for p in doc.chunks if p["kind"] == "row")
    header = next(line for line in text.splitlines() if line.startswith("Schiff"))
    assert len(set(header.split(" | "))) == 4
    assert not found["E5"]


def test_a_choice_above_the_names_is_a_table_of_its_own(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Ranking")
        sheet.write_row("A1", ["Pick a year", "2019", "Pick a place", "Oslo"], bold)
        sheet.write_row("A3", ["County", "Value", "Rank", "Change"], bold)
        for row, name in enumerate(["Agder", "Troms", "Vestland", "Viken"], 4):
            sheet.write_row(row - 1, 0, [name, 100 - row, row, 2])
        sheet.freeze_panes(3, 0)

    found = fields(read(tmp_path, build))
    assert [found[c] for c in ("A4", "B5", "C6", "D7")] == ["County", "Value", "Rank", "Change"]


def test_the_value_of_a_label_is_no_name_for_the_number_below_it(tmp_path):
    def build(book, bold, filled):
        sheet = book.add_worksheet("Modell")
        sheet.write_row("A1", ["Anzahl der Läufe", 100])
        sheet.write("A2", "Antithetisch")
        sheet.write("B2", "nein", bold)
        sheet.write("A3", "Zufallszahlen")
        sheet.write_formula("B3", "=B1*4", None, 400)

    said = words(read(tmp_path, build))
    assert said["B3"] == "Zufallszahlen (B3) = Anzahl der Läufe (B1) × 4"


def test_the_words_about_a_picture_are_told_and_its_file_name_is_not(tmp_path):
    import io

    from PIL import Image

    picture = io.BytesIO()
    Image.new("RGB", (8, 8), "red").save(picture, "PNG")

    def build(book, bold, filled):
        sheet = book.add_worksheet("Start")
        sheet.write("A1", "Welcome")
        said = ["Site plan of the harbour", "scan 12.PNG", "", "image001", "學校的校徽"]
        said.append("A picture containing water, outdoor\n\nDescription automatically generated")
        said += [
            "Ein Bild, das Wasser enthält.\n\nAutomatisch generierte Beschreibung",
            "C:\\Bilder\\Hafen von oben",
        ]
        for row, words in enumerate(said):
            options = {"image_data": picture, "description": words}
            sheet.insert_image(6 * row + 2, 2, "a.png", options)

    doc = read(tmp_path, build)
    (packet,) = [p for p in doc.chunks if "Picture" in p["text"]]
    assert packet["text"].split("\n") == [
        "Start",
        "Picture: Site plan of the harbour",
        "",
        "Picture: 學校的校徽",
    ]
    cited = [(c["sheet"], c.get("cell")) for c in packet["evidence"]]
    assert cited == [("Start", "C3"), ("Start", "C27")]
    left_out = ("scan 12", "image001", "outdoor", "Wasser", "von oben")
    assert not any(words in p["text"] for p in doc.chunks for words in left_out)
    assert "harbour" not in doctwill.convert(tmp_path / "book.xlsx")
