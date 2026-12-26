"""Synthetic MS-CFB and MS-OVBA parts. No external office program or source fixture."""

import io
import json
import struct
import zipfile

import doctwill
import pytest
from test_sheet_shapes import book, control, vml


def packed(data):
    # MS-OVBA 2.4.1. Every group contains eight literal bytes, with no copy tokens.
    stream = bytearray([1])
    for start in range(0, len(data), 3584):
        chunk = data[start : start + 3584]
        block = b"".join(b"\0" + chunk[i : i + 8] for i in range(0, len(chunk), 8))
        stream.extend(struct.pack("<H", 0xB000 + len(block) - 1))
        stream.extend(block)
    return stream


def project(code, module="Actions", page=1252, standard=True, offset=0):
    """One regular VBA stream and one dir stream. Pad to the MS-CFB regular-sector cutoff."""
    free, end, fat = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD

    def record(tag, data=b""):
        return struct.pack("<HI", tag, len(data)) + data

    directory = b"".join(
        [
            record(3, struct.pack("<H", page)),
            record(15, b"\1\0"),
            record(0x19, module.encode()),
            record(0x1A, module.encode()),
            record(0x31, struct.pack("<I", offset)),
            record(0x21 if standard else 0x22),
            record(0x2B),
            record(0x10),
        ]
    )

    def entry(name, kind, child=free, right=free, sector=end, size=0):
        text = (name + "\0").encode("utf-16-le")
        return struct.pack("<64sHBBIII36xIQ", text, len(text), kind, 1, free, right, child, sector, size)

    # One directory sector, one FAT sector and two chains of eight sectors.
    header = bytearray(512)
    header[:8] = bytes.fromhex("d0cf11e0a1b11ae1")
    struct.pack_into("<5H", header, 24, 62, 3, 0xFFFE, 9, 6)
    struct.pack_into("<9I", header, 40, 0, 1, 0, 0, 4096, end, 0, end, 0)
    struct.pack_into("<109I", header, 76, 1, *([free] * 108))
    entries = (
        entry("Root Entry", 5, child=1)
        + entry("VBA", 1, child=2)
        + entry("dir", 2, right=3, sector=2, size=4096)
        + entry(module, 2, sector=10, size=4096)
    )
    table = [end, fat, *range(3, 10), end, *range(11, 18), end]
    directory = packed(directory)
    stream = packed(code.encode(f"cp{page}"))
    assert max(len(stream), len(directory)) <= 4096
    return (
        bytes(header)
        + entries
        + struct.pack("<128I", *table, *([free] * (128 - len(table))))
        + directory.ljust(4096, b"\0")
        + stream.ljust(4096, b"\0")
    )


def macro_book(data, **options):
    package = io.BytesIO(book(fmt="xlsm", **options))
    with zipfile.ZipFile(package, "a") as z:
        z.writestr("xl/vbaProject.bin", data)
    return package.getvalue()


def test_one_click_one_passage_and_cited_helpers(tmp_path):
    data = project(
        "Sub Update()\r\nGather\r\nPublish\r\nEnd Sub\r\n"
        'Private Sub Gather()\r\nMsgBox "Ready"\r\nEnd Sub\r\n'
        'Private Sub Publish()\r\nWorksheets("Report").Range("A1").Value = 12\r\nEnd Sub'
    )
    path = tmp_path / "work.xlsm"
    path.write_bytes(macro_book(data, controls=vml(control("Button", "Recalculate", macro="[0]!Update"))))
    flow = doctwill.load(path, include_workflows=True).metadata["workflows"]
    update, gather, publish = flow["procedures"]
    assert update["calls"] == ["Gather", "Publish"]
    assert publish["callers"] == gather["callers"] == ["Actions.Update"]
    assert flow["controls"][0]["cell"] == "B2"
    assert flow["controls"][0]["procedure"] == "Update"
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    hits = {p["kind"]: p for text, p in doc.records() if "Recalculate" in text}
    # The overview of the workbook names the button too, and what it starts.
    assert [p["kind"] for text, p in doc.records() if "Recalculate" in text] == ["workbook", "procedure"]
    hit = hits["procedure"]
    assert "on sheet Plan" in hit["text"]
    assert "Ready" in hit["text"] and "Report!A1" in hit["text"]
    assert "lines 8–10" in hit["text"]
    assert hit["evidence"][0]["lines"] == [1, 4]
    (helpers,) = [p for p in doc.chunks if p["kind"] == "procedure" and p != hit]
    assert [x["procedure"] for x in helpers["evidence"]] == ["Gather", "Publish"]
    # The numbers of the procedures that one calls are those of the nodes beside it.
    nodes = {n["id"]: n for n in hit["program"]["nodes"]}
    entry = next(n for n in nodes.values() if n["source"].get("procedure") == "Update")
    assert [nodes[t]["source"]["procedure"] for t in entry["targets"]] == ["Gather", "Publish"]
    graph = doctwill.read_layout(path, include_workflows=True)
    assert sum(e["type"] == "invokes" for e in graph.relations) == 1


def test_a_passage_cites_its_macro_and_its_formula(tmp_path):
    data = project('Sub Update()\r\nGather\r\nEnd Sub\r\nPrivate Sub Gather()\r\nMsgBox "Ready"\r\nEnd Sub')
    rows = (
        '<row r="1"><c r="A1" t="inlineStr"><is><t>Part</t></is></c><c r="B1" t="inlineStr"><is><t>Load</t></is></c></row>'
        '<row r="2"><c r="A2" t="inlineStr"><is><t>Beam</t></is></c><c r="B2"><f>2*21</f><v>42</v></c></row>'
    )
    path = tmp_path / "work.xlsm"
    path.write_bytes(macro_book(data, rows=rows))
    chunks = {c["text"].split("\n")[0].split(" (")[0]: c for c in doctwill.convert(path, to="chunks")}
    update = chunks["Macro Actions.Update"]
    assert update["cite"] == "work.xlsm, macro Actions.Update, lines 1-3"
    assert update["source"] == {"file": "work.xlsm", "macros": ["Actions.Update"], "lines": "1-3"}
    for chunk in chunks.values():
        assert chunk["cite"] != "work.xlsm", chunk


