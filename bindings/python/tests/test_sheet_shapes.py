"""What stands on a worksheet above its cells is text of the sheet: text boxes, other shapes and the captions of
controls. Each is told once, with the cell under its corner, and what the author hid is told nowhere.

The workbooks are built here. HIDDEN marks what nobody sees in Excel."""

import io
import json
import struct
import time
import uuid
import zipfile

import doctwill
import pytest
from test_hidden_pictures import (
    HIDDEN_COLUMNS,
    HIDDEN_ROWS,
    RELATIONSHIP,
    SHEET_TYPES,
    XDR,
    absolute,
    archive,
    content_types,
    extracted,
    group,
    one_cell,
    relationships,
    shown,
    two_cell,
)
from test_hidden_workbook import everything
from test_part_bounds import FLOOD, pack

MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"
TABLE = (
    '<row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c><c r="B1" t="inlineStr"><is><t>Count</t></is></c></row>'
    '<row r="2"><c r="A2" t="inlineStr"><is><t>Pump</t></is></c><c r="B2"><v>7</v></c></row>'
)


def run(text):
    return f"<a:r><a:rPr/><a:t>{text}</a:t></a:r>"


def body(*paragraphs):
    texts = "".join(f"<a:p>{p if p.startswith('<') else run(p)}</a:p>" for p in paragraphs)
    return f"<xdr:txBody><a:bodyPr/>{texts}</xdr:txBody>"


def box(*paragraphs, hide="", macro="", link="", more=""):
    """A text box, or any other shape with text."""
    flag = f' hidden="{hide}"' if hide else ""
    return (
        f'<xdr:sp macro="{macro}" textlink="{link}"><xdr:nvSpPr><xdr:cNvPr id="2" name="NAME-OF-SHAPE"{flag}>'
        f"{more}</xdr:cNvPr><xdr:cNvSpPr/></xdr:nvSpPr><xdr:spPr/>{body(*paragraphs)}</xdr:sp>"
    )


def stand_in(text):
    """The copy that Excel keeps of a form control among the other shapes."""
    mark = (
        '<a:extLst><a:ext uri="{63B3BB69-23CF-44E3-9099-C40C66FF867C}"><a14:compatExt '
        'xmlns:a14="http://schemas.microsoft.com/office/drawing/2010/main" spid="_x0000_s1025"/></a:ext></a:extLst>'
    )
    return box(text, hide="1", more=mark)


def alternatives(choice, fallback):
    return (
        f'<mc:AlternateContent xmlns:mc="{MC}"><mc:Choice Requires="a14">{choice}</mc:Choice>'
        f"<mc:Fallback>{fallback}</mc:Fallback></mc:AlternateContent>"
    )


def control(kind, text="", place="1, 0, 1, 0, 3, 5, 3, 5", *, style="", marks="", macro="", number=1025):
    """A control as Excel keeps it in a VML drawing. `place` counts columns and rows from zero."""
    words = f"<v:textbox><div style='text-align:left'><font>{text}</font></div></v:textbox>" if text else ""
    action = f"<x:FmlaMacro>{macro}</x:FmlaMacro>" if macro else ""
    return (
        f'<v:shape id="_x0000_s{number}" type="#_x0000_t201" style="position:absolute;{style}">{words}'
        f'<x:ClientData ObjectType="{kind}">{marks}<x:Anchor>\n {place}</x:Anchor>{action}</x:ClientData></v:shape>'
    )


def vml(*shapes):
    return (
        '<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" '
        f'xmlns:x="urn:schemas-microsoft-com:office:excel">{"".join(shapes)}</xml>'
    )


def text_of_forms(text):
    """One byte for each character where that is enough, or two, in steps of four bytes."""
    try:
        data, packed = text.encode("latin-1"), 1 << 31
    except UnicodeEncodeError:
        data, packed = text.encode("utf-16-le"), 0
    return struct.pack("<I", len(data) | packed), data + b"\0" * (-len(data) % 4)


CLASSES = {
    "button": "D7053240-CE69-11CD-A777-00DD01143C57",
    "label": "978C9E23-D4B0-11CE-BF2D-00AA003F40D0",
    "check": "8BD21D40-EC42-11CE-9E0D-00AA006002F3",
    "option": "8BD21D50-EC42-11CE-9E0D-00AA006002F3",
    "toggle": "8BD21D60-EC42-11CE-9E0D-00AA006002F3",
    "text": "8BD21D10-EC42-11CE-9E0D-00AA006002F3",
}


