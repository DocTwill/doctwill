"""Only rules and dependencies visible to a reader belong in workbook passages."""

import json
import zipfile

import doctwill
import pytest
import xlsxwriter


def update(path, edit):
    with zipfile.ZipFile(path) as z:
        parts = {part: z.read(part) for part in z.namelist()}
    edit(parts)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for part, data in parts.items():
            z.writestr(part, data)


def text(path, kind):
    (doc,) = doctwill.ingest(path)
    return "\n".join(p["text"] for p in doc.chunks if p["kind"] == kind)


@pytest.mark.parametrize("hide", [True, False])
def test_visible_formulas_determine_overview_sources(tmp_path, hide):
    path = tmp_path / "overview.xlsx"
    with xlsxwriter.Workbook(path) as book:
        form = book.add_worksheet("Totals")
        form.write_formula("A1", '=HYPERLINK("#East!B1","Region")', None, "Region")
        form.write_formula("A2", "=East!B1")
        data = book.add_worksheet("East")
        data.write("B1", 44)
        data.add_table("C3:D5", {"name": "Bags", "columns": [{"header": "ID"}, {"header": "Qty"}]})
        book.add_worksheet("Prices").write_formula("A1", "=SUM(Bags[Qty])")
        book.define_name("Inventory", "=East!$B$1")
        book.add_worksheet("Stock").write_formula("A1", "=Inventory")
        external = book.add_worksheet("Old")
        external.write_formula("C3", "=[1]Source!A1")
        if hide:
            external.very_hidden()

    def links(parts):
        xml = "xl/workbook.xml"
        rels = "xl/_rels/workbook.xml.rels"
        parts[xml] = parts[xml].replace(
            b"</sheets>",
            b'</sheets><externalReferences><externalReference r:id="item"/></externalReferences>',
        )
        item = b'<Relationship Id="item" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLink" Target="externalLinks/data.xml"/>'
        parts[rels] = parts[rels].replace(b"</Relationships>", item + b"</Relationships>")
        parts["xl/externalLinks/data.xml"] = b"<externalLink/>"
        parts["xl/externalLinks/_rels/data.xml.rels"] = (
            b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            b'<Relationship Id="x" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/externalLinkPath" Target="old-data.xlsx" TargetMode="External"/></Relationships>'
        )

    update(path, links)
    overview = text(path, "workbook")
    assert ("old-data.xlsx" in overview) != hide
    for name in ["Totals", "Prices", "Stock"]:
        assert any(
            line.startswith(name) and "with values from East" in line for line in overview.splitlines()
        )


@pytest.mark.parametrize("hide", [True, False])
def test_omit_entire_validation_expressions_that_use_hidden_cells(tmp_path, hide):
    path = tmp_path / "input.xlsx"
    with xlsxwriter.Workbook(path) as book:
        form = book.add_worksheet("Entry")
        sheet = book.add_worksheet("Limits")
        sheet.write("A1", 120)
        form.write("J2", 17)
        form.write("J3", 4)
        form.write("K2", 15, book.add_format({"num_format": ";;;"}) if hide else None)
        book.define_name("Threshold", "=Limits!$A$1")
        book.define_name("Computed", "=Threshold*2")
        form.data_validation("A1", {"validate": "custom", "value": "=A1<Computed"})
        form.data_validation("A2", {"validate": "custom", "value": "=COUNTIF(Limits!A1:A5,A2)>0"})
        form.data_validation("A3", {"validate": "list", "source": "=OFFSET(Threshold,0,0,3,1)"})
        for row, ref in [(4, "J2"), (5, "K2"), (6, "Limits!$A$1")]:
            form.data_validation(f"A{row}", {"validate": "decimal", "criteria": "<", "value": "=" + ref})
        form.data_validation("B2:B3", {"validate": "decimal", "criteria": ">", "value": "=J2"})
        form.write_formula("C4", "=Threshold*3", None, 360)
        if hide:
            sheet.hide()
            form.set_column("J:J", None, None, {"hidden": True})
    if hide:

        def hidden(parts):
            xml = "xl/workbook.xml"
            parts[xml] = parts[xml].replace(b'name="Threshold"', b'name="Threshold" hidden="1"')

        update(path, hidden)
    words = text(path, "rule")
    assert words
    if hide:
        assert "A4" in words and "A5" in words and "A6" in words
    for source in ("Computed", "Limits", "Threshold", "J2", "K2", "column J"):
        assert (source in words) != hide, words
    assert "=Threshold*3" in text(path, "formula")


