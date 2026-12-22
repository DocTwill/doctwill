"""The addresses and values in formula packets have to agree with the workbook."""

import json
import zipfile

import doctwill
import xlsxwriter


def edit(path, part, old, new):
    with zipfile.ZipFile(path) as src:
        parts = {p: src.read(p) for p in src.namelist()}
    assert old in parts[part]
    parts[part] = parts[part].replace(old, new)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as dst:
        for name, contents in parts.items():
            dst.writestr(name, contents)


def formulas(path, sheet):
    (doc,) = doctwill.ingest(path)
    packets = [p for p in doc.chunks if p["kind"] == "formula" and p["context"][0] == sheet]
    assert packets, doc.warnings
    return {f["cell"]: f for p in packets for f in p.get("program", {}).get("formulas", [])}, packets


def test_named_references_follow_the_caller_on_each_relative_axis(tmp_path):
    path = tmp_path / "invoice.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Frais")
        rates = book.add_worksheet("L'été")
        rates.write("C1", "Cost")
        rates.write("C4", 3.5)
        rates.write("D1", 13)
        rates.write("E5", 22)
        book.define_name("UnitPrice", "='L''été'!$C1")
        book.define_name("Coefficient", "='L''été'!A$1")
        book.define_name("Next", "='L''été'!B2")
        book.define_name("Block", "='L''été'!$C$1:$C1")
        book.define_name("Fixed", "='L''été'!$C$4")
        sheet.write_formula("D4", "=UnitPrice+Coefficient+Next+SUM(Block)")
        sheet.write_formula("F2", "=Fixed")
        sheet.write_formula("B8", "=UnitPrice")
        sheet.write_formula("B9", "=UnitPrice")
    found, packets = formulas(path, "Frais")
    items = found["D4"]["inputs"]
    assert [(x["range"], x.get("value")) for x in items] == [
        ("C4", "3.5"),
        ("D1", "13"),
        ("E5", "22"),
        ("C1:C4", None),
    ]
    assert "UnitPrice ('L''été'!C4)" in found["D4"]["words"]
    assert found["F2"]["inputs"][0]["value"] == "3.5"
    assert found["B8"]["range"] == "B8:B9"
    assert "C8)" not in found["B8"]["words"]
    assert "'L''été'!C4 = 3.5" in packets[0]["text"]


def test_a_hidden_name_never_discloses_its_target_or_chain(tmp_path):
    path = tmp_path / "hidden.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Front")
        data = book.add_worksheet("Source")
        data.write_formula("J8", "=4567+123", None, 4690)
        data.write_formula("J9", "=2*11", None, 22)
        book.define_name("Private", "=Source!$J$8")
        book.define_name("PrivateNumber", "=129.45")
        book.define_name("Price", "=Source!$J$9")
        book.define_name("Front!Price", "=Source!$J$8")
        sheet.write_formula("A1", "=Private+PrivateNumber+front!Price", None, 0)
    for key in (b'name="Private"', b'name="PrivateNumber"', b'localSheetId="0"'):
        edit(path, "xl/workbook.xml", key, key + b' hidden="1"')
    found, packets = formulas(path, "Front")
    assert [i.get("hidden") for i in found["A1"]["inputs"]] == [True] * 3
    data = json.dumps([dict(p) for p in packets] + [p.units for p in packets])
    # The digest of the file can have these digits by chance.
    data = data.replace(packets[0]["document"]["sha256"], "")
    for word in ("J8", "J9", "4690", "4567", "129.45", "Source"):
        assert word not in data


def test_hidden_formulas_stay_private_when_their_cells_show_nothing(tmp_path):
    path = tmp_path / "private.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Checks")
        s.protect()
        secret = book.add_format({"hidden": True, "num_format": "0;-0;;@"})
        s.write_formula("A1", "=IF(10453,0,1)", secret, 0)
        s.write_formula("B2", '=IF(7985,"","a")', secret, "")
        s.write_formula("C9", '=IF(28719,"","b")', secret, "")
    for cell in ("B2", "C9"):
        key = f'<c r="{cell}"'.encode()
        edit(path, "xl/worksheets/sheet1.xml", key, key + b' t="str"')
    (doc,) = doctwill.ingest(path)
    assert not any(p["kind"] == "formula" for p in doc.chunks)
    assert not doctwill.load(path, include_formulas=True).metadata["formulas"]


