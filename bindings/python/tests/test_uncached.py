"""Workbooks that no program has calculated since they were written: their formulas have no stored result."""

import io

import doctwill
import pytest
from test_ocr_objects import opendocument
from test_package_xml import parts
from test_part_bounds import pack
from test_sheet_shapes import book

HEAD = "".join(
    f'<c r="{c}1" t="inlineStr"><is><t>{t}</t></is></c>'
    for c, t in zip("ABCD", ["Item", "Net", "Gross", "Note"], strict=True)
)


def cell(place, value="", formula="", look=0):
    formula = formula and f"<f>{formula}</f>"
    value = value and f"<v>{value}</v>"
    return f'<c r="{place}" s="{look}">{formula}{value}</c>'


def workbook(rows, **options):
    body = f'<row r="1">{HEAD}</row>'
    body += "".join(f'<row r="{i}">{"".join(cells)}</row>' for i, cells in enumerate(rows, 2))
    return book(rows=body, **options)


def told(name, raw, **options):
    """The text, its warnings, the text of the passages and the status of the passages."""
    doc = doctwill.load_bytes(name, raw, **options)
    stream = io.BytesIO(raw)
    stream.name = name
    (item,) = doctwill.ingest([stream])
    return doc, " ".join(doc.warnings), "\n".join(chunk["text"] for chunk in item.chunks), item


NOTICE = "To get the results, open the file in Excel or LibreOffice, save it and read that copy."


def test_the_formula_stands_beside_the_missing_result():
    raw = workbook(
        [
            [cell("A2", "1"), cell("B2", "40"), cell("C2", formula="B2*1.19")],
            [cell("A3", "2"), cell("B3", "60"), cell("C3", "71.4", "B3*1.19")],
            [cell("B4", formula="SUM(B2:B3)"), cell("C4", formula="IF(B4&gt;1,\n&quot;a|b&quot;,0)")],
        ]
    )
    doc, notes, passages, item = told("plan.xlsx", raw)
    assert "| 1 | 40 | [no cached result] =B2*1.19 |" in doc.content
    assert "| 2 | 60 | 71.4 |" in doc.content
    assert '| [no cached result] =SUM(B2:B3) | [no cached result] =IF(B4>1, "a\\|b",0) |' in doc.content
    assert notes == f"3 formulas have no stored result, the first in Plan!C2. {NOTICE}"
    assert "[no cached result] =B2*1.19" in passages and "[no cached result] =SUM(B2:B3)" in passages
    assert item.status == "partial" and notes in item.warnings

    # convert() tells it as any other thing that a file lacks, and convert_all() counts the file as partial.
    with pytest.warns(doctwill.IncompleteWarning, match="3 formulas have no stored result"):
        assert "=B2*1.19" in doctwill.convert(raw)
    (converted,) = doctwill.convert_all([raw], to="markdown")
    assert converted.status == "partial"


def test_a_calculated_workbook_says_nothing():
    raw = workbook([[cell("A2", "1"), cell("B2", "40"), cell("C2", "47.6", "B2*1.19")]])
    doc, notes, passages, item = told("plan.xlsx", raw)
    assert "| 1 | 40 | 47.6 |" in doc.content and "=" not in doc.content and notes == ""
    assert "no cached result" not in passages and item.status == "ok"


def test_a_formula_that_the_sheet_keeps_is_not_told():
    looks = (
        '<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        '<numFmts><numFmt numFmtId="170" formatCode=";;;"/></numFmts><cellXfs><xf numFmtId="0"/>'
        '<xf numFmtId="0"><protection hidden="1"/></xf><xf numFmtId="170"/></cellXfs></styleSheet>'
    )
    rows = [
        [
            cell("B2", formula="SUM(B3:B9)", look=1),
            cell("C2", formula="B2*2", look=2),
            cell("D2", formula="B2*3"),
        ]
    ]
    files = parts(workbook(rows, extra='<sheetProtection sheet="1"/>'))
    files["xl/styles.xml"] = looks
    links = "xl/_rels/workbook.xml.rels"
    files[links] = files[links].replace(
        b"</Relationships>",
        b'<Relationship Id="looks" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/'
        b'styles" Target="styles.xml"/></Relationships>',
    )
    doc, notes, passages, _ = told("plan.xlsx", pack(files))
    for text in (doc.content, passages):
        assert "[no cached result]" in text and "SUM" not in text and "B2*2" not in text
    assert "[no cached result] =B2*3" in doc.content
    # The cell whose format shows nothing is no missing result.
    assert notes.startswith("2 formulas have no stored result, the first in Plan!B2.")


def test_many_long_formulas_leave_room_for_the_text():
    long = "+".join(["B2"] * 400)
    rows = [[cell(f"A{i}", "7"), cell(f"C{i}", formula=long)] for i in range(2, 402)]
    doc, notes, _, _ = told("plan.xlsx", workbook(rows), max_output_bytes=40_000)
    assert doc.content.count("| 7 |") == 400 and doc.content.count("[no cached result]") == 400
    # 200 characters of a formula, and no more than an eighth of the room for all of them
    assert doc.content.count("=B2+B2") == 40_000 // 8 // 205
    assert notes.startswith("400 formulas have no stored result, the first in Plan!C2.")


def test_an_open_document_sheet_tells_its_formulas_too():
    def cell(text="", **attributes):
        names = {"formula": "table:formula", "kind": "office:value-type", "value": "office:value"}
        given = "".join(f' {names.get(key, key)}="{value}"' for key, value in attributes.items())
        return f"<table:table-cell{given}>{text and f'<text:p>{text}</text:p>'}</table:table-cell>"

    rows = [
        cell("Item") + cell("Net") + cell("Gross"),
        cell("Seal") + cell("40", kind="float", value="40") + cell(formula="of:=[.B2]*(1+[$Rates.$B$1])"),
        cell("Pump")
        + cell("60", kind="float", value="60")
        + cell("71.4", formula="of:=[.B3]*1.19", kind="float", value="71.4"),
        cell("None") + cell(formula="of:=SUM([.B2:.B3])") + cell(formula="of:=&quot;&quot;", kind="string"),
    ]
    table = "".join(f"<table:table-row>{row}</table:table-row>" for row in rows)
    plan = f'<table:table table:name="Plan">{table}</table:table>'
    doc, notes, passages, item = told("plan.ods", opendocument("ods", plan))
    assert "| Seal | 40 | [no cached result] =B2*(1+$Rates.$B$1) |" in doc.content
    assert "| Pump | 60 | 71.4 |" in doc.content
    assert "| None | [no cached result] =SUM(B2:B3) |" in doc.content
    assert notes == f"2 formulas have no stored result, the first in Plan!C2. {NOTICE}"
    assert "=SUM(B2:B3)" in passages and item.status == "partial"

    locked = plan.replace('"Plan"', '"Plan" table:protected="true"')
    assert "| Seal | 40 | [no cached result] |" in told("plan.ods", opendocument("ods", locked))[0].content
