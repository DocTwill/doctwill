"""Byte-level controls for the spreadsheet question generator."""

import io
import tempfile
import unittest
from pathlib import Path
from zipfile import ZipFile

if __package__:
    from . import sheets as qa
else:
    import sheets as qa


def package(parts):
    out = io.BytesIO()
    with ZipFile(out, "w") as z:
        for name, data in parts.items():
            z.writestr(name, data)
    return out.getvalue()


class SheetEvidence(unittest.TestCase):
    def test_xlsx_storage_formula_visibility_and_scoped_chart(self):
        data = package(
            {
                "xl/workbook.xml": """<workbook xmlns:r="urn:r"><sheets>
                <sheet name="Orders" r:id="r4"/><sheet name="Costs" r:id="r3" state="veryHidden"/>
                <sheet name="Trend" r:id="r2"/></sheets>
                <definedNames><definedName name="Region">Orders!$B$2</definedName></definedNames>
                </workbook>""",
                "xl/_rels/workbook.xml.rels": """<Relationships>
                <Relationship Id="r4" Target="worksheets/data.xml"/>
                <Relationship Id="r3" Target="worksheets/hidden.xml"/>
                <Relationship Id="r2" Target="chartsheets/series.xml"/>
                </Relationships>""",
                "xl/worksheets/hidden.xml": "<unparseable>",
                "xl/sharedStrings.xml": """<sst><si><r><t>Order </t></r><r><t>ID</t></r>
                <rPh><t>phonetic</t></rPh></si></sst>""",
                "xl/worksheets/data.xml": """<?xml version="1.0"?>
                extraneous preamble
                <worksheet><dimension ref="A1"/><cols><col min="4" max="4" hidden="1"/></cols><sheetData>
                <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="inlineStr"><is><t>Region</t></is></c></row>
                <row r="2"><c r="A2" t="inlineStr"><is><t>0047</t></is></c>
                <c r="B2"><f>Costs!E9</f><v>375</v></c><c r="D2"><v>123</v></c></row>
                <row r="3" hidden="1"><c r="A3"><v>987</v></c></row></sheetData>
                <mergeCells><mergeCell ref="B1:C1"/></mergeCells></worksheet>""",
                "xl/chartsheets/series.xml": '<chartsheet xmlns:r="urn:r"><drawing r:id="d"/></chartsheet>',
                "xl/chartsheets/_rels/series.xml.rels": '<Relationships><Relationship Id="d" Target="../drawings/f.xml"/></Relationships>',
                "xl/drawings/f.xml": '<drawing xmlns:r="urn:r"><absoluteAnchor><chart r:id="g"/></absoluteAnchor></drawing>',
                "xl/drawings/_rels/f.xml.rels": '<Relationships><Relationship Id="g" Target="../charts/data.xml"/></Relationships>',
                "xl/charts/data.xml": """<chartSpace><chart><title><t>Sales</t></title><plotArea><lineChart>
                <ser><val><numRef><f>Orders!B2:B9</f><numCache><pt idx="5"><v>987.12</v></pt>
                </numCache></numRef></val></ser></lineChart></plotArea></chart></chartSpace>""",
            }
        )
        book, grid, chart = qa.read(data, "xlsx")
        self.assertEqual(book.extras[0][2], "Orders!$B$2")
        self.assertEqual(grid.rows, {1: {1: "Order ID", 2: "Region"}, 2: {1: "0047", 2: "375"}})
        self.assertEqual(grid.formulas, {"B2": "Costs!E9"})
        self.assertEqual(grid.merges, {"B1": "C1"})
        self.assertIn("preamble", grid.loc("A2"))
        self.assertEqual([item[2] for item in chart.extras], ["Sales", "Orders!B2:B9", "987.12"])
        self.assertIn("point 6", chart.extras[-1][1])
        self.assertIn("pt[@idx=5]", chart.extras[-1][3])

    def test_ods_repeated_rows_hidden_columns_and_merges(self):
        data = package(
            {
                "content.xml": f"""<doc xmlns:t="{qa.T[1:-1]}" xmlns:o="{qa.O[1:-1]}">
          <o:spreadsheet><t:table t:name="Inventory">
          <t:table-column t:number-columns-repeated="3"/><t:table-column t:visibility="collapse"/>
          <t:table-row t:number-rows-repeated="7"/>
          <t:table-row><t:table-cell t:number-columns-spanned="2"><p>New<s/>York</p></t:table-cell>
          <t:covered-table-cell/><t:table-cell o:value="00333" t:formula="of:=[.A1]"/>
          <t:table-cell o:value="321"/></t:table-row></t:table></o:spreadsheet></doc>"""
            }
        )
        (sheet,) = qa.read(data, "ods")
        self.assertEqual(sheet.rows, {8: {1: "New York", 3: "00333"}})
        self.assertEqual(sheet.merges, {"A8": "B8"})
        self.assertEqual(sheet.formulas, {"C8": "of:=[.A1]"})

    def test_csv_multiline_and_leading_zero(self):
        (sheet,) = qa.read(b'Key,Cost\r\n"New\r\nYork","12,345"\r\n00012,14\r\n', "csv")
        self.assertEqual(sheet.value("A2"), "New York")
        self.assertEqual(sheet.value("B2"), "12,345")
        self.assertEqual(sheet.value("A3"), "00012")
        self.assertIn("record 3, field 1", sheet.loc("A3"))

    def test_short_table_no_padding_duplicates_or_answer_leak(self):
        records = b"Field\tValue\nInvoice\t00017\nAmount\t369.50\nAmount\t369.50\n"
        key = qa.digest(records)
        info = {"file": key + ".tsv", "format": "tsv", "sha256": key, "group": "demo"}
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / info["file"]
            path.write_bytes(records)
            rows = qa.generate((path, info))
            self.assertEqual(len(rows), 4)
            self.assertEqual(rows, qa.generate((path, info)))
            for field in ("question", "answer", "locator"):
                self.assertEqual(len(rows), len({r[field] for r in rows}))
            self.assertFalse(qa.admissible("Which amount is 369.50?", "369.50"))
            self.assertFalse(qa.admissible("Which password is stored?", "123"))
            path.write_bytes(records + b"more")
            with self.assertRaisesRegex(ValueError, "Digest mismatch"):
                qa.generate((path, info))

    def test_review_policy_rejects_changed_evidence(self):
        file, tab = next(iter(qa.CHECKED))
        with self.assertRaisesRegex(ValueError, "Reviewed answer mismatch"):
            qa.reviews(file, qa.Sheet(tab, "BIFF"))


