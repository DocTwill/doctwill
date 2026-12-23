"""Legacy workbooks tell what their records prove to show. What a damaged file leaves open stays out,
a warning names it, and the rest is read."""

import io
import struct
import zlib

import doctwill
import pytest
from test_hidden_workbook import TYPED, everything

xlwt = pytest.importorskip("xlwt")
container = pytest.importorskip("xlwt.CompoundDoc")

BOF, EOF, ROW, COLUMNS, FORMAT, XF, DIRECTORY = 0x0809, 0x000A, 0x0208, 0x007D, 0x041E, 0x00E0, 0x0085
NOTE, OBJECT, TEXT, CONTINUE, CHART_TEXT = 0x001C, 0x005D, 0x01B6, 0x003C, 0x100D
SECRETS = ["secret", "92000", "93000"]


def wages(closed=True):
    """The records of three sheets. The first one hides a column, a row and what some cells hold, and
    the last one is hidden."""
    book = xlwt.Workbook()
    sheet = book.add_sheet("Löhne")
    none = xlwt.easyxf(num_format_str=";;;")
    for c, name in enumerate(["Person", "Level", "Wage", "Grade", "Days"]):
        sheet.write(0, c, name)
    for r in range(1, 9):
        sheet.write(r, 0, "secret-person" if r == 4 else f"Person {r}")
        sheet.write(r, 1, r)
        sheet.write(r, 2, 920000 + r)
        sheet.write(r, 3, 930000 + r, none)
        sheet.write(r, 4, r * 3)
    sheet.col(2).hidden = True
    sheet.row(4).hidden = True
    other = book.add_sheet("Orte")
    for r, values in enumerate([("Town", "People"), ("Tainan", 1850000)]):
        for c, value in enumerate(values):
            other.write(r, c, value)
    if closed:
        last = book.add_sheet("secret-name")
        last.write(0, 0, "secret-sheet")
        last.visibility = 1
    stream, at, found = book.get_biff_data(), 0, []
    while at < len(stream):
        kind, size = struct.unpack_from("<HH", stream, at)
        found.append((kind, stream[at + 4 : at + 4 + size]))
        at += 4 + size
    return found


def packed(records):
    return b"".join(struct.pack("<HH", kind, len(data)) + data for kind, data in records)


def compound(stream, name="Workbook"):
    out = io.BytesIO()
    container.XlsDoc().save(out, bytes(stream))
    # The directory of a compound file holds the name in 64 bytes, and its length behind them.
    old, new = ("Workbook".encode("utf-16-le"), name.encode("utf-16-le"))
    head, tail = out.getvalue().split(old + bytes(48))
    return head + new.ljust(64, b"\0") + struct.pack("<H", len(new) + 2) + tail[2:]


def workbook(records, name="Workbook"):
    """A file of these records. Its directory points to where the sheets are now."""
    stream = bytearray(packed(records))
    at, depth, entries, starts = 0, 0, [], []
    for kind, data in records:
        if kind == DIRECTORY:
            entries.append(at + 4)
        if kind == BOF:
            if at and not depth:
                starts.append(at)
            depth += 1
        depth -= kind == EOF
        at += 4 + len(data)
    for entry, start in zip(entries, starts, strict=True):
        struct.pack_into("<I", stream, entry, start)
    return compound(stream, name)


def changed(records, kind, change, which=lambda data: True):
    """The records with those of one kind replaced, or without them where `change` gives none."""
    assert any(k == kind and which(data) for k, data in records)
    new = [(k, change(data) if k == kind and which(data) else data) for k, data in records]
    return [(k, data) for k, data in new if data is not None]


def cut(kind, size, which=lambda data: True):
    return lambda records: changed(records, kind, lambda data: data[:size], which)


def number(data, at=0):
    return struct.unpack_from("<H", data, at)[0]


def silent(data):
    return b";;;" in data or ";;;".encode("utf-16-le") in data


def style(size):
    """Cuts the style that belongs to the format that shows nothing."""

    def cut(records):
        (own,) = (number(data) for kind, data in records if kind == FORMAT and silent(data))
        return changed(records, XF, lambda data: data[:size], lambda data: number(data, 2) == own)

    return cut


def told(path, data, stops=TYPED):
    path.write_bytes(data)
    said = everything(path, stops=stops)
    assert not [(reader, word) for reader, text in said.items() for word in SECRETS if word in text]
    return said


