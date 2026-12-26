"""A local path often holds the name of a person. What is written about formulas, queries, connections
and macros names the file without its folders. The person here is invented: Maria Zebra."""

import json

import doctwill
import pytest
from test_macro_passages import _xls_with_vba, cells, macro_book, modules
from test_ocr_objects import opendocument
from test_workbook_queries import _mashup_xml, _patch_xlsx

xlsxwriter = pytest.importorskip("xlsxwriter")

HOME = "C:\\Users\\maria.zebra\\Documents"


def told(path, **options):
    """The text of the passages of a file. Nothing that the reader gives names the person."""
    (doc,) = doctwill.ingest(path, **options)
    assert doc.status in {"ok", "partial"}, doc.warnings
    text = "\n".join(p["text"] for p in doc.chunks)
    parts = [doc.chunks, [p.units for p in doc.chunks], doc.warnings, list(doc.records())]
    parts += [doctwill.convert(path, to="chunks", **options)]
    if path.suffix in {".xlsx", ".xlsm", ".xls"}:
        parts += doctwill.read_agent(path, include_workflows=True).chunks()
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
        # Newer functions, as a file has them.
        (
            '=_xlfn.CONCAT("C:\\Users\\","maria.zebra","\\",A2)',
            '=CONCAT("[folder]\\","[folder]","\\",A2)',
        ),
        (
            '=_xlfn.LET(_xlpm.name,"Zebra","D:\\Plans\\"&_xlpm.name&"\\"&A2)',
            '=LET(name,"[folder]","[folder]\\"&name&"\\"&A2)',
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
    # The cell shows it as the file has it, also the marks of newer functions.
    assert f"[no cached result] {shown}" in text.replace("_xlfn.", "").replace("_xlpm.", "")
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


@pytest.mark.filterwarnings("ignore:Unknown worksheet reference")
def test_a_chart_names_the_workbook_of_its_values_without_folders(tmp_path):
    """The values of a chart can stand in another workbook. The passage and the metadata name it."""
    path = tmp_path / "chart.xlsx"
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Plan")
        sheet.write_row("A1", ["Part", "Price"])
        chart = wb.add_chart({"type": "column"})
        for column in "BC":
            chart.add_series(
                {
                    "categories": f"='{HOME}\\[prices 2026.xlsx]All''s'!$A$2:$A$4",
                    "values": f"='{HOME}\\[prices 2026.xlsx]All''s'!${column}$2:${column}$4",
                }
            )
        sheet.insert_chart("E2", chart)
    where = "'[folder]\\[prices 2026.xlsx]All''s'"
    shown = f"Categories: {where}!$A$2:$A$4. Values: Series1 {where}!$B$2:$B$4; Series2 {where}!$C$2:$C$4."
    assert shown in told(path)
    doc = doctwill.load(path)
    assert shown.replace("\\", "\\\\") in doc.content
    (chart,) = doc.metadata["charts"]
    assert chart["series"][0]["values"] == f"{where}!$B$2:$B$4"
    assert "zebra" not in json.dumps([doc.content, doc.metadata]).lower()


def test_the_chart_of_a_slide_names_its_workbook_without_folders(tmp_path):
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    deck, data = pptx.Presentation(), CategoryChartData()
    data.categories = ["North", "South"]
    data.add_series("Sales", (10, 20))
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    frame = slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5_000_000, 3_000_000, data)
    # A linked chart: PowerPoint writes the workbook in brackets, with or without its folders.
    tag = "{http://schemas.openxmlformats.org/drawingml/2006/chart}f"
    for f in frame.chart._chartSpace.iter(tag):
        f.text = f"[{HOME}\\prices.xlsx]" + f.text if "A" in f.text else f"'{HOME}\\[prices.xlsx]Sheet1'!$B$2"
    deck.save(tmp_path / "deck.pptx")
    doc = doctwill.load(tmp_path / "deck.pptx")
    assert "| North | 10 |" in doc.content
    (series,) = doc.metadata["charts"][0]["series"]
    assert series["categories"] == "[[folder]\\prices.xlsx]Sheet1!$A$2:$A$3"
    assert series["values"] == "'[folder]\\[prices.xlsx]Sheet1'!$B$2"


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
    for shown in [f"P-1 | {file} | {file}\n", f"From {file}", f"Hint: File: {file}"]:
        assert shown in text, text


