"""The metadata of a workbook: the list of its formulas is made only for a caller who can see it, and
the passages of a document do not ask for the metadata again and again."""

import doctwill
import pytest
import xlsxwriter
from doctwill import _convert, ingestion
from doctwill._native import Loader
from test_hidden_pictures import HIDDEN_ROWS
from test_macro_passages import macro_book, project
from test_media_files import archive, parts, sheet_sound
from test_video import Reader


def protected(path):
    """Six formulas. Two of them are hidden, and the result of another one is in a format that shows nothing."""
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Rates")
        sheet.write_row("A1", ["Item", "Cost", "Price"])
        hidden, blank = book.add_format({"hidden": True}), book.add_format({"num_format": ";;;"})
        for r, style in enumerate([hidden, None, hidden, None, blank], 1):
            sheet.write_row(r, 0, [f"Pump {r}", r * 10])
            sheet.write_formula(r, 2, f"=B{r + 1}*1.75", style, r * 17.5)
        sheet.write_formula("A7", '="Sum of "&5', None, "Sum of 5")
        sheet.protect()


def macros(path):
    code = 'Sub Update()\r\nGather\r\nEnd Sub\r\nPrivate Sub Gather()\r\nMsgBox "Ready"\r\nEnd Sub'
    head = '<c r="A1" t="inlineStr"><is><t>Part</t></is></c><c r="B1" t="inlineStr"><is><t>Load</t></is></c>'
    rows = "".join(
        f'<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>Beam {r}</t></is></c><c r="B{r}"><f>2*{r}</f></c></row>'
        for r in range(2, 6)
    )
    path.write_bytes(macro_book(project(code), rows=f'<row r="1">{head}</row>{rows}'))


def parsed(path, loader):
    """The document and the packets that ingest() gets."""
    ((_, told, error),) = _convert._parsed(path, loader, 1, None, 4096, False)
    if error:
        raise error
    return told


@pytest.mark.parametrize(("name", "build", "count"), [("a.xlsx", protected, 3), ("b.xlsm", macros, 4)])
def test_passages_are_the_same_without_the_list_of_formulas(tmp_path, name, build, count):
    path = tmp_path / name
    build(path)
    loader = Loader(include_formulas=True, include_workflows=True)
    whole, packets, lost = loader._workbook(name, path.read_bytes(), 4096)
    listed = whole.metadata
    assert len(listed.pop("formulas")) == count
    if build is protected:
        assert listed["hidden_content"]["formulas"] == 2
    _, _, doc, _, (found, missing), _ = parsed(path, Loader())
    assert doc.metadata == listed
    assert (found, missing, doc.warnings) == (packets, lost, whole.warnings)
    assert doc.content == whole.content and doc.blocks == whole.blocks


def test_only_a_list_of_formulas_counts_against_the_limit(tmp_path):
    path = tmp_path / "a.xlsx"
    protected(path)
    texts = [
        [packet["text"] for packet, _ in parsed(path, Loader(max_blocks=most))[4][0]] for most in (1000, 3)
    ]
    assert texts[0] == texts[1] and "Sum of 5" in str(texts)


def test_a_list_of_formulas_ends_at_the_limit(tmp_path):
    path = tmp_path / "a.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Rates")
        for c in range(6):
            sheet.write_formula(0, c, f"={c}+1", None, c + 1)
    doc = doctwill.load(path, include_formulas=True, max_blocks=4)
    assert [f["cell"] for f in doc.metadata["formulas"]] == ["A1", "B1", "C1", "D1"]
    assert doc.warnings == ["The list of formulas ends after 4 of them: max_blocks (4) is reached."]
    assert doc.metadata["incomplete"] and "| 6 |" in doc.content
    assert not doctwill.load(path, include_formulas=True, max_blocks=6).warnings


def test_a_result_that_shows_its_metadata_has_the_list(tmp_path):
    files = parts(sheet_sound())
    sheet, rows = "xl/worksheets/sheet1.xml", HIDDEN_ROWS.encode()
    assert files[sheet].count(rows) == 1
    files[sheet] = files[sheet].replace(rows, b'<row r="2"><c r="A2"><f>6*7</f><v>42</v></c></row>' + rows)
    path = tmp_path / "sound.xlsx"
    path.write_bytes(archive(files))
    (item,) = doctwill.ingest(path, video=Reader())
    assert item.metadata["formulas"] == [{"sheet": "Shown", "cell": "A2", "formula": "=6*7", "cached": "42"}]
    (item,) = doctwill.ingest(path)
    assert item.metadata == {} and "6*7" in str([dict(packet) for packet in item.chunks])


class Counted:
    """A document that counts how often its metadata is asked for."""

    def __init__(self, doc):
        self.doc, self.looks = doc, 0

    def __getattr__(self, name):
        return getattr(self.doc, name)

    @property
    def metadata(self):
        self.looks += 1
        return self.doc.metadata


@pytest.mark.parametrize("name", ["b.xlsm", "c.md", "d.pptx"])
def test_passages_ask_seldom_for_the_metadata(tmp_path, name):
    path = tmp_path / name
    if name == "b.xlsm":
        macros(path)
    elif name == "d.pptx":
        from test_slide_tables import deck

        deck(path)
    else:
        path.write_text("# Pumps\n\nEach pump has a valve.\n", encoding="utf-8")
    reader, _, doc, data, book, notes = parsed(path, Loader())
    doc = Counted(doc)
    result = ingestion._ingested(name, ingestion._Name(reader), doc, data, book, 4096, None, [], notes)
    if name in ("b.xlsm", "d.pptx"):
        assert doc.looks == 1  # Reuse native metadata across the whole document.
    else:
        assert doc.looks <= 4
    (item,) = doctwill.ingest(path)
    assert item.chunks and [dict(packet) for packet in result.chunks] == [
        dict(packet) for packet in item.chunks
    ]