def test_structured_inputs_use_table_bounds_and_follow_calculated_columns(tmp_path):
    path = tmp_path / "orders.xlsx"
    with xlsxwriter.Workbook(path) as book:
        calc = book.add_worksheet("Output")
        sheet = book.add_worksheet("Data")
        sheet.add_table(
            "B3:D7",
            {
                "name": "Orders",
                "total_row": True,
                "columns": [{"header": s} for s in ["Count", "It's #1", "Amount"]],
            },
        )
        for n in range(4, 7):
            sheet.write_row(n - 1, 1, [n, 5])
            sheet.write_formula(n - 1, 3, "=Orders[[#This Row],[Count]]*[@[It''s '#1]]", None, 5 * n)
        sheet.write("D7", 75)
        calc.write_formula("B1", "=SUM(orders[Amount])")
        calc.write_formula("B2", "=Orders[[#Totals],[Amount]]")
        calc.write_formula("B3", "=Orders[[#Headers],[Amount]]")
        calc.write_formula("B4", "=SUM(Orders[[#Data],[#Totals],[Amount]])")
        calc.write_formula("B5", "=SUM(Orders[[#All],[Count]:[Amount]])")
        calc.write_formula("B6", "=SUM(Orders[Unknown])")
        calc.write_formula("B7", "=SUM(Orders[It''s '#1])")
    found, packets = formulas(path, "Output")
    assert [found[c]["inputs"][0]["range"] for c in ("B1", "B2", "B3", "B4", "B5", "B7")] == [
        "D4:D6",
        "D7",
        "D3",
        "D4:D7",
        "B3:D7",
        "C4:C6",
    ]
    assert found["B2"]["inputs"][0]["value"] == "75"
    assert found["B3"]["inputs"][0]["value"] == "Amount"
    assert not any(i.get("range") for i in found["B6"].get("inputs", []))
    assert any("Data!D4:D6" in p["text"] and " × " in p["text"] for p in packets)
    own, _ = formulas(path, "Data")
    assert [(i["sheet"], i["range"], i["value"]) for i in own["D4"]["inputs"]] == [
        ("Data", "B4", "4"),
        ("Data", "C4", "5"),
    ]


def test_hidden_structured_inputs_keep_only_what_the_formula_says(tmp_path):
    path = tmp_path / "covered.xlsx"
    with xlsxwriter.Workbook(path) as book:
        data = book.add_worksheet("Base")
        data.add_table("C2:D4", {"name": "Parts", "columns": [{"header": "Type"}, {"header": "Rate"}]})
        data.write_column("D3", [4147, 9827])
        data.set_column("D:D", None, None, {"hidden": True})
        sheet = book.add_worksheet("Total")
        sheet.write_formula("A1", "=SUM(Parts[Rate])", None, 7)
        sheet.write_formula("A3", "=SUM('[1]Base'!Parts[Type])", None, 8)
    found, packets = formulas(path, "Total")
    assert found["A1"]["inputs"][0]["hidden"] is True
    assert "Rate" not in found["A1"]["words"]
    assert not any("range" in i for i in found["A3"].get("inputs", []))
    # The digest of the file can have these digits by chance.
    data = json.dumps([dict(p) for p in packets]).replace(packets[0]["document"]["sha256"], "")
    assert not any(x in data for x in ("4147", "9827", "D3:D4"))