def test_a_function_says_which_cells_call_it_and_a_search_finds_it_by_their_names(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    code = (
        "Public Function KvAdj(q, t)\r\nKvAdj = q * 1.07 ^ (t - 20)\r\nEnd Function\r\n"
        "Function Max(a, b)\r\nIf a > b Then Max = a Else Max = b\r\nEnd Function\r\n"
        "Function Unasked(a)\r\nUnasked = a + 1\r\nEnd Function\r\n"
        "Function Elsewhere(a)\r\nElsewhere = a - 1\r\nEnd Function"
    )
    (tmp_path / "vba.bin").write_bytes(project(code, "Pumps"))
    path = tmp_path / "pumps.xlsm"
    with writer.Workbook(path) as made:
        made.add_vba_project(str(tmp_path / "vba.bin"))
        sheet = made.add_worksheet("Pump test")
        bold = made.add_format({"bold": True})
        sheet.write_row("A1", ["Run", "Flow", "Oil temperature", "Flow at 20 degrees", "Larger flow"], bold)
        for row in range(2, 6):
            sheet.write_row(row - 1, 0, [f"R-{row}", 10 * row, 20 + row])
            sheet.write_formula(row - 1, 3, f"=KvAdj(B{row},C{row})", None, 11.5 * row)
            sheet.write_formula(row - 1, 4, f"=MAX(B{row},D{row})", None, 11.5 * row)
        # The same function without a name for its cell, in a hidden row and on a hidden sheet.
        sheet.write_formula("H9", "=Pumps.KvAdj(B2,30)", None, 39.3)
        sheet.write("A12", "LEAKrow")
        sheet.write_formula("D12", '=KvAdj(LEN("LEAKtext"),1)', None, 1)
        sheet.set_row(11, None, None, {"hidden": True})
        # A function of another file with a name that a macro has as well.
        sheet.write_formula("K9", "='[tools.xlam]Any'!Elsewhere(B2)", None, 19)
        store = made.add_worksheet("LEAKsheet")
        store.write("A1", "LEAKhead", bold)
        store.write_formula("A2", "=KvAdj(1,2)", None, 1)
        store.hide()

    (doc,) = doctwill.ingest(path)
    macros = [(text, p) for text, p in doc.records() if p["kind"] == "procedure"]
    # The one that cells call has a passage of its own, the others are too short for one.
    ((index, called),) = [(text, p) for text, p in macros if "Macro Pumps.KvAdj" in p["text"]]
    assert called["text"].split("\n")[:3] == [
        "Macro Pumps.KvAdj (lines 1–3) · function",
        "Starts when Excel calculates Flow at 20 degrees (D2:D5), H9 on sheet Pump test",
        "Gets q and t",
    ]
    assert "Flow at 20 degrees" in index and "D2:D5" not in index
    # The overview lists what starts by itself, such as an event, and no function of the cells.
    (overview,) = [p["text"] for _, p in doc.records() if p["kind"] == "workbook"]
    assert "KvAdj" not in overview and "4 macros in Pumps" in overview
    others = "\n".join(p["text"] for _, p in macros if p is not called)
    assert all(f"Macro Pumps.{name} (" in others for name in ("Max", "Unasked", "Elsewhere"))
    assert "Starts" not in others
    units = [unit for p in doc.chunks for unit in p.units]
    assert "LEAK" not in json.dumps([*map(dict, doc.chunks), units, doc.warnings])


@pytest.mark.parametrize("state", ["hidden", "veryHidden"])
def test_sheet_code_is_read_without_disclosing_the_sheet(tmp_path, state):
    code = (
        "Private Sub Toolbar_Click()\r\n"
        "' ThisMustNeverAppear\r\n"
        'MsgBox "Добрый день"\r\n'
        'MsgBox "pass" & "word=NeverShown"\r\n'
        "End Sub"
    )
    data = macro_book(
        project(code, "SheetCode", 1251, standard=False),
        more=[("Public", "")],
        controls=vml(control("Button", "ConfidentialCaption", macro="[0]!Toolbar_Click")),
        hide=state,
    )
    # Give the hidden sheet a code name, a cell and a control. Include a visible sheet too.
    output = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as src, zipfile.ZipFile(output, "w") as z:
        for name in src.namelist():
            payload = src.read(name)
            if name == "xl/workbook.xml":
                payload = payload.replace(b'"Plan"', b'"ArchiveSecrets"')
            if name == "xl/worksheets/sheet1.xml":
                payload = payload.replace(
                    b"<sheetData>", b'<sheetPr codeName="SheetCode"/><sheetData>'
                ).replace(b"</sheetData>", b'<row r="20"><c r="A20"><v>884422</v></c></row></sheetData>')
            z.writestr(name, payload)
    path = tmp_path / "hidden.xlsm"
    path.write_bytes(output.getvalue())
    native = doctwill.load(path, include_workflows=True)
    (proc,) = native.metadata["workflows"]["procedures"]
    assert "Добрый день" in proc["description"]
    assert not proc["triggers"]
    (doc,) = doctwill.ingest(path)
    assert any("Добрый день" in c["text"] for c in doc.chunks)
    text = json.dumps([native.metadata, native.content, doc.chunks, doc.warnings], ensure_ascii=False)
    for hidden in ("ArchiveSecrets", "ConfidentialCaption", "884422", "NeverShown", "ThisMustNeverAppear"):
        assert hidden not in text


def test_no_source_is_one_warning_and_the_sheet_survives():
    data = macro_book(project("Sub Demo()\r\nEnd Sub", offset=4096))
    doc = doctwill.load_bytes("broken.xlsm", data, include_workflows=True)
    assert doc.metadata["workflows"]["vba"] == "unreadable"
    assert len([w for w in doc.warnings if "VBA" in w]) == 1
    assert doc.content and not doc.metadata["workflows"]["procedures"]


def test_search_terms_do_not_compete_with_cell_citations(tmp_path):
    path = tmp_path / "batch.xlsm"
    path.write_bytes(
        macro_book(
            project(
                "Sub NothingToDo()\r\nEnd Sub\r\nSub Batch()\r\n"
                'Sheets("Report").Range("X19").Value = "Delivered"\r\n'
                'Sheets("Report").Range("X20").Value = "Delivered"\r\n'
                'MsgBox "Check X19"\r\nEnd Sub'
            ),
            controls=vml(control("Button", "Publish", macro="[0]!Batch")),
        )
    )
    native = doctwill.load(path, include_workflows=True)
    assert len(native.metadata["workflows"]["procedures"]) == 2
    (doc,) = doctwill.ingest(path)
    ((index, packet),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
    assert "Publish" in index and "Report" in index and "Actions.Batch" in index
    assert index.count("Delivered") == 1 and "Check X19" in index
    assert "Report!X20" not in index
    assert "Report!X19" in packet["text"] and "Report!X20" in packet["text"]
    assert "lines 3–7" in packet["text"]


@pytest.mark.parametrize(
    ("module", "name", "words"),
    [
        ("Module1", "ImportBankStatement", ["import bank statement"]),
        ("modCustomerOrders", "send_PDF_report", ["send PDF report", "mod customer orders"]),
        ("Actions", "PDFReport2025", ["PDF report 2025"]),
        ("Actions", "RAISE_RENTS", ["raise rents"]),
        ("Actions", "Archive", []),
    ],
)
def test_the_words_of_a_macro_name_can_be_found(tmp_path, module, name, words):
    path = tmp_path / "names.xlsm"
    code = f'Sub {name}()\r\nSheets("Data").Range("A1").Value = 5\r\nEnd Sub'
    path.write_bytes(macro_book(project(code, module=module)))
    (doc,) = doctwill.ingest(path)
    ((index, packet),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
    assert index.splitlines()[-1 - len(words) :] == [f"Excel VBA macro {module}.{name}", *words]
    # The passage itself stays as the code has it.
    assert f"{module}.{name}" in packet["text"]
    assert not any(line in packet["text"] for line in words)


def modules(*parts, keys=""):
    """A project with several modules and the text stream PROJECT. `parts` are (name, kind, code)."""
    free, end, fat = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD

    def record(tag, data=b""):
        return struct.pack("<HI", tag, len(data)) + data

    directory = record(3, struct.pack("<H", 1252)) + record(15, struct.pack("<H", len(parts)))
    for name, kind, _code in parts:
        directory += record(0x19, name.encode()) + record(0x1A, name.encode()) + record(0x31, bytes(4))
        directory += record(0x21 if kind == "Module" else 0x22) + record(0x2B)
    listed = [f"{kind}={name}" + ("/&H00000000" if kind == "Document" else "") for name, kind, _ in parts]
    streams = [("VBA", None), ("PROJECT", "\r\n".join([*listed, keys, ""]).encode())]
    streams += [("dir", packed(directory + record(0x10)))]
    streams += [(name, packed(code.replace("\n", "\r\n").encode("cp1252"))) for name, _, code in parts]
    # Every stream takes whole sectors behind two sectors of entries and one of the table.
    table, body, entries = [1, end, fat], b"", []
    for name, data in [("Root Entry", None), *streams]:
        start, size = end, 0
        if data is not None:
            sectors = max(8, (len(data) + 511) // 512)
            size = sectors * 512
            start = len(table)
            table += [*range(start + 1, start + sectors), end]
            body += data.ljust(size, b"\0")
        entries.append(
            [name, 5 if name == "Root Entry" else 1 if data is None else 2, free, free, start, size]
        )
    assert len(entries) <= 8 and len(table) <= 128
    # VBA beside PROJECT in the root, all other streams in a row inside of VBA.
    entries[0][3], entries[1][2], entries[1][3] = 1, 2, 3
    for i in range(3, len(entries) - 1):
        entries[i][2] = i + 1
    directory = b""
    for name, kind, right, child, start, size in entries:
        text = (name + "\0").encode("utf-16-le")
        directory += struct.pack("<64sHBBIII36xIQ", text, len(text), kind, 1, free, right, child, start, size)
    header = bytearray(512)
    header[:8] = bytes.fromhex("d0cf11e0a1b11ae1")
    struct.pack_into("<5H", header, 24, 62, 3, 0xFFFE, 9, 6)
    struct.pack_into("<9I", header, 40, 0, 1, 0, 0, 4096, end, 0, end, 0)
    struct.pack_into("<109I", header, 76, 2, *([free] * 108))
    table = struct.pack("<128I", *table, *([free] * (128 - len(table))))
    return bytes(header) + directory.ljust(1024, b"\0") + table + body


def cells(*rows):
    """Sheet rows from (number, {column: value})."""
    out = ""
    for number, values in rows:
        out += f'<row r="{number}">'
        for column, value in values.items():
            if isinstance(value, str):
                out += f'<c r="{column}{number}" t="inlineStr"><is><t>{value}</t></is></c>'
            else:
                out += f'<c r="{column}{number}"><v>{value}</v></c>'
        out += "</row>"
    return out


LOADS = cells(
    (1, {"A": "Beams of hall 2"}),
    (2, {"A": "Largest load", "B": 40}),
    (4, {"A": "Beam", "B": "Load", "C": "State"}),
    (5, {"A": "B-1", "B": 12, "C": "ok"}),
    (6, {"A": "B-2", "B": 42, "C": "ok"}),
)
CHECK = """Attribute VB_Name = "Loads"
Option Explicit
Const Factor = 1.5
Sub Check()
    Dim r As Long
    ' A note of the author
    For r = 5 To 6
        If Worksheets("Plan").Cells(r, 2).Value * Factor > Worksheets("Plan").Range("B2").Value Then
            Worksheets("Plan").Cells(r, 3).Value = "too heavy"
        End If
    Next r
End Sub"""


def macro(path, **options):
    (doc,) = doctwill.ingest(path, **options)
    assert doc.status == "ok", doc.warnings
    return "\n".join(p["text"] for p in doc.chunks if p["kind"] in ("procedure", "code"))


def test_a_step_says_its_condition_with_the_names_of_the_sheet(tmp_path):
    path = tmp_path / "loads.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", CHECK)), rows=LOADS))
    text = macro(path)
    assert (
        "• for each r from 5 to 6 (line 7):\n"
        "  • if Load (column B of sheet Plan, row r) × Factor (1.5) is more than Largest load (Plan!B2) (line 8):\n"
        "    • writes “too heavy” to State (column C of sheet Plan, row r) (line 9)\n"
        "The names of columns stand in row 4 of sheet Plan."
    ) in text
    # The text of load() has the places, and no marks for the names that it does not look up.
    flow = doctwill.load(path, include_workflows=True).metadata["workflows"]
    step = next(s for s in flow["procedures"][0]["steps"] if s["action"] == "write")
    assert step["text"] == "writes “too heavy” to column C of sheet Plan, row r"
    assert step["condition"].startswith(
        "if (column B of sheet Plan, row r) × Factor (1.5) is more than Plan!B2, for"
    )
    assert not any(ord(c) < 32 and c != "\n" for c in json.dumps(flow, ensure_ascii=False))


