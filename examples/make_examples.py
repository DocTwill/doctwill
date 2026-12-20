"""Write the two example files of the README: python make_examples.py [FOLDER]

plant.xlsm has two sheets, formulas, a button and the program behind it. pump-room.dxf is a drawing with a title
block, rooms, doors, a dimension and a table drawn with lines. Both are made up, with the standard library only.
"""

import struct
import sys
import zipfile
from pathlib import Path
from xml.sax.saxutils import escape

PROGRAM = """\
Sub CreateOrder()
' Copies every part below its minimum to the order sheet
Dim r
For r = 4 To 7
  If Worksheets("Stock").Cells(r, 6).Value > 0 Then AddLine r
Next
Worksheets("Order").Range("B2").Value = Date
MsgBox "The order is ready. Check it before you send it."
End Sub

Private Sub AddLine(r)
Dim n
n = Worksheets("Order").Range("A1000").End(-4162).Row + 1
Worksheets("Order").Cells(n, 1).Value = Worksheets("Stock").Cells(r, 1).Value
Worksheets("Order").Cells(n, 2).Value = Worksheets("Stock").Cells(r, 6).Value
End Sub
"""

STOCK = [
    ["Spare parts, pump station 3"],
    [],
    ["Part", "Description", "Shelf", "On hand", "Minimum", "To order"],
    ["P-100", "Shaft seal 40 mm", "A2", 12, 20, ("MAX(0,E4-D4)", 8)],
    ["P-200", "Bearing 6204", "A3", 55, 30, ("MAX(0,E5-D5)", 0)],
    ["P-300", "Filter cartridge 10 µm", "B1", 4, 10, ("MAX(0,E6-D6)", 6)],
    ["P-400", "Coupling sleeve", "B4", 2, 6, ("MAX(0,E7-D7)", 4)],
]
ORDER = [
    ["Purchase order"],
    ["Date"],
    ["Supplier", "Nordwind Technik"],
    ["Part", "Quantity"],
]


def sheet(rows, tail=""):
    body = ""
    for r, row in enumerate(rows, 1):
        cells = ""
        for c, value in enumerate(row):
            place = f"{'ABCDEFGH'[c]}{r}"
            if isinstance(value, tuple):
                cells += f'<c r="{place}"><f>{value[0]}</f><v>{value[1]}</v></c>'
            elif isinstance(value, str):
                cells += f'<c r="{place}" t="inlineStr"><is><t>{escape(value)}</t></is></c>'
            else:
                cells += f'<c r="{place}"><v>{value}</v></c>'
        body += f'<row r="{r}">{cells}</row>'
    return (
        '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
        f"<sheetData>{body}</sheetData>{tail}</worksheet>"
    )


def packed(data):
    """A stream in the container of MS-OVBA 2.4.1, stored without copy tokens."""
    out = bytearray([1])
    for start in range(0, len(data), 3584):
        chunk = data[start : start + 3584]
        block = b"".join(b"\0" + chunk[i : i + 8] for i in range(0, len(chunk), 8))
        out += struct.pack("<H", 0xB000 + len(block) - 1) + block
    return bytes(out)


def project(code, module="Purchasing"):
    """The VBA project: a compound file with one directory stream and one module."""
    free, end, fat = 0xFFFFFFFF, 0xFFFFFFFE, 0xFFFFFFFD

    def record(tag, data=b""):
        return struct.pack("<HI", tag, len(data)) + data

    directory = b"".join(
        [
            record(3, struct.pack("<H", 1252)),
            record(15, b"\1\0"),
            record(0x19, module.encode()),
            record(0x1A, module.encode()),
            record(0x31, bytes(4)),
            record(0x21),
            record(0x2B),
            record(0x10),
        ]
    )

    def entry(name, kind, child=free, right=free, sector=end, size=0):
        text = (name + "\0").encode("utf-16-le")
        return struct.pack("<64sHBBIII36xIQ", text, len(text), kind, 1, free, right, child, sector, size)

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
    return (
        bytes(header)
        + entries
        + struct.pack("<128I", *table, *([free] * (128 - len(table))))
        + packed(directory).ljust(4096, b"\0")
        + packed(code.replace("\n", "\r\n").encode("cp1252")).ljust(4096, b"\0")
    )


