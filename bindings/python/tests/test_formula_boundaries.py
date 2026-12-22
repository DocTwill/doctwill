"""A heading or a group label is usable only while the records still support it."""

import doctwill
import pytest
import xlsxwriter


def words(path):
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    return {
        f["cell"]: f["words"] for p in doc.chunks if p["kind"] == "formula" for f in p["program"]["formulas"]
    }


@pytest.mark.parametrize("kind", ["title", "header", "second", "note"])
@pytest.mark.parametrize("same", [True, False])
def test_section_breaks_require_the_same_record_columns(tmp_path, kind, same):
    path = tmp_path / "measurements.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Feld")
        b = book.add_format({"bold": True})
        if kind == "title":
            s.merge_range("A1:C1", "Saatgut", b)
        elif kind == "header":
            s.merge_range("B1:C1", "Bestand", b)
        elif kind == "second":
            s.write_row("B1", ["Vorjahr", "Dieses Jahr"], b)
        else:
            s.merge_range("B10:C10", "Die Zahlen sind gerundet.")
        s.write_row("A2", ["Sorte", "Anzahl", "Preis"], b)
        for i, k in enumerate(["Hafer", "Mais", "Roggen"], 3):
            s.write_row(i, 0, [k, i, 2 * i])
        s.write("A8", "Später" if same else "Mittlerer Preis")
        s.write_formula("B8", "=AVERAGE(C4:C6)", None, 8)
        if same:
            s.write("C8", 5)
        s.write_column("F1", list(range(12)))
    subject, body = words(path)["B8"].split(" = ")
    assert ("Anzahl" in subject) == same
    assert "Preis" in body


@pytest.mark.parametrize("gap", [False, True])
@pytest.mark.parametrize("bold", [False, True])
@pytest.mark.parametrize("equal", [False, True])
def test_words_between_measurements_do_not_imply_a_new_header(tmp_path, gap, bold, equal):
    path = tmp_path / "air.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Air")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["Station", "Wind", "Rain", "Total"], b)
        s.write_row("A2", ["North", 10, 12])
        s.write_row("A3", ["East", 7, 10])
        r = 4 + gap
        s.write_row(
            r - 1, 0, ["Middle", "Missing", "Missing" if equal else "Unavailable"], b if bold else None
        )
        for j, k in enumerate(["West", "South", "Hill"], r + 1):
            s.write_row(j - 1, 0, [k, j, j + 1])
            s.write_formula(j - 1, 3, f"=B{j}+C{j}*{j}", None, j)
    subject, body = words(path)[f"D{r + 2}"].split(" = ")
    assert "South" in subject
    if equal and not gap:
        assert "Wind" in body and "Rain" in body
    elif not equal and (gap or bold):
        assert "Missing" in body and "Unavailable" in body
    else:
        assert all(label not in body for label in ["Wind", "Rain", "Missing", "Unavailable"])


@pytest.mark.parametrize("extra", ["group", "units"])
def test_a_local_heading_with_a_second_line_stops_the_previous_heading(tmp_path, extra):
    path = tmp_path / "stacked.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Locations")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["Parts", "Count", "Price"], b)
        s.write_row("B2", ["pieces", "EUR"])
        for i, k in enumerate(["Knob", "Bolt", "Screw"], 2):
            s.write_row(i, 0, [k, i, i * 3])
        s.write_row("A7", ["Station", "Visitors", "Days"])
        if extra == "units":
            s.write_row("B8", ["people", "days"])
        else:
            s.write("A8", "South")
        for i, k in enumerate(["La Paz", "Salta", "Puno"], 8):
            s.write_row(i, 0, [k, i, i + 10])
        s.write("A12", "Total")
        s.write_formula("B12", "=SUM(B9:B11)", None, 27)
        s.write_column("F1", list(range(20)))
    assert "Count" not in words(path)["B12"]


def test_record_key_moving_to_another_column_ends_the_header(tmp_path):
    path = tmp_path / "moved.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Market")
        b = book.add_format({"bold": True})
        s.write_row("A1", ["ID", "Plant", "Water", "Cost"], b)
        for i, k in enumerate(["Basil", "Dill", "Mint"], 1):
            s.write_row(i, 0, [i, k, 5, 10])
        for i, k in enumerate(["Rent", "Tax", "Travel"], 4):
            s.write_row(i, 0, [k, 10, 20])
        s.write("A8", "All")
        for c in ("B", "C"):
            s.write_formula(f"{c}8", f"=SUM({c}5:{c}7)", None, 42)
    assert all(label not in words(path)["B8"] for label in ("Plant", "Water"))


