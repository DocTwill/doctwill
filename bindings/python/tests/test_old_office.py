"""Old Office files under the names of others, and the files that stand under an old Office name. All are made here."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file
from test_word_6 import style, word_2, word_6

ROWS = [["Part", "Count"], ["Bolt", 12], ["Nut", 3.5]]
ENDINGS = ["xls", "xlt", "xla", "doc", "dot", "ppt", "pot", "pps", "xlsx", "docx", "txt", "bin"]


def record(tag, *parts):
    data = b"".join(parts)
    return struct.pack("<HH", tag, len(data)) + data


def cells(rows, version=5, page=None):
    """The cells of a sheet as Excel 2 (one form) and Excel 3 to 95 (another) store them."""
    out = b""
    for row, values in enumerate(rows):
        for column, value in enumerate(values):
            place = struct.pack("<HH", row, column) + bytes(3 if version == 2 else 2)
            if isinstance(value, str):
                text = value.encode(page or "ascii")
                size = struct.pack("<B" if version == 2 else "<H", len(text))
                out += record(0x0004 if version == 2 else 0x0204, place, size, text)
            else:
                out += record(0x0003 if version == 2 else 0x0203, place, struct.pack("<d", value))
    return out


BEGIN = {
    # What a page prints that writes the first record by itself: no version.
    "printed": record(0x0809, struct.pack("<4H", 0, 0x10, 0, 0)),
    "excel 5": record(0x0809, struct.pack("<4H", 0x0500, 0x10, 0, 0)),
    "excel 4": record(0x0409, struct.pack("<3H", 0, 0x10, 0)),
    "excel 3": record(0x0209, struct.pack("<3H", 0, 0x10, 0)),
    "excel 2": record(0x0009, struct.pack("<2H", 2, 0x10)),
}
END = record(0x000A)


def bare(kind, rows=ROWS, page=None):
    """The records of one sheet, without a compound file around them."""
    return BEGIN[kind] + cells(rows, 2 if kind == "excel 2" else 5, page) + END


def grid(doc):
    """The rows of the only table."""
    (table,) = doc.tables
    rows = [[None] * table["columns"] for _ in range(table["rows"])]
    for cell in table["cells"]:
        rows[cell["row"] - 1][cell["column"] - 1] = cell["text"]
    return rows


def texts(path):
    """What `load()` gives, after a look that a path and its bytes give the same passages, with the same words."""
    doc = doctwill.load(path, include_table_cells=True)
    (by_path,), (by_bytes,) = doctwill.ingest(path), doctwill.ingest(path.read_bytes())
    words = [" ".join(chunk["text"].split()) for chunk in by_path.chunks]
    assert words == [" ".join(chunk["text"].split()) for chunk in by_bytes.chunks]
    return doc, " ".join(words)


@pytest.mark.parametrize("ending", ENDINGS)
@pytest.mark.parametrize("kind", BEGIN)
def test_a_sheet_without_a_container_is_read_under_every_name(tmp_path, kind, ending):
    path = tmp_path / f"stock.{ending}"
    path.write_bytes(bare(kind))
    doc, passages = texts(path)
    assert doc.metadata["format"] == "xls"
    assert grid(doc) == [["Part", "Count"], ["Bolt", "12"], ["Nut", "3.5"]]
    for word in ["Part", "Bolt", "12", "Nut", "3.5"]:
        assert word in passages
    told = any("is an Excel 97-2003 workbook" in warning for warning in doc.warnings)
    assert told == (ending not in ("xls", "xlt", "xla", "bin"))


def test_a_printed_sheet_says_nothing_about_its_letters(tmp_path):
    """The records have no code page. The letters are recognised as in a plain text."""
    path = tmp_path / "stock.xls"
    for page, rows in {
        "cp1251": [["Деталь", "Количество"], ["Болты лежат в сарае", 12], ["Гайки лежат на полке", 40]],
        "cp1252": [["Bezeichnung", "Stück"], ["Schrauben für ältere Geräte", 12], ["Große Muttern", 40]],
        "shift_jis": [
            ["部品の名前", "数量"],
            ["ボルトは小屋にあります", 12],
            ["ナットは棚の上にあります", 40],
        ],
        "big5": [["零件名稱", "數量"], ["螺絲在倉庫裡", 12], ["螺帽在架子上", 40]],
        "utf-8": [["部品の名前", "Stück"], ["ボルトは小屋にあります", 12], ["Гайки", 40]],
    }.items():
        path.write_bytes(bare("printed", rows, page))
        doc, passages = texts(path)
        assert grid(doc) == [[str(value) for value in row] for row in rows], page
        assert rows[1][0] in passages


@pytest.mark.parametrize("ending", ENDINGS)
def test_a_document_is_read_under_every_name(tmp_path, ending):
    path = tmp_path / f"report.{ending}"
    for data in (
        word_2([("The bolts are in the shed.\r", [])]),
        word_6([(0, [("The bolts are in the shed.", b"")])], [style("Normal")]),
    ):
        path.write_bytes(data)
        doc, passages = texts(path)
        assert doc.metadata["format"] == "doc"
        assert doc.content.strip() == "The bolts are in the shed."
        assert "The bolts are in the shed." in passages


@pytest.mark.parametrize(
    ("data", "kind"),
    [
        (compound_file({"PP40": bytes(4096)}), "a PowerPoint 4 presentation"),
        (compound_file({"StarCalcDocument": bytes(4096)}), "a StarCalc spreadsheet"),
        (b"\xffWPC\x40\x01\0\0\x01\x0a" + bytes(600), "a WordPerfect document"),
        (b"\xfe\x37\0\x1c" + bytes(600), "a Word 4 document for the Macintosh"),
        (b"\x0b\xad\xde\xed\0\0\0\x03" + bytes(600), "a PowerPoint 3 presentation"),
    ],
)
def test_a_file_of_another_program_says_what_it_is(tmp_path, data, kind):
    for ending in ("doc", "xls", "ppt", "bin"):
        path = tmp_path / f"old.{ending}"
        path.write_bytes(data)
        with pytest.raises(
            doctwill.UnsupportedFormatError, match=f"old.{ending} is {kind}, which DocTwill does not read"
        ):
            doctwill.load(path)


def test_text_under_the_name_of_an_office_file(tmp_path):
    prose = "The bolts are in the shed.\r\nThe nuts are on the shelf.\r\n"
    page = "<html><body><h1>Report</h1><p>The bolts are in the shed.</p></body></html>"
    japanese = "ボルトは小屋にあります。\r\nナットは棚の上にあります。\r\n" * 3
    for ending in ("doc", "xls", "ppt", "rtf", "docx"):
        path = tmp_path / f"old.{ending}"
        path.write_bytes(prose.encode() + b"\x1a" * 70)
        doc, passages = texts(path)
        assert doc.metadata["format"] == "txt"
        assert "The nuts are on the shelf." in doc.content and "The nuts are on the shelf." in passages
        path.write_bytes(page.encode())
        doc, passages = texts(path)
        assert doc.metadata["format"] == "html"
        assert "Report" in doc.content and "<h1>" not in doc.content
        path.write_bytes(japanese.encode("shift_jis"))
        doc, passages = texts(path)
        assert "ナットは棚の上にあります。" in doc.content and "ナットは棚の上にあります。" in passages


def test_what_is_nothing_known_says_so(tmp_path):
    path = tmp_path / "old.doc"
    path.write_bytes(bytes(k * 197 % 256 for k in range(3000)))
    with pytest.raises(
        doctwill.DocumentError, match="old.doc is not a Word 97-2003 document .DOC., and its content"
    ):
        doctwill.load(path)
