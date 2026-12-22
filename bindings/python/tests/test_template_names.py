"""Templates, add-ins, master documents and flat XML files are read wherever the documents of their kind are read."""

import hashlib
import io
import json
import re
import zipfile

import doctwill
import pytest
from doctwill.compat import UnifiedDocumentLoader
from test_hidden_pictures import ppt_shape
from test_macro_passages import modules
from test_opendocument import PARTS, SPACES, cell, p, row, table, tag
from test_speaker_notes import ppt_slides

writer = pytest.importorskip("xlsxwriter")

# The second module belongs to the hidden sheet.
CODE = modules(
    ("Main", "Module", '\' SECRET remark\nSub Update()\nMsgBox "SEEN macro"\nEnd Sub'),
    ("Sheet2", "Document", 'Private Sub Worksheet_Activate()\nRange("A1").Value = 5 \' LEAK\nEnd Sub'),
)
MACRO = "application/vnd.ms-excel.{}.macroEnabled.main+xml"
OFFICE = "application/vnd.openxmlformats-officedocument.spreadsheetml.{}.main+xml"
HIDING = (
    '<style:style style:name="off" style:family="table"><style:table-properties table:display="false"/></style:style>'
    '<style:style style:name="none" style:family="text"><style:text-properties text:display="none"/></style:style>'
    '<style:style style:name="skip" style:family="drawing-page">'
    '<style:drawing-page-properties presentation:visibility="hidden"/></style:style>'
)


def excel(kind, macros=None):
    """A sheet that hides a row and a column, and a hidden sheet, stored as the given kind of workbook."""
    data = io.BytesIO()
    with writer.Workbook(data, {"in_memory": True}) as book:
        sheet, hidden = book.add_worksheet("SEEN sheet"), book.add_worksheet("LEAK sheet")
        for r, cells in enumerate(
            (["Part", "Count", "LEAK price"], ["SEEN bolt", 12, "LEAK"], ["LEAK nut", 40, 3])
        ):
            sheet.write_row(r, 0, cells)
        sheet.set_row(2, None, None, {"hidden": True})
        sheet.set_column("C:C", None, None, {"hidden": True})
        hidden.write("A1", "LEAK hidden")
        hidden.hide()
        if macros:
            book.set_vba_name("ThisWorkbook")
            sheet.set_vba_name("Sheet1")
            hidden.set_vba_name("Sheet2")
            book.add_vba_project(io.BytesIO(macros), is_stream=True)
    before = MACRO.format("sheet") if macros else OFFICE.format("sheet")
    out = io.BytesIO()
    with zipfile.ZipFile(data) as source, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as made:
        for info in source.infolist():
            part = source.read(info)
            if info.filename == "[Content_Types].xml":
                assert before.encode() in part
                part = part.replace(before.encode(), kind.encode())
            made.writestr(info.filename, part)
    return out.getvalue()


def old_excel():
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet, hidden = book.add_sheet("SEEN sheet"), book.add_sheet("LEAK sheet")
    for r, cells in enumerate(
        (["Part", "Count", "LEAK price"], ["SEEN bolt", 12, "LEAK"], ["LEAK nut", 40, 3])
    ):
        for c, value in enumerate(cells):
            sheet.write(r, c, value)
    sheet.row(2).hidden = True
    sheet.col(2).hidden = True
    hidden.write(0, 0, "LEAK hidden")
    hidden.visibility = 1
    data = io.BytesIO()
    book.save(data)
    return data.getvalue()


def opendocument(fmt, flat=False):
    if fmt == "ods":
        columns = tag("table-column") * 2 + tag("table-column", visibility="collapse")
        body = table(
            columns,
            row("Part", "Count", "LEAK price"),
            row("SEEN bolt", "12", "LEAK"),
            row("LEAK nut", "40", "3", visibility="collapse"),
            name="SEEN sheet",
        ) + table(row(cell("LEAK hidden")), name="LEAK sheet", style_name="off")
    elif fmt == "odt":
        body = p("SEEN bolts are in the shed.") + p(
            '<text:span text:style-name="none">LEAK</text:span>SEEN end'
        )
    else:
        page = '<draw:page draw:style-name="{}"><draw:frame><draw:text-box>{}</draw:text-box></draw:frame></draw:page>'
        body = page.format("shown", p("SEEN plan")) + page.format("skip", p("LEAK plan"))
    kind = f"application/vnd.oasis.opendocument.{PARTS[fmt]}"
    inside = (
        f"<office:automatic-styles>{HIDING}</office:automatic-styles>"
        f"<office:body><office:{PARTS[fmt]}>{body}</office:{PARTS[fmt]}></office:body>"
    )
    if flat:
        return f'<?xml version="1.0"?><office:document {SPACES} office:mimetype="{kind}">{inside}</office:document>'.encode()
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as made:
        made.writestr("mimetype", kind)
        made.writestr("content.xml", f"<office:document-content {SPACES}>{inside}</office:document-content>")
    return data.getvalue()


def old_slides():
    return ppt_slides(([ppt_shape(text="SEEN plan")], False), ([ppt_shape(text="LEAK plan")], True))