def test_a_statistic_beside_the_list_does_not_belong_to_the_nearest_record(tmp_path):
    path = tmp_path / "survey.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Basin")
        s.write_row(
            "A1", ["Lake", "Depth", "Figures", "Rank", "Change", "Share"], book.add_format({"bold": True})
        )
        for i, k in enumerate(["Po", "Riva", "Sena", "Tajo"], 1):
            s.write_row(i, 0, [k, i * 2])
        s.write_formula("C2", "=AVERAGE(B2:B5)", None, 5)
        s.write_formula("C3", "=MAX(B2:B5)", None, 8)
        s.write_formula("C4", "=C3/C2", None, 1.6)
        s.write_formula("D3", "=RANK(B3,B2:B5)", None, 3)
        s.write_formula("E4", "=B4-B3", None, 2)
        s.write_formula("F5", "=B5/SUM(B2:B5)", None, 0.4)
    found = words(path)
    for row in range(2, 5):
        assert "· Figures" not in found[f"C{row}"]
    assert "Riva" in found["D3"].split(" = ")[0]
    assert "Sena" in found["E4"].split(" = ")[0]
    assert "Tajo" in found["F5"].split(" = ")[0]


@pytest.mark.parametrize(
    "values",
    [
        ["On hold", "", "Dry", "", "Check"],
        ["kg", "kg", "g", "kg", "kg"],
        ["Maple", "Oak", "Ash", "Pine", "Elm"],
        [20, "late", 17, "n/a", 14],
    ],
)
def test_words_with_their_own_field_do_not_displace_the_item(tmp_path, values):
    path = tmp_path / "remarks.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Goods")
        s.write_row("A1", ["Species", "Volume", "Note", "Price", "Amount"], book.add_format({"bold": True}))
        for r, (label, v) in enumerate(zip(["Fir", "Birch", "Poplar", "Larch", "Cedar"], values), 2):
            s.write_row(r - 1, 0, [label, r, v, r * 2])
            s.write_formula(r - 1, 4, f"=B{r}*D{r}+{r}", None, 100)
    sentences = words(path)
    for r, label in enumerate(["Fir", "Birch", "Poplar", "Larch", "Cedar"], 2):
        assert f"{label} · Amount" in sentences[f"E{r}"]


def test_repeated_heads_support_two_lists_even_without_a_gap(tmp_path):
    path = tmp_path / "lists.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Bilan")
        s.write_row("A1", ["Actif", "EUR", "Part", "Passif", "EUR", "Part"], book.add_format({"bold": True}))
        for r, (left, right) in enumerate(
            [("Local", "Dettes"), ("Machines", "Impôt"), ("Véhicules", "Salaires"), ("Achats", "Banque")], 2
        ):
            s.write_row(r - 1, 0, [left, 100, r, right, 50])
            s.write_formula(r - 1, 5, f"=E{r}*{r}", None, r * 50)
    sentences = words(path)
    assert "Impôt" in sentences["F3"] and "Machines" not in sentences["F3"]


def test_a_range_never_displays_a_single_incomplete_label(tmp_path):
    path = tmp_path / "totals.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Kosten")
        s.write_row("A1", ["Büro", "Licht", None, "Miete"], book.add_format({"bold": True}))
        for r, name in enumerate(["Bern", "Luzern", "Genf"], 1):
            s.write_row(r, 0, [name, 2, 4, 8])
        s.write("A5", "Gesamt")
        for c in "BCD":
            s.write_formula(f"{c}5", f"=SUM({c}2:{c}4)", None, 10)
    subject = words(path)["B5"].split(" = ")[0]
    assert "B5:D5" in subject
    assert ("Licht" not in subject and "Miete" not in subject) or "and more" in subject


def test_numbering_does_not_displace_the_first_column_of_words(tmp_path):
    path = tmp_path / "numbers.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Volumes")
        sheet.write_row("A1", ["No.", "City", "Unit", "Total"], book.add_format({"bold": True}))
        for r, name in enumerate(["Tirana", "Bari", "Brno", "Varna"], 2):
            sheet.write_row(r - 1, 0, [r, name, 7])
            sheet.write_formula(r - 1, 3, f"=C{r}*{r}", None, 7 * r)
    assert "Bari" in words(path)["D3"]


