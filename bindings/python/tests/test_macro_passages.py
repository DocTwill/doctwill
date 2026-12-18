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