def test_a_column_with_two_names_or_a_hidden_one_has_only_its_letter(tmp_path):
    code = CHECK.replace("r = 5 To 6", "r = 5 To 60")
    second = cells(
        (20, {"A": "Bolt", "B": "Torque"}), (21, {"A": "M8", "B": 25}), (22, {"A": "M10", "B": 49})
    )
    path = tmp_path / "two.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", code)), rows=LOADS + second))
    text = macro(path)
    assert "if (column B of sheet Plan, row r) × Factor (1.5) is more than" in text
    assert "Torque (column" not in text and "Load (column" not in text
    path = tmp_path / "hidden.xlsm"
    hidden = '<cols><col min="3" max="3" hidden="1"/></cols>'
    path.write_bytes(macro_book(modules(("Loads", "Module", CHECK)), rows=LOADS, cols=hidden))
    text = macro(path)
    assert "writes “too heavy” to column C of sheet Plan, row r" in text and "State" not in text


def test_arrays_filters_and_the_active_cell_get_the_names_of_their_columns(tmp_path):
    code = """Attribute VB_Name = "Loads"
Public wsPlan As Worksheet
Sub Check()
    Set wsPlan = Worksheets("Plan")
    Dim all As Variant
    all = wsPlan.Range("A5:C6").Value
    wsPlan.Range("A4:C6").AutoFilter Field:=2, Criteria1:=">40"
    wsPlan.Select
    Range("B5").Select
    Do While ActiveCell.Value <> ""
        ActiveCell.Offset(0, 1).Value = "seen"
        ActiveCell.Offset(1, 0).Select
    Loop
    Mark all
End Sub
Private Sub Mark(all)
    If all(1, 2) = 0 Then wsPlan.Range("C5").Value = "none"
End Sub"""
    path = tmp_path / "all.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", code)), rows=LOADS))
    text = macro(path)
    for step in (
        "• sets all to Plan!A5:C6, with the columns Beam (A), Load (B), State (C) (line 6)",
        "• filters Plan!A4:C6 by Load (column B) for “>40” (line 7)",
        "• selects Load (Plan!B5) (line 9)",
        "  • selects the cell below the active cell on Plan (line 12)",
        "• if all(1, 2) is 0, writes “none” to State (Plan!C5) (line 17)",
    ):
        assert step in text
    # The heading of a hidden column stays out of all of them.
    path = tmp_path / "hidden.xlsm"
    cols = '<cols><col min="2" max="2" hidden="1"/></cols>'
    path.write_bytes(macro_book(modules(("Loads", "Module", code)), rows=LOADS, cols=cols))
    text = macro(path)
    assert "• filters Plan!A4:C6 by column B for “>40” (line 7)" in text
    assert "Load" not in text.replace("Loads", "")