@pytest.mark.parametrize("hide", [True, False])
def test_partly_hidden_lists_do_not_claim_to_be_complete(tmp_path, hide):
    path = tmp_path / "choices.xlsx"
    with xlsxwriter.Workbook(path) as book:
        form = book.add_worksheet("Orders")
        sheet = book.add_worksheet("Choices")
        sheet.write_column("A1", ["Colour", "Ruby", "Blue", "Ochre", "Lime"])
        book.define_name("Colours", "=Choices!$A$2:$A$5")
        form.write_row("D2", ["S", "M", "L"])
        form.data_validation("A1", {"validate": "list", "source": "=Colours"})
        form.data_validation("A2", {"validate": "list", "source": "=$D$2:$F$2"})
        if hide:
            sheet.set_row(1, None, None, {"hidden": True})
            sheet.set_row(3, None, None, {"hidden": True})
            form.set_column("E:E", None, None, {"hidden": True})
    assert "Colours (Choices!A2:A5)" in text(path, "workbook")
    rules = text(path, "rule")
    if hide:
        assert "Blue, Lime, …" in rules and "S, L, …" in rules
        assert "Ruby" not in rules and "Ochre" not in rules
    else:
        assert "Ruby, Blue, Ochre, Lime" in rules and "S, M, L" in rules
        assert "…" not in rules


@pytest.mark.parametrize("hide", [True, False])
def test_validation_switches_and_nonblocking_alerts(tmp_path, hide):
    path = tmp_path / "messages.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Entry")
        sheet.write("B1", 44)
        sheet.data_validation(
            "A1",
            {
                "validate": "list",
                "source": ["A", "B"],
                "show_error": not hide,
                "error_message": "Choose one",
                "input_message": "First hint",
            },
        )
        sheet.data_validation(
            "A2", {"validate": "any", "input_message": "Second hint", "show_input": not hide}
        )
        for n, style in enumerate(("warning", "information"), 3):
            sheet.data_validation(
                f"A{n}",
                {
                    "validate": "list",
                    "source": ["C", "D"],
                    "error_type": style,
                    "error_message": "Check this",
                },
            )
    if hide:

        def disable(parts):
            xml = "xl/worksheets/sheet1.xml"
            parts[xml] = parts[xml].replace(b"<dataValidations ", b'<dataValidations disablePrompts="1" ')

        update(path, disable)
    rules = text(path, "rule")
    assert "require confirmation" in rules and "after a notice" in rules
    assert "Check this" in rules
    for word in ("Choose one", "First hint", "Second hint"):
        assert (word in rules) != hide, rules
    if hide:
        (doc,) = doctwill.ingest(path)
        assert "First hint" not in json.dumps([p.units for p in doc.chunks])


def test_count_only_visible_chart_sheets(tmp_path):
    path = tmp_path / "diagrams.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Input")
        sheet.write_column("A1", [11, 20])
        for title, visible in [("First", True), ("Second", False)]:
            chart = book.add_chart({"type": "line"})
            chart.add_series({"values": "=Input!$A$1:$A$2"})
            chart.set_title({"name": title + " trend"})
            tab = book.add_chartsheet(title)
            tab.set_chart(chart)
            if not visible:
                tab.hide()
    overview = text(path, "workbook")
    assert "2 sheets" in overview and "First: 1 chart: First trend" in overview
    assert "Second" not in overview