def test_plain_limits_have_their_own_headings_beside_a_bold_class_column(tmp_path):
    path = tmp_path / "limits.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Batches")
        bold = book.add_format({"bold": True})
        s.write_row("A3", ["Batch", "Lot", "Weight", "Length", "Cost", "Count", "Band"], bold)
        s.write_row("I3", ["Minimum", "Maximum", "Band"])
        for i, amount in enumerate([150, 270, 70, 90]):
            s.write_row(i + 3, 0, [f"Batch {i}", 20, 3, 6, 2, amount])
            s.write_row(i + 3, 8, [100 * i + 1, 100 * (i + 1), f"Group {i + 1}"])
            s.write_formula(
                i + 3,
                6,
                f"=IF(F{i + 4}<=$J$4,$K$4,IF(F{i + 4}<=$J$5,$K$5,$K$6))",
                None,
                f"Group {(amount - 1) // 100 + 1}",
            )
        s.write_formula("A10", "=I4+J4", None, 101)
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok"
    formula = next(
        f
        for p in doc.chunks
        if p["kind"] == "formula"
        for f in p["program"]["formulas"]
        if f["cell"] == "A10"
    )
    assert [(i["range"], i.get("name"), i.get("value")) for i in formula["inputs"]] == [
        ("I4", "Minimum", "1"),
        ("J4", "Maximum", "100"),
    ]
    assert "Group 2" not in formula["words"]


@pytest.mark.parametrize("merged", [False, True])
def test_a_styled_form_title_and_a_single_code_end_the_previous_heading(tmp_path, merged):
    path = tmp_path / "form.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Regions")
        codes = book.add_worksheet("Codes")
        codes.write_row("A1", ["West", "SW"])
        codes.write_row("A2", ["East", "SE"])
        b = book.add_format({"bold": True})
        s.write("G4", "Which region?", b)
        s.write_formula("H4", '=VLOOKUP("West",Codes!A1:B2,2,FALSE)', None, "SW")
        s.write("G5", "Regional selection", b)
        s.write_formula("G6", "=RIGHT(G9,3)", None, "321")
        if merged:
            for column in "GHI":
                s.merge_range(f"{column}7:{column}8", "", b)
        s.write_formula("G7", '=IF(G4="","Choose region","Choose site")', None, "Choose site")
        s.write_formula("H7", '="Days"', None, "Days")
        s.write("I7", "Position")
        s.write_row("G9", ["Site 321", "Monday", "North"])
    found = words(path)
    assert [found[cell].split(" = ")[0] for cell in ("G6", "G7", "H7")] == [
        "G6 (below “Regional selection”)",
        "G7 (below “Regional selection”)",
        "Choose site (H7)",
    ]


@pytest.mark.parametrize("merged", [False, True])
@pytest.mark.parametrize("same", [False, True])
def test_a_text_column_turning_numeric_ends_the_header_across_a_gap(tmp_path, merged, same):
    path = tmp_path / "stations.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Stations")
        bold = book.add_format({"bold": True})
        s.write_row("A1", ["Station", "Wind", "Note", "Rain", "Score"], bold)
        s.merge_range("A2:E2", "North", bold)
        for r in range(3, 7):
            s.write_row(r - 1, 0, [f"Site {r}", 2, "clear", 5])
            s.write_formula(f"E{r}", f"=B{r}+D{r}*{r}", None, 2 + 5 * r)
        if merged:
            s.merge_range("A8:E8", "South", bold)
        for r in range(9, 13):
            s.write_row(r - 1, 0, [f"Point {r}", 4, "dry" if same else 8, 7])
            s.write_formula(f"E{r}", f"=B{r}+D{r}*{r}", None, 4 + 7 * r)
        # Another list keeps the intervening rows in the same block.
        s.write_row("H1", ["City", "Population"], bold)
        for r in range(2, 15):
            s.write_row(r - 1, 7, [f"Place {r}", r])
    found = words(path)
    assert "Wind" in found["E4"]
    assert "Point 10" in found["E10"]
    for name in ("Wind", "Rain", "Score"):
        assert (name in found["E10"]) == same


@pytest.mark.parametrize("gap", [0, 1, 2])
def test_a_summary_next_to_an_unheaded_list_has_no_record_name(tmp_path, gap):
    path = tmp_path / "temperatures.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Temperatures")
        for r, name in enumerate(["Hill", "Valley", "Bay", "Cliff"], 1):
            s.write_row(r - 1, 0, [name, 10 * r, r])
        column = "DEF"[gap]
        s.write_formula(f"{column}2", "=AVERAGE(B1:B4)", None, 25)
        s.write_formula(f"{column}3", "=MAX(B1:B4)", None, 40)
        s.write("H1", "Mean")
        s.write_formula("I1", "=AVERAGE(B1:B4)", None, 25)
        s.write("A6", "Highest")
        s.write_formula("B6", "=MAX(B1:B4)", None, 40)
    sentences = words(path)
    for row in (2, 3):
        cell = f"{column}{row}"
        assert sentences[cell].split(" = ")[0] == cell
    assert "Mean" in sentences["I1"].split(" = ")[0]
    assert "Highest" in sentences["B6"].split(" = ")[0]