def test_the_source_stands_behind_each_macro_only_when_it_is_asked_for(tmp_path):
    path = tmp_path / "loads.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", CHECK)), rows=LOADS))
    flow = doctwill.load(path, include_workflows=True).metadata["workflows"]
    plain = json.dumps([flow, macro(path)], ensure_ascii=False)
    for code in ("Option Explicit", "A note of the author", "Next r", "declarations"):
        assert code not in plain
    flow = doctwill.load(path, include_macro_source=True).metadata["workflows"]
    assert flow["procedures"][0]["source"] == "\n".join(CHECK.split("\n")[3:])
    (outside,) = flow["declarations"]
    assert outside == {"module": "Loads", "lines": [2, 3], "source": "Option Explicit\nConst Factor = 1.5"}
    (doc,) = doctwill.ingest(path, include_macro_source=True)
    (listing,) = [p for p in doc.chunks if p["kind"] == "code"]
    assert "Source of macro Loads.Check, lines 4–12\n4 | Sub Check()\n" in listing["text"]
    assert "\n8 |         If Worksheets(" in listing["text"]
    assert {tuple(e["lines"]) for e in listing["evidence"]} == {(2, 3), (4, 12)}
    # The search finds the macro by its name, not by the words of its code.
    assert "Loads.Check" in listing["index_text"] and "Worksheets" not in listing["index_text"]
    chunks = doctwill.convert(path, to="chunks", include_macro_source=True)
    assert sum("12 | End Sub" in c["text"] for c in chunks) == 1
    (item,) = doctwill.convert_all([path], to="chunks", include_macro_source=True)
    assert sum("12 | End Sub" in c["text"] for c in item.output) == 1
    for call in (doctwill.convert, lambda *a, **k: next(doctwill.convert_all(*a, **k))):
        with pytest.raises(ValueError, match="include_macro_source"):
            call(path, include_macro_source=True)


def test_a_long_source_is_cut_between_its_lines(tmp_path):
    lines = "\n".join(f'    Cells({n}, 1).Value = "row {n}"' for n in range(1, 90))
    path = tmp_path / "long.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", f"Sub Fill()\n{lines}\nEnd Sub"))))
    (doc,) = doctwill.ingest(path, chunk_size=400, include_macro_source=True)
    parts = [p["text"] for p in doc.chunks if p["kind"] == "code"]
    assert len(parts) > 2 and all(t.startswith("Source of macro Loads.Fill, lines ") for t in parts)
    numbers = [int(line.split(" | ")[0]) for text in parts for line in text.splitlines()[1:]]
    assert numbers == list(range(1, 92))


# A password and the mark of a project that nobody is meant to see, with the key bytes of an open one.
OPEN = 'CMG="0705D8E3D8EDDBF1DBF1DBF1DBF1"\r\nDPB="0E0CD1ECDFF4E7F5E7F5E7"\r\nGC="1517CAF1D6F9D7F9D706"'
LOCKED = OPEN.replace('GC="1517CAF1D6F9D7F9D706"', 'GC="1517CAF1D6F9D7F9D7F9"')


@pytest.mark.parametrize(("keys", "shown"), [(OPEN, True), (LOCKED, False)])
def test_a_locked_project_keeps_its_source(tmp_path, keys, shown):
    path = tmp_path / "keys.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", CHECK), keys=keys), rows=LOADS))
    (doc,) = doctwill.ingest(path, include_macro_source=True)
    text = "\n".join(p["text"] for p in doc.chunks)
    assert ("Option Explicit" in text) is shown
    assert any("locked for viewing" in w for w in doc.warnings) is not shown
    # What the macro does is told either way, as before.
    assert "writes “too heavy” to State" in text


def test_the_code_of_a_hidden_sheet_stays_out(tmp_path):
    inner = 'Private Sub Worksheet_Activate()\nMe.Range("A1").Value = 5 \'remark inside\nEnd Sub'
    data = modules(("Loads", "Module", CHECK), ("SheetX", "Document", inner))
    path = tmp_path / "behind.xlsm"
    path.write_bytes(macro_book(data, rows=LOADS, more=[("Costs", "hidden")]))
    (doc,) = doctwill.ingest(path, include_macro_source=True)
    text = json.dumps([p["text"] for p in doc.chunks], ensure_ascii=False)
    assert "Option Explicit" in text and "remark inside" not in text and "Costs" not in text
    assert any("source code of 1 hidden sheet" in w for w in doc.warnings)


def test_a_long_macro_keeps_program_evidence_and_bounded_context(tmp_path):
    # A long procedure split across chunks keeps concise program metadata instead of
    # copying its entire description into every chunk and dropping program evidence.
    body = "\n".join(
        f'    If x = {n} Then\n        Worksheets("Plan").Range("B2").Value = {n}\n    End If'
        for n in range(1, 220)
    )
    code = f"Sub Big()\n    Dim x As Long\n{body}\nEnd Sub"
    path = tmp_path / "long_proc.xlsm"
    path.write_bytes(macro_book(modules(("Loads", "Module", code))))
    (doc,) = doctwill.ingest(path, chunk_size=512)
    procs = [p for p in doc.chunks if p["kind"] == "procedure"]
    assert len(procs) >= 3
    for p in procs:
        assert "program" in p
        assert not any("incomplete evidence" in lim for lim in p["limitations"])
        summary = p["program"]["nodes"][0]["summary"]
        assert len(summary) < len(p["text"])

    # Many unique cell references trim context_nodes within budget in linear time.
    many = "\n".join(f'    Worksheets("Plan").Cells({n}, 2).Value = {n}' for n in range(1, 350))
    many_code = f"Sub FillMany()\n{many}\nEnd Sub"
    path2 = tmp_path / "many_refs.xlsm"
    path2.write_bytes(macro_book(modules(("Loads", "Module", many_code))))
    (doc2,) = doctwill.ingest(path2, chunk_size=512)
    procs2 = [p for p in doc2.chunks if p["kind"] == "procedure"]
    assert len(procs2) >= 2
    assert all(p["text"].strip() for p in procs2)


def test_split_macro_units_and_chunks_keep_header_and_trigger(tmp_path):
    branches = []
    for n in range(1, 28):
        kw = "If" if n == 1 else "ElseIf"
        branches.append(
            f'    {kw} Worksheets("Plan").Range("A2").Value = "Tier{n}" Then\n'
            f'        Worksheets("Plan").Range("B2").Value = "Code-{n}"'
        )
    code = "Sub Classify()\n" + "\n".join(branches) + "\n    End If\nEnd Sub"
    path = tmp_path / "classify.xlsm"
    path.write_bytes(
        macro_book(
            modules(("Rules", "Module", code)),
            controls=vml(control("Button", "Classify Tiers", macro="[0]!Rules.Classify")),
        )
    )
    # Within one chunk, search units after the first repeat the macro name and button trigger.
    (doc,) = doctwill.ingest(path, include_macro_source=True)
    (proc,) = [p for p in doc.chunks if p["kind"] == "procedure"]
    assert len(proc.units) >= 2
    for u in proc.units:
        assert "Excel VBA macro Rules.Classify" in u["text"]
        assert "Classify Tiers" in u["text"]
        assert "Macro Rules.Classify" in u["excerpt"]
        assert "Classify Tiers" in u["excerpt"]
        a, b = u["excerpt_span"]
        assert u["excerpt"][u["lead"] :] == proc["text"][a:b]

    # Source passages split into units also retain their "Source of macro ..." heading.
    (listing,) = [p for p in doc.chunks if p["kind"] == "code"]
    source_units = doctwill._units.units(listing, listing["text"])
    assert len(source_units) >= 2
    for idx_text, *_rest in source_units:
        assert "Source of macro Rules.Classify" in idx_text

    # Splitting one long macro across multiple chunks also keeps the header and trigger on every chunk.
    (small,) = doctwill.ingest(path, chunk_size=350)
    parts = [p for p in small.chunks if p["kind"] == "procedure"]
    assert len(parts) >= 2
    for part in parts:
        assert "Macro Rules.Classify" in part["text"]
        assert "Classify Tiers" in part["text"]