FOURTH = (4).to_bytes(2, "little")
LINES = "Left out rows or columns of sheet Löhne: their records do not say whether they show."
UNCLEAR = "Left out the contents of sheet Löhne: it hides rows or columns, and the file does not say which."
CELLS = "Left out 7 cells of sheet Löhne whose number format cannot be read."


@pytest.mark.parametrize(
    ("change", "warning"),
    [
        (cut(ROW, 4, lambda data: data[:2] == FOURTH), LINES),
        (cut(COLUMNS, 6, lambda data: data[8] & 1), LINES),
        (cut(ROW, 1, lambda data: data[:2] == FOURTH), UNCLEAR),
        (cut(COLUMNS, 2, lambda data: data[8] & 1), UNCLEAR),
        (lambda records: changed(records, COLUMNS, lambda d: d[:2] + b"\1\0" + d[4:]), UNCLEAR),
        (style(3), CELLS),
        (cut(FORMAT, 6, silent), CELLS),
        (lambda records: changed(records, FORMAT, lambda d: d[:4] + b"\x0c" + d[5:], silent), CELLS),
        (lambda records: changed(records, FORMAT, lambda d: None, silent), CELLS),
    ],
)
def test_a_damaged_record_shows_nothing_that_was_hidden(tmp_path, change, warning):
    f = tmp_path / "wages.xls"
    said = told(f, workbook(change(wages())))
    for reader in ("load", "ingest"):
        assert "Tainan" in said[reader]
        # The rest of the sheet is there, unless nobody knows what that is.
        assert ("Person 3" in said[reader]) is (warning != UNCLEAR)
    doc = doctwill.load(f)
    assert doc.warnings == [warning] and doc.metadata["incomplete"]
    assert doc.metadata["hidden_content"]["sheets"] == 1
    (item,) = doctwill.ingest(f)
    assert item.status == "partial" and warning in item.warnings


def test_a_cell_without_a_style_stays_out(tmp_path):
    records = wages()
    (own,) = (number(data) for kind, data in records if kind == FORMAT and silent(data))
    last = max(at for at, (kind, _) in enumerate(records) if kind == XF)
    assert number(records.pop(last)[1], 2) == own
    f = tmp_path / "wages.xls"
    said = told(f, workbook(records))
    assert "Person 3" in said["load"] and doctwill.load(f).warnings == [CELLS]


def astray(data, which):
    """The file with some entries of its directory pointing to nowhere."""
    entries = [entry for kind, entry in wages() if kind == DIRECTORY]
    for entry in which:
        place = data.index(entries[entry][4:]) - 4
        data = data[:place] + b"\x77\x77\0\0" + data[place + 4 :]
    return data


def test_a_sheet_that_may_be_hidden_is_not_told(tmp_path):
    f = tmp_path / "wages.xls"
    note = "Left out a sheet: the file does not say whether it is hidden."
    before = doctwill.load_bytes("wages.xls", workbook(wages()))
    assert before.warnings == [] and "Person 3" in before.content and "Tainan" in before.content
    # The first entry is cut behind its state, and nothing says which sheet the last one hides.
    records = wages()
    first = next(at for at, (kind, _) in enumerate(records) if kind == DIRECTORY)
    records[first] = (DIRECTORY, records[first][1][:5])
    said = told(f, astray(workbook(records), [2]))
    assert "Person 3" in said["load"] and "Tainan" in said["load"]
    doc = doctwill.load(f)
    assert doc.warnings == [note] and doc.metadata["incomplete"]
    # The first entry ends before its state. Its sheet counts as unknown, not as hidden.
    records[first] = (DIRECTORY, records[first][1][:4])
    said = told(f, workbook(records))
    assert "Person 3" not in said["load"] and "Tainan" in said["load"]
    doc = doctwill.load(f)
    assert doc.warnings == [note] and doc.metadata["hidden_content"] == {"sheets": 1}
    # No entry points to a sheet.
    f.write_bytes(astray(workbook(wages()), range(3)))
    doc = doctwill.load(f)
    assert doc.content == "" and doc.warnings == [note] * 2
    assert "secret" not in str(doc.to_dict())
    # That is no matter where none is hidden.
    doc = doctwill.load_bytes("wages.xls", astray(workbook(wages(closed=False)), range(2)))
    assert doc.content == before.content and doc.warnings == []