def test_hidden_names_are_not_resolved_in_validation_or_overviews(tmp_path):
    path = tmp_path / "rules.xlsx"
    with xlsxwriter.Workbook(path) as book:
        front = book.add_worksheet("Review")
        lists = book.add_worksheet("Lists")
        secret = book.add_worksheet("Off")
        secret.hide()
        front.write("A1", "Region")
        front.write("A2", "North")
        lists.write("A1", "Options")
        lists.write("J12", "Private choice")
        front.write("C2", 2468, book.add_format({"num_format": ";;;"}))
        front.write_comment("C2", "Private note")
        front.data_validation("A2", {"validate": "list", "source": "=PrivateList"})
        front.data_validation("C2", {"validate": "list", "source": ["Private rule"]})
        book.define_name("PrivateList", "=Lists!$J$12")
        book.define_name("Off!LocalList", "=Lists!$J$12")
        book.define_name("Masked", "=Review!$C$2")
    edit(path, "xl/workbook.xml", b'name="PrivateList"', b'name="PrivateList" hidden="1"')
    (doc,) = doctwill.ingest(path)
    told = "\n".join(p["text"] for p in doc.chunks if p["kind"] in {"rule", "workbook", "note"})
    assert "hides" in told
    for secret in ("J12", "LocalList", "Masked", "Private choice", "Private note", "Private rule"):
        assert secret not in told


def test_a_spill_is_one_formula_even_when_each_cell_has_a_value(tmp_path):
    path = tmp_path / "spill.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Results")
        s.write_row("A1", ["ID", "Weight", "Sorted"], book.add_format({"bold": True}))
        for r in range(1, 101):
            s.write_row(r, 0, [f"Part {r}", 101 - r])
        s.write_dynamic_array_formula("C2:C101", "=_xlfn._xlws.SORT(B2:B101)", None, 1)
        for r in range(2, 101):
            s.write(r, 2, r)
        s.write_formula("D2", "=B2+1")
        s.write_formula("D3", "=B3+1")
    found, packets = formulas(path, "Results")
    assert set(found) == {"C2", "D2"}
    assert found["C2"]["range"] == "C2:C101" and found["D2"]["range"] == "D2:D3"
    assert "Part " not in found["C2"]["words"].split(" = ")[0]
    assert "B2:B101" in found["C2"]["words"]
    assert sum(p["text"].count("=SORT(") for p in packets) == 1
    (doc,) = doctwill.ingest(path)
    rows = [p for p in doc.chunks if p["kind"] == "row"]
    assert (
        sum(
            f["expression"].endswith("SORT(B2:B101)")
            for p in rows
            for f in p.get("program", {}).get("formulas", [])
        )
        == 1
    )
    assert any(
        c["cell"] == "C101" and c["value"] == "100" and c["value_source"] == "cached"
        for p in rows
        for c in p["data"]["cells"]
    )


def test_only_a_visible_array_anchor_can_supply_an_expression(tmp_path):
    path = tmp_path / "anchor.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Array")
        sheet.write_array_formula("B1:C2", "{=98173*A1:A2}", None, 1)
        sheet.set_row(0, None, None, {"hidden": True})
        sheet.write("B2", 7)
        sheet.write("C2", 8)
        sheet.write_array_formula("B4:C5", "{=A4:A5*2}", None, 2)
        sheet.write("C5", 9)
        target = book.add_worksheet("View")
        target.write_formula("A1", "=Array!C5+Array!C2", None, 17)
    found, packets = formulas(path, "Array")
    assert set(found) == {"B4"}
    assert found["B4"]["range"] == "B4:C5"
    assert "98173" not in str([dict(p) for p in packets])
    _, view = formulas(path, "View")
    assert "Array!B4:C5" in view[0]["text"]
    assert "98173" not in view[0]["text"]
    assert "98173" not in str(doctwill.load(path, include_formulas=True).metadata["formulas"])