def workbook(path):
    def links(*items):
        return (
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            + "".join(f'<Relationship Id="{i}" Type="{t}" Target="{to}"/>' for i, t, to in items)
            + "</Relationships>"
        )

    office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
    button = (
        '<xml xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office" '
        'xmlns:x="urn:schemas-microsoft-com:office:excel"><v:shape id="_x0000_s1025" type="#_x0000_t201">'
        "<v:textbox><div><font>Create order</font></div></v:textbox>"
        '<x:ClientData ObjectType="Button"><x:Anchor>7, 0, 2, 0, 9, 0, 4, 0</x:Anchor>'
        "<x:FmlaMacro>[0]!CreateOrder</x:FmlaMacro></x:ClientData></v:shape></xml>"
    )
    files = {
        "[Content_Types].xml": '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        '<Default Extension="vml" ContentType="application/vnd.openxmlformats-officedocument.vmlDrawing"/>'
        '<Default Extension="bin" ContentType="application/vnd.ms-office.vbaProject"/>'
        '<Override PartName="/xl/workbook.xml" '
        'ContentType="application/vnd.ms-excel.sheet.macroEnabled.main+xml"/>'
        '<Override PartName="/xl/worksheets/sheet1.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
        '<Override PartName="/xl/worksheets/sheet2.xml" '
        'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>',
        "_rels/.rels": links(("rId1", f"{office}/officeDocument", "xl/workbook.xml")),
        "xl/workbook.xml": '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
        f'xmlns:r="{office}"><sheets><sheet name="Stock" sheetId="1" r:id="rId1"/>'
        '<sheet name="Order" sheetId="2" r:id="rId2"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": links(
            ("rId1", f"{office}/worksheet", "worksheets/sheet1.xml"),
            ("rId2", f"{office}/worksheet", "worksheets/sheet2.xml"),
            ("rId3", "http://schemas.microsoft.com/office/2006/relationships/vbaProject", "vbaProject.bin"),
        ),
        "xl/worksheets/sheet1.xml": sheet(STOCK, '<legacyDrawing r:id="rId1"/>'),
        "xl/worksheets/_rels/sheet1.xml.rels": links(
            ("rId1", f"{office}/vmlDrawing", "../drawings/vmlDrawing1.vml")
        ),
        "xl/worksheets/sheet2.xml": sheet(ORDER),
        "xl/drawings/vmlDrawing1.vml": button,
        "xl/vbaProject.bin": project(PROGRAM),
    }
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in files.items():
            z.writestr(name, data)


