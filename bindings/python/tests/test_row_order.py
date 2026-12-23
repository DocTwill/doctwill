"""Worksheets whose rows or cells do not stand in their order in the file, or stand there twice. Every row goes to its
place, and of two cells at one place the last one counts, as in LibreOffice."""

import re
import zipfile

import doctwill
import pytest

HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
MAIN = "http://schemas.openxmlformats.org/spreadsheetml/2006/main"
OFFICE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
PACKAGE = "http://schemas.openxmlformats.org/package/2006"
KIND = "application/vnd.openxmlformats-officedocument.spreadsheetml"


def workbook(folder, rows, name="ward.xlsx"):
    parts = {
        "[Content_Types].xml": f'<Types xmlns="{PACKAGE}/content-types">'
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
        '<Default Extension="xml" ContentType="application/xml"/>'
        f'<Override PartName="/xl/workbook.xml" ContentType="{KIND}.sheet.main+xml"/>'
        f'<Override PartName="/xl/worksheets/sheet1.xml" ContentType="{KIND}.worksheet+xml"/></Types>',
        "_rels/.rels": f'<Relationships xmlns="{PACKAGE}/relationships">'
        f'<Relationship Id="rId1" Type="{OFFICE}/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml": f'<workbook xmlns="{MAIN}" xmlns:r="{OFFICE}">'
        '<sheets><sheet name="Ward" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels": f'<Relationships xmlns="{PACKAGE}/relationships">'
        f'<Relationship Id="rId1" Type="{OFFICE}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>',
        "xl/worksheets/sheet1.xml": f'<worksheet xmlns="{MAIN}"><sheetData>{"".join(rows)}</sheetData></worksheet>',
    }
    path = folder / name
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as file:
        for part, xml in parts.items():
            file.writestr(part, HEAD + xml)
    return path


def cell(place, value=None):
    if value is None:
        return f'<c r="{place}"/>'
    if isinstance(value, str):
        return f'<c r="{place}" t="inlineStr"><is><t>{value}</t></is></c>'
    return f'<c r="{place}"><v>{value}</v></c>'


def row(number, *cells, look=""):
    return f'<row r="{number}"{look}>{"".join(cell(*c) for c in cells)}</row>'


def read(path):
    """What load() and ingest() give, without the name of the file, and the warnings."""
    document = doctwill.load(path)
    [packets] = doctwill.ingest(path)
    assert packets.status != "failed", packets.warnings
    return document.content, [chunk["text"] for chunk in packets.chunks], document.warnings


NAMES = row(1, ("A1", "Room"), ("B1", "Beds"), ("C1", "Nurse"))
ROOMS = [row(n, (f"A{n}", f"room {n}"), (f"B{n}", n * 3), (f"C{n}", f"nurse {n}")) for n in range(2, 7)]


@pytest.mark.parametrize("order", [[3, 1, 0, 2, 5, 4], [5, 4, 3, 2, 1, 0], [1, 2, 3, 4, 5, 0]])
def test_every_row_goes_to_its_place(order, tmp_path):
    rows = [NAMES, *ROOMS]
    wanted = read(workbook(tmp_path, rows))
    assert "room 4" in wanted[0] and not wanted[2]
    assert read(workbook(tmp_path, [rows[i] for i in order], "mixed.xlsx")) == wanted


def test_a_row_can_come_in_pieces_and_its_cells_from_right_to_left(tmp_path):
    wanted = read(workbook(tmp_path, [NAMES, *ROOMS]))
    pieces = [row(1, ("C1", "Nurse"), ("B1", "Beds"), ("A1", "Room"))]
    for n in range(2, 7):
        pieces += [row(n, (f"C{n}", f"nurse {n}")), row(n, (f"A{n}", f"room {n}"), (f"B{n}", n * 3))]
    assert read(workbook(tmp_path, pieces, "pieces.xlsx")) == wanted


def test_a_hidden_row_in_front_hides_itself_and_no_other(tmp_path):
    hidden = row(2, ("A2", "LEAK a"), ("B2", 77123), ("C2", "LEAK c"), look=' hidden="1"')
    text, passages, _ = read(workbook(tmp_path, [hidden, NAMES, *ROOMS[1:]]))
    for shown in [text, "\n".join(passages)]:
        assert "Room" in shown and "nurse 3" in shown and "LEAK" not in shown and "77123" not in shown


@pytest.mark.parametrize("first", [True, False])
def test_a_row_that_is_hidden_in_one_of_its_pieces_is_hidden(first, tmp_path):
    looks = [' hidden="1"', ""] if first else ["", ' hidden="1"']
    pieces = [row(3, ("A3", "LEAK a"), look=looks[0]), row(3, ("B3", 77123), look=looks[1])]
    text, passages, _ = read(workbook(tmp_path, [NAMES, ROOMS[0], *pieces, *ROOMS[2:]]))
    assert "LEAK" not in text + "".join(passages) and "77123" not in text + "".join(passages)
    assert "room 4" in text


@pytest.mark.parametrize("apart", [True, False], ids=["in two rows", "in one row"])
def test_the_last_of_two_cells_at_one_place_counts(apart, tmp_path):
    early, late = ("A2", "early"), ("A2", "late")
    rows = [row(2, early, ("B2", 6)), row(2, late)] if apart else [row(2, early, late, ("B2", 6))]
    text, passages, warnings = read(workbook(tmp_path, [NAMES, *rows, *ROOMS[1:]]))
    assert re.search(r"late \| 6", text) and "early" not in text
    assert "late" in "".join(passages) and "early" not in "".join(passages)
    assert warnings == ["Ignored a cell of sheet Ward that the file states again further on."]


def test_no_row_is_told_of_a_sheet_in_disorder_that_does_not_fit(tmp_path):
    # Behind the last row that fits there can be rows that belong above it.
    path = workbook(tmp_path, [row(n, (f"A{n}", f"room {n}"), (f"B{n}", n)) for n in range(500, 0, -1)])
    with zipfile.ZipFile(path) as file:
        size = sum(part.file_size for part in file.infolist())
    assert "room 500" in doctwill.load(path, max_archive_bytes=size).content
    limit = size * 3 // 4
    cut = doctwill.load(path, max_archive_bytes=limit)
    assert "room" not in cut.content and cut.metadata["incomplete"]
    assert cut.warnings == [f"Left out all rows of sheet Ward: max_archive_bytes ({limit}) is reached."]


def test_an_empty_cell_does_not_take_the_place_of_a_text(tmp_path):
    rows = [NAMES, *ROOMS, row(3, ("A3",), ("B3",))]
    assert read(workbook(tmp_path, rows)) == read(workbook(tmp_path, [NAMES, *ROOMS], "plain.xlsx"))