def test_what_is_written_about_cells_names_files_without_their_folders(tmp_path):
    """The passages of the rows have what the cells show. Those of formulas, rules and macros, and the
    overview, name cells by their labels and quote their values."""
    file = f"{HOME}\\prices.xlsx"
    path = tmp_path / "about.xlsm"
    code = (
        'Sub Read()\n  Workbooks.Open Sheets("Paths").Range("B3")\n'
        '  ThisWorkbook.Sheets("Paths").Range("C8") = 1\nEnd Sub'
    )
    (tmp_path / "vba.bin").write_bytes(modules(("Actions", "Module", code)))
    with xlsxwriter.Workbook(path) as wb:
        sheet = wb.add_worksheet("Plan")
        sheet.write("A1", HOME)
        sheet.write_row("A3", ["File", "Rows", "Twice"])
        for row, name in enumerate(["a.csv", "b.csv", "c.csv"], 3):
            sheet.write_row(row, 0, [f"{HOME}\\{name}", row])
            sheet.write_formula(row, 2, f"=B{row + 1}*2", value=2 * row)
        sheet.data_validation("F4", {"validate": "list", "source": "=Paths!$B$3:$B$4"})
        more = wb.add_worksheet("Paths")
        more.write_row("A3", ["Prices", file])
        more.write_row("A4", ["Orders", f"{HOME}\\orders"])
        more.write_formula("A6", "=B3", value=file)
        more.write_formula("A7", "=LEN(B4)", value=30)
        more.write_row("A8", [f"{HOME}\\d.csv", None, 7])
        more.insert_button("E2", {"macro": "Read", "caption": "Read"})
        both = wb.add_worksheet("Both")
        both.write_row("A1", ["Month", f"{HOME}\\north.xlsx", f"{HOME}\\south.xlsx", "Sum"])
        for row, month in enumerate(["May", "June", "July"], 1):
            both.write_row(row, 0, [month, row, 5])
            both.write_formula(row, 3, f"=B{row + 1}+C{row + 1}", value=row + 5)
        wb.add_vba_project(str(tmp_path / "vba.bin"))
    (doc,) = doctwill.ingest(path)
    about = [p for p in doc.chunks if p["category"] == "program" or p["kind"] in {"rule", "workbook"}]
    assert {p["kind"] for p in about} >= {"formula", "procedure", "rule", "workbook"}
    everything = json.dumps([about, [p.units for p in about]], ensure_ascii=False, default=str)
    at = everything.find("zebra")
    assert at < 0, everything[max(0, at - 200) : at + 60]
    text = "\n".join(p["text"] for p in about)
    for shown in [
        "Plan › [folder] › Formulas",
        "[folder]\\a.csv, [folder]\\b.csv, [folder]\\c.csv",
        "A6: =B3 → [folder]\\prices.xlsx, from B3 = [folder]\\prices.xlsx",
        "from B4 = [folder]",
        "one of the values in Paths!B3:B4: [folder]\\prices.xlsx, [folder]",
        "Plan › [folder]: 3 rows with File, Rows, Twice",
        "writes 1 to [folder]\\d.csv (Paths!C8)",
        "= [folder]\\north.xlsx (column B) + [folder]\\south.xlsx (column C)",
    ]:
        assert shown in text, shown + "\n\n" + text
    # A value that is not told as it is stored is not given as the stored one.
    (formula,) = (f for p in about for f in p.get("program", {}).get("formulas", []) if f["cell"] == "A6")
    assert "cached" not in formula and "value" not in formula["inputs"][0]
    assert formula["inputs"][0]["preview"] == "[folder]\\prices.xlsx"
    # The packets for an agent tell the same: `data` has the cells, `program` is about them.
    packets = list(doctwill.read_agent(path, include_workflows=True).chunks())
    about = [p for p in packets if p["category"] == "program"]
    assert {p["kind"] for p in about} >= {"formula", "procedure", "control"}
    everything = json.dumps([about, [p.get("program") for p in packets]], ensure_ascii=False, default=str)
    at = everything.find("zebra")
    assert at < 0, everything[max(0, at - 200) : at + 60]
    text = "\n".join(p["text"] for p in about)
    assert "Plan › [folder]\nPlan!C4 · [folder]\\a.csv · Twice = 6 ← Plan!B4" in text, text
    assert "Paths!A7 · 30 · [folder]\\prices.xlsx = 30 ← Paths!B4" in text, text
    assert file in json.dumps([p.get("data") for p in packets], ensure_ascii=False).replace("\\\\", "\\")


def with_parts(tmp_path, parts):
    """A workbook with one small sheet and these parts beside it."""
    base = tmp_path / "base.xlsx"
    with xlsxwriter.Workbook(base) as wb:
        wb.add_worksheet("Plan").write_row("A1", ["Part", "Price"])
    path = tmp_path / "parts.xlsx"
    _patch_xlsx(base, path, parts)
    return path


def with_query(tmp_path, *queries):
    code = "section Section1;\n" + "\n".join(f"shared {query}\n;" for query in queries)
    return with_parts(tmp_path, {"customXml/item1.xml": _mashup_xml(code)})


PARAMETER = 'meta [IsParameterQuery=true, Type="Text", IsParameterQueryRequired=true]'


@pytest.mark.parametrize(
    ("queries", "shown"),
    [
        ([f'Root = "{HOME}" {PARAMETER}'], f'"[folder]" {PARAMETER}'),
        ([f'Root = "{HOME}"'], '"[folder]"'),
        (['Root = "/Users/maria.zebra/Documents"'], '"[folder]"'),
        (['File = "\\\\server\\zebra\\prices.csv"'], '"[folder]\\prices.csv"'),
        (
            [f'Orders = let Root = "{HOME}\\", Data = File.Contents(Root & "a.csv") in Data'],
            'let Root = "[folder]", Data = File.Contents(Root & "a.csv") in Data',
        ),
        # The folder in the parameter, more folders behind it in another query.
        (
            [f'Root = "{HOME}"', 'Orders = File.Contents(Root & "\\Maria Zebra\\a.csv")'],
            'File.Contents(Root & "\\[folder]\\a.csv")',
        ),
        (
            [f'Orders = Table.SelectRows(Folder.Files("{HOME}"), each [Folder Path] = "{HOME}\\")'],
            'Table.SelectRows(Folder.Files("[folder]"), each [Folder Path] = "[folder]")',
        ),
        (
            ['Orders = Table.SelectRows(All, each Text.Contains([Folder Path], "Maria Zebra"))'],
            'Table.SelectRows(All, each Text.Contains([Folder Path], "[folder]"))',
        ),
        (
            [f'Orders = All{{[#"Folder Path"="{HOME}\\",Name="a.csv"]}}[Content]'],
            'All{[#"Folder Path"="[folder]",Name="a.csv"]}[Content]',
        ),
        # What Power Query writes when somebody clicks through folders.
        (
            ['A = Folder.Contents("D:\\"){[#"Folder Path"="D:\\",Name="Zebra"]}[Content]'],
            'Folder.Contents("[folder]"){[#"Folder Path"="[folder]",Name="[folder]"]}[Content]',
        ),
        (
            ['A = let #"D:\\_Zebra" = Folder.Contents("D:\\"){[Name="Zebra"]}[Content] in #"D:\\_Zebra"'],
            'let #"[folder]" = Folder.Contents("[folder]"){[Name="[folder]"]}[Content] in #"[folder]"',
        ),
        (
            ['Orders = Folder.Files("C:\\Users\\maria.zebra" & "\\")'],
            'Folder.Files("[folder]" & "\\")',
        ),
        (
            ['Orders = File.Contents("C:\\Users\\" & "maria.zebra" & "\\sales.csv")'],
            'File.Contents("[folder]\\" & "[folder]" & "\\sales.csv")',
        ),
        ([f'Orders = File.Contents("{HOME}\\sales.csv")'], 'File.Contents("[folder]\\sales.csv")'),
        (['Orders = File.Contents("/home/zebra/報表.csv")'], 'File.Contents("[folder]/報表.csv")'),
        (
            ['Orders = SharePoint.Files("https://zebra-my.sharepoint.com/personal/maria_zebra_com")'],
            'SharePoint.Files("[folder]")',
        ),
        (
            [f'Orders = let #"{HOME}\\_a xlsx" = 1 in #"{HOME}\\_a xlsx" // from {HOME}'],
            'let #"[folder]\\_a xlsx" = 1 in #"[folder]\\_a xlsx" // from [folder]',
        ),
        (
            [f'Orders = Odbc.Query("dsn=a", "SELECT * FROM `{HOME}\\a.accdb`.T WHERE b = 1")'],
            'Odbc.Query("dsn=a", "SELECT * FROM `[folder]\\a.accdb`.T WHERE b = 1")',
        ),
        ([f'#"{HOME}\\a.csv" = 1'], "Power Query “[folder]\\a.csv”"),
        # A parameter for the person who reads the file, as many guides advise.
        (
            [
                f'User = "maria.zebra" {PARAMETER}',
                'Orders = File.Contents("C:\\Users\\" & User & "\\Desktop\\a.csv")',
            ],
            f'"[folder]" {PARAMETER}',
        ),
        (
            ['Path = "C:\\Users\\O\'Neill Zebra\\報表" meta [Type="Text"]'],
            '"[folder]" meta [Type="Text"]',
        ),
    ],
)
def test_a_query_names_a_file_without_its_folders(tmp_path, queries, shown):
    assert shown in told(with_query(tmp_path, *queries))