def drawing(path):
    """AutoCAD 2000 text format with the fewest records that a reader needs."""
    out, handle = [], [0x100]

    def put(*pairs):
        for code, value in pairs:
            out.extend([str(code), str(value)])

    def entity(kind, layer, *pairs):
        handle[0] += 1
        put((0, kind), (5, f"{handle[0]:X}"), (8, layer), *pairs)

    def text(x, y, height, words, layer):
        entity("TEXT", layer, (10, x), (20, y), (30, 0), (40, height), (1, words))

    def line(x1, y1, x2, y2, layer):
        entity("LINE", layer, (10, x1), (20, y1), (30, 0), (11, x2), (21, y2), (31, 0))

    def box(x, y, w, h, layer):
        entity(
            "LWPOLYLINE", layer, (90, 4), (70, 1), *[
                pair for px, py in ((x, y), (x + w, y), (x + w, y + h), (x, y + h)) for pair in ((10, px), (20, py))
            ]
        )  # fmt: skip

    put(
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1015"),
        (9, "$INSUNITS"),
        (70, 4),
        (0, "ENDSEC"),
    )
    put((0, "SECTION"), (2, "TABLES"), (0, "TABLE"), (2, "LAYER"), (70, 5))
    for name in ("WALLS", "ROOMS", "VALVES", "SCHEDULE", "TITLE"):
        put((0, "LAYER"), (2, name), (70, 0), (62, 7), (6, "CONTINUOUS"))
    put((0, "ENDTAB"), (0, "ENDSEC"))
    put((0, "SECTION"), (2, "BLOCKS"), (0, "BLOCK"), (8, "0"), (2, "GATE_VALVE"), (70, 2))
    put((10, 0), (20, 0), (30, 0), (3, "GATE_VALVE"))
    entity("CIRCLE", "0", (10, 0), (20, 0), (30, 0), (40, 60))
    entity(
        "ATTDEF", "0", (10, 0), (20, 80), (30, 0), (40, 50), (1, ""), (3, "Valve number"), (2, "TAG"), (70, 0)
    )
    entity(
        "ATTDEF",
        "0",
        (10, 0),
        (20, 140),
        (30, 0),
        (40, 50),
        (1, ""),
        (3, "Nominal size"),
        (2, "SIZE"),
        (70, 0),
    )
    put((0, "ENDBLK"), (8, "0"), (0, "ENDSEC"))
    put((0, "SECTION"), (2, "ENTITIES"))
    for x, y, w, h, name in ((0, 0, 6000, 4000, "PUMP ROOM"), (6000, 0, 3000, 4000, "CONTROL ROOM")):
        box(x, y, w, h, "WALLS")
        text(x + 300, y + 3500, 200, name, "ROOMS")
        text(x + 300, y + 3200, 150, f"{w * h / 1e6:.1f} m2", "ROOMS")
    for x, y, tag, size in (
        (1500, 1200, "V-101", "DN80"),
        (3000, 1200, "V-102", "DN80"),
        (4500, 1200, "V-103", "DN50"),
    ):
        entity("INSERT", "VALVES", (66, 1), (2, "GATE_VALVE"), (10, x), (20, y), (30, 0))
        entity("ATTRIB", "VALVES", (10, x), (20, y + 80), (30, 0), (40, 50), (1, tag), (2, "TAG"), (70, 0))
        entity("ATTRIB", "VALVES", (10, x), (20, y + 140), (30, 0), (40, 50), (1, size), (2, "SIZE"), (70, 0))
        entity("SEQEND", "VALVES")
    rows = (
        ("VALVE", "SIZE", "SERVES"),
        ("V-101", "DN80", "PUMP 1 SUCTION"),
        ("V-102", "DN80", "PUMP 2 SUCTION"),
        ("V-103", "DN50", "DRAIN"),
    )
    left, top, widths = 0, -800, (1200, 1000, 2600)
    for r in range(len(rows) + 1):
        line(left, top - 300 * r, left + sum(widths), top - 300 * r, "SCHEDULE")
    for c in range(len(widths) + 1):
        x = left + sum(widths[:c])
        line(x, top, x, top - 300 * len(rows), "SCHEDULE")
    for r, row in enumerate(rows):
        for c, words in enumerate(row):
            text(left + sum(widths[:c]) + 80, top - 300 * r - 200, 120, words, "SCHEDULE")
    text(6000, -900, 300, "PUMP STATION 3", "TITLE")
    text(6000, -1300, 150, "GROUND FLOOR PLAN, SCALE 1:50", "TITLE")
    text(6000, -1600, 150, "DRAWING NO. PS3-101 REV B", "TITLE")
    put((0, "ENDSEC"), (0, "EOF"))
    Path(path).write_text("\n".join(out) + "\n", encoding="ascii")


if __name__ == "__main__":
    folder = Path(sys.argv[1] if len(sys.argv) > 1 else ".")
    folder.mkdir(parents=True, exist_ok=True)
    workbook(folder / "plant.xlsm")
    drawing(folder / "pump-room.dxf")
    for name in ("plant.xlsm", "pump-room.dxf"):
        print("wrote", folder / name)