def test_a_file_that_ends_early_says_so():
    records = wages()
    starts = [at for at, (kind, _) in enumerate(records) if kind == BOF]
    row = next(at for at, (kind, _) in enumerate(records) if at > starts[1] and kind == ROW)
    size = [len(packed(records[:end])) for end in (2, row + 3, starts[2], starts[3])]
    stream = packed(records)
    # The last record of a sheet has four bytes.
    for end, told in ((size[0], 0), (size[1], 0), (size[2] - 4, 0), (size[3] - 4, 1), (size[3], 2)):
        doc = doctwill.load_bytes("wages.xls", compound(stream[:end]))
        said = str(doc.to_dict())
        assert not [word for word in SECRETS if word in said]
        assert ("Person 3" in said) is (told > 0) and ("Tainan" in said) is (told > 1)
        # Between two sheets nothing shows that there was more.
        assert doc.warnings == (["The workbook ends early. What follows is missing."] if told < 2 else [])


def excel_95(records):
    """The same workbook as Excel 5 and 95 write it: texts of one byte for each character in their
    cells, and shorter heads."""
    (table,) = (data for kind, data in records if kind == 0x00FC)
    texts, at = [], 8
    while at < len(table):
        count, flags = struct.unpack_from("<HB", table, at)
        size = count * (2 if flags & 1 else 1)
        texts.append(table[at + 3 : at + 3 + size].decode("utf-16-le" if flags & 1 else "latin-1"))
        at += 3 + size
    for kind, data in records:
        if kind == BOF:
            data = struct.pack("<HH", 0x0500, number(data, 2)) + data[4:8]
        elif kind == DIRECTORY:
            name = data[8:].decode("utf-16-le" if data[7] & 1 else "latin-1").encode("cp1252")
            data = data[:6] + bytes([len(name)]) + name
        elif kind == FORMAT:
            code = data[5:].decode("utf-16-le" if data[4] & 1 else "latin-1").encode("cp1252")
            data = data[:2] + bytes([len(code)]) + code
        elif kind == 0x00FD:
            kind, text = 0x0204, texts[number(data, 6)].encode("cp1252")
            data = data[:6] + struct.pack("<H", len(text)) + text
        elif kind == 0x0042:
            data = struct.pack("<H", 1252)
        elif kind == 0x00FC:
            continue
        yield kind, data


def test_excel_95_hides_the_same(tmp_path):
    f = tmp_path / "wages.xls"
    told(f, workbook(list(excel_95(wages())), name="Book"))
    old, new = doctwill.load(f), doctwill.load_bytes("wages.xls", workbook(wages()))
    assert old.content == new.content and "| Person 5 | 5 |  | 15 |" in old.content
    assert old.warnings == [] and old.metadata["hidden_content"] == new.metadata["hidden_content"]


def test_biff5_without_xf_or_format_records_reads_general_cells():
    def label(row, col, xf, text):
        raw = text.encode("cp1252")
        return (0x0204, struct.pack("<HHHH", row, col, xf, len(raw)) + raw)

    def num(row, col, xf, val):
        return (0x0203, struct.pack("<HHHd", row, col, xf, val))

    bof_book = (BOF, struct.pack("<HHHH", 0x0500, 0x0005, 0, 0))
    bof_sheet = (BOF, struct.pack("<HHHH", 0x0500, 0x0010, 0, 0))
    sheet_entry = (DIRECTORY, struct.pack("<IHB", 0, 0, 4) + b"Data")
    body = [
        bof_sheet,
        label(0, 0, 15, "Client"),
        label(0, 1, 15, "Revenue"),
        label(1, 0, 15, "Acme"),
        num(1, 1, 15, 420.5),
        (EOF, b""),
    ]
    clean = workbook([bof_book, sheet_entry, (EOF, b""), *body], name="Book")
    doc = doctwill.load_bytes("minimal.xls", clean)
    assert not doc.warnings
    assert "Client" in doc.content and "Acme" in doc.content and "420.5" in doc.content

    # If a custom FORMAT is declared without XF records, cells are still withheld safely.
    hiding_fmt = (FORMAT, struct.pack("<HB", 164, 3) + b";;;")
    masked = workbook([bof_book, hiding_fmt, sheet_entry, (EOF, b""), *body], name="Book")
    doc_masked = doctwill.load_bytes("masked.xls", masked)
    assert "Acme" not in doc_masked.content and doc_masked.metadata["incomplete"]


