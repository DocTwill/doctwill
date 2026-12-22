"""A local path often holds the name of a person. What is written about formulas, queries, connections
and macros names the file without its folders. The person here is invented: Maria Zebra."""

import json

import doctwill
import pytest
from test_ocr_objects import opendocument

xlsxwriter = pytest.importorskip("xlsxwriter")

HOME = "C:\\Users\\maria.zebra\\Documents"


def told(path, **options):
    """The text of the passages of a file. Nothing that the reader gives names the person."""
    (doc,) = doctwill.ingest(path, **options)
    assert doc.status in {"ok", "partial"}, doc.warnings
    text = "\n".join(p["text"] for p in doc.chunks)
    parts = [doc.chunks, [p.units for p in doc.chunks], doc.warnings, list(doc.records())]
    parts += [doctwill.convert(path, to="chunks", **options)]
    everything = json.dumps(parts, ensure_ascii=False, default=str).lower()
    at = everything.find("zebra")
    assert at < 0, everything[max(0, at - 200) : at + 60]
    return text


@pytest.mark.filterwarnings("ignore:.*no stored result")
@pytest.mark.parametrize(
    ("formula", "shown"),
    [
        (f'=HYPERLINK("{HOME}\\prices.pdf","Open")', '=HYPERLINK("[folder]\\prices.pdf","Open")'),
        (f'=HYPERLINK("{HOME}\\"&A2&".pdf","Open")', '=HYPERLINK("[folder]\\"&A2&".pdf","Open")'),
        (
            '=HYPERLINK("\\\\server\\"&A2&"\\Maria Zebra\\a.pdf")',
            '=HYPERLINK("[folder]\\"&A2&"\\[folder]\\a.pdf")',
        ),
        (f"='{HOME}\\[prices.xlsx]Rates'!$B$2*B2", "='[folder]\\[prices.xlsx]Rates'!$B$2*B2"),
        (
            "='file:///C:/Users/maria.zebra/rates.ods'#$Rates.A1*B2",
            "='[folder]/rates.ods'#$Rates.A1*B2",
        ),
        (f'=IF(B2>9,"{HOME}\\high.txt","low")', '=IF(B2>9,"[folder]\\high.txt","low")'),
        (f'=COUNTIF(A2:A3,"{HOME}")', '=COUNTIF(A2:A3,"[folder]")'),
        (
            '=HYPERLINK("https://zebra-my.sharepoint.com/personal/maria_zebra_com/list.xlsx")',
            '=HYPERLINK("[folder]/list.xlsx")',
        ),
    ],
)
def test_a_formula_names_a_file_without_its_folders(tmp_path, formula, shown):
    path = tmp_path / "formula.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Plan")
        sheet.write_row("A1", ["Part", "Price", "Result"])
        sheet.write_row("A2", ["P-1", 10])
        sheet.write_row("A3", ["P-2", 20])
        sheet.write_formula("C2", formula, value=5)
        # Without a stored result the cell itself shows the formula.
        sheet.write_formula("C3", formula, value="")
    text = told(path)
    assert f"C2: {shown}" in text
    assert f"[no cached result] {shown}" in text
    assert "zebra" not in doctwill.convert(path).lower()
    # What the workbook stores is given to those who ask for it.
    stored = doctwill.load(path, include_formulas=True).metadata["formulas"]
    assert stored[0]["formula"] == formula


@pytest.mark.filterwarnings("ignore:.*no stored result")
def test_a_formula_of_an_open_document_names_a_file_without_its_folders(tmp_path):
    formulas = [
        "of:=HYPERLINK(&quot;file:///C:/Users/maria.zebra/a.pdf&quot;;&quot;Open&quot;)",
        "of:=['file:///C:/Users/maria.zebra/rates.ods'#$Rates.A1]*2",
    ]
    cells = "".join(f'<table:table-cell table:formula="{formula}"/>' for formula in formulas)
    table = f'<table:table table:name="Plan"><table:table-row>{cells}</table:table-row></table:table>'
    path = tmp_path / "plan.ods"
    path.write_bytes(opendocument("ods", table))
    text = told(path)
    assert '=HYPERLINK("[folder]/a.pdf";"Open")' in text
    assert "='[folder]/rates.ods'#$Rates.A1*2" in text


def test_names_and_rules_name_files_without_their_folders(tmp_path):
    path = tmp_path / "rules.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Plan")
        sheet.write_row("A1", ["Part", "File"])
        sheet.write_row("A2", ["P-1", "a.txt"])
        sheet.write_row("A3", ["P-2", "b.txt"])
        sheet.write_formula("D2", '=Root&"\\a.csv"', value="x")
        wb.define_name("Root", f'="{HOME}\\"')
        wb.define_name("Store", '="\\\\server\\zebra\\orders.csv"')
        wb.define_name("Shares", '="Data\\2026\\shares.csv"')
        red = wb.add_format({"bg_color": "#ff0000"})
        sheet.conditional_format(
            "A2:A3", {"type": "formula", "criteria": f'=$B2="{HOME}\\c.txt"', "format": red}
        )
        sheet.conditional_format(
            "B2:B3", {"type": "text", "criteria": "containing", "value": f"{HOME}\\d.txt", "format": red}
        )
        sheet.data_validation("F2:F3", {"validate": "custom", "value": f'=F2<>"{HOME}\\e.csv"'})
        sheet.data_validation("G2:G3", {"validate": "list", "source": ["all", f"{HOME}\\f.csv"]})
    text = told(path)
    for shown in [
        'Root (="[folder]")',
        'Store (="[folder]\\orders.csv")',
        'Shares (="Data\\2026\\shares.csv")',
        "D2 = Root (“[folder]”) & “\\a.csv”",
        '=$B2="[folder]\\c.txt"',
        "containing “[folder]\\d.txt”",
        '=F2<>"[folder]\\e.csv"',
        "one of all, [folder]\\f.csv",
    ]:
        assert shown in text, shown


def test_what_a_sheet_shows_stays_as_it_is(tmp_path):
    path = tmp_path / "content.xlsx"
    file = "C:\\Users\\maria\\prices.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Plan")
        sheet.write_row("A1", ["Part", "Source"])
        sheet.write_row("A2", ["P-1", file])
        sheet.write_comment("A2", f"From {file}")
        sheet.write_formula("C2", "=B2", value=file)
        sheet.data_validation("D2", {"validate": "any", "input_title": "File", "input_message": file})
    (doc,) = doctwill.ingest(path)
    text = "\n".join(p["text"] for p in doc.chunks)
    for shown in [f"| {file} |", f"From {file}", f"=B2 → {file}", f"Hint: File: {file}"]:
        assert shown in text, text