def stored(kind, caption, value="1"):
    """An ActiveX control as Excel stores it: [MS-OFORMS] 2.2.1, 2.2.4 and 2.2.5."""
    size = struct.pack("<II", 4000, 900)
    length, data = text_of_forms(caption)
    if kind in ("button", "label"):
        rest = struct.pack("<I", 1 << 3 | 1 << 5) + length + data + size
    else:
        held, own = text_of_forms(value)
        bits = 1 << 1 | 1 << 2 | 1 << 6 | 1 << 8 | 1 << 22 | 1 << 23 | 1 << 31
        rest = struct.pack("<QIIB3x", bits, 0x80000005, 0x80000008, 4) + held + length + size + own + data
    return uuid.UUID(CLASSES[kind]).bytes_le + struct.pack("<HH", 0x200, len(rest)) + rest


def active(kind, caption, number, *, as_text=False, data=None):
    """The parts of an ActiveX control and its shape on the sheet."""
    space = 'xmlns:ax="http://schemas.microsoft.com/office/2006/activeX"'
    head = f'<ax:ocx ax:classid="{{{CLASSES[kind]}}}" {space} xmlns:r="{RELATIONSHIP}"'
    if as_text:
        values = (
            f'<ax:ocxPr ax:name="BackColor" ax:value="1"/><ax:ocxPr ax:name="Caption" ax:value="{caption}"/>'
        )
        return {"xml": f'{head} ax:persistence="persistPropertyBag">{values}</ax:ocx>', "number": number}
    return {
        "xml": f'{head} ax:persistence="persistStreamInit" r:id="rId1"/>',
        "bin": stored(kind, caption) if data is None else data,
        "number": number,
    }


def book(anchors=(), controls="", forms=(), *, fmt="xlsx", rows=TABLE, cols="", extra="", more=(), hide=""):
    """A workbook whose sheet "Plan" has a small table and draws `anchors` and `controls`."""
    cells = f"<sheetData>{rows}</sheetData>" if rows else "<sheetData/>"
    links, tail = [], ""
    files = {}
    if anchors:
        links.append(("rId1", "drawing", "../drawings/drawing1.xml"))
        tail += '<drawing r:id="rId1"/>'
        drawn = anchors if isinstance(anchors, str) else f"<xdr:wsDr {XDR}>{''.join(anchors)}</xdr:wsDr>"
        files["xl/drawings/drawing1.xml"] = drawn
    if controls:
        links.append(("rId2", "vmlDrawing", "../drawings/vmlDrawing1.vml"))
        tail += '<legacyDrawing r:id="rId2"/>'
        files["xl/drawings/vmlDrawing1.vml"] = controls
    if forms:
        named = ""
        for n, form in enumerate(forms, 1):
            links.append((f"rId{n + 9}", "control", f"../activeX/activeX{n}.xml"))
            named += f'<control shapeId="{form["number"]}" r:id="rId{n + 9}" name="NAME-OF-CONTROL"/>'
            files[f"xl/activeX/activeX{n}.xml"] = form["xml"]
            if "bin" in form:
                files[f"xl/activeX/activeX{n}.bin"] = form["bin"]
                files[f"xl/activeX/_rels/activeX{n}.xml.rels"] = (
                    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
                    '<Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2006/relationships/'
                    f'activeXControlBinary" Target="activeX{n}.bin"/></Relationships>'
                )
        # Excel names the controls twice, for new and for old versions.
        tail += alternatives(f"<controls>{named}</controls>", f"<controls>{named}</controls>")
    names = ["Plan", *(name for name, _state in more)]
    states = [hide, *(state for _name, state in more)]
    main = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
    files |= {
        "_rels/.rels": relationships([("rId1", "officeDocument", "xl/workbook.xml")]),
        "xl/workbook.xml": f'<workbook xmlns="{main}" xmlns:r="{RELATIONSHIP}"><sheets>'
        + "".join(
            f'<sheet name="{name}" sheetId="{i}" r:id="rId{i}"{state and f" state={chr(34)}{state}{chr(34)}"}/>'
            for i, (name, state) in enumerate(zip(names, states, strict=True), 1)
        )
        + "</sheets></workbook>",
        "xl/_rels/workbook.xml.rels": relationships(
            [(f"rId{i}", "worksheet", f"worksheets/sheet{i}.xml") for i in range(1, len(names) + 1)]
        ),
        "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{main}" xmlns:r="{RELATIONSHIP}">{cols}{cells}{tail}{extra}</worksheet>',
        "xl/worksheets/_rels/sheet1.xml.rels": relationships(links),
    }
    for i in range(2, len(names) + 1):
        files[f"xl/worksheets/sheet{i}.xml"] = (
            f'<worksheet xmlns="{main}"><sheetData>{TABLE}</sheetData></worksheet>'
        )
    types = [("/xl/workbook.xml", SHEET_TYPES[fmt])]
    return pack({"[Content_Types].xml": content_types(types), **files})