def test_a_query_keeps_folders_that_are_not_local(tmp_path):
    queries = [
        'A = File.Contents(Excel.CurrentWorkbook(){[Name="Root"]}[Content]{0}[Column1] & "\\Slips\\2026\\a.csv")',
        'B = SharePoint.Files("https://firm.sharepoint.com/sites/Plans", [ApiVersion = 15])',
        'C = Web.Contents("https://example.com/", [RelativePath = "/users/7/orders"])',
        'D = Text.Split([Folder Path], "\\")',
    ]
    text = told(with_query(tmp_path, *queries))
    for query in queries:
        assert query.split(" = ", 1)[1] in text


def connection(tmp_path, source, command, more="", url=""):
    from xml.sax.saxutils import escape

    source, command, more = (escape(s, {'"': "&quot;", "\n": "&#10;"}) for s in (source, command, more))
    inner = f'<webPr url="{escape(url)}"/>' if url else f'<dbPr connection="{source}" command="{command}"/>'
    xml = (
        '<?xml version="1.0" encoding="UTF-8"?>'
        '<connections xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        f'<connection id="1" name="Query from {more or "Files"}" description="{more}" type="1">{inner}'
        "</connection></connections>"
    )
    return with_parts(tmp_path, {"xl/connections.xml": xml.encode()})


@pytest.mark.parametrize(
    ("command", "shown"),
    [
        (
            f"SELECT `Plan$`.Item\nFROM `{HOME}\\b.xlsx`.`Plan$` `Plan$`",
            "FROM `[folder]\\b.xlsx`.`Plan$` `Plan$`",
        ),
        # The driver for Access leaves the ending of the database out.
        (f"SELECT a.b FROM `{HOME}\\Shop`.Orders a", "SELECT a.b FROM `[folder]\\Shop`.Orders a"),
        (
            f"SELECT * FROM [Excel 12.0;Database={HOME}\\b.xlsx].[Plan$]",
            "SELECT * FROM [Excel 12.0;Database=[folder]\\b.xlsx].[Plan$]",
        ),
        (
            "SELECT * FROM [Database=https://a-my.sharepoint.com/personal/zebra/b.xlsx].[Plan$]",
            "SELECT * FROM [Database=[folder]/b.xlsx].[Plan$]",
        ),
        (
            "SELECT * FROM Orders WHERE pw='zebra123' AND State='open'",
            "SELECT * FROM Orders WHERE pw='[withheld]' AND State='open'",
        ),
    ],
)
def test_a_command_names_a_database_without_its_folders(tmp_path, command, shown):
    path = connection(tmp_path, f"DSN=MS Access Database;DBQ={HOME}\\Shop.mdb;DefaultDir={HOME};", command)
    assert shown in told(path)


def test_the_words_and_the_source_of_a_connection_name_files_without_their_folders(tmp_path):
    text = told(connection(tmp_path, "Provider=x", "Orders", f"{HOME}\\b.accdb"))
    assert "Data connection “Query from [folder]\\b.accdb”" in text
    assert "\n[folder]\\b.accdb\n" in text
    text = told(connection(tmp_path, "", "", url=f"{HOME}\\levels.xml"))
    assert "Web source: [folder]\\levels.xml" in text


def test_a_value_of_a_password_field_is_withheld_with_a_warning(tmp_path):
    (doc,) = doctwill.ingest(connection(tmp_path, "Provider=x", "SELECT * FROM a WHERE pin = 1234"))
    assert "SELECT * FROM a WHERE pin = [withheld]" in "\n".join(p["text"] for p in doc.chunks)
    assert "it may be a password" in " ".join(doc.warnings)
    (doc,) = doctwill.ingest(connection(tmp_path, "Provider=x", "INSERT INTO a (b, pw) VALUES (1, 'x')"))
    assert "INSERT" not in "\n".join(p["text"] for p in doc.chunks)
    assert "it may contain credentials" in " ".join(doc.warnings)
    queries = ['pin = "1234"', 'Orders = Table.SelectRows(All, each [pw] = "1234" and [State] = "open")']
    (doc,) = doctwill.ingest(with_query(tmp_path, *queries))
    text = "\n".join(p["text"] for p in doc.chunks)
    assert "1234" not in text and '[pw] = "[withheld]" and [State] = "open"' in text
    assert len(doc.warnings) == 2


def with_macros(tmp_path, *parts):
    """A workbook with macros. A part is code for a module, or (name of the module, code)."""
    parts = [part if isinstance(part, tuple) else ("Actions", part) for part in parts]
    path = tmp_path / "macros.xlsm"
    code = [(name, "Module", code) for name, code in parts]
    path.write_bytes(macro_book(modules(*code), rows=cells((1, {"A": "Part"}))))
    return path


FILE = f"{HOME}\\prices 2026.xlsx"