def test_shared_formulas_move_but_orphans_have_no_invented_template(tmp_path):
    path = tmp_path / "shared.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Calc")
        for n in range(1, 4):
            sheet.write_formula(f"B{n}", f"=A{n}*2", None, n)
    part = "xl/worksheets/sheet1.xml"
    edit(path, part, b"<f>A1*2</f>", b'<f t="shared" si="1" ref="B1:B2">A1*2</f>')
    edit(path, part, b"<f>A2*2</f>", b'<f t="shared" si="1"/>')
    edit(path, part, b"<f>A3*2</f>", b'<f t="shared" si="2"/>')
    found, packets = formulas(path, "Calc")
    assert set(found) == {"B1"} and found["B1"]["range"] == "B1:B2"
    assert "B2: =A2*2" in packets[0]["text"]
    (doc,) = doctwill.ingest(path)
    assert doc.status == "partial" and any("template" in w for w in doc.warnings)


def test_picture_descriptions_can_be_one_word(tmp_path):
    import io

    from PIL import Image

    path = tmp_path / "drawing.xlsx"
    picture = io.BytesIO()
    Image.new("RGB", (8, 8), "green").save(picture, "PNG")
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Route")
        for r, word in enumerate(
            ["Logo", "Organigramm", "Flowchart", "image001", "scan.png", "/tmp/private"]
        ):
            s.insert_image(4 * r, 0, "a.png", {"image_data": picture, "description": word})
    (doc,) = doctwill.ingest(path)
    text = "\n".join(p["text"] for p in doc.chunks)
    for word in ("Logo", "Organigramm", "Flowchart"):
        assert "Picture: " + word in text
    assert not any(w in text for w in ("image001", "scan.png", "private"))


def test_lookups_only_claim_a_match_in_the_same_row_or_column_when_proven(tmp_path):
    path = tmp_path / "find.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Lookup")
        s.write_row("A1", ["Customer", "City", "Amount"], book.add_format({"bold": True}))
        s.write_row("A2", ["A", "Paris", 20])
        s.write_row("A3", ["B", "Nice", 27])
        s.write_row("A4", ["C", "Metz", 30])
        s.write("G2", False)
        for r, expr in enumerate(
            [
                "INDEX(C3:C4,MATCH(F2,A2:A3,0))",
                "_xlfn.XLOOKUP(F2,A2:A3,C3:C4)",
                "SUMIF(A2:A3,F2,C3:C4)",
                "VLOOKUP(F2,A2:C4,3,G2)",
                "VLOOKUP(F2,A2:C4,3,0.0)",
                "VLOOKUP(F2,A2:C4,3,1)",
                "INDEX(C2:C4,MATCH(F2,A2:A4,0))",
                "VLOOKUP(F2,B1:D9,4294967296,0)",
                "SUMIFS(C3:C4,A2:A3,F2)",
                "INDEX(C3:D3,MATCH(F2,A2:B2,0))",
            ],
            10,
        ):
            s.write_formula(f"E{r}", "=" + expr)
    found, _ = formulas(path, "Lookup")
    words = {int(k[1:]): f["words"] for k, f in found.items()}
    for row in (10, 11, 12, 13, 18, 19):
        assert " where " not in words[row] and "last entry" not in words[row]
    assert " where " in words[14] and " where " in words[16]
    assert "last entry" in words[15]
    assert "4294967296" in words[17]


def test_adjacent_copies_share_an_entry_only_with_equal_result_shapes(tmp_path):
    path = tmp_path / "copies.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Copies")
        for row in range(2, 10):
            s.write(f"A{row}", "red,blue,green")
            s.write_array_formula(f"B{row}:B{row}", "{=LEN(A" + str(row) + ")}", None, 14)
            end = "F" if row < 8 else "E"
            s.write_dynamic_array_formula(f"D{row}:{end}{row}", f'=_xlfn.TEXTSPLIT(A{row},",")', None, "red")
            s.write(f"E{row}", "blue")
            if end == "F":
                s.write(f"F{row}", "green")
        s.write_array_formula("H1:H2", "{=A1:A2}", None, 1)
        s.write_array_formula("H3:H4", "{=A3:A4}", None, 2)
        s.write_array_formula("I1:I2", "{=B1:B2}", None, 1)
        s.write_array_formula("I3:I4", "{=B3:B4}", None, 2)
    found, _ = formulas(path, "Copies")
    assert {cell: f["range"] for cell, f in found.items()} == {
        "B2": "B2:B9",
        "D2": "D2:F7",
        "D8": "D8:E9",
        "H1": "H1:I4",
    }