def test_macro_index_keeps_conditions_loops_named_ranges_and_sheets(tmp_path):
    code = """Sub Reprice()
    Dim r As Long
    Dim rate As Double
    rate = Range("MarkupRate").Value
    For r = 5 To 6
        If Worksheets("Plan").Cells(r, 2).Value > rate Then Worksheets("Plan").Cells(r, 3).Value = "High"
    Next r
End Sub"""
    names = '<definedNames><definedName name="MarkupRate">Plan!$B$2</definedName></definedNames>'
    raw = macro_book(
        modules(("Pricing", "Module", code)),
        rows=LOADS,
        controls=vml(control("Button", "Apply Markup", macro="[0]!Pricing.Reprice")),
    )
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(raw)) as zin, zipfile.ZipFile(out, "w") as zout:
        for item in zin.namelist():
            payload = zin.read(item)
            if item == "xl/workbook.xml":
                payload = payload.replace(b"</workbook>", names.encode() + b"</workbook>")
            zout.writestr(item, payload)
    path = tmp_path / "reprice.xlsm"
    path.write_bytes(out.getvalue())
    (doc,) = doctwill.ingest(path)
    (proc,) = [p for p in doc.chunks if p["kind"] == "procedure"]
    index = proc["index_text"]
    assert "Conditional action" not in index
    assert "MarkupRate" in index
    assert "for each r from 5 to 6" in index
    assert "Load" in index and "more than rate" in index
    assert "when you click the button “Apply Markup” on sheet Plan" in index
    assert "at B2" not in index


def test_ribbon_custom_ui_links_callbacks_and_skips_hidden_controls(tmp_path):
    code = """Sub InitRibbon(ribbon As IRibbonUI)
    Worksheets("Plan").Range("A1").Value = "Ready"
End Sub
Sub ExportLedger(control As IRibbonControl)
    Worksheets("Plan").Range("C5").Value = "Exported"
End Sub
Sub HiddenAction(control As IRibbonControl)
    Worksheets("Plan").Range("C6").Value = "Secret"
End Sub"""
    custom_ui = (
        b'<customUI xmlns="http://schemas.microsoft.com/office/2009/07/customui" onLoad="InitRibbon">'
        b'<ribbon><tabs><tab id="t1" label="Finance Tools">'
        b'<group id="g1" label="Ledger">'
        b'<button id="b1" label="Export Ledger" onAction="ExportLedger"/>'
        b'<button id="b2" label="Hidden Export" visible="false" onAction="HiddenAction"/>'
        b"</group></tab></tabs></ribbon></customUI>"
    )
    rel = (
        b'<Relationship Id="rIdUi" '
        b'Type="http://schemas.microsoft.com/office/2007/relationships/ui/extensibility" '
        b'Target="customUI/customUI14.xml"/>'
    )
    raw = macro_book(modules(("RibbonMod", "Module", code)), rows=LOADS)
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(raw)) as zin, zipfile.ZipFile(out, "w") as zout:
        for item in zin.namelist():
            payload = zin.read(item)
            if item == "_rels/.rels":
                payload = payload.replace(b"</Relationships>", rel + b"</Relationships>")
            zout.writestr(item, payload)
        zout.writestr("customUI/customUI14.xml", custom_ui)
    path = tmp_path / "ribbon.xlsm"
    path.write_bytes(out.getvalue())
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    procs = {p["evidence"][0]["procedure"]: p for p in doc.chunks if p["kind"] == "procedure"}
    assert "Starts when the ribbon loads" in procs["InitRibbon"]["text"]
    export = procs["ExportLedger"]
    assert "Starts when you click the ribbon button “Export Ledger” on tab Finance Tools" in export["text"]
    assert "Export Ledger" in export["index_text"]
    assert "Hidden Export" not in json.dumps([dict(c) for c in doc.chunks], ensure_ascii=False)
    (ov,) = [p for p in doc.chunks if p["kind"] == "workbook"]
    assert "ribbon button “Export Ledger” on tab Finance Tools" in ov["text"]


def test_form_control_cell_links_and_ranges_respect_visibility(tmp_path):
    rows = cells(
        (1, {"A": "Option", "B": "Flag", "C": "Pick"}),
        (2, {"A": "North", "B": "TRUE", "C": 1}),
        (3, {"A": "South"}),
        (4, {"A": "East"}),
    )
    controls = vml(
        control("Checkbox", "Include VAT", "4, 0, 1, 0, 5, 0, 2, 0", marks="<x:FmlaLink>$B$2</x:FmlaLink>"),
        control(
            "Drop",
            "",
            "4, 0, 3, 0, 5, 0, 4, 0",
            marks="<x:FmlaLink>$C$2</x:FmlaLink><x:FmlaRange>$A$2:$A$4</x:FmlaRange>",
        ),
        control(
            "Checkbox",
            "Secret Toggle",
            "4, 0, 5, 0, 5, 0, 6, 0",
            marks="<x:FmlaLink>Vault!$A$1</x:FmlaLink>",
        ),
    )
    data = book(rows=rows, controls=controls, more=[("Vault", "hidden")])
    path = tmp_path / "controls.xlsx"
    path.write_bytes(data)
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    (ctrl_pkt,) = [p for p in doc.chunks if p["kind"] == "rule" and "› Controls" in p["text"]]
    text = ctrl_pkt["text"]
    assert "Check box “Include VAT” at E2: linked to" in text and "B2, now TRUE" in text
    assert "Drop-down list at E4: options from Option (A2:A4): North, South, East" in text
    assert "linked to" in text and "C2, now 1" in text
    assert "Check box “Secret Toggle” at E6: linked to a hidden cell" in text
    assert "Vault" not in text