@pytest.mark.parametrize(
    ("line", "shown"),
    [
        ('Workbooks.Open "%s"', "opens file [folder]\\prices 2026.xlsx"),
        ('Workbooks.OpenText Filename:="%s"', "opens file [folder]\\prices 2026.xlsx"),
        ('Set b = Workbooks.Open("%s")', "opens file [folder]\\prices 2026.xlsx"),
        ('ActiveWorkbook.SaveAs "%s"', "saves this workbook to [folder]\\prices 2026.xlsx"),
        ('ActiveWorkbook.SaveCopyAs "%s"', "saves this workbook to [folder]\\prices 2026.xlsx"),
        (
            'ActiveSheet.ExportAsFixedFormat Type:=xlTypePDF, Filename:="%s"',
            "exports the active sheet to [folder]\\prices 2026.xlsx as PDF",
        ),
        ('Kill "%s"', "deletes the file [folder]\\prices 2026.xlsx"),
        ('FileCopy "%s", "a.xlsx"', "copies the file [folder]\\prices 2026.xlsx to a.xlsx"),
        ('FileCopy "a.xlsx", "%s"', "copies the file a.xlsx to [folder]\\prices 2026.xlsx"),
        ('Name "%s" As "b.xlsx"', "renames the file [folder]\\prices 2026.xlsx to b.xlsx"),
        ('Open "%s" For Input As #1', "opens for reading file [folder]\\prices 2026.xlsx"),
        ('Open "%s" For Output As #1', "opens for writing file [folder]\\prices 2026.xlsx"),
        ('Shell "C:\\Users\\maria.zebra\\tool.exe /a"', "starts program [folder]\\tool.exe"),
    ],
)
def test_a_step_names_a_file_without_its_folders(tmp_path, line, shown):
    for name in (FILE, "\\\\server\\maria zebra\\prices 2026.xlsx", "D:\\Zebra\\Maria\\prices 2026.xlsx"):
        text = told(with_macros(tmp_path, "Sub Run()\n  " + line.replace("%s", name) + "\nEnd Sub"))
        assert shown in text


@pytest.mark.parametrize(
    ("code", "shown"),
    [
        (f'MkDir "{HOME}\\Maria"', "creates the folder [folder]"),
        (f'RmDir "{HOME}"', "deletes the folder [folder]"),
        # A name without an ending can be the one of a folder.
        (f'Name "{HOME}\\Zebra old" As "{HOME}\\Zebra"', "renames the file [folder] to [folder]"),
        (
            f'Set fso = CreateObject("Scripting.FileSystemObject")\nfso.CopyFile "{FILE}", "c.xlsx"',
            "calls fso.CopyFile with “[folder]\\prices 2026.xlsx” and “c.xlsx”",
        ),
        (
            f'Set fso = CreateObject("Scripting.FileSystemObject")\nfso.CreateFolder "{HOME}\\Maria"',
            "calls fso.CreateFolder with “[folder]”",
        ),
        (
            (
                'Set o = CreateObject("Outlook.Application")\nSet m = o.CreateItem(0)\n'
                f'm.Attachments.Add "{FILE}"\nm.Display'
            ),
            "attaches to the email [folder]\\prices 2026.xlsx",
        ),
        (
            (
                'Set c = CreateObject("ADODB.Connection")\n'
                f'c.Open "Driver={{Microsoft Access Driver (*.mdb, *.accdb)}};DBQ={HOME}\\shop.accdb"'
            ),
            "opens database file [folder]\\shop.accdb",
        ),
        # In variables, constants and pieces.
        (f'p = "{HOME}\\"\nWorkbooks.Open p & "a.xlsx"', "opens file [folder]\\a.xlsx"),
        (f'Const P = "{HOME}"\nWorkbooks.Open P & "\\a.xlsx"', "opens file [folder]\\a.xlsx"),
        (
            'u = "maria.zebra"\nWorkbooks.Open "C:\\Users\\" & u & "\\x.xlsx"',
            "opens file [folder]\\x.xlsx",
        ),
        (
            'f = Dir("*.csv")\nWorkbooks.Open "C:\\Users\\maria.zebra\\" & f',
            "opens the file “[folder]\\” & f",
        ),
        (
            'f = Dir("*.csv")\nu = "maria.zebra"\nWorkbooks.Open "C:\\Users\\" & u & "\\" & f',
            "sets u to “[folder]” (line 3)\n• opens the file “[folder]\\” & u & “\\” & f",
        ),
        (
            'Workbooks.Open "\\\\server\\" & Range("B1") & "\\Maria Zebra\\a.xlsx"',
            "opens the file “[folder]\\” & B1 & “\\[folder]\\a.xlsx”",
        ),
        (
            'Workbooks.Open Environ("USERPROFILE") & "\\Desktop\\Maria Zebra\\a.xlsx"',
            "opens the file Environ(“USERPROFILE”) & “\\[folder]\\a.xlsx”",
        ),
        (
            'h = Environ$("OneDrive")\nd = h & "\\Plans\\"\nWorkbooks.Open d & "Maria Zebra\\a.xlsx"',
            "opens the file d & “[folder]\\a.xlsx”",
        ),
        (
            'Workbooks.Open "C:\\Users\\" & LCase("Maria.Zebra") & "\\" & Format(Now, "yyyy") & ".xlsx"',
            "opens the file “[folder]\\” & (“[folder]” in small letters) & “\\” & ",
        ),
        (
            'Workbooks.Open Environ("PUBLIC") & "\\Documents\\Maria Zebra\\a.xlsx"',
            "opens the file Environ(“PUBLIC”) & “\\[folder]\\a.xlsx”",
        ),
        (
            'Workbooks.Open Environ("SystemDrive") & "\\Maria Zebra\\a.xlsx"',
            "opens the file Environ(“SystemDrive”) & “\\[folder]\\a.xlsx”",
        ),
        (
            'Workbooks.Open "%ProgramFiles(x86)%\\Maria Zebra\\a.xlsx"',
            "opens file [folder]\\a.xlsx",
        ),
        (
            'MsgBox "Saved in " & Environ("USERPROFILE") & "\\Desktop\\Maria Zebra\\a.xlsx"',
            "shows a message “Saved in ” & Environ(“USERPROFILE”) & “\\[folder]\\a.xlsx”",
        ),
        (
            'Workbooks.Open "Macintosh HD:Users:maria.zebra:prices.xlsx"',
            "opens file [folder]:prices.xlsx",
        ),
        ('Workbooks.Open "/Users/maria.zebra/報表 2026.xlsx"', "opens file [folder]/報表 2026.xlsx"),
        # Addresses stay out of the steps as a whole.
        (
            'Workbooks.Open "https://firm-my.sharepoint.com/personal/maria_zebra/Documents/a.xlsx"',
            "opens a file",
        ),
    ],
)
def test_a_path_that_a_macro_puts_together_loses_its_folders(tmp_path, code, shown):
    if "報" in code:
        code = code.replace("報表", "Bericht")
        shown = shown.replace("報表", "Bericht")
    assert shown in told(with_macros(tmp_path, f"Sub Run()\n{code}\nEnd Sub"))


