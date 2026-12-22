"""A part whose checksum is wrong costs itself at most. Its text is read as far as its markup goes, with a notice,
unless it can hide something: the mark that hides it can be damaged like every other byte.
"""

import io
import struct
import zipfile

import doctwill
import docx
import pptx
import pytest
from test_opendocument import package


def wrong(data, part, before=b"", after=b""):
    """The package with the first `before` of a part changed to `after`, which are of one length. Its checksum
    stays that of the part before. Without a change it is wrong itself."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w") as new:
        for item in old.infolist():
            new.writestr(item.filename, old.read(item))
        start = new.getinfo(part).header_offset
    raw = bytearray(out.getvalue())
    if before:
        assert len(before) == len(after)
        at = raw.index(before, start)
        raw[at : at + len(before)] = after
        return bytes(raw)
    raw[start + 14] ^= 1
    with zipfile.ZipFile(io.BytesIO(bytes(raw))) as whole:
        at = whole.start_dir
    while raw[at : at + 4] == b"PK\1\2":
        name, extra, comment = struct.unpack("<3H", raw[at + 28 : at + 34])
        if raw[at + 46 : at + 46 + name] == part.encode():
            raw[at + 16] ^= 1
        at += 46 + name + extra + comment
    return bytes(raw)


def broken(data, part):
    """The package with zeros in the packed data of a part, as a lost block of a disk leaves them."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for item in old.infolist():
            new.writestr(item.filename, old.read(item))
        info = new.getinfo(part)
    raw = bytearray(out.getvalue())
    at = info.header_offset + 30 + len(part) + info.compress_size * 2 // 3
    raw[at : at + 40] = bytes(40)
    return bytes(raw)


def deck():
    file = pptx.Presentation()
    for name in ("First", "Second", "Third"):
        slide = file.slides.add_slide(file.slide_layouts[5])
        slide.shapes.title.text = name
        for n in range(1, 60):
            box = slide.shapes.add_textbox(0, n * 100_000, 900_000, 90_000)
            box.text_frame.text = f"{name} point {n}"
    out = io.BytesIO()
    file.save(out)
    return out.getvalue()


def read(name, data, tmp_path):
    path = tmp_path / name
    path.write_bytes(data)
    doc = doctwill.load(path)
    assert doc.metadata["incomplete"] and doc.metadata["package_recovered"]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    return doc, "\n".join(doc.warnings)


SECOND = "ppt/slides/slide2.xml"


def test_a_slide_with_a_wrong_checksum_is_read_and_named(tmp_path):
    data = deck()
    whole = doctwill.load_bytes("deck.pptx", data).content
    doc, said = read("deck.pptx", wrong(data, SECOND), tmp_path)
    assert doc.content == whole
    assert f"wrong checksum of slide 2 ({SECOND})" in said
    doc, said = read("deck.pptx", wrong(data, SECOND, b"Second point 7<", b"Sacond point 7<"), tmp_path)
    assert doc.content == whole.replace("Second point 7\n", "Sacond point 7\n")
    assert f"slide 2 ({SECOND})" in said


@pytest.mark.parametrize("how", ["tag", "zeros"])
def test_a_slide_is_read_up_to_its_first_fault(tmp_path, how):
    data = deck()
    if how == "tag":
        data = wrong(data, SECOND, b"Second point 40</a:t>", b"Second point 40</a:u>")
    else:
        data = broken(data, SECOND)
    doc, said = read("deck.pptx", data, tmp_path)
    assert f"wrong checksum of slide 2 ({SECOND}), kept only what stands before the first fault" in said
    text = doc.content
    assert "## Second" in text and "Second point 9" in text and "Second point 59" not in text
    assert all(f"{name} point {n}" in text for name in ("First", "Third") for n in (1, 59))
    assert text.index("First point 59") < text.index("Second point 9") < text.index("Third point 1")


def test_a_slide_that_hides_something_is_left_out_with_a_wrong_checksum(tmp_path):
    name = b'name="TextBox 5"'
    for mark in (b' hidden="1"', b' hidden="0"', b' hiddem="1"', b' iidden="1"'):
        data = deck()
        with zipfile.ZipFile(io.BytesIO(data)) as old:
            slide = old.read(SECOND)
        assert slide.count(name) == 1
        out = io.BytesIO()
        with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w") as new:
            for item in old.infolist():
                marked = slide.replace(name, name + mark)
                new.writestr(item.filename, marked if item.filename == SECOND else old.read(item))
        doc, said = read("deck.pptx", wrong(out.getvalue(), SECOND), tmp_path)
        assert "Second" not in doc.content
        assert "First point 59" in doc.content and "Third point 59" in doc.content
        assert f"lost slide 2 ({SECOND}), its checksum is wrong" in said