class SparseWorkbookEvidence(unittest.TestCase):
    @staticmethod
    def sparse():
        return package(
            {
                "xl/workbook.xml": """<workbook xmlns:r="urn:r"><sheets>
                    <sheet name="Hours" sheetId="8" r:id="A"/>
                    <sheet name="Costs" sheetId="2" r:id="B" state="veryHidden"/></sheets>
                    <definedNames><definedName localSheetId="0" name="_xlnm.Print_Area">Hours!$A$1:$M$34</definedName></definedNames>
                    </workbook>""",
                "xl/_rels/workbook.xml.rels": """<Relationships>
                <Relationship Id="A" Target="worksheets/sheet8.xml"/>
                <Relationship Id="B" Target="worksheets/sheet2.xml"/>
                </Relationships>""",
                "xl/worksheets/sheet8.xml": """<worksheet xmlns:r="urn:r">
                <sheetData/><mergeCells><mergeCell ref="E6:F6"/></mergeCells>
                <drawing r:id="drawing"/><controls><control name="Selector" r:id="ctl" shapeId="2020"/>
                <control name="Selector" shapeId="2020" r:id="ctl"/></controls>
                <dataValidations><dataValidation sqref="A4:B6" prompt="Choose a region"/></dataValidations>
                </worksheet>""",
                "xl/worksheets/_rels/sheet8.xml.rels": """<Relationships>
                <Relationship Id="drawing" Target="../drawings/object.xml"/>
                <Relationship Id="ctl" Target="../activeX/object.xml"/>
                </Relationships>""",
                "xl/drawings/object.xml": """<drawing><twoCellAnchor><from><col>2</col><row>0</row></from>
                <to><col>6</col><row>5</row></to><sp><cNvPr name="Selector"/><t>Find region</t></sp></twoCellAnchor></drawing>""",
                "xl/activeX/object.xml": "<not-parsed>",
                "xl/worksheets/sheet2.xml": "<must-not-read>",
            }
        )

    def test_sparse_non_grid_facts_preserve_old_rows(self):
        if __package__:
            from .sheets_layout import supplement
        else:
            from sheets_layout import supplement
        existing = {"question": "What is the saved date?", "answer": "2025-09-20", "locator": "B24"}
        result = supplement(self.sparse(), "book.xlsm", [existing.copy()])
        self.assertEqual(result[0], existing)
        facts = {r["kind"]: r["answer"] for r in result[1:]}
        self.assertEqual(facts["drawing_anchor"], "C1:G6")
        self.assertEqual(facts["drawing_text"], "Find region")
        self.assertEqual(facts["control_binding"], "xl/activeX/object.xml")
        self.assertEqual(facts["print_area"], "Hours!$A$1:$M$34")
        self.assertEqual(facts["validation_scope"], "A4:B6")
        self.assertEqual(facts["merged_range"], "E6:F6")
        self.assertEqual(facts["sheet_order"], "Hours, Costs")
        self.assertEqual(facts["hidden_tab"], "Costs")
        self.assertEqual(sum(row.get("kind") == "control_name" for row in result), 1)

    def test_sparse_review_is_bound_to_verified_evidence(self):
        if __package__:
            from .sheets_layout import CHECKED_LAYOUT, supplement
        else:
            from sheets_layout import CHECKED_LAYOUT, supplement
        with self.assertRaisesRegex(ValueError, "Missing layout evidence"):
            supplement(self.sparse(), next(iter(CHECKED_LAYOUT)), [])

    def test_shortfall_only_no_synthetic_negatives(self):
        if __package__:
            from .sheets_layout import supplement
        else:
            from sheets_layout import supplement
        existing = [{"answer": str(i)} for i in range(30)]
        self.assertEqual(supplement(b"ignored", "book.xlsx", existing.copy()), existing)
        empty = package({"xl/workbook.xml": "<workbook><sheets/></workbook>"})
        self.assertEqual(supplement(empty, "blank.xlsx", []), [])