def told(doc):
    """The paragraphs of the document, each with its row and column counted from one."""
    raw = doc.content.encode()
    return [
        (b["source"].get("row"), b["source"].get("column"), raw[b["start"] : b["end"]].decode())
        for b in doc.blocks
        if b["kind"] == "text"
    ]


def words(data, fmt="xlsx", **options):
    return [text for _row, _column, text in told(doctwill.load_bytes(f"book.{fmt}", data, **options))]


def hidden(doc):
    return (doc.metadata.get("hidden_content") or {}).get("shapes", 0)


def passages(tmp_path, data, fmt="xlsx"):
    path = tmp_path / f"book.{fmt}"
    path.write_bytes(data)
    (item,) = doctwill.ingest(path)
    return item


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_text_boxes_and_captions_are_text_of_their_sheet(fmt, tmp_path):
    data = book(
        [
            one_cell(20, 3, box("請先更新匯率，再按重新計算")),
            two_cell(
                (4, 2),
                (8, 5),
                box("Bitte zuerst die Stammdaten prüfen", "Danach <b>freigeben</b>".replace("<", "&lt;")),
            ),
            absolute(box("Оновіть курс перед друком")),
        ],
        vml(
            control("Checkbox", "Avec les arrêts", "1, 4, 10, 2, 3, 9, 11, 8"),
            control("Button", "Neu rechnen", "6, 0, 4, 0, 8, 0, 6, 0", number=1026),
        ),
        fmt=fmt,
    )
    doc = doctwill.load_bytes(f"book.{fmt}", data)
    # After the table, from top to bottom. One without a cell comes first.
    assert told(doc) == [
        (None, None, "Оновіть курс перед друком"),
        (5, 3, "Bitte zuerst die Stammdaten prüfen"),
        (5, 3, "Danach \\<b\\>freigeben\\</b\\>"),
        (5, 7, "Neu rechnen"),
        (11, 2, "Avec les arrêts"),
        (21, 4, "請先更新匯率，再按重新計算"),
    ]
    assert doc.content.index("| Pump | 7 |") < doc.content.index("Оновіть")
    assert all(b["source"]["sheet"] == "Plan" for b in doc.blocks if b["kind"] == "text")
    assert "NAME-OF" not in doc.content and not doc.warnings and not hidden(doc)

    item = passages(tmp_path, data, fmt)
    assert item.status == "ok", item.warnings
    (texts,) = [p for p in item.chunks if p["kind"] == "text"]
    assert texts["category"] == "prose"
    assert texts["text"].splitlines()[:4] == [
        "Plan",
        "Оновіть курс перед друком",
        "",
        "Bitte zuerst die Stammdaten prüfen",
    ]
    assert "Danach <b>freigeben</b>" in texts["text"]
    cells = [(e["sheet"], e.get("cell")) for e in texts["evidence"]]
    assert cells == [("Plan", None), ("Plan", "C5"), ("Plan", "G5"), ("Plan", "B11"), ("Plan", "D21")]
    # Each is found by its own words, once.
    index = [text for text, _packet in item.records()]
    for text in ("Оновіть курс", "Stammdaten", "Neu rechnen", "arrêts", "更新匯率"):
        assert sum(text in found for found in index) == 1, text


def test_a_sheet_with_text_boxes_and_no_cell(tmp_path):
    # Excel closes the cells of such a sheet at once: `<sheetData/>`.
    data = book([one_cell(1, 1, box("Read me first"))], rows="", more=[("Data", "")])
    doc = doctwill.load_bytes("book.xlsx", data)
    assert told(doc) == [(2, 2, "Read me first")] and "| Pump | 7 |" in doc.content
    item = passages(tmp_path, data)
    (text,) = [p for p in item.chunks if p["kind"] == "text"]
    assert text["text"] == "Plan\nRead me first" and text["evidence"][0]["cell"] == "B2"
    # A merged area of such a sheet is still no table.
    merged = book(
        [one_cell(1, 1, box("Read me first"))],
        rows="",
        extra='<mergeCells><mergeCell ref="A1:C2"/></mergeCells>',
    )
    assert not doctwill.load_bytes("book.xlsx", merged).tables


