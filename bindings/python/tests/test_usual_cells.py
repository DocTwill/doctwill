"""Large sheets have a quick reader for the usual form of a cell. It finds what the reader of any XML finds."""

import html
import io
import re

import doctwill
import pytest
from test_package_xml import SHEET, parts
from test_part_bounds import pack

writer = pytest.importorskip("xlsxwriter")
STRINGS = "xl/sharedStrings.xml"


def made(rows=400):
    """A sheet with cells of each kind."""
    data = io.BytesIO()
    with writer.Workbook(data, {"in_memory": True}) as book:
        sheet = book.add_worksheet("Pumps")
        looks = [
            book.add_format({"num_format": code}) for code in ("yyyy-mm-dd", "0.0%", "[h]:mm", "#,##0.00")
        ]
        bold = book.add_format({"bold": True})
        heads = ["Name", "Since", "Share", "Time", "Price", "Twice", "Open", "Team", "Note", "LEAK"]
        sheet.write_row("A1", heads, bold)
        for row in range(1, rows):
            sheet.write_string(row, 0, f"Pump {row % 37} <&> \u00e9")
            for column, look in enumerate(looks, 1):
                sheet.write_number(row, column, row * 1.25 + column, look)
            sheet.write_formula(row, 5, f"=E{row + 1}*2", looks[3], row * 2.5 + 8)
            sheet.write_boolean(row, 6, row % 3 == 0)
            sheet.write_formula(
                row, 7, f'=IF(G{row + 1},"R&D","All")', None, "R&D" if row % 3 == 0 else "All"
            )
            sheet.write_rich_string(row, 8, "see ", bold, f"page {row % 5}", " and more")
            sheet.write_string(row, 9, "LEAK")
        sheet.write_array_formula("L2:L4", "{=E2:E4*3}", None, 7.5)
        sheet.merge_range("L6:M6", "Both")
        sheet.set_row(7, None, None, {"hidden": True})
        sheet.set_column("J:J", None, None, {"hidden": True})
    return parts(data.getvalue())


def told(files, path):
    """All that the readers say about a workbook, except what names the file itself."""
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    metadata = {key: value for key, value in doc.metadata.items() if key not in ("sha256", "size_bytes")}
    chunks = [{key: value for key, value in chunk.items() if key != "document"} for chunk in item.chunks]
    return doc.content, doc.warnings, metadata, chunks, item.warnings, item.status


def compared(files, path):
    """The same workbook as it is, and with a tab in each cell. That means the same and is not the usual form."""
    cells = files[SHEET]
    assert len(cells) > 100_000
    usual = told(files, path)
    slow = re.sub(rb"<c ", b"<c\t", cells)
    assert slow != cells
    assert usual == told({**files, SHEET: slow}, path)
    return usual


def changed(files, part, old, new):
    text, count = re.subn(old, new, files[part].decode(), count=1)
    assert count == 1, old
    return {**files, part: text.encode()}


def test_all_kinds_of_cells(tmp_path):
    content, warnings, _, chunks, more, status = compared(made(), tmp_path / "pumps.xlsx")
    assert not warnings and not more and status == "ok"
    for text in (html.unescape(content), "\n".join(chunk["text"] for chunk in chunks)):
        # The first row with values, the last one, and one in the middle
        for row in (1, 399, 200):
            assert f"Pump {row % 37} <&> \u00e9" in text and f"{row * 1.25 + 4:,.2f}" in text
        assert "see page 4 and more" in text and "R&D" in text and "Both" in text
        assert "LEAK" not in text and f"| {7 * 1.25 + 4:,.2f} |" not in text


@pytest.mark.parametrize(
    "old,new",
    [
        # A text that the table does not hold, a cell that says no place, and values that are none
        (r'(<c r="A300" t="s"><v>)\d+<', r"\g<1>99999<"),
        (r'(<c r="A300" t="s"><v>)\d+<', r"\g<1>x<"),
        (r'<c r="A300"', "<c"),
        (r'(<c r="E300" s="\d+"><v>)[\d.]+<', r"\g<1>1e999<"),
        (r'(<c r="E300" s="\d+"><v>)[\d.]+<', r"\g<1>none<"),
        (r'(<c r="E300" s="\d+"><v>)[\d.]+<', r"\g<1>&#49;2<"),
        (r'(<c r="E300" s="\d+"><v>)[\d.]+<', r"\g<1><!-- -->12<"),
        (r'<c r="E300" s="\d+"><v>[\d.]+<', '<c r="E300" t="d"><v>2024-02-29<'),
        (r'<c r="E300" s="\d+"><v>[\d.]+<', '<c r="E300" t="e"><v>#DIV/0!<'),
        (r'<c r="E300" s="\d+">', '<c r="E300" s="999">'),
        (r"<f>E300\*2</f>", '<f t="shared" si="0" ref="F300:F310">E300*2</f>'),
        (r"<f>E300\*2</f>", '<f t="shared" si="5"/>'),
        (r'<row r="300"[^>]*>', "<row>"),
        (r'<row r="300"[^>]*>', '<row r="300" hidden="1">'),
    ],
)
def test_one_cell_of_another_form(tmp_path, old, new):
    content, *_ = compared(changed(made(), SHEET, old, new), tmp_path / "pumps.xlsx")
    assert f"{298 * 1.25 + 4:,.2f}" in content and f"{398 * 1.25 + 4:,.2f}" in content


