"""Excel Power Query (DataMashup) and data connection passages: visible, sanitized, and searchable."""

import base64
import io
import struct
import zipfile

import doctwill
import pytest

xlsxwriter = pytest.importorskip("xlsxwriter")


def _mashup_xml(m_code: str) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Formulas/Section1.m", m_code.encode())
    inner = buf.getvalue()
    raw = struct.pack("<II", 0, len(inner)) + inner + struct.pack("<III", 0, 0, 0)
    b64 = base64.b64encode(raw).decode("ascii")
    return (
        '<?xml version="1.0" encoding="utf-8"?>'
        '<DataMashup xmlns="http://schemas.microsoft.com/DataMashup">'
        f"{b64}</DataMashup>"
    ).encode()


def _patch_xlsx(src, dst, additions: dict[str, bytes], transforms=None):
    transforms = transforms or {}
    with zipfile.ZipFile(src, "r") as zin, zipfile.ZipFile(dst, "w", zipfile.ZIP_DEFLATED) as zout:
        for info in zin.infolist():
            data = zin.read(info.filename)
            if info.filename in transforms:
                data = transforms[info.filename](data)
            if info.filename not in additions:
                zout.writestr(info, data)
        for name, data in additions.items():
            zout.writestr(name, data)


def test_power_query_mashup_and_table_binding(tmp_path):
    base = tmp_path / "base.xlsx"
    with xlsxwriter.Workbook(base) as wb:
        raw = wb.add_worksheet("RawOrders")
        raw.write_row("A1", ["OrderID", "Status", "Amount"])
        raw.write_row("A2", ["ORD-1", "Open", 250])
        raw.add_table(
            "A1:C2",
            {
                "name": "RawOrders",
                "columns": [{"header": "OrderID"}, {"header": "Status"}, {"header": "Amount"}],
            },
        )

        out = wb.add_worksheet("CleanOrders")
        out.write_row("A1", ["OrderID", "NetAmount"])
        out.write_row("A2", ["ORD-1", 225])
        out.add_table(
            "A1:B2",
            {
                "name": "FilteredOrders",
                "columns": [{"header": "OrderID"}, {"header": "NetAmount"}],
            },
        )

    m_code = """section Section1;
[ Description = "Drops cancelled orders and applies a 10% fee" ]
shared FilteredOrders = let
    Source = Excel.CurrentWorkbook(){[Name="RawOrders"]}[Content],
    Filtered = Table.SelectRows(Source, each [Status] <> "Cancelled" and [Amount] >= 100),
    Added = Table.AddColumn(Filtered, "NetAmount", each [Amount] * 0.9)
in
    Added;
"""
    connections = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<connections xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <connection id="1" name="Query - FilteredOrders" description="Connection to the 'FilteredOrders' query in the workbook." type="5">
    <dbPr connection="Provider=Microsoft.Mashup.OleDb.1;Data Source=$Workbook$;Location=FilteredOrders" command="SELECT * FROM [FilteredOrders]" commandType="2"/>
  </connection>
</connections>"""

    target = tmp_path / "pq.xlsx"
    _patch_xlsx(
        base,
        target,
        {
            "customXml/item1.xml": _mashup_xml(m_code),
            "xl/connections.xml": connections,
        },
        transforms={
            "xl/tables/table2.xml": lambda d: d.replace(
                b'displayName="FilteredOrders"',
                b'displayName="FilteredOrders" connectionId="1"',
            )
        },
    )

    (doc,) = doctwill.ingest(target)
    assert doc.status == "ok"
    pq = [p for p in doc.chunks if p["kind"] == "code"]
    assert len(pq) == 1
    p = pq[0]
    assert p["category"] == "program"
    assert p["context"] == ["CleanOrders", "Power Query"]
    assert "Power Query “FilteredOrders” (loaded to CleanOrders › FilteredOrders)" in p["text"]
    assert "Drops cancelled orders and applies a 10% fee" in p["text"]
    assert "Reads workbook table “RawOrders”; filters rows and adds columns." in p["text"]
    assert '[Status] <> "Cancelled" and [Amount] >= 100' in p["text"]
    assert p["evidence"][0]["query"] == "FilteredOrders"
    assert p["evidence"][0]["sheet"] == "CleanOrders"

    overview = [p for p in doc.chunks if p["kind"] == "workbook"]
    expected = "Power Query and data connections: FilteredOrders (to CleanOrders › FilteredOrders)"
    assert overview and expected in overview[0]["text"]

    # Standalone UTF-16LE DataMashup (as Windows Excel writes customXml/item1.xml) also parses.
    utf16_target = tmp_path / "pq_utf16.xlsx"
    xml_utf16 = (
        '<?xml version="1.0" encoding="utf-16"?>' + _mashup_xml(m_code).decode().split("?>", 1)[1]
    ).encode("utf-16")
    _patch_xlsx(base, utf16_target, {"customXml/item1.xml": xml_utf16})
    (doc16,) = doctwill.ingest(utf16_target)
    assert any(p["kind"] == "code" and "FilteredOrders" in p["text"] for p in doc16.chunks)

    # Markdown conversion remains untouched by Power Query passages.
    assert "Table.SelectRows" not in doctwill.convert(target)


def test_power_query_redacts_secrets_paths_inline_data_and_hidden_sources(tmp_path):
    base = tmp_path / "base.xlsx"
    with xlsxwriter.Workbook(base) as wb:
        vis = wb.add_worksheet("Summary")
        vis.write_row("A1", ["Item", "Value"])
        vis.write_row("A2", ["Widget", 50])
        vis.add_table("A1:B2", {"name": "VisibleSales", "columns": [{"header": "Item"}, {"header": "Value"}]})

        hid = wb.add_worksheet("SecretSheet")
        hid.hide()
        hid.write_row("A1", ["SecretCol"])
        hid.write_row("A2", ["TOP_SECRET_ROW"])
        hid.add_table("A1:A2", {"name": "HiddenTbl", "columns": [{"header": "SecretCol"}]})

    m_code = r"""section Section1;