def before_excel_5(version, *, flat=(), narrow=(), formats=(), looks=None):
    """One sheet without a container. The rows of `flat` have no height, the columns of `narrow` no
    width. `looks` has the numbers of the formats of single cells, which only Excel 2 writes in this way."""
    first = {2: 0x0009, 3: 0x0209, 4: 0x0409}[version]
    records = [(first, struct.pack("<HHH", version, 0x0010, 0)[: 4 if version == 2 else 6])]
    for code in ["General", "0.00", "#,##0;-#,##0", "m/d/yy", *formats]:
        text = bytes([len(code)]) + code.encode()
        records.append((0x041E, b"\0\0" + text) if version == 4 else (0x001E, text))
    for c in narrow:
        data = struct.pack("<HHHHH", c, c, 0, 0, 1)
        records.append((0x0024, bytes([c, c, 0, 0])) if version == 2 else (COLUMNS, data))
    cells = [["Item", "Price", "Stock"], ["Pump", 12.5, 4], ["Valve", 777.25, 5], ["Pipe", 3, 6]]
    for r in range(len(cells)):
        size = 0 if r in flat else 255
        if version == 2:
            records.append((0x0008, struct.pack("<HHHHHB", r, 0, 3, size, 0, 0)))
        else:
            records.append((ROW, struct.pack("<HHHHHHHH", r, 0, 3, 255, 0, 0, 0 if size else 0x20, 0)))
    for r, values in enumerate(cells):
        for c, value in enumerate(values):
            at = struct.pack("<HHBB", r, c, 0, (looks or {}).get((r, c), 0))
            if isinstance(value, str):
                size = struct.pack("<H", len(value)) if version > 2 else bytes([0, len(value)])
                records.append((0x0204 if version > 2 else 0x0004, at + size + value.encode()))
            else:
                data = at + bytes(version == 2) + struct.pack("<d", value)
                records.append((0x0203 if version > 2 else 0x0003, data))
    return packed([*records, (EOF, b"")])


@pytest.mark.parametrize("version", [2, 3, 4])
def test_the_first_versions_of_excel_hide_rows_and_columns_too(version):
    def load(**options):
        return doctwill.load_bytes("stock.xls", before_excel_5(version, **options))

    def rows(doc):
        return [line for line in doc.content.splitlines() if line.startswith("| ") and "---" not in line]

    whole = ["| Item | Price | Stock |", "| Pump | 12.5 | 4 |", "| Valve | 777.25 | 5 |", "| Pipe | 3 | 6 |"]
    assert rows(load()) == whole and load().warnings == []
    doc = load(flat=[2])
    assert rows(doc) == [*whole[:2], whole[3]] and doc.metadata["hidden_content"] == {"rows": 1}
    doc = load(narrow=[1])
    assert rows(doc) == ["| Item | Stock |", "| Pump | 4 |", "| Valve | 5 |", "| Pipe | 6 |"]
    # One of the formats in the file hides its cells. Excel 2 says with each cell which one it has.
    doc = load(formats=[";;;"])
    if version == 2:
        assert rows(doc) == whole and doc.warnings == []
        doc = load(formats=[";;;"], looks={(1, 0): 4, (2, 1): 4, (3, 1): 1})
        assert rows(doc) == [whole[0], "|  | 12.5 | 4 |", "| Valve |  | 5 |", "| Pipe | 3.00 | 6 |"]
        assert doc.metadata["hidden_content"] == {"cells": 2}
        return
    # The records with the looks of Excel 3 and 4 are not in this file.
    assert rows(doc) == [] and doc.metadata["incomplete"]
    assert doc.warnings == [
        "Left out the contents of sheet Sheet1: it hides values, and the file does not say which."
    ]