def letter(hidden=False, drawing=""):
    file = docx.Document()
    file.add_heading("Harbour report", 1)
    for n in range(1, 90):
        file.add_paragraph(f"Line {n} of the report")
    if hidden:
        run = file.add_paragraph("Open ").add_run("LEAK")
        run.font.hidden = True
    if drawing:
        file.add_paragraph()._p.append(docx.oxml.parse_xml(drawing))
    out = io.BytesIO()
    file.save(out)
    return out.getvalue()


def test_a_document_with_a_wrong_checksum_keeps_its_text(tmp_path):
    body = "word/document.xml"
    doc, said = read("letter.docx", wrong(letter(), body), tmp_path)
    assert doc.content == doctwill.load_bytes("letter.docx", letter()).content
    assert f"wrong checksum of {body}" in said
    for data in (
        wrong(letter(), body, b"Line 80 of the report</w:t>", b"Line 80 of the report</w:u>"),
        broken(letter(), body),
    ):
        doc, said = read("letter.docx", data, tmp_path)
        assert "Line 40 of the report" in doc.content and "Line 89" not in doc.content
        assert "kept only what stands before the first fault" in said
    # Hidden text can come out when its mark is damaged. Then the file says what is wrong with it, as before.
    hiding = letter(hidden=True)
    space = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
    shape = f'<w:r {space}><w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="visibility:hidden"/></w:pict></w:r>'
    frame = f'<w:r {space}><w:drawing><docPr id="7" name="Box" hidden="1"/></w:drawing></w:r>'
    for data in (
        wrong(hiding, body),
        wrong(hiding, body, b"<w:vanish/>", b"<w:vanisj/>"),
        wrong(letter(drawing=shape), body),
        wrong(letter(drawing=frame), body),
    ):
        with pytest.raises(doctwill.DocumentError, match="(?i)checksum"):
            doctwill.load_bytes("letter.docx", data)


@pytest.mark.parametrize("fmt", ["odt", "odp"])
def test_an_open_document_with_a_wrong_checksum_keeps_its_text(tmp_path, fmt):
    lines = "".join(f"<text:p>Line {n}</text:p>" for n in range(1, 90))
    slide = f'<draw:page draw:name="a"><draw:frame><draw:text-box>{lines}</draw:text-box></draw:frame></draw:page>'
    data = package(fmt, slide if fmt == "odp" else lines)
    name = f"file.{fmt}"
    doc, said = read(name, wrong(data, "content.xml"), tmp_path)
    assert doc.content == doctwill.load_bytes(name, data).content and "Line 89" in doc.content
    assert "wrong checksum of content.xml" in said
    hiding = package(fmt, (slide if fmt == "odp" else lines).replace("Line 5<", "Line 5<text:hidden-text/><"))
    with pytest.raises(doctwill.DocumentError, match="(?i)checksum"):
        doctwill.load_bytes(name, wrong(hiding, "content.xml"))


def test_a_sheet_that_breaks_with_a_wrong_checksum_costs_no_other(tmp_path):
    xlsxwriter = pytest.importorskip("xlsxwriter")
    out = io.BytesIO()
    with xlsxwriter.Workbook(out) as book:
        for name in ("Plan", "Costs", "Notes"):
            sheet = book.add_worksheet(name)
            for row in range(30):
                sheet.write_row(row, 0, [f"{name} pump {row}", 700 + row])
    data = out.getvalue()
    doc, said = read(
        "a.xlsx", wrong(data, "xl/worksheets/sheet2.xml", b"<v>715</v>", b"<v>715</w>"), tmp_path
    )
    assert (
        "Plan pump 29" in doc.content and "Notes pump 29" in doc.content and "Costs pump" not in doc.content
    )
    assert "lost sheet Costs (xl/worksheets/sheet2.xml), its checksum is wrong" in said
    # The strings before a fault keep their numbers, and a cell whose string is gone stays empty.
    doc, said = read(
        "a.xlsx", wrong(data, "xl/sharedStrings.xml", b"Notes pump 5</t>", b"Notes pump 5</u>"), tmp_path
    )
    assert "| Notes pump 4 | 704 |" in doc.content and "Notes pump 5" not in doc.content
    assert "| Costs pump 29 | 729 |" in doc.content and "705" in doc.content.split("Notes pump 4")[1]
    assert "incomplete shared strings for sheet Plan, Costs, Notes" in said