shared SecretConn = let
    Source = Sql.Database("db.corp.local", "finance", [Password="SuperSecret999!"])
in
    Source;
shared ApiKeyParam = "zx9876543210abcdefghijk" meta [IsParameterQuery=true, Type="Text"];
shared FileImport = let
    Raw = Csv.Document(File.Contents("C:\Users\alice\private\monthly_sales.csv")),
    Clean = Table.PromoteHeaders(Raw)
in
    Clean;
shared Entered = Table.FromRecords({[Key="LEAK_INLINE_VALUE", Amt=42]});
shared FromHiddenSheet = let
    S = Excel.Workbook(File.Contents("x.xlsx")){[Item="SecretSheet"]}[Data]
in
    S;
shared FromHiddenTable = let
    S = Excel.CurrentWorkbook(){[Name="HiddenTbl"]}[Content]
in
    S;
shared ChainedHidden = let
    S = Table.SelectRows(FromHiddenTable, each [SecretCol] <> null)
in
    S;
"""
    target = tmp_path / "pq_safe.xlsx"
    _patch_xlsx(base, target, {"customXml/item1.xml": _mashup_xml(m_code)})

    (doc,) = doctwill.ingest(target)
    all_text = "\n".join(p["text"] for p in doc.chunks)

    # Secrets, private params, local paths, inline values, and hidden-sheet queries never leak.
    assert "SuperSecret999" not in all_text
    assert "zx9876543210abcdefghijk" not in all_text
    assert "alice" not in all_text
    assert "LEAK_INLINE_VALUE" not in all_text
    assert "SecretSheet" not in all_text
    assert "HiddenTbl" not in all_text
    assert "FromHiddenTable" not in all_text
    assert "ChainedHidden" not in all_text

    # Safe query keeps filename and operation.
    assert 'File.Contents("[folder]\\monthly_sales.csv")' in all_text
    assert "Power Query “Entered”" in all_text
    assert "Table.FromRecords" in all_text


def test_standalone_sql_connection_omits_connection_string_credentials(tmp_path):
    base = tmp_path / "base.xlsx"
    with xlsxwriter.Workbook(base) as wb:
        ws = wb.add_worksheet("Orders")
        ws.write("A1", "OrderID")
        ws.write("A2", 101)

    connections = b"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<connections xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">
  <connection id="7" name="OpenOrdersSQL" description="Active orders feed" type="1">
    <dbPr connection="Driver={ODBC Driver 18};Server=sql.internal;UID=svc_acct;PWD=DoNotLeakPassword!" command="SELECT order_id, total FROM sales.orders WHERE status = 'OPEN'"/>
  </connection>
</connections>"""
    target = tmp_path / "sql_conn.xlsx"
    _patch_xlsx(base, target, {"xl/connections.xml": connections})

    (doc,) = doctwill.ingest(target)
    all_text = "\n".join(p["text"] for p in doc.chunks)
    assert "Data connection “OpenOrdersSQL”" in all_text
    assert "SELECT order_id, total FROM sales.orders WHERE status = 'OPEN'" in all_text
    assert "DoNotLeakPassword" not in all_text
    assert "svc_acct" not in all_text