@pytest.mark.parametrize("version", [3, 4])
def test_biff3_and_biff4_with_xf_records_format_and_hide_per_cell(version):
    bof_tag = {3: 0x0209, 4: 0x0409}[version]
    fmt_tag = {3: 0x001E, 4: 0x041E}[version]
    xf_tag = {3: 0x0243, 4: 0x0443}[version]
    records = [(bof_tag, struct.pack("<HHH", version, 0x0010, 0))]
    # Font 0 regular, Font 1 bold (grbit bit 0 = 1)
    records.append((0x0231, struct.pack("<HHH", 200, 0, 0) + b"\x05Arial"))
    records.append((0x0231, struct.pack("<HHH", 200, 1, 0) + b"\x05Arial"))
    # Sequential FORMAT table: 0=General, 1=0.00%, 2="Yes";"Yes";"No" (unused), 3=;;;
    for code in ("General", "0.00%", '"Yes";"Yes";"No"', ";;;"):
        body = bytes([len(code)]) + code.encode()
        records.append((fmt_tag, (b"\0\0" + body) if version == 4 else body))
    # XF 0: regular General; XF 1: bold General; XF 2: regular 0.00%; XF 3: hidden ;;;
    for font_id, fmt_id in ((0, 0), (1, 0), (0, 1), (0, 3)):
        records.append((xf_tag, bytes([font_id, fmt_id]) + bytes(10)))

    def label(r, c, xf, text):
        raw = text.encode("cp1252")
        return (0x0204, struct.pack("<HHHH", r, c, xf, len(raw)) + raw)

    def num(r, c, xf, val):
        return (0x0203, struct.pack("<HHHd", r, c, xf, val))

    records.extend(
        [
            label(0, 0, 1, "Item"),
            label(0, 1, 1, "Rate"),
            label(0, 2, 1, "Secret"),
            label(1, 0, 0, "Pump"),
            num(1, 1, 2, 0.125),
            num(1, 2, 3, 99999),
            (EOF, b""),
        ]
    )
    doc = doctwill.load_bytes("old.xls", packed(records))
    assert not doc.warnings
    assert "Pump" in doc.content and "12.50%" in doc.content
    assert "99999" not in doc.content
    assert doc.metadata["hidden_content"] == {"cells": 1}


def note(row, column, shape, text):
    """The records of a note. The object and its text come first."""
    return [
        (OBJECT, struct.pack("<HHHHH16x", 0x15, 0x12, 0x19, shape, 0)),
        (TEXT, struct.pack("<HHHHHHHI", 0, 0, 0, 0, 0, len(text), 0, 0)),
        (CONTINUE, b"\0" + text.encode()),
        (NOTE, struct.pack("<HHHHHB", row, column, 0, shape, 3, 0) + b"Ann\0"),
    ]


def chart(name):
    """A chart without a place, so that it could lie over hidden cells."""
    return [
        (OBJECT, struct.pack("<HHHHH16x", 0x15, 0x12, 0x05, 9, 0)),
        (BOF, struct.pack("<HHHH", 0x0600, 0x0020, 0, 0)),
        (0x1025, bytes(32)),
        (0x1033, b""),
        (CHART_TEXT, b"\0\0" + bytes([len(name), 0]) + name.encode()),
        (0x1027, struct.pack("<3H", 1, 0, 0)),
        (0x1034, b""),
        (EOF, b""),
    ]


def test_notes_and_charts_stay_with_what_they_belong_to(tmp_path):
    records = wages()
    ends = [at for at, (kind, _) in enumerate(records) if kind == EOF]
    lies = note(4, 0, 1, "secret-row") + note(2, 2, 2, "secret-column") + chart("secret-chart")
    last = note(0, 0, 1, "secret-note") + chart("secret-series")
    for end, more in (
        (ends[3], last),
        (ends[2], chart("People by town")),
        (ends[1], [*lies, *note(1, 1, 3, "Level of last year")]),
    ):
        records[end:end] = more
    f = tmp_path / "wages.xls"
    said = told(f, workbook(records))
    assert all("People by town" in said[reader] for reader in ("load", "ingest"))
    # The text leaves notes out, and the passages hold those of the cells that show.
    assert "Level of last year" in said["ingest"] and "Level of last year" not in said["load"]
    assert doctwill.load(f).metadata["hidden_content"]["notes"] == 3
    (given,) = doctwill.ingest(f)
    assert given.hidden_content["notes"] == 2


def atom(head, kind, data):
    return struct.pack("<HHI", head, kind, len(data)) + data


def png(width, height):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    rows = b"".join(b"\0" + bytes((x * y) % 251 for x in range(3 * width)) for y in range(height))
    head = chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    return b"\x89PNG\r\n\x1a\n" + head + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def shape(number, first=1, last=8):
    """An object over some rows of a sheet that shows a picture of the workbook."""
    parts = atom(0x04B2, 0xF00A, bytes(8)) + atom(0x13, 0xF00B, struct.pack("<HI", 0x4104, number))
    parts += atom(0, 0xF010, struct.pack("<9H", 0, 6, 0, first, 0, 9, 0, last + 1, 0))
    return [
        (0x00EC, atom(0xF, 0xF004, parts)),
        (OBJECT, struct.pack("<HHHHH16x", 0x15, 0x12, 0x08, number, 0)),
    ]


