import gzip
import importlib.util
import json
import sys
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile

import pytest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("claims_shown", HERE / "shown.py")
shown = importlib.util.module_from_spec(spec)
sys.modules["claims_shown"] = shown  # its pool's workers take its functions by this name
spec.loader.exec_module(shown)
sys.path.insert(0, str(HERE.parent))
evidence = importlib.import_module("chunking.rag.facets.evidence")

TABLE = "| Item | Amount |\n|---|---|\n| Steel | {} |\n"


def facts(*rows):
    return [([*vals], loc) for vals, loc in rows]


def test_the_shown_form_of_a_cell_follows_the_format_that_its_text_implies():
    assert shown.pattern_of("1,234.50") == "#,##0.00"
    assert shown.pattern_of("12.5%") == "0.0%"
    assert shown.pattern_of("$1,234.50") == "$#,##0.00"
    assert shown.pattern_of("(1,234)") == "#,##0;(#,##0)"
    assert shown.pattern_of("7") == "0"
    assert shown.pattern_of("1.234,50") is None and shown.pattern_of("Steel") is None
    assert shown.pattern_of("(1,234") is None


def test_an_xlsx_cell_has_its_stored_value_and_the_forms_of_its_number_format_also_in_a_generated_grid(
    tmp_path,
):
    from openpyxl import Workbook

    book = Workbook()
    costs = book.active
    costs.title = "Costs"
    costs.append(["Item", "Amount", "Note"])
    costs.append(["Steel", 1234.5, "kept"])
    costs["B2"].number_format = "#,##0.00"
    grid = book.create_sheet("Matrix")
    grid.append(["", "Share"])
    grid.append(["Steel", 0.125])
    grid["B2"].number_format = "0.0%"
    path = tmp_path / "a.xlsx"
    book.save(path)
    got = shown.xlsx_forms(
        path,
        facts(
            (["steel", "amount", "1234.5"], "xl/worksheets/sheet1.xml | 'Costs'!B2"),
            (["steel", "note", "kept"], "xl/worksheets/sheet1.xml | 'Costs'!C2"),
            (["steel", "share", "0.125"], "Matrix/R2C2"),
        ),
    )
    assert {"1234.5", "1234.50", "1,234.50"} <= set(got[0]) and "1,234.5" not in got[0]
    assert got[1] == ["kept"]
    assert {"0.125", "12.5%"} <= set(got[2])


def test_an_xls_number_takes_the_forms_of_its_biff_format_and_other_cells_keep_their_one_form():
    cells = {
        (1, 1): SimpleNamespace(ctype=2, xf_index=0),  # a number in #,##0.00
        (1, 2): SimpleNamespace(ctype=1, xf_index=1),  # text
        (1, 3): SimpleNamespace(ctype=2, xf_index=1),  # a number in General
    }
    sheet = SimpleNamespace(nrows=2, ncols=4, cell=lambda r, c: cells[r, c])
    book = SimpleNamespace(
        nsheets=1,
        sheet_by_index=lambda i: sheet,
        xf_list=[SimpleNamespace(format_key=164), SimpleNamespace(format_key=0)],
        format_map={164: SimpleNamespace(format_str="#,##0.00"), 0: SimpleNamespace(format_str="General")},
    )
    got = shown.xls_book_forms(
        book,
        facts(
            (["steel", "amount", "1234.5"], "BIFF sheet 1 | 'S'!B2"),
            (["steel", "note", "kept"], "BIFF sheet 1 | 'S'!C2"),
            (["steel", "count", "7"], "BIFF sheet 1 | 'S'!D2"),
            (["steel", "far", "1"], "BIFF sheet 2 | 'T'!A1"),
        ),
    )
    assert {"1234.5", "1,234.50", "1234.50"} <= set(got[0])
    assert got[1:] == [["kept"], ["7"], ["1"]]


def _ods(path, rows):
    body = "".join(f"<table:table-row>{cells}</table:table-row>" for cells in rows)
    content = (
        '<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
        'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" '
        'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet>'
        f'<table:table table:name="S">{body}</table:table></office:spreadsheet></office:body>'
        "</office:document-content>"
    )
    with ZipFile(path, "w") as z:
        z.writestr("content.xml", content)
    return path


def test_an_ods_cell_has_the_text_that_it_shows_and_its_stored_number_counted_as_the_bank_counts_cells(
    tmp_path,
):
    def cell(kind, value, text):
        return (
            f'<table:table-cell office:value-type="{kind}" office:value="{value}"><text:p>{text}</text:p>'
            "</table:table-cell>"
        )

    path = _ods(
        tmp_path / "a.ods",
        [
            "<table:table-cell><text:p>Item</text:p></table:table-cell>",
            "<table:table-cell><text:p>Steel</text:p></table:table-cell>"
            + cell("float", "1234.5", "1,234.50")
            + cell("percentage", "0.125", "12.50%"),
            '<table:table-cell table:number-columns-repeated="2"/>' + cell("float", "7", "7.00"),
        ],
    )
    got = shown.ods_forms(
        path,
        facts(
            (["steel", "amount", "1,234.50"], "content.xml | 'S'!B2"),
            (["steel", "share", "12.50%"], "content.xml | 'S'!C2"),
            (["x", "y", "7.00"], "content.xml | 'S'!C3"),
            (["steel", "item", "Steel"], "content.xml | 'S'!A2"),
        ),
    )
    assert {"1,234.50", "1234.5", "1234.50"} <= set(got[0])
    assert {"12.50%", "0.125"} <= set(got[1])
    assert {"7.00", "7"} <= set(got[2])
    assert got[3] == ["Steel"]