def test_keep_ranges_in_concat_and_whitespace_in_text_constants(tmp_path):
    path = tmp_path / "text.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Input")
        s.write("A1", "x")
        s.write("A2", "y")
        s.write_formula("C1", "=CONCAT(A1:A2)")
        s.write_formula("C2", '=A1&"\n"&A2')
        s.write_formula("C3", '=A1&"\t"&A2')
        s.write_formula("C4", '=A1=" East  Coast "')
    words, _ = formulas(path, "Input")
    assert "CONCAT(" in words["C1"]["words"]
    assert "line break" in words["C2"]["words"] and "tab" in words["C3"]["words"]
    assert "“ East  Coast ”" in words["C4"]["words"]


def test_table_and_name_lookups_require_aligned_areas(tmp_path):
    path = tmp_path / "areas.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Sales")
        s.add_table("A1:B4", {"name": "Amounts", "columns": [{"header": "Type"}, {"header": "Cost"}]})
        book.define_name("Kinds", "=Sales!$A$2:$A$4")
        book.define_name("Costs", "=Sales!$B$2:$B$4")
        book.define_name("Later", "=Sales!$B$3:$B$5")
        s.write_formula("D1", '=SUMIF(Amounts[Type],"x",Amounts[Cost])')
        s.write_formula("D2", '=SUMIF(Kinds,"x",Costs)')
        s.write_formula("D3", '=SUMIF(Kinds,"x",Later)')
        s.write_formula("D4", '=SUMIF(Amounts[Type],"x",Amounts[[#All],[Cost]])')
    found, _ = formulas(path, "Sales")
    assert all(" where " in found[k]["words"] for k in ("D1", "D2"))
    assert all(" where " not in found[k]["words"] for k in ("D3", "D4"))


def test_shared_formula_translation_preserves_quoted_names_and_text(tmp_path):
    path = tmp_path / "quarters.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Calc")
        sheet.write_formula("C2", "=1")
        sheet.write_formula("C3", "=2")
    part = "xl/worksheets/sheet1.xml"
    template = """'Q1'!B2+SUM(Parts[Q1])+單價A1+N("D5")+A1048576+$A$7"""
    edit(path, part, b"<f>1</f>", f'<f t="shared" si="3" ref="C2:C3">{template}</f>'.encode())
    edit(path, part, b"<f>2</f>", b'<f t="shared" si="3"/>')
    entries = doctwill.load(path, include_formulas=True).metadata["formulas"]
    assert entries[1]["formula"] == """='Q1'!B3+SUM(Parts[Q1])+單價A1+N("D5")+A1+$A$7"""


def test_the_master_of_a_shared_formula_can_follow_an_overwritten_cell(tmp_path):
    path = tmp_path / "shared.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Calc")
        sheet.write("B2", 99)
        for i, cell in enumerate(["C2", "D2", "B3"], 1):
            sheet.write_formula(cell, f"={i}")
    part = "xl/worksheets/sheet1.xml"
    edit(path, part, b"<f>1</f>", b'<f t="shared" si="0" ref="B2:D9">B1+$A2+E$2</f>')
    for digit in ("2", "3"):
        edit(path, part, f"<f>{digit}</f>".encode(), b'<f t="shared" si="0"/>')
    entries = doctwill.load(path, include_formulas=True).metadata["formulas"]
    assert {e["cell"]: e["formula"] for e in entries} == {
        "C2": "=B1+$A2+E$2",
        "D2": "=C1+$A2+F$2",
        "B3": "=A2+$A3+D$2",
    }
    found, packets = formulas(path, "Calc")
    assert "B3" in found and found["B3"]["expression"] == "=A2+$A3+D$2"
    assert "D2: =C1+$A2+F$2" in "\n".join(p["text"] for p in packets)