def test_a_container_that_does_not_say_so_holds_its_pictures():
    """Some programs write the version of a record where that of a container stands."""
    files = [png(40, 40), png(50, 30)]
    entries = b"".join(
        atom(0x62, 0xF007, bytes(36) + atom(0x6E00, 0xF01E, bytes(17) + file)) for file in files
    )
    for version in (0xF, 0):
        records = wages()
        ends = [at for at, (kind, _) in enumerate(records) if kind == EOF]
        group = atom(version, 0xF000, atom(version, 0xF001, entries))
        for end, more in ((ends[1], shape(2)), (ends[0], [(0x00EB, group)])):
            records[end:end] = more
        doc = doctwill.load_bytes("wages.xls", workbook(records), extract_images=True)
        assert [(i["source"]["sheet"], i["width"], i["height"]) for i in doc.images] == [("Löhne", 50, 30)]


def test_a_picture_stands_with_the_sheet_that_shows_it():
    records = wages()
    files = [png(40, 40), png(50, 30), png(60, 20), png(70, 70), png(80, 25)]
    entries = b"".join(
        atom(0x62, 0xF007, bytes(36) + atom(0x6E00, 0xF01E, bytes(17) + file)) for file in files
    )
    # The first one is on the hidden sheet, the fourth over the hidden row, the last one on none.
    ends = [at for at, (kind, _) in enumerate(records) if kind == EOF]
    for end, more in (
        (ends[3], shape(1)),
        (ends[2], shape(3)),
        (ends[1], shape(2) + shape(4, 4, 4)),
        (ends[0], [(0x00EB, atom(0xF, 0xF000, atom(0xF, 0xF001, entries)))]),
    ):
        records[end:end] = more
    doc = doctwill.load_bytes("wages.xls", workbook(records), extract_images=True)
    assert [(i["source"]["sheet"], i["width"], i["height"]) for i in doc.images] == [
        ("Löhne", 50, 30),
        ("Orte", 60, 20),
    ]
    assert doc.metadata["hidden_content"]["pictures"] == 1


@pytest.mark.parametrize(
    ("kind", "data"),
    [
        (0x0203, struct.pack("<d", 97.25)),
        (0x0205, b"\x01\x00"),
        (0x027E, struct.pack("<I", (100 << 2) | 2)),
        (0x00FD, struct.pack("<I", 1)),
        (0x0204, b"\x02\x00\x01" + "水車".encode("utf-16-le")),
        (0x00D6, b"\x02\x00\x00ab"),
        (0x0006, struct.pack("<d", 19.5)),
        (0x00BD, struct.pack("<IHIH", 10, 0, 14, 1)),
        (0x00BE, struct.pack("<HH", 0, 1)),
    ],
)
def test_a_short_cell_warns_once_and_the_rest_of_the_sheet_survives(tmp_path, kind, data):
    records = wages()
    end = [at for at, (tag, _) in enumerate(records) if tag == EOF][1]
    body = struct.pack("<HHH", 11, 0, 0) + data
    records.insert(end, (kind, body))
    whole = doctwill.load_bytes("intact.xls", workbook(records))
    assert whole.warnings == []
    records[end : end + 1] = [(kind, body[:-1]), (kind, body[:3])]
    path = tmp_path / "short.xls"
    path.write_bytes(workbook(records))
    doc = doctwill.load(path)
    assert "Person 5" in doc.content and "Tainan" in doc.content
    assert doc.warnings == ["A cell record on sheet Löhne is cut short. Some values may be missing."]
    assert doc.metadata["incomplete"]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and doc.warnings[0] in item.warnings


def test_short_cells_only_name_visible_sheets_and_keep_later_values():
    records = wages()
    # Cut a real cell in the middle of the first sheet and one on the hidden sheet.
    broken = cut(0x00FD, 9, lambda data: number(data) == 2 or number(data) == 0)(records)
    doc = doctwill.load_bytes("short.xls", workbook(broken))
    assert "Person 2" not in doc.content and "Person 3" in doc.content and "Tainan" in doc.content
    assert len(doc.warnings) == 2
    assert "Löhne" in doc.warnings[0] and "Orte" in doc.warnings[1]
    assert "secret" not in str(doc.to_dict())