def _xls_with_vba(workbook_bytes, code, module="Module1", project_text=""):
    """Build a minimal BIFF8 .xls MS-CFB containing Workbook + _VBA_PROJECT_CUR/VBA/*."""
    free, end, fat = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD

    def record(tag, data=b""):
        return struct.pack("<HI", tag, len(data)) + data

    directory = packed(
        b"".join(
            [
                record(3, struct.pack("<H", 1252)),
                record(15, b"\1\0"),
                record(0x19, module.encode()),
                record(0x1A, module.encode()),
                record(0x31, struct.pack("<I", 0)),
                record(0x21),
                record(0x2B),
                record(0x10),
            ]
        )
    )
    mod_stream = packed(code.encode("cp1252"))
    proj_stream = project_text.encode("cp1252")

    def pad_regular(blob):
        size = max(4096, ((len(blob) + 511) // 512) * 512)
        return bytes(blob).ljust(size, b"\0")

    streams = [
        pad_regular(workbook_bytes),
        pad_regular(directory),
        pad_regular(mod_stream),
        pad_regular(proj_stream),
    ]
    # Sector 0..1 = Directory, Sector 2 = FAT, Sector 3.. = streams.
    table = [1, end, fat]
    starts = []
    for blob in streams:
        start = len(table)
        starts.append(start)
        count = len(blob) // 512
        table.extend(range(start + 1, start + count))
        table.append(end)
    assert len(table) <= 128

    def entry(name, kind, child=free, right=free, sector=end, size=0):
        text = (name + "\0").encode("utf-16-le")
        return struct.pack("<64sHBBIII36xIQ", text, len(text), kind, 1, free, right, child, sector, size)

    header = bytearray(512)
    header[:8] = bytes.fromhex("d0cf11e0a1b11ae1")
    struct.pack_into("<5H", header, 24, 62, 3, 0xFFFE, 9, 6)
    struct.pack_into("<9I", header, 40, 0, 1, 0, 0, 4096, end, 0, end, 0)
    struct.pack_into("<109I", header, 76, 2, *([free] * 108))
    entries = (
        entry("Root Entry", 5, child=1)
        + entry("Workbook", 2, right=2, sector=starts[0], size=len(streams[0]))
        + entry("_VBA_PROJECT_CUR", 1, child=3)
        + entry("VBA", 1, right=4, child=5)
        + entry("PROJECT", 2, sector=starts[3], size=len(streams[3]))
        + entry("dir", 2, right=6, sector=starts[1], size=len(streams[1]))
        + entry(module, 2, sector=starts[2], size=len(streams[2]))
        + bytes(128)
    )
    fat_sector = struct.pack("<128I", *table, *([free] * (128 - len(table))))
    return bytes(header) + entries + fat_sector + b"".join(streams)


def test_legacy_xls_vba_macros_in_load_and_ingest(tmp_path):
    xlwt = pytest.importorskip("xlwt")
    wb = xlwt.Workbook()
    ws = wb.add_sheet("Payroll")
    ws.write(0, 0, "Employee")
    ws.write(0, 1, "Bonus")
    ws.write(1, 0, "Ada")
    ws.write(1, 1, 500)

    code = (
        "Sub Auto_Open()\r\n"
        'Worksheets("Payroll").Range("B2").Value = 750\r\n'
        "End Sub\r\n"
        "Function Commission(amount As Double) As Double\r\n"
        "Commission = amount * 0.15\r\n"
        "End Function\r\n"
    )
    path = tmp_path / "legacy.xls"
    path.write_bytes(_xls_with_vba(wb.get_biff_data(), code))

    loaded = doctwill.load(path, include_workflows=True)
    flows = loaded.metadata["workflows"]
    assert flows["vba"] == "parsed"
    names = [p["name"] for p in flows["procedures"]]
    assert names == ["Auto_Open", "Commission"]

    (doc,) = doctwill.ingest(path, include_macro_source=True)
    assert doc.status == "ok", doc.warnings
    procs = {p["evidence"][0]["procedure"]: p for p in doc.chunks if p["kind"] == "procedure"}
    assert "Auto_Open" in procs and "Commission" in procs
    assert "Starts when the workbook opens" in procs["Auto_Open"]["text"]
    assert "Payroll" in procs["Auto_Open"]["text"]
    code_chunks = [p for p in doc.chunks if p["kind"] == "code"]
    assert any("Commission = amount * 0.15" in p["text"] for p in code_chunks)


def test_long_macro_search_units_keep_enclosing_loop_and_condition(tmp_path):
    body = [
        "Sub ApplyTiers()",
        "    Dim r As Long, tag As String",
        "    For r = 2 To 50",
        '        tag = Worksheets("Report").Cells(r, 1).Value',
        '        If tag = "ALPHA" Then',
    ]
    for i in range(1, 46):
        body.append(f'            Worksheets("Report").Cells(r, {i + 1}).Value = "TIER-STEP-{i:02d}"')
    body.extend(
        [
            '        ElseIf tag = "OMEGA" Then',
            '            Worksheets("Report").Cells(r, 2).Value = "FINAL-FLAG"',
            "        End If",
            "    Next r",
            "End Sub",
        ]
    )
    path = tmp_path / "split_scope.xlsm"
    path.write_bytes(
        macro_book(
            project("\r\n".join(body), module="Tiers"),
            controls=vml(control("Button", "Apply Tiers", macro="[0]!ApplyTiers")),
        )
    )
    (doc,) = doctwill.ingest(path)
    (proc,) = [p for p in doc.chunks if p["kind"] == "procedure"]
    assert len(proc.units) >= 2
    # Every split unit retains the macro preamble and active loop/branch context.
    for unit in proc.units[1:]:
        assert "Excel VBA macro Tiers.ApplyTiers" in unit["text"]
        assert "Apply Tiers" in unit["text"]
        assert "for each r from 2 to 50" in unit["text"]
    # The unit holding TIER-STEP-45 is still nested inside the ALPHA branch, and no unit ends on a dangling opener.
    step45 = next(u for u in proc.units if "TIER-STEP-45" in u["text"])
    assert "if tag is “ALPHA”" in step45["text"]
    for unit in proc.units:
        assert not unit["text"].rstrip().endswith(":")


def test_the_last_steps_of_a_long_macro_can_be_found_and_read(tmp_path):
    # The short words of these steps fit in one search unit, while the description is much longer than a hit gives.
    moves = [
        f'    Worksheets("Ledger").Cells(line, {n}).Value = Worksheets("Till").Cells(row, {n + 3}).Value'
        for n in range(1, 25)
    ]
    code = "\n".join(
        [
            "Sub CloseTheTill()",
            "    Dim row As Long, line As Long",
            "    For row = 5 To 40",
            "        line = row + 100",
            *moves,
            "    Next row",
            '    Worksheets("Till").Range("K2").Value = Worksheets("Till").Range("K2").Value + 1',
            '    MsgBox "The till is closed, please count the drawer"',
            "End Sub",
        ]
    )
    path = tmp_path / "till.xlsm"
    path.write_bytes(
        macro_book(
            modules(("DayEnd", "Module", code)),
            controls=vml(control("Button", "Close the day", macro="[0]!DayEnd.CloseTheTill")),
        )
    )
    (doc,) = doctwill.ingest(path)
    ((index, proc),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
    steps = [line for line in proc["text"].split("\n") if line.lstrip().startswith("• ")]
    assert len(proc.units) >= 2
    # Each part has the words for its own steps, and what a hit gives holds them. Together they hold all.
    for unit in proc.units:
        assert len(unit["excerpt"]) <= 1600
        assert "Close the day" in unit["text"] and "Excel VBA macro DayEnd.CloseTheTill" in unit["text"]
        assert "(line " not in unit["text"]
        assert "Macro DayEnd.CloseTheTill (lines 1–32)" in unit["excerpt"]
        assert ("count the drawer" in unit["text"]) <= ("count the drawer" in unit["excerpt"])
    assert all(any(step.strip() in unit["excerpt"] for unit in proc.units) for step in steps)
    assert "count the drawer" in proc.units[-1]["text"]
    assert "count the drawer" not in proc.units[0]["text"]
    # The whole macro is still one record.
    assert "count the drawer" in index and "(line " not in index


def covered(packet):
    """The text of a passage that lies in no search unit."""
    end, missing = 0, ""
    for unit in packet.units:
        start, stop = unit["span"]
        missing += packet["text"][end:start]
        end = stop
    return (missing + packet["text"][end:]).strip()


def test_equal_steps_of_a_long_macro_keep_a_unit_each(tmp_path):
    # Only the line of the code tells these blocks apart, once their short words leave out the line numbers.
    block = [
        f'    Worksheets("Summary").Range("{c}4").Value = Worksheets("Till").Range("{c}9").Value'
        for c in "ABCDEFGHIJKLMNOPQRST"
    ]
    lines = ["Sub Quarter()"]
    for _ in range(5):
        lines += ['    MsgBox "Next month"', *block]
    path = tmp_path / "quarter.xlsm"
    path.write_bytes(macro_book(modules(("Months", "Module", "\n".join([*lines, "End Sub"])))))
    (doc,) = doctwill.ingest(path)
    (proc,) = [p for p in doc.chunks if p["kind"] == "procedure"]
    assert len(proc.units) >= 5
    assert covered(proc) == ""
    texts = [" ".join(unit["text"].split()) for unit in proc.units]
    assert len(set(texts)) == len(texts)


def test_a_macro_with_many_callers_keeps_its_steps(tmp_path):
    # Some number of callers fills a unit of their own, and the next one has the very words of the whole macro.
    steps = "\n".join(
        f'    MsgBox "Shift {n} of the chosen day starts at the north gate"' for n in range(3, 15)
    )
    alone = 0
    for count in range(24, 40):
        callers = [f"Sub WhenTheDayButtonNumber{n}IsPressed()\n    ShowTheDay\nEnd Sub" for n in range(count)]
        code = "\n".join([*callers, f"Sub ShowTheDay()\n{steps}\nEnd Sub"])
        path = tmp_path / f"days{count}.xlsm"
        path.write_bytes(macro_book(modules(("Days", "Module", code))))
        (doc,) = doctwill.ingest(path)
        (proc,) = [p for p in doc.chunks if p["text"].startswith("Macro Days.ShowTheDay ")]
        alone += "• " not in proc["text"][slice(*proc.units[0]["span"])]
        assert covered(proc) == ""
        assert any("Shift 14 of the chosen day" in unit["text"] for unit in proc.units)
        assert any("Shift 14 of the chosen day" in unit["excerpt"] for unit in proc.units)
    assert alone


def test_an_early_exit_adds_no_empty_words_to_the_search(tmp_path):
    # Every step behind the exit only runs where the macro got that far. That says nothing about the step.
    code = """Sub SendTheRota()
    If Worksheets("Rota").Range("B2").Value = "" Then Exit Sub
    Worksheets("Rota").Range("H2").Value = "sent"
    MsgBox "The rota is on its way to the crew"
End Sub"""
    path = tmp_path / "rota.xlsm"
    path.write_bytes(macro_book(modules(("Crew", "Module", code))))
    (doc,) = doctwill.ingest(path)
    ((index, proc),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
    assert "exits the procedure" in proc["text"] and "branch is taken" not in index
    assert [line for line in index.split("\n") if "rota is on its way" in line] == [
        "shows a message “The rota is on its way to the crew”"
    ]


def test_the_names_in_the_steps_can_be_found_by_their_words(tmp_path):
    # People ask for the unit price, while the code says `unitPrice`. Who knows the name finds it as well.
    steps = [
        "Sub Prices()",
        "    Dim unitPrice As Double, stock_level As Long, i As Long",
        '    unitPrice = Worksheets("Raw_Data").Range("B2").Value',
        '    stock_level = Worksheets("Raw_Data").Range("C2").Value',
        '    Worksheets("Offer").Range("B4").Value = unitPrice * stock_level',
        '    Worksheets("Offer").PageSetup.Orientation = xlLandscape',
        '    MsgBox "Written by priceList"',
    ]
    for name, more in (("short", []), ("long", [f'    MsgBox "Offer {n} is on its way"' for n in range(90)])):
        path = tmp_path / f"{name}.xlsm"
        path.write_bytes(macro_book(modules(("Offers", "Module", "\n".join([*steps, *more, "End Sub"])))))
        (doc,) = doctwill.ingest(path)
        ((index, proc),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
        assert (len(proc.units) > 1) == bool(more)
        for text in (index, proc.units[0]["text"]):
            assert "sets unitPrice to " in text
            (said,) = [line for line in text.split("\n") if "unit price" in line]
            assert set(said.split(", ")) == {"unit price", "stock level", "raw data", "page setup"}


def test_the_search_knows_by_what_a_macro_filters(tmp_path):
    # A field with nothing but its number says little. What the rows must have says more, also without a quoted text.
    code = """Sub ShowMine()
    Dim chosen As String
    chosen = InputBox("Whose orders?")
    Worksheets("Orders").UsedRange.AutoFilter Field:=2
    Worksheets("Orders").UsedRange.AutoFilter Field:=3, Criteria1:=chosen
End Sub"""
    path = tmp_path / "mine.xlsm"
    path.write_bytes(macro_book(modules(("Lists", "Module", code))))
    (doc,) = doctwill.ingest(path)
    ((index, proc),) = [(i, p) for i, p in doc.records() if p["kind"] == "procedure"]
    filters = [line for line in index.split("\n") if line.startswith("filters ")]
    assert "by field 2 for all values (line 4)" in proc["text"]
    assert len(filters) == 2 and filters[1].endswith(" by field 3 for chosen")
    # A person asks how to see all rows again, not for the number of the column.
    assert filters[0].endswith(" for all values") and " by " not in filters[0]


def test_search_names_keep_first_mentions_outside_quotes():
    from doctwill._workflows import _told_names

    step = "Copy orderTotal to tax_due, then orderTotal again"
    lines = [step, "Read “outerLimit” from itemCode", step, "Copy tax_due to OrderTotal"]
    assert _told_names(lines) == "order total, tax due, item code"


def test_macro_summary_counts_distinct_cells_below_a_call_and_in_the_overview(tmp_path):
    cells = ["A3", "C4", "D5", "G6", "E8", "H10"]
    commands = "".join(f'Worksheets("Plan").Range("{cell}").Value = ""\r\n' for cell in cells)
    data = project(f"Sub Update()\r\nResetForm\r\nEnd Sub\r\nSub ResetForm()\r\n{commands}End Sub")
    buttons = control("Button", "Post", macro="[0]!Update") + control(
        "Button", "Reset", macro="[0]!ResetForm"
    )
    path = tmp_path / "form.xlsm"
    path.write_bytes(macro_book(data, controls=vml(buttons)))
    caller, helper = doctwill.load(path, include_workflows=True).metadata["workflows"]["procedures"]
    assert "5 more cells" in helper["summary"]
    assert "5 more cells" in caller["description"]
    (doc,) = doctwill.ingest(path)
    (overview,) = [c["text"] for c in doc.chunks if c["kind"] == "workbook"]
    assert "5 more cells" in overview and "6 cells" in overview
    detail = [c["text"] for c in doc.chunks if c["kind"] == "procedure"]
    assert any("Macro Actions.Update" in text and "5 more cells" in text for text in detail)
    assert any(all(f"Plan!{cell}" in text for cell in cells) for text in detail)
    chunks = doctwill.convert(path, to="chunks")
    assert any("Macro Actions.Update" in c["text"] and "5 more cells" in c["text"] for c in chunks)


@pytest.mark.parametrize("target", ['Range("A1")', 'Range("A2:B5")', "Cells(i, 3)"])
def test_writes_to_the_same_cell_a_range_or_a_variable_are_counted_as_steps(tmp_path, target):
    code = f'Sub Post()\r\nRange("A1").Value = 4\r\n{target}.Value = 6\r\nEnd Sub'
    path = tmp_path / "post.xlsm"
    path.write_bytes(macro_book(project(code)))
    (proc,) = doctwill.load(path, include_workflows=True).metadata["workflows"]["procedures"]
    assert "1 more write step" in proc["summary"]
    assert "more cell" not in proc["summary"]


def test_single_write_summary_is_unchanged_and_further_steps_are_counted(tmp_path):
    code = 'Sub One()\r\nRange("A1").Value = 4\r\nEnd Sub\r\n'
    code += 'Sub Several()\r\nMsgBox "A"\r\nMsgBox "B"\r\nMsgBox "C"\r\nEnd Sub'
    path = tmp_path / "post.xlsm"
    path.write_bytes(macro_book(project(code)))
    one, several = doctwill.load(path, include_workflows=True).metadata["workflows"]["procedures"]
    assert one["summary"] == "This procedure writes 4 to A1."
    assert "2 more steps" in several["summary"]


@pytest.mark.parametrize(
    ("start", "end"),
    [
        ("If cancelled Then Exit Sub", ""),
        ("#If Windows Then", "#End If"),
        ("If cancelled Then GoTo Done", "Done:"),
    ],
)
def test_a_branch_outside_the_write_does_not_promise_a_cell_count(tmp_path, start, end):
    code = f'Sub Reset()\r\n{start}\r\nRange("A1").Value = 3\r\nRange("B4").Value = 8\r\n{end}\r\nEnd Sub'
    path = tmp_path / "start.xlsm"
    path.write_bytes(macro_book(project(code)))
    (proc,) = doctwill.load(path, include_workflows=True).metadata["workflows"]["procedures"]
    assert "1 more write step" in proc["summary"]
    assert "more cell" not in proc["summary"] and "if this branch is taken" in proc["summary"]


@pytest.mark.parametrize("target", ["A+2", "A01", "$B$4"])
def test_only_a_certain_distinct_address_is_a_second_cell(tmp_path, target):
    code = f'Sub Post()\r\nRange("B4").Value = 1\r\nRange("{target}").Value = 2\r\nEnd Sub'
    p = tmp_path / "addresses.xlsm"
    p.write_bytes(macro_book(project(code)))
    (proc,) = doctwill.load(p, include_workflows=True).metadata["workflows"]["procedures"]
    assert "1 more write step" in proc["summary"] and "more cell" not in proc["summary"]


def test_an_overview_keeps_omitted_counts_after_a_long_action(tmp_path):
    detail = "Reminder to review the report before confirming the transfer " * 6
    code = "\r\n".join(
        [
            "Sub Start()",
            "Prepare",
            "End Sub",
            "Sub Prepare()",
            f'MsgBox "{detail}"',
            f'MsgBox "{detail}"',
            'Range("B1").Value = 1',
            'Range("D4").Value = 2',
            'Range("B2").Value = 9',
            'MsgBox "Finished"',
            "End Sub",
        ]
    )
    file = tmp_path / "button.xlsm"
    buttons = control("Button", "Start", macro="[0]!Start") + control(
        "Button", "Prepare", macro="[0]!Prepare"
    )
    file.write_bytes(macro_book(project(code), controls=vml(buttons)))
    a, b = doctwill.load(file, include_workflows=True).metadata["workflows"]["procedures"]
    assert b["summary"].endswith("It also writes to 2 more cells and has 2 other steps.")
    assert a["summary"].endswith("The called procedure writes to 3 cells and has 3 other steps.")
    (result,) = doctwill.ingest(file)
    summary = "\n".join(c["text"] for c in result.chunks if c["kind"] == "workbook")
    for words in ("2 more cells and has 2 other steps.", "3 cells and has 3 other steps."):
        assert words in summary


@pytest.mark.parametrize("more,other", [(0, ""), (1, " and 1 other step"), (4, " and 4 other steps")])
def test_two_counts_of_what_is_left_out_are_one_sentence(tmp_path, more, other):
    """Behind "It has 3 more write steps." a second "It has 4 more steps." read as if one of them were wrong."""
    code = ["Sub Start()", "Prepare", "End Sub", "Sub Prepare()"]
    code += ['Range("A1").Value = 1', 'MsgBox "Begin"', 'Kill "old.txt"']
    code += [f'Range("A{n}:B{n}").Value = {n}' for n in (2, 3, 4)]
    code += [f'MsgBox "Step {n} is done"' for n in range(more)]
    file = tmp_path / "prepare.xlsm"
    file.write_bytes(macro_book(project("\r\n".join([*code, "End Sub"]))))
    start, prepare = doctwill.load(file, include_workflows=True).metadata["workflows"]["procedures"]
    assert prepare["summary"].endswith(f" It has 3 more write steps{other}.")
    assert prepare["summary"].count(" It has ") == 1
    assert start["summary"].endswith(f" The called procedure has 4 write steps and {more + 2} other steps.")


def macro_summary(code):
    data = macro_book(project("Sub Check()\r\n" + code.replace("\n", "\r\n") + "\r\nEnd Sub"))
    doc = doctwill.load_bytes("actions.xlsm", data, include_workflows=True)
    return json.dumps(doc.metadata["workflows"]["procedures"], ensure_ascii=False)


@pytest.mark.parametrize("notice", ["PIN: see page 2035", "PIN reset in room 4281", "PIN policy year 2032"])
def test_a_label_distinguishes_a_page_or_room_from_a_pin(notice):
    assert notice in macro_summary(f'MsgBox "{notice}"')


@pytest.mark.parametrize("extension", ["xlsx", "XLSM", "csv", "pdf"])
def test_long_descriptive_filenames_are_preserved_without_directories(extension):
    filename = f"Annual2027NorthernDistrictShipmentsReport9.{extension}"
    summary = macro_summary(f'Workbooks.Open "C:\\Users\\Private\\{filename}"')
    assert filename in summary and "Private" not in summary


def test_a_camel_case_predicate_is_distinct_from_a_password_name():
    summary = macro_summary('hasLo = True\nIf hasLo Then MsgBox "Ready"')
    assert "hasLo" in summary and "true" in summary and "Ready" in summary
    assert "a value that is not shown" not in summary


@pytest.mark.parametrize(
    "code, secret",
    [
        ('MsgBox "PIN: 4731. See page 2025"', "4731"),
        ('MsgBox "PIN: see page 2035 for code 6528"', "6528"),
        ('MsgBox "PIN: 4743 is the room code"', "4743"),
        ('haslo = "HiddenValue"\nMsgBox haslo', "HiddenValue"),
        ('hasLo = "HiddenValue"\nActiveSheet.Unprotect hasLo\nMsgBox hasLo', "HiddenValue"),
        ('MsgBox "1a2b3c4d1a2b3c4d1a2b3c4d1a2b3c4d1a2b3c4d"', "1a2b3c4d"),
        ('MsgBox "1a2b3c4d1a2b3c4d1a2b3c4d1a2b3c4d1a2b3c4d.xlsx"', "1a2b3c4d"),
        ('MsgBox "Value2027NorthernDistrictShipmentsReport9.key"', "Value2027"),
    ],
)
def test_labels_extensions_and_case_cannot_override_real_secret_use(code, secret):
    assert secret not in macro_summary(code)