@pytest.mark.parametrize(
    "old,new",
    [
        ("", ""),
        (r'<c r="E2300" s="\d+">', '<c r="E2300" s="999">'),
        (r'(<c r="E2300" s="\d+">)<v>[^<]*</v>', r"\g<1><v/>"),
        # What stops the quick reader late: a text that the table does not hold
        (r'(<c r="A2300" t="s"><v>)\d+<', r"\g<1>99999<"),
        (r'<c r="A2300"', "<c"),
        (r'<row r="2300"[^>]*>', '<row r="2300" hidden="1">'),
        (r'<row r="2300"[^>]*>', '<!-- --><row r="2300">'),
    ],
)
def test_a_sheet_that_several_threads_read(tmp_path, old, new):
    files = made(2500)
    assert len(files[SHEET]) > 800_000
    if old:
        files = changed(files, SHEET, old, new)
    content, *_ = compared(files, tmp_path / "pumps.xlsx")
    rows = [content.index(f"| {row * 1.25 + 4:,.2f} |") for row in range(1, 2500) if row not in (7, 2299)]
    assert rows == sorted(rows)


def test_a_formula_for_many_cells_reads_as_one_in_each(tmp_path):
    files = made()

    def formula(row):
        # The last place goes over the edge of the sheet and on at its other side.
        edge = (1_048_573 + row - 2) % 1_048_576 + 1
        return f"E{row}*2+$E$2+SUM(B{row}:C$2)+LOG10(D{row})+'E 1'!E{row}+A{edge}+LEN(\"E2\")"

    def shared(row):
        if row > 2:
            return '<f t="shared" si="0"/>'
        return f'<f t="shared" ref="F2:F400" si="0">{formula(row)}</f>'

    cells = files[SHEET].decode()
    said = []
    for write in (shared, lambda row: f"<f>{formula(row)}</f>"):
        parts = re.split(r"<f>E(\d+)\*2</f>", cells)
        assert len(parts) == 2 * 399 + 1
        parts[1::2] = [write(int(row)) for row in parts[1::2]]
        text = "".join(parts)
        said.append(compared({**files, SHEET: text.encode()}, tmp_path / "pumps.xlsx"))
    assert said[0] == said[1]
    # A passage tells it once for all of its rows, except where it goes over the edge.
    formulas = [f for chunk in said[0][3] for f in chunk.get("program", {}).get("formulas", [])]
    places = [f.get("range", f["cell"]) for f in formulas if f["cell"].startswith("F")]
    assert places[0] == "F2:F4" and places[1].startswith("F5:F") and len(places) < 60


def test_styles_that_name_no_format(tmp_path):
    files = made()
    text, count = re.subn(rb"(<cellXfs [^>]*>)<xf [^>]*/>", rb"\1<xf/>", files["xl/styles.xml"])
    assert count == 1
    content, *_ = compared({**files, "xl/styles.xml": text}, tmp_path / "pumps.xlsx")
    assert f"{398 * 1.25 + 4:,.2f}" in content


@pytest.mark.parametrize("old,new", [("E300", "E299"), ("E300", "E301"), ("A300", "A12"), ("A300", "B300")])
def test_a_cell_that_says_another_place(tmp_path, old, new):
    files = changed(made(), SHEET, f'<c r="{old}"', f'<c r="{new}"')
    said = []
    for cell in ("<c ", "<c\t"):
        try:
            said.append(
                told({**files, SHEET: files[SHEET].replace(b"<c ", cell.encode())}, tmp_path / "pumps.xlsx")
            )
        except doctwill.DocumentError as error:
            said.append(str(error))
    assert said[0] == said[1]


@pytest.mark.parametrize(
    "old,new",
    [
        (r"<si><t>Pump 1 ", "<si><rPh><t>LEAK</t></rPh><t>Pump 1 "),
        (r"<si><t>Pump 1 ", '<si><t xml:space="preserve">  Pump_x0020_1 '),
        (r"<si><t>Pump 1 .*?</si>", "<si/>"),
        (r"</sst>", ""),
        (r"<sst [^>]*>", "<sst>"),
    ],
)
def test_other_shared_texts(tmp_path, old, new):
    content, *_ = compared(changed(made(), STRINGS, old, new), tmp_path / "pumps.xlsx")
    assert "LEAK" not in content and f"{398 * 1.25 + 4:,.2f}" in content