def test_a_path_goes_through_procedures_and_modules(tmp_path):
    files = (
        'Public Root As String, Base As String\nConst Who = "maria.zebra"\n'
        "Sub Run()\n"
        '  Root = Environ("USERPROFILE")\n'
        '  Base = "%USERPROFILE%"\n'
        '  Take Root, "Maria Zebra"\n'
        '  Workbooks.Open "C:\\Users\\" & Who & "\\" & Range("B2")\n'
        '  Workbooks.Open Desk() & "\\Maria Zebra\\c.xlsx"\n'
        "End Sub\n"
        "Sub Take(folder, person)\n"
        '  Workbooks.Open folder & "\\Desktop\\" & person & "\\a.xlsx"\n'
        "End Sub\n"
        "Function Desk()\n"
        '  Desk = Environ("USERPROFILE") & "\\Desktop"\n'
        "End Function"
    )
    more = (
        "Sub More()\n"
        '  Workbooks.Open Root & "\\Maria Zebra\\b.xlsx"\n'
        '  Shell "explorer " & Base & "\\Maria Zebra"\n'
        '  Workbooks.Open Base & "\\Maria Zebra\\d.xlsx"\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, ("Files", files), ("Other", more)))
    assert "calls Take with Root and “[folder]”" in text
    assert "opens the file folder & “\\[folder]\\” & person & “\\a.xlsx”" in text
    assert "opens the file “[folder]\\” & Who & “\\” & " in text
    assert "opens the file the result of Desk & “\\[folder]\\c.xlsx”" in text or "Desk()" in text
    assert "opens the file Root & “\\[folder]\\b.xlsx”" in text
    assert "sets Base to “%USERPROFILE%”" in text
    assert "opens the file Base & “\\[folder]\\d.xlsx”" in text


RECORD = "Private Type Settings\n  Root As String\n  Who As String\n  Files(1 To 3) As String\nEnd Type\n"
LIST = 'Set d = CreateObject("Scripting.Dictionary")\n'


@pytest.mark.parametrize(
    ("before", "code", "shown"),
    [
        (
            RECORD,
            (
                'Dim s As Settings\ns.Root = "C:\\Users\\"\ns.Who = "maria.zebra"\n'
                'Workbooks.Open s.Root & s.Who & "\\Maria Zebra\\a.xlsx"'
            ),
            ["sets s.Who to “[folder]”", "opens the file s.Root & s.Who & “\\[folder]\\a.xlsx”"],
        ),
        (
            RECORD,
            (
                f'Dim s As Settings\nWith s\n.Files(2) = "{HOME}"\nEnd With\n'
                'Workbooks.Open s.Files(2) & "\\Maria Zebra\\a.xlsx"'
            ),
            ["opens the file s.Files(2) & “\\[folder]\\a.xlsx”"],
        ),
        (
            "",
            'Dim f(2) As String\nf(1) = "C:\\Users\\"\nWorkbooks.Open f(1) & "maria.zebra\\a.xlsx"',
            ["opens the file f(1) & “[folder]\\a.xlsx”"],
        ),
        # What one entry of a list is says nothing about the others.
        (
            "",
            (
                f'{LIST}d("root") = "{HOME}"\nd("title") = "Plans for 2026"\n'
                'Workbooks.Open d("root") & "\\Maria Zebra\\a.xlsx"'
            ),
            ["for “title” to “Plans for 2026”", "for “root”) & “\\[folder]\\a.xlsx”"],
        ),
        (
            "",
            f'{LIST}d.Add "root", "{HOME}"\nWorkbooks.Open d.Item("root") & "\\Maria Zebra\\a.xlsx"',
            ["& “\\[folder]\\a.xlsx”"],
        ),
        (
            "",
            f'For Each f In Array("{HOME}", "D:\\Zebra")\n  Workbooks.Open f & "\\Maria Zebra\\a.xlsx"\nNext',
            ["opens the file f & “\\[folder]\\a.xlsx”"],
        ),
        (
            "",
            f'p = Split("{HOME};D:\\Zebra", ";")\nWorkbooks.Open p(0) & "\\Maria Zebra\\a.xlsx"',
            ["opens the file p(0) & “\\[folder]\\a.xlsx”"],
        ),
        # The address in one list says nothing about the numbers in another.
        (
            "",
            (
                'root = Environ("APPDATA") & "\\Zebra"\nMain.Links.List(0, 1) = "https://example.com/a/"\n'
                'n = Main.Plans.List(2, 1)\nKill root & "\\plan" & n & ".txt"'
            ),
            ["deletes the file root & “\\plan” & n & “.txt”"],
        ),
        # The names in the list of a loop stand where its variable does.
        (
            "",
            (
                'For Each who In Array("Maria Zebra", "Karl Zebra")\n'
                '  Workbooks.Open "D:\\Plans\\" & who & "\\a.xlsx"\nNext'
            ),
            ["for each who in the list “[folder]”, “[folder]”", "“[folder]\\” & who & “\\a.xlsx”"],
        ),
        (
            "",
            'For Each who In Split("Maria Zebra;Karl Zebra", ";")\n  MkDir "D:\\Plans\\" & who\nNext',
            ["for each who in the parts of “[folder]” between “;”"],
        ),
        (
            "",
            'For Each depot In Array("North", "South")\n  Workbooks.Open "D:\\Zebra\\" & depot & ".xlsx"\nNext',
            ["for each depot in the list “North”, “South”", "“[folder]\\” & depot & “.xlsx”"],
        ),
    ],
)
def test_a_path_goes_through_records_and_lists(tmp_path, before, code, shown):
    text = told(with_macros(tmp_path, f"{before}Sub Run()\n{code}\nEnd Sub"))
    for words in shown:
        assert words in text, text


def test_a_path_goes_through_the_names_of_other_modules(tmp_path):
    settings = (
        'Public Const Root = "C:\\Users\\"\nPublic Const Who = "maria.zebra"\n'
        "Private base As String\n"
        "Public Property Let Folder(value As String)\n  base = value\nEnd Property\n"
        'Public Sub Take()\n  Workbooks.Open base & "\\Maria Zebra\\b.xlsx"\nEnd Sub'
    )
    code = (
        "Sub Run()\n"
        '  Workbooks.Open Settings.Root & Settings.Who & "\\a.xlsx"\n'
        f'  Settings.Folder = "{HOME}"\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, code, ("Settings", settings)))
    assert "opens the file Settings.Root & Settings.Who & “\\a.xlsx”" in text
    assert "opens the file base & “\\[folder]\\b.xlsx”" in text


def test_words_behind_a_path_stay(tmp_path):
    code = (
        "Sub Run()\n"
        f'  folder = "{HOME}"\n'
        '  MsgBox "The folder " & folder & " does not exist."\n'
        '  MsgBox folder & " Fehlt noch"\n'
        '  Err.Raise 1, , "Could not write to " & folder & ", please try again"\n'
        '  MsgBox "Saved as " & folder & " (2).xlsx"\n'
        '  other = folder & " Zebra"\n  Range("B1") = other\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, code))
    for words in (
        "“The folder ” & folder & “ does not exist.”",
        "shows a message folder & “ Fehlt noch”",
        "“Could not write to ” & folder & “, please try again”",
        "“Saved as ” & folder & “ (2).xlsx”",
        "sets other to folder & “[folder]”",
    ):
        assert words in text, text


def test_a_name_of_a_file_stays_whatever_else_happens_to_its_variable(tmp_path):
    below = (
        "Function Below(ByVal name As String) As String\n"
        '  Below = Environ("APPDATA") & "\\" & name & "\\"\nEnd Function'
    )
    code = (
        'Sub Run()\n  Workbooks.Open Below("Maria Zebra") & "a.xlsm"\n  Kill Below("Plan 2026.xlsm")\n'
        '  n = "Plan " & Range("B1") & ".xlsm"\n  Kill Below(n)\n'
        '  who = "zebra.old"\n  Workbooks.Open Environ("USERPROFILE") & "\\" & who & "\\b.xlsm"\nEnd Sub'
    )
    text = told(with_macros(tmp_path, ("Places", below), code))
    assert "sets who to “[folder]”" in text, text
    assert "opens the file Below(“[folder]”) & “a.xlsm”" in text, text
    assert "deletes the file Below(“Plan 2026.xlsm”)" in text, text
    assert "sets n to “Plan ” & B1 in the active workbook & “.xlsm”" in text, text


def test_each_text_says_itself_whether_it_names_a_folder(tmp_path):
    full = (
        "Function Full(ByVal rest As String) As String\n"
        '  Full = fso.BuildPath(Environ("OneDrive"), rest)\nEnd Function'
    )
    code = (
        'Sub Run()\n  Workbooks.Open Full("Maria Zebra\\") & "a.xlsx"\n  ChDir Full("Zebra")\n'
        '  title = "Plan " & Format(Date, "yyyy")\n  Workbooks.Open Full(title) & ".xlsx"\nEnd Sub'
    )
    text = told(with_macros(tmp_path, ("Full", full), code))
    assert "opens the file Full(“[folder]”) & “a.xlsx”" in text
    assert "sets title to “Plan ” & (today's date in the form yyyy)" in text


def test_the_names_in_a_path_say_nothing_about_all_of_it(tmp_path):
    ensure = (
        "Sub Ensure(ByVal p As String)\n"
        '  parts = Split(Mid$(p, 3), "\\")\n  now = "\\\\" & parts(0) & "\\" & parts(1)\n  MkDir now\nEnd Sub'
    )
    code = 'Sub Run()\n  where = ThisWorkbook.Path & "\\Slips 2026"\n  Ensure where\nEnd Sub'
    text = told(with_macros(tmp_path, code, ("Folders", ensure)))
    assert "sets where to ThisWorkbook.Path & “\\Slips 2026”" in text, text


def test_a_call_without_a_path_keeps_its_words(tmp_path):
    joins = (
        "Function Joined(ByVal a As String, ByVal b As String) As String\n"
        '  Joined = a & "\\" & b\nEnd Function'
    )
    code = (
        'Sub Run()\n  Const STAR = "*"\n'
        '  Workbooks.Open Joined("C:\\Users\\Maria Zebra", "Zebra") & "\\a.xlsx"\n'
        '  Range("B1") = Joined("12345", "Part 7")\n  Range("B2") = Joined("<b>", "</b>")\n'
        '  Kill Joined(ThisWorkbook.Path & "\\Slips", STAR)\n'
        '  slips = ThisWorkbook.Path & "\\Slips"\n  Kill Joined(slips & "\\2026", STAR)\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, code, ("Formats", joins)))
    assert "writes Joined(“12345”, “Part 7”) to B1" in text
    assert "“[folder]”) & “\\a.xlsx”" in text and "Joined(“<b>”, “</b>”) to B2" in text
    assert "deletes the file Joined(ThisWorkbook.Path & “\\Slips”, STAR)" in text
    assert "deletes the file Joined(slips & “\\2026”, STAR)" in text


def test_a_path_goes_through_the_methods_of_a_class(tmp_path):
    store = (
        "Public Sub Load(ByVal root As String)\n"
        '  Workbooks.Open root & "Maria Zebra\\a.xlsx"\nEnd Sub\n'
        "Public Sub Fetch(ByVal who As String)\n"
        '  Workbooks.Open "C:\\Users\\" & who & "\\b.xlsx"\nEnd Sub\n'
        "Public Function Full(ByVal name As String) As String\n"
        '  Full = "C:\\Data\\" & name & "\\"\nEnd Function'
    )
    code = (
        "Sub Run()\n  Dim s As New Store\n"
        '  s.Load "C:\\Users\\"\n  s.Fetch "maria.zebra"\n  s.Fetch who:="maria.zebra"\n'
        '  Workbooks.Open s.Full("Maria Zebra") & "c.xlsx"\n'
        '  Workbooks.Open Store.Full("Maria Zebra") & "d.xlsx"\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, ("Store", store), code))
    assert "opens the file root & “[folder]\\a.xlsx”" in text
    assert "opens the file s.Full(“[folder]”) & “c.xlsx”" in text
    assert "opens the file Store.Full(“[folder]”) & “d.xlsx”" in text


def test_a_name_of_excel_says_nothing_about_a_variable(tmp_path):
    code = (
        "Sub Run()\n"
        f'  path = "{HOME}"\n  Range("A1") = path\n  ActiveSheet.Name = "Overview"\n'
        '  Workbooks.Open wb.Path & "\\Slips\\a.xlsx"\n'
        '  Workbooks.Open Range("B1") & "\\Slips\\b.xlsx"\n'
        '  Workbooks.Open "D:\\Zebra\\" & ActiveSheet.Name & "\\c.xlsx"\n'
        '  Dim part As Item\n  part.Name = "Part 7"\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, "Private Type Item\n  Name As String\nEnd Type\n" + code))
    assert "sets part.Name to “Part 7”" in text
    assert "opens the file wb.Path & “\\Slips\\a.xlsx”" in text
    assert "opens the file B1 in the active workbook & “\\Slips\\b.xlsx”" in text
    assert "renames the active sheet to Overview" in text


def test_a_macro_keeps_folders_that_are_not_local(tmp_path):
    code = (
        "Sub Run()\n"
        '  Workbooks.Open ThisWorkbook.Path & "\\Slips\\2026\\a.xlsx"\n'
        '  Workbooks.Open ThisWorkbook.Path & "\\Slips\\" & Range("B1") & "\\b.xlsx"\n'
        '  Workbooks.Open "Slips\\2026\\c.xlsx"\n'
        '  who = "Maria"\n'
        '  MsgBox "Hello " & who & " on " & Format(Now, "dd/mm/yyyy") & " and/or later"\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, code))
    assert "opens file [workbook folder]\\Slips\\2026\\a.xlsx" in text
    assert "opens the file ThisWorkbook.Path & “\\Slips\\” & B1 in workbook" in text
    assert "opens file Slips\\2026\\c.xlsx" in text
    assert "“ and/or later”" in text and "in the form dd/mm/yyyy" in text and "Maria" in text


def test_a_macro_of_an_old_workbook_names_files_without_their_folders(tmp_path):
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    book.add_sheet("Plan").write(0, 0, "Part")
    book.save(tmp_path / "plain.xls")
    data = (tmp_path / "plain.xls").read_bytes()
    path = tmp_path / "old.xls"
    path.write_bytes(_xls_with_vba(data, f'Sub Run()\r\n  Workbooks.Open "{FILE}"\r\nEnd Sub'))
    assert "opens file [folder]\\prices 2026.xlsx" in told(path)


def test_the_source_of_a_macro_stays_as_written(tmp_path):
    path = with_macros(tmp_path, f'Sub Run()\n  Workbooks.Open "{FILE}"\nEnd Sub')
    (doc,) = doctwill.ingest(path, include_macro_source=True)
    text = "\n".join(p["text"] for p in doc.chunks)
    assert f'Workbooks.Open "{FILE}"' in text and "opens file [folder]\\prices 2026.xlsx" in text


def test_what_the_code_does_with_a_path_says_what_its_last_name_is(tmp_path):
    code = (
        'Const NAME = "Quarter"\n'
        "Sub Run()\n"
        '  home = Environ("USERPROFILE")\n'
        '  ActiveWorkbook.SaveAs home & "\\Desktop\\Bill " & Range("B1") & " " & Format(Now, "yyyy") & ending\n'
        '  Open home & "\\Zebra\\LEVELS.QQ1" For Binary As #1\n'
        '  first = "Zebra"\n'
        "  second = first\n"
        '  Workbooks.Open home & "\\" & second & "\\b.xlsx"\n'
        '  base = "Plan"\n'
        '  ActiveWorkbook.SaveCopyAs home & "\\Zebra\\" & base & "_" & NAME & "_" & Format(Now, "yyyy")\n'
        '  Save home, "Costs 2026"\n'
        '  Make home, "Zebra"\n'
        '  MsgBox "file=" & home & " / rows=" & Range("B2")\n'
        '  Set fso = CreateObject("Scripting.FileSystemObject")\n'
        '  Workbooks.Open fso.BuildPath(home, "Maria Zebra\\d.xlsx")\n'
        '  Keep fso.BuildPath(home, "Zebra"), Environ("USERNAME"), "Zebra", ".qq2"\n'
        "End Sub\n"
        "Sub Save(folder, report)\n"
        '  ActiveWorkbook.SaveAs folder & "\\" & report\n'
        "End Sub\n"
        "Sub Make(folder, part)\n"
        '  MkDir folder & "\\" & part\n'
        "End Sub\n"
        "Sub Keep(folder, user, person, ending)\n"
        '  person = Right("Zebra", 5)\n'
        '  Open folder & "\\" & user & "\\" & person & "\\" & String(3, "0") & ending For Input As #1\n'
        "End Sub"
    )
    text = told(with_macros(tmp_path, code))
    for shown in (
        "saves this workbook to home & “\\[folder]\\Bill ” & ",
        "home & “\\[folder]\\LEVELS.QQ1”",
        "sets first to “[folder]”",
        "sets base to “Plan”",
        "home & “\\[folder]\\” & base & “_” & NAME (“Quarter”) & “_” & ",
        "calls Save with home and “Costs 2026”",
        "calls Make with home and “[folder]”",
        "shows a message “file=” & home & “ / rows=” & ",
        "opens the file fso.BuildPath(home, “[folder]\\d.xlsx”)",
        "calls Keep with fso.BuildPath(home, “[folder]”), Environ(“USERNAME”), “[folder]” and “.qq2”",
        "sets person to last 5 characters of “[folder]”",
        "& person & “\\” & String(3, “0”) & ending",
    ):
        assert shown in text, shown


def test_a_power_bi_model_names_files_without_their_folders(tmp_path):
    def table(name, query, kind="m", **more):
        return {"name": name, "columns": [], "partitions": [{"source": {"type": kind, **query}}], **more}

    folder = {
        "kind": "m",
        "name": "Root",
        "expression": f'"{HOME}" meta [IsParameterQuery=true, Type="Text"]',
    }
    tables = [
        table("Prices", {"expression": f'let s = Excel.Workbook(File.Contents("{HOME}\\prices.xlsx")) in s'}),
        table(
            "Orders", {"expression": 'let s = Csv.Document(File.Contents(Root & "\\Zebra\\orders.csv")) in s'}
        ),
        table("Files", {"expression": f'let s = Folder.Files("{HOME}") in s'}),
        table(
            "Plan",
            {"query": f"SELECT * FROM `{HOME}\\plan.xlsx`.`Plan$` WHERE pw='letmein77' AND Part=5"},
            "query",
        ),
        table("Stock", {"query": f"SELECT * FROM `{HOME}\\stock`.Parts", "dataSource": "a"}, "query"),
        table(
            "Links",
            {"expression": f'ROW("Link", "{HOME}\\list.pdf") -- from {HOME}\\list.pdf'},
            "calculated",
            description=f"Read from {HOME}\\links.xlsx every week",
            measures=[{"name": "Path", "expression": f'"{HOME}\\" & MAX(Links[Part]) & ".pdf"'}],
        ),
    ]
    source = f"Provider=Microsoft.ACE.OLEDB.12.0;Data Source={HOME}\\stock.accdb"
    model = {
        "tables": tables,
        "expressions": [folder],
        "dataSources": [{"name": "a", "connectionString": source}],
    }
    path = tmp_path / "model.bim"
    path.write_text(json.dumps({"model": model}))
    text = told(path)
    for shown in (
        'File.Contents("[folder]\\prices.xlsx")',
        'File.Contents(Root & "\\[folder]\\orders.csv")',
        'Folder.Files("[folder]")',
        '"[folder]" meta [IsParameterQuery=true',
        "SELECT * FROM `[folder]\\plan.xlsx`.`Plan$` WHERE pw='[withheld]' AND Part=5",
        "SELECT * FROM `[folder]\\stock`.Parts",
        'ROW("Link", "[folder]\\list.pdf") -- from [folder]\\list.pdf',
        '"[folder]\\" & MAX(Links[Part]) & ".pdf"',
        "Read from [folder]\\links.xlsx every week",
        "data source · [folder]\\stock.accdb",
    ):
        assert shown in text, shown
    doc = doctwill.load(path)
    assert "zebra" not in str(doc.to_dict()).lower()
    assert any("query literal was withheld" in warning for warning in doc.warnings)


@pytest.mark.parametrize(
    "piece",
    [
        'UPPER("Zebra")',
        'LOWER("Zebra")',
        'PROPER(TRIM("Zebra"))',
        'SWITCH(A2,"Special","Zebra","South")',
        'IF(A2="Special","Zebra","North")',
        'CHOOSE(B2,"North","Zebra")',
        '_xlfn.IFS(A2="Special","Zebra",A2="Base","East")',
    ],
)
def test_folder_roles_reach_only_the_result_arms_of_formulas(tmp_path, piece):
    path = tmp_path / "forms.xlsx"
    code = '=HYPERLINK("D:\\Projects\\"&' + piece + '&"\\rates.pdf","Open")'
    with xlsxwriter.Workbook(path) as workbook:
        page = workbook.add_worksheet("Rates")
        page.write_row("A1", ["Name", "Index", "Record"])
        page.write_row("A2", ["Code", 2])
        page.write_formula("C2", code, value="")
    shown = told(path)
    assert "rates.pdf" in shown and "Open" in shown
    assert "Zebra" not in doctwill.convert(path)
    if "Special" in piece:
        assert "Special" in shown
    assert (
        doctwill.load(path, include_formulas=True)
        .metadata["formulas"][0]["formula"]
        .endswith('&"\\rates.pdf","Open")')
    )


@pytest.mark.parametrize(
    ("query", "keep"),
    [
        (
            (
                'Data = let Cfg = [Folder="Zebra", Note="Winter"], '
                'Rows = File.Contents("D:\\Plans\\" & Cfg[Folder] & "\\rates.csv") in Rows'
            ),
            'Note="Winter"',
        ),
        (
            (
                'Data = let Areas = {"East", "Zebra"}, '
                'Rows = File.Contents("D:\\Plans\\" & Areas{1} & "\\rates.csv") in Rows'
            ),
            '"East"',
        ),
        ('Data = "D:\\Projects\\Zebra.old"', '"[folder]"'),
        ('Data = File.Contents("D:\\Zebra\\ledger.xlsx.old")', "ledger.xlsx.old"),
    ],
)
def test_local_folders_propagate_through_m_items_but_other_fields_stay(tmp_path, query, keep):
    assert keep in told(with_query(tmp_path, query))


@pytest.mark.parametrize(
    ("setup", "source", "keep"),
    [
        ('Dim sections(2) As String\nsections(1) = "Zebra"\nsections(2) = "Winter"', "sections(1)", "Winter"),
        (LIST + 'd("root") = "Zebra"\nd("title") = "Notice"', 'd("root")', "Notice"),
        (LIST + 'd.Add "root", "Zebra"\nd.Add "title", "Notice"', 'd.Item("root")', "Notice"),
        ('Range("B1").Value = "Zebra"\nRange("C1").Value = "Notes"', 'Range("B1")', "Notes"),
        ('Cells(1, 2).Value = "Zebra"\nCells(1, 3).Value = "Notes"', "Cells(1, 2)", "Notes"),
        ('items = Array("Zebra", "West")', "items(0)", "items"),
        (
            'Sheets("From").Range("$B$1").Value = "Zebra"\nSheets("Other").Range("$B$1").Value = "Notes"',
            'Sheets("From").Range("B1")',
            "Notes",
        ),
    ],
)
def test_path_slots_do_not_confuse_unrelated_macro_values(tmp_path, setup, source, keep):
    code = f'Sub Run()\n{setup}\nWorkbooks.Open "D:\\Archive\\" & {source} & "\\prices.xlsx"\nEnd Sub'
    shown = told(with_macros(tmp_path, code))
    assert "prices.xlsx" in shown and keep in shown


def test_sheet_selectors_keep_their_names_when_also_used_in_paths(tmp_path):
    code = """Sub Run()
For Each region In Array("North", "South")
    Sheets(region).Copy
    MkDir "D:\\Archive\\" & region
Next
For Each person In Array("Zebra", "Private")
    Sheets("Rates").Copy
    MkDir "D:\\Archive\\" & person
Next
End Sub"""
    shown = told(with_macros(tmp_path, code))
    assert "North" in shown and "South" in shown and "Rates" in shown
    assert "Private" not in shown and "Archive" not in shown