# Each ending, the one that DocTwill has always read, and what makes the files of both names.
FILES = {
    "xltx": ("xlsx", lambda: excel(OFFICE.format("template"))),
    "xltm": ("xlsm", lambda: excel(MACRO.format("template"), CODE)),
    "xlam": ("xlsm", lambda: excel(MACRO.format("addin"), CODE)),
    "xlt": ("xls", old_excel),
    "xla": ("xls", old_excel),
    "ppa": ("ppt", old_slides),
    "ott": ("odt", lambda: opendocument("odt")),
    "odm": ("odt", lambda: opendocument("odt")),
    "oth": ("odt", lambda: opendocument("odt")),
    "ots": ("ods", lambda: opendocument("ods")),
    "otp": ("odp", lambda: opendocument("odp")),
    "fodt": ("odt", lambda: opendocument("odt")),
    "fods": ("ods", lambda: opendocument("ods")),
    "fodp": ("odp", lambda: opendocument("odp")),
}


def ways(path):
    """What each way to read a file gives for this one: alone, in its folder, in an archive and in a list."""
    archive = path.parent.with_suffix(".zip")
    with zipfile.ZipFile(archive, "w") as made:
        made.write(path, path.name)
    loader = doctwill.Loader()

    def passages(source):
        return [(d.status, d.warnings, d.hidden_content, d.chunks) for d in doctwill.ingest(source)]

    def chunks(source):
        return [(c.status, c.warnings, c.output) for c in doctwill.convert_all(source, to="chunks")]

    def batch(source):
        return [item.error or item.document.content for item in source]

    said = {
        "load": loader.load(path).content,
        "ingest": passages(path),
        "ingest folder": passages(path.parent),
        "ingest archive": passages(archive),
        "ingest list": passages([path]),
        "records": [text for d in doctwill.ingest(path) for text, _ in d.records()],
        "source": [(d.warnings, d.chunks) for d in doctwill.ingest(path, include_macro_source=True)],
        "chunks": doctwill.convert(path, to="chunks"),
        "chunks folder": chunks(path.parent),
        "chunks archive": chunks(archive),
        "batch folder": batch(loader.batch(path.parent)),
        "batch archive": batch(loader.batch(archive)),
        "batch list": batch(loader.batch_files([path])),
        "unified": [
            r.content
            for r in UnifiedDocumentLoader(ocr_provider=None).load_directory(path.parent, recursive=False)
        ],
    }
    digest = hashlib.sha256(path.read_bytes()).hexdigest()
    plain = {}
    for way, what in said.items():
        text = json.dumps(what, ensure_ascii=False)
        plain[way] = text.replace(digest, "DIGEST").replace(digest[:12], "DIGEST")
    return plain


@pytest.mark.parametrize("ending", FILES)
def test_each_way_reads_a_template_or_an_add_in_like_its_document(tmp_path, ending):
    known, make = FILES[ending]
    said = []
    for name in (known, ending):
        path = tmp_path / name / f"plan.{name}"
        path.parent.mkdir()
        path.write_bytes(opendocument(known, flat=True) if name.startswith("fod") else make())
        # A title in a list of chunks can have the ending of the format.
        own = re.compile(rf"plan\.({known}|{name})\b")
        said.append({way: own.sub("NAME", text) for way, text in ways(path).items()})
    document, template = said
    for way, text in document.items():
        assert "SEEN" in text and "LEAK" not in text, (way, text)
        # Remarks in a macro come only with its source, and not from behind a hidden sheet.
        assert ("SECRET" in text) == (way == "source" and known == "xlsm"), (way, text)
        assert ("source code of 1 hidden sheet" in text) == ("SECRET" in text), (way, text)
    if ending.startswith("fod"):
        # The compatibility loader marks the sheets and slides of packed files only.
        del document["unified"], template["unified"]
    assert template == document


@pytest.mark.parametrize("name", ["plan.bak", "plan.xlsx.download", "plan"])
def test_a_workbook_gives_its_passages_under_any_name(tmp_path, name):
    known, path = tmp_path / "plan.xlsx", tmp_path / name
    for made in (known, path):
        made.write_bytes(excel(OFFICE.format("sheet")))
    (as_known,), (as_named,) = doctwill.ingest(known), doctwill.ingest(path)
    assert as_named.status == as_known.status == "ok"
    assert [c["text"] for c in as_named.chunks] == [c["text"] for c in as_known.chunks]
    texts = [[c["text"] for c in doctwill.convert(made, to="chunks")] for made in (known, path)]
    assert texts[0] == texts[1] and "SEEN" in str(texts)


@pytest.mark.parametrize("ending", ["xltx", "xltm", "xlam", "xlt", "xla"])
def test_typed_tables_of_templates_and_add_ins(tmp_path, ending):
    known, make = FILES[ending]
    data = make()
    said = []
    for name in (known, ending):
        path = tmp_path / f"plan.{name}"
        path.write_bytes(data)
        with doctwill.read_workbook(path) as book:
            said.append([(s.name, [r.values for t in s.tables for r in t.iter_rows()]) for s in book.sheets])
        with doctwill.read_workbook(io.BytesIO(data), filename=path.name) as book:
            assert [s.name for s in book.sheets] == [name for name, _rows in said[-1]]
    assert said[0] == said[1] and "SEEN bolt" in str(said[0])