def test_a_cell_counts_as_shown_or_as_stored_and_a_number_rounded_otherwise_counts_in_neither_form():
    fact = (["steel", "amount", "1234.5"], "xl/worksheets/sheet1.xml | 'Costs'!B2")
    facets = evidence.with_shown({"header_row_value": [fact]}, [["1234.5", "1234.50", "1,234.50"]])
    assert facets["header_row_shown"] == [(["steel", "amount", "1234.5\x1f1234.50\x1f1,234.50"], fact[1])]
    found = {
        printed: evidence.Match(facets).run(TABLE.format(printed), "xlsx")
        for printed in ("1,234.50", "1234.5", "1,234.5", "1,235")
    }
    assert {p: (f["header_row_value"], f["header_row_shown"]) for p, f in found.items()} == {
        "1,234.50": (0, 1),
        "1234.5": (1, 1),
        "1,234.5": (0, 0),
        "1,235": (0, 0),
    }


def test_a_cell_scaled_by_its_format_or_shown_without_its_minus_counts_as_shown(tmp_path):
    """Decided on 17 December 2026: `#,##0,` shows 1234567 as 1,235, and a negative under a section without a minus
    shows none; the stored number and the mixed forms count as before, a number rounded otherwise in neither form."""
    from openpyxl import Workbook

    book = Workbook()
    costs = book.active
    costs.title = "Costs"
    costs.append(["Item", "Amount"])
    costs.append(["Steel", 1234567])
    costs.append(["Iron", -1234.5])
    costs["B2"].number_format = "#,##0,"
    costs["B3"].number_format = "#,##0.00;[Red]#,##0.00"
    path = tmp_path / "a.xlsx"
    book.save(path)
    steel = (["steel", "amount", "1234567"], "xl/worksheets/sheet1.xml | 'Costs'!B2")
    iron = (["iron", "amount", "-1234.5"], "xl/worksheets/sheet1.xml | 'Costs'!B3")
    forms = dict(zip(("steel", "iron"), shown.xlsx_forms(path, facts(steel, iron)), strict=True))
    table = "| Item | Amount |\n|---|---|\n| {} | {} |\n"
    found = {}
    for fact, printed in (
        (steel, "1,235"),
        (steel, "1234567"),
        (steel, "1,234"),
        (iron, "1,234.50"),
        (iron, "-1,234.50"),
        (iron, "1,234.5"),
    ):
        name = fact[0][0]
        facets = evidence.with_shown({"header_row_value": [fact]}, [forms[name]])
        found[name, printed] = evidence.Match(facets).run(table.format(name.title(), printed), "xlsx")[
            "header_row_shown"
        ]
    assert found == {
        ("steel", "1,235"): 1,
        ("steel", "1234567"): 1,
        ("steel", "1,234"): 0,
        ("iron", "1,234.50"): 1,
        ("iron", "-1,234.50"): 1,
        ("iron", "1,234.5"): 0,
    }


def test_the_forms_must_be_one_list_per_fact_of_the_bank():
    facets = {"header_row_value": [(["a", "b", "1"], "x")]}
    assert evidence.with_shown(facets, None) is facets
    assert evidence.with_shown({"row_pair": []}, [["1"]]) == {"row_pair": []}
    with pytest.raises(ValueError, match="2 forms for 1 facts"):
        evidence.with_shown(facets, [["1"], ["2"]])


def test_shown_jsonl_has_one_line_per_workbook_with_table_rows(tmp_path, monkeypatch):
    data = tmp_path / "data"
    corpus = data / "benchmark-0.2.0.dev7/corpus"
    (corpus / "files").mkdir(parents=True)
    (corpus / "manifest.jsonl").write_text("")
    ods = _ods(
        corpus / "files" / ("a" * 64 + ".ods"),
        [
            "<table:table-cell><text:p>Item</text:p></table:table-cell>",
            (
                '<table:table-cell><text:p>Steel</text:p></table:table-cell><table:table-cell office:value-type="float" '
                'office:value="1234.5"><text:p>1,234.50</text:p></table:table-cell>'
            ),
        ],
    )
    bank = data / "rag-0.2.0.dev8/facets-bank.jsonl.gz"
    bank.parent.mkdir(parents=True)
    with gzip.open(bank, "wt") as f:
        fact = [["steel", "amount", "1,234.50"], "content.xml | 'S'!B2"]
        print(json.dumps({"file": ods.name, "format": "ods", "facets": {"header_row_value": [fact]}}), file=f)
        print(json.dumps({"file": "b" * 64 + ".docx", "format": "docx", "facets": {"row_pair": []}}), file=f)
        print(json.dumps({"file": "c" * 64 + ".xls", "format": "xls", "facets": {"chart_range": []}}), file=f)
    monkeypatch.setenv("DOCTWILL_DATA", str(data))
    monkeypatch.setattr(sys, "argv", ["shown.py", str(tmp_path / "out"), "--jobs", "1"])
    shown.main()
    with gzip.open(tmp_path / "out/shown.jsonl.gz", "rt") as f:
        lines = [json.loads(x) for x in f]
    assert [x["file"] for x in lines] == [ods.name]
    assert {"1,234.50", "1234.5"} <= set(lines[0]["forms"][0])
    record = json.loads((tmp_path / "out/identity.json").read_text())
    assert record["scorer"] == "shown.py" and record["checks"]["ods"]["with another form"] == 1