def test_a_text_box_of_another_writing_program(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "book.xlsx"
    with writer.Workbook(path) as out:
        sheet = out.add_worksheet("Kassa")
        sheet.write_row("A1", ["Dag", "Bedrag"])
        sheet.insert_textbox("D3", "Vul alleen de gele cellen in.\nBewaar daarna het bestand.")
        sheet.insert_button("D12", {"macro": "Opslaan", "caption": "Bewaren"})
        sheet.write_comment("A1", "NOTE-OF-A-CELL")
    doc = doctwill.load(path)
    assert told(doc) == [
        (3, 4, "Vul alleen de gele cellen in."),
        (3, 4, "Bewaar daarna het bestand."),
        (12, 4, "Bewaren"),
    ]
    # Notes are no text of the sheet, though Excel keeps their boxes beside the controls.
    assert "NOTE-OF-A-CELL" not in doc.content


def test_text_in_groups_alternatives_connectors_and_fields():
    inner = group(box("Deep"), hide=False)
    joined = "<a:r><a:t>Net</a:t></a:r><a:r><a:t> price</a:t></a:r><a:br/><a:fld id='1' type='x'><a:t>2024</a:t></a:fld>"
    line = (
        '<xdr:cxnSp macro=""><xdr:nvCxnSpPr><xdr:cNvPr id="9" name="Line"/></xdr:nvCxnSpPr><xdr:spPr/>'
        f"{body('Goes to B')}</xdr:cxnSp>"
    )
    data = book(
        [
            one_cell(1, 1, group(box("First"), inner, box(joined), hide=False)),
            # A group of alternatives, an anchor of alternatives, and text of alternatives.
            one_cell(2, 1, group(alternatives(box("New look"), box("HIDDEN old look")), hide=False)),
            alternatives(one_cell(3, 1, box("New place")), one_cell(0, 0, box("HIDDEN old place"))),
            one_cell(4, 1, box(alternatives(run("x² is new"), run("HIDDEN picture of x²")))),
            one_cell(5, 1, line),
            # Nothing to tell.
            one_cell(6, 1, box("", "<a:r><a:t>  </a:t></a:r>", "<a:endParaRPr/>")),
            one_cell(7, 1, box("<!-- HIDDEN remark --><a:r><a:t><!-- HIDDEN too -->Said</a:t></a:r>")),
        ]
    )
    doc = doctwill.load_bytes("book.xlsx", data)
    assert told(doc) == [
        (2, 2, "First"),
        (2, 2, "Deep"),
        (2, 2, "Net price  \n2024"),
        (3, 2, "New look"),
        (4, 2, "New place"),
        (5, 2, "x² is new"),
        (6, 2, "Goes to B"),
        (8, 2, "Said"),
    ]
    assert "HIDDEN" not in doc.content and not hidden(doc) and not doc.warnings


def test_hidden_shapes_are_told_nowhere_and_counted(tmp_path):
    # Rows 5, 6 and 10 and columns D and E are hidden; anchors count from zero.
    data = book(
        [
            one_cell(1, 1, box("HIDDEN itself", hide="1")),
            one_cell(1, 1, box("HIDDEN by a flag that is no truth value", hide="maybe")),
            one_cell(
                2, 1, group(box("HIDDEN one"), group(box("HIDDEN two"), hide=False), box("HIDDEN three"))
            ),
            two_cell((4, 1), (5, 2), box("HIDDEN rows")),
            two_cell((11, 3), (12, 4), box("HIDDEN columns"), edit="twoCell"),
            alternatives(two_cell((4, 1), (5, 2), box("HIDDEN rows of an alternative")), ""),
            # These show: one is no more than empty, and the others keep their size or have a row that shows.
            one_cell(3, 1, box("", hide="1")),
            two_cell((4, 10), (5, 11), box("Keeps its size"), edit="oneCell"),
            two_cell((4, 13), (5, 14), box("Keeps its place"), edit="absolute"),
            one_cell(9, 1, box("Starts in a hidden row")),
            two_cell((5, 16), (6, 17), box("One row shows")),
            # It shows the value of a cell in a hidden column, as Excel does.
            one_cell(13, 1, box("Total 4,711", link="$D$5", hide="0")),
        ],
        vml(
            control("Button", "HIDDEN button", style="visibility: hidden", macro="HIDDEN_Macro"),
            f'<v:group style="visibility:hidden">{control("Label", "HIDDEN label")}{control("GBox", "HIDDEN frame")}</v:group>',
            # Without a mark it moves and sizes with its cells. Excel writes the marks for one that does not.
            control("Radio", "HIDDEN option", "1, 0, 4, 0, 3, 5, 5, 9"),
            control("Radio", "Fixed option", "1, 0, 4, 0, 3, 5, 5, 9", marks="<x:SizeWithCells/>"),
            control(
                "Radio",
                "Free option",
                "1, 0, 4, 0, 3, 5, 5, 9",
                marks="<x:MoveWithCells/><x:SizeWithCells>True</x:SizeWithCells>",
            ),
            control(
                "Radio",
                "HIDDEN option that says no",
                "1, 0, 4, 0, 3, 5, 5, 9",
                marks="<x:SizeWithCells>False</x:SizeWithCells>",
            ),
        ),
        fmt="xlsm",
        rows=TABLE + HIDDEN_ROWS,
        cols=HIDDEN_COLUMNS,
        more=[("Other", "")],
    )
    path = tmp_path / "book.xlsm"
    path.write_bytes(data)
    said = everything(path)
    assert [reader for reader, text in said.items() if "HIDDEN" in text] == []
    for text in (
        "Keeps its size",
        "Keeps its place",
        "Starts in a hidden row",
        "One row shows",
        "Total 4,711",
        "Fixed option",
        "Free option",
    ):
        assert text in said["load"] and text in said["ingest"], text
    # A group counts once: two shapes, a group, three anchors; a button, a group and two options.
    assert hidden(doctwill.load(path)) == 10 and hidden(doctwill.load(path, include_workflows=True)) == 10


@pytest.mark.parametrize("state", ["hidden", "veryHidden", "perhaps"])
def test_shapes_of_a_hidden_sheet_stay_out(state):
    data = book(
        [one_cell(1, 1, box("HIDDEN text"))],
        vml(control("Button", "HIDDEN button", macro="HIDDEN_Macro")),
        fmt="xlsm",
        hide=state,
        more=[("Open", "")],
    )
    doc = doctwill.load_bytes("book.xlsm", data, include_workflows=True)
    assert "HIDDEN" not in json.dumps(doc.to_dict()) and "| Pump | 7 |" in doc.content
    # The sheet stands for all that is on it.
    assert doc.metadata["hidden_content"] == {"sheets": 1}


def test_a_sheet_that_does_not_say_what_it_hides_tells_what_keeps_its_size(tmp_path):
    cols = '<cols><col min="0" max="0" width="9" hidden="1" customWidth="1"/></cols>'
    data = book(
        [two_cell((1, 1), (2, 2), box("HIDDEN perhaps")), one_cell(5, 1, box("Ask the office for the key"))],
        cols=cols,
    )
    doc = doctwill.load_bytes("book.xlsx", data)
    assert told(doc) == [(6, 2, "Ask the office for the key")] and hidden(doc) == 1
    item = passages(tmp_path, data)
    assert item.status == "partial"
    assert [p["text"] for p in item.chunks] == ["Plan\nAsk the office for the key"]


def test_the_copy_of_a_control_among_the_shapes_is_not_told_twice(tmp_path):
    data = book(
        [
            alternatives(two_cell((1, 1), (3, 3), stand_in("Start")), ""),
            one_cell(5, 1, group(stand_in("Ready"), box("A frame around it"), hide=False)),
        ],
        vml(control("Button", "Start"), control("Checkbox", "Ready", "1, 0, 5, 0, 3, 5, 6, 5")),
    )
    doc = doctwill.load_bytes("book.xlsx", data)
    assert told(doc) == [(2, 2, "Start"), (6, 2, "A frame around it"), (6, 2, "Ready")]
    # A copy is no hidden shape.
    assert not hidden(doc)


def test_captions_of_controls_and_what_is_no_caption():
    kinds = ["Button", "Checkbox", "Radio", "GBox", "Label"]
    shapes = [control(k, f"Caption of {k}", f"1, 0, {i}, 0, 2, 5, {i}, 9") for i, k in enumerate(kinds, 1)]
    quiet = [
        control("Drop", place="4, 0, 1, 0, 5, 0, 2, 0", marks="<x:FmlaRange>$H$1:$H$3</x:FmlaRange>"),
        control("Spin", place="4, 0, 3, 0, 5, 0, 4, 0"),
        control("Note", "NOTE-OF-A-CELL", "4, 0, 5, 0, 5, 0, 6, 0"),
        # The picture in the header of a printed page is no object of the sheet.
        '<v:shape id="LH"><v:imagedata o:title="NAME-OF-PICTURE"/><v:textbox><div>HEADER</div></v:textbox></v:shape>',
    ]
    doc = doctwill.load_bytes("book.xlsx", book(controls=vml(*shapes, *quiet)))
    assert [text for *_cell, text in told(doc)] == [f"Caption of {k}" for k in kinds]
    assert not any(word in doc.content for word in ("NOTE", "NAME-OF", "HEADER")) and not doc.warnings
    # Only notes: nothing to read, not even a part that is no XML.
    notes = vml(control("Note", "NOTE-OF-A-CELL")).replace("</xml>", "<br></xml>")
    doc = doctwill.load_bytes("book.xlsx", book(controls=notes))
    assert told(doc) == [] and not doc.warnings


def test_a_caption_is_read_as_a_web_page():
    # Excel breaks long lines of the part at spaces, and can leave `br` open as in old web pages.
    text = "Print\r\n   the <font>whole</font>\r\n  list<br>with prices</font></div><div><font>(slow)"
    doc = doctwill.load_bytes("book.xlsx", book(controls=vml(control("Button", text))))
    assert [text for *_cell, text in told(doc)] == ["Print the whole list  \nwith prices", "(slow)"]
    assert not doc.warnings


def test_captions_of_activex_controls(tmp_path):
    forms = [
        active("button", "Bericht für März", 1025),
        active("label", "重新計算", 1026),
        active("check", "Avec les arrêts", 1027),
        active("option", "Тільки підсумки", 1028),
        active("toggle", "Show details", 1029),
        active("check", "From a list of values", 1030, as_text=True),
        # A person typed it, or will. It is no caption.
        active("text", "", 1031, data=stored("text", "", "TYPED-BY-SOMEONE")),
    ]
    shapes = [
        control("Pict", place=f"1, 0, {i}, 0, 2, 5, {i}, 9", number=f["number"])
        for i, f in enumerate(forms, 1)
    ]
    data = book(controls=vml(*shapes), forms=forms, fmt="xlsm")
    doc = doctwill.load_bytes("book.xlsm", data)
    assert told(doc) == [
        (2, 2, "Bericht für März"),
        (3, 2, "重新計算"),
        (4, 2, "Avec les arrêts"),
        (5, 2, "Тільки підсумки"),
        (6, 2, "Show details"),
        (7, 2, "From a list of values"),
    ]
    assert not doc.warnings and "TYPED" not in json.dumps(doc.to_dict())
    assert passages(tmp_path, data, "xlsm").status == "ok"


@pytest.mark.parametrize("cut", [3, 17, 30, -4])
def test_an_activex_control_that_does_not_add_up_costs_its_caption(cut, tmp_path):
    whole = stored("button", "BROKEN caption")
    forms = [active("button", "", 1025, data=whole[:cut]), active("button", "Good caption", 1026)]
    shapes = [control("Pict", place=f"1, 0, {i}, 0, 2, 5, {i}, 9", number=1024 + i) for i in (1, 2)]
    data = book([one_cell(8, 1, box("A text box"))], vml(*shapes), forms, fmt="xlsm")
    doc = doctwill.load_bytes("book.xlsm", data)
    assert [text for *_cell, text in told(doc)] == ["Good caption", "A text box"]
    (warning,) = doc.warnings
    assert warning.startswith("Text boxes or controls of sheet Plan skipped: xl/activeX/activeX1.xml")
    item = passages(tmp_path, data, "xlsm")
    assert item.status == "partial" and warning in item.warnings


def test_a_part_that_cannot_be_read_costs_a_warning(tmp_path):
    shapes = vml(control("Button", "Good caption"))
    broken = f"<xdr:wsDr {XDR}>{one_cell(1, 1, box('Lost'))}"
    flood = f"<xdr:wsDr {XDR}>{one_cell(1, 1, box('Lost'))}{FLOOD}</xdr:wsDr>"
    for drawing in (broken, flood):
        data = book(drawing, shapes, more=[("Data", "")])
        doc = doctwill.load_bytes("book.xlsx", data)
        assert [text for *_cell, text in told(doc)] == ["Good caption"]
        assert doc.content.count("| Pump | 7 |") == 2
        assert any(
            "Text boxes or controls of sheet Plan skipped: xl/drawings/drawing1.xml" in w
            for w in doc.warnings
        )
        item = passages(tmp_path, data)
        assert item.status == "partial" and "Good caption" in json.dumps([dict(p) for p in item.chunks])
    data = book([one_cell(1, 1, box("Good text"))], shapes.replace("</v:shape>", "", 1))
    doc = doctwill.load_bytes("book.xlsx", data)
    assert [text for *_cell, text in told(doc)] == ["Good text"] and len(doc.warnings) == 1


def test_shapes_nested_too_deep_count_as_hidden():
    deep = box("HIDDEN at the bottom")
    for _ in range(70):
        deep = group(deep, hide=False)
    near = box("Within reach")
    for _ in range(30):
        near = group(near, hide=False)
    doc = doctwill.load_bytes("book.xlsx", book([one_cell(1, 1, deep), one_cell(2, 1, near)]))
    assert [text for *_cell, text in told(doc)] == ["Within reach"] and hidden(doc) == 1


def test_a_control_with_a_macro_is_told_once_to_an_index(tmp_path):
    data = book(
        [
            one_cell(3, 1, box("Round shape that prints", macro="[0]!Print_All")),
            one_cell(6, 1, box("Only a note")),
        ],
        vml(control("Button", "Update\r\n   rates", macro="[0]!Update_Rates")),
        fmt="xlsm",
    )
    doc = doctwill.load_bytes("book.xlsm", data, include_workflows=True)
    # The caption is text of the sheet, and what it starts stays with the workflow.
    assert [text for *_cell, text in told(doc)] == ["Update rates", "Round shape that prints", "Only a note"]
    assert "Update_Rates" not in doc.content
    assert [(c["label"], c["target"]) for c in doc.metadata["workflows"]["controls"]] == [
        ("Update rates", "Update_Rates"),
        ("Round shape that prints", "Print_All"),
    ]
    item = passages(tmp_path, data, "xlsm")
    index = [text for text, _packet in item.records()]
    for text in ("Update rates", "Round shape that prints", "Only a note"):
        assert sum(text in found for found in index) == 1, text
    (note,) = [p for p in item.chunks if p["kind"] == "text"]
    assert note["text"] == "Plan\nOnly a note"


def test_long_texts_share_passages_within_the_size(tmp_path):
    native = pytest.importorskip("doctwill._native")
    long = " ".join(f"Schritt {i} steht hier." for i in range(400))
    data = book(
        [one_cell(i, 1, box(f"Hinweis {i} zur Kasse")) for i in range(40)] + [one_cell(50, 2, box(long))]
    )
    path = tmp_path / "book.xlsx"
    path.write_bytes(data)
    for size in (64, 256, 4096):
        (item,) = doctwill.ingest(path, chunk_size=size)
        texts = [p for p in item.chunks if p["kind"] == "text"]
        assert all(native.count_tokens(p["text"]) <= size for p in texts)
        assert all(p["text"].startswith("Plan\n") for p in texts)
        cells = {e["cell"] for p in texts for e in p["evidence"]}
        assert cells == {f"B{i}" for i in range(1, 41)} | {"C51"}
        together = " ".join(p["text"] for p in texts)
        assert all(f"Hinweis {i} zur Kasse" in together for i in range(40))
        assert all(f"Schritt {i} steht" in together for i in range(0, 400, 7))
    assert len(texts) < 4


def test_shapes_come_in_the_same_order_whatever_the_file_does():
    places = [(7, 2), (1, 5), (1, 1), (3, 0)]
    for order in (places, places[::-1]):
        data = book([one_cell(r, c, box(f"At {r} {c}")) for r, c in order])
        assert words(data) == ["At 1 1", "At 1 5", "At 3 0", "At 7 2"]


@pytest.mark.parametrize(
    ("word", "shapes", "pictures"),
    [
        (None, True, True),
        ("all", True, True),
        # A gray box stands in the place of each picture and each chart.
        ("placeholders", True, False),
        ("none", False, False),
        # A word that no workbook has does not say that the objects show.
        ("All", False, False),
    ],
)
def test_a_workbook_can_hide_all_its_objects_at_once(tmp_path, word, shapes, pictures):
    writer = pytest.importorskip("xlsxwriter")
    built = io.BytesIO()
    with writer.Workbook(built) as plan:
        sheet = plan.add_worksheet("Plan")
        sheet.write_column("A1", ["Month", "May", "June"])
        sheet.write_column("B1", ["Count", 4, 9])
        sheet.insert_textbox("E2", "How to fill in this sheet")
        sheet.insert_button("E12", {"macro": "Recalculate", "caption": "Calculate again"})
        sheet.insert_image("E20", "stamp.png", {"image_data": io.BytesIO(shown())})
        places = [plan.add_chart({"type": "column"}), plan.add_chart({"type": "line"})]
        for name, chart in zip(["Produced", "Forecast"], places, strict=True):
            chart.add_series({"name": name, "categories": "=Plan!$A$2:$A$3", "values": "=Plan!$B$2:$B$3"})
        sheet.insert_chart("K2", places[0])
        # This chart is a sheet and not an object above one.
        plan.add_chartsheet("Overview").set_chart(places[1])
    with zipfile.ZipFile(built) as old:
        parts = {name: old.read(name) for name in old.namelist()}
    if word:
        main = parts["xl/workbook.xml"]
        assert main.count(b"<workbookPr ") == 1
        parts["xl/workbook.xml"] = main.replace(
            b"<workbookPr ", f'<workbookPr showObjects="{word}" '.encode()
        )
    f = tmp_path / "book.xlsx"
    f.write_bytes(archive(parts))

    doc = doctwill.load(f, include_workflows=True)
    for text in ("How to fill in this sheet", "Calculate again"):
        assert (text in doc.content) == shapes
    assert ("Produced" in doc.content) == pictures
    assert "Forecast" in doc.content and "| June | 9 |" in doc.content
    assert len(doc.metadata["workflows"]["controls"]) == shapes
    images, read = extracted("book.xlsx", f.read_bytes())
    assert len(images) == pictures
    counts = read.metadata.get("hidden_content", {})
    assert counts == ({} if shapes else {"shapes": 2}) | ({} if pictures else {"pictures": 1})
    unclear = [w for w in doc.warnings if "does not say clearly whether they show" in w]
    assert len(unclear) == (word == "All") == ("incomplete" in doc.metadata)

    said = everything(f)
    for reader, text in said.items():
        assert pictures or "Produced" not in text, reader
        assert shapes or "How to fill" not in text and "Calculate again" not in text, reader
    assert pictures == ("Produced" in said["ingest"]) and shapes == ("Recalculate" in said["ingest"])


def test_drawings_made_to_take_long_are_read_in_one_pass():
    shape = '<xdr:sp macro="m"><xdr:nvSpPr/><xdr:txBody><a:p>'
    within = "<v:shape><x:ClientData ObjectType='Label'/><v:textbox>"

    def files(many):
        nested = shape * many + run("Inside") + "</a:p></xdr:txBody></xdr:sp>" * many
        last = 10 * many
        return [
            # Shapes in shapes, text boxes in text boxes, and a shape that says what it is again and again.
            book([one_cell(1, 1, nested)]),
            book(controls=vml(within * many, "Inside", "</v:textbox></v:shape>" * many)),
            book(
                controls=vml(
                    "<v:shape>", "<x:ClientData ObjectType='Label'/>" * (5 * many // 2), "</v:shape>"
                )
            ),
            # Many objects over many hidden rows.
            book(
                [two_cell((0, 1), (last - 1, 2), box("HIDDEN"))] * (many // 10),
                rows="".join(f'<row r="{r}" hidden="1"/>' for r in range(1, last + 1)),
            ),
        ]

    def spent(data):
        seconds = []
        for _ in range(3):
            start = time.process_time()
            doc = doctwill.load_bytes("book.xlsx", data)
            seconds.append(time.process_time() - start)
        return min(seconds), doc

    # As much as a part can hold that is packed this well: four million bytes.
    docs = []
    for small, large in zip(files(10_000), files(40_000), strict=True):
        (before, _), (after, doc) = spent(small), spent(large)
        # Four times as much takes about four times as long, and not sixteen times.
        assert after < 10 * before + 0.01
        docs.append(doc)
    assert not any("skipped" in warning for doc in docs for warning in doc.warnings)
    assert hidden(docs[3]) == 4_000 and "HIDDEN" not in docs[3].content
