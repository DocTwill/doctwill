"""Notes of cells, on workbooks built here.

Excel shows a note when somebody points at its cell. The text of a sheet leaves notes out, and says how
many cells of its shown sheets hold one, also in hidden rows and columns. The passages hold the notes of
shown cells and count those of hidden rows and columns. A hidden sheet counts as a whole.
"""

import json
import zipfile

import doctwill
import pytest


def test_the_text_tells_how_many_notes_of_shown_sheets_it_leaves_out(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "book.xlsx"
    with writer.Workbook(path) as out:
        sheet = out.add_worksheet("Plan")
        sheet.write_row("A1", ["Name", "Menge"])
        sheet.write_row("A2", ["Birnen", 4])
        sheet.write_comment("B2", "Sichtbare Notiz zur Menge")
        sheet.write_comment("A2", "Zweite Notiz")
        sheet.write_comment("A5", "Notiz in verborgener Zeile")
        sheet.set_row(4, None, None, {"hidden": True})
        sheet.write_comment("F1", "Notiz in verborgener Spalte")
        sheet.set_column("F:F", None, None, {"hidden": True})
        secret = out.add_worksheet("Geheim")
        secret.write("A1", "Inhalt")
        secret.write_comment("A1", "Notiz auf verborgenem Blatt")
        secret.hide()
    doc = doctwill.load(path)
    assert doc.metadata["hidden_content"]["notes"] == 4
    assert doc.metadata["hidden_content"]["sheets"] == 1
    assert "Notiz" not in doc.content and "Birnen" in doc.content
    ingested = next(doctwill.ingest(path))
    assert ingested.hidden_content["notes"] == 2
    passages = " ".join(json.dumps(dict(chunk), ensure_ascii=False) for chunk in ingested.chunks)
    assert "Sichtbare Notiz zur Menge" in passages and "verborgen" not in passages


def test_a_note_in_a_hidden_column_without_values_is_told(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "book.xlsx"
    with writer.Workbook(path) as out:
        sheet = out.add_worksheet("Plan")
        sheet.write_row("B1", ["Name", "Menge"])
        sheet.write_row("B2", ["Birnen", 4])
        sheet.write_comment("A2", "Notiz in leerer verborgener Spalte")
        sheet.set_column("A:A", None, None, {"hidden": True})
    doc = doctwill.load(path)
    assert doc.metadata["hidden_content"] == {"notes": 1}
    assert "Notiz" not in doc.content and "Birnen" in doc.content
    assert next(doctwill.ingest(path)).hidden_content == {"notes": 1}


def test_a_workbook_without_notes_tells_none(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "book.xlsx"
    with writer.Workbook(path) as out:
        sheet = out.add_worksheet("Plan")
        sheet.write_row("A1", ["Name", "Menge"])
        sheet.insert_textbox("D3", "Nur ein Kasten")
    doc = doctwill.load(path)
    assert "notes" not in doc.metadata.get("hidden_content", {})
    assert "Nur ein Kasten" in doc.content


def test_openpyxl_comments_and_threaded_comments_without_legacy_drawing(tmp_path):
    openpyxl = pytest.importorskip("openpyxl")
    from openpyxl.comments import Comment

    ox_path = tmp_path / "openpyxl_notes.xlsx"
    wb = openpyxl.Workbook()
    ws = wb.active
    ws.title = "Summary"
    ws.append(["Part", "Qty"])
    ws.append(["Valve", 10])
    ws.append(["HiddenPart", 5])
    ws["A2"].comment = Comment("Visible openpyxl note", "Engineer")
    ws["A3"].comment = Comment("Hidden row note", "Engineer")
    ws.row_dimensions[3].hidden = True
    wb.save(ox_path)

    doc = doctwill.load(ox_path)
    assert doc.metadata["hidden_content"]["notes"] == 2
    assert "Visible openpyxl note" not in doc.content
    ingested = next(doctwill.ingest(ox_path))
    assert ingested.hidden_content["notes"] == 1
    passages = " ".join(text for text, _ in ingested.records())
    assert "Visible openpyxl note" in passages and "Hidden row note" not in passages

    # Excel 365 threaded comments carry no legacyDrawing element in the worksheet XML.
    tc_path = tmp_path / "threaded.xlsx"
    with zipfile.ZipFile(tc_path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
            '<Override PartName="/xl/threadedComments/threadedComment1.xml" ContentType="application/vnd.ms-excel.threadedcomments+xml"/>'
            "</Types>",
        )
        z.writestr(
            "_rels/.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/workbook.xml",
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            '<sheets><sheet name="Review" sheetId="1" r:id="rId1"/></sheets></workbook>',
        )
        z.writestr(
            "xl/_rels/workbook.xml.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/worksheets/sheet1.xml",
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            '<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c></row>'
            '<row r="2"><c r="A2" t="inlineStr"><is><t>Pump</t></is></c></row></sheetData></worksheet>',
        )
        z.writestr(
            "xl/worksheets/_rels/sheet1.xml.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/threadedComments/threadedComment1.xml",
            '<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">'
            '<threadedComment ref="A2" dT="2026-06-01T10:00:00.00" personId="{00000000-0000-0000-0000-000000000001}" id="{00000000-0000-0000-0000-000000000002}">'
            "<text>Verify impeller clearance</text></threadedComment></ThreadedComments>",
        )

    doc_tc = doctwill.load(tc_path)
    assert doc_tc.metadata["hidden_content"] == {"notes": 1}
    assert "Verify impeller clearance" not in doc_tc.content
    ing_tc = next(doctwill.ingest(tc_path))
    assert "notes" not in ing_tc.hidden_content
    tc_passages = " ".join(text for text, _ in ing_tc.records())
    assert "Verify impeller clearance" in tc_passages

    # Legacy comments1.xml without a legacyDrawing tag in the worksheet XML.
    leg_path = tmp_path / "legacy_no_vml.xlsx"
    with zipfile.ZipFile(leg_path, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr(
            "[Content_Types].xml",
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>'
            '<Override PartName="/xl/comments1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.comments+xml"/>'
            "</Types>",
        )
        z.writestr(
            "_rels/.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/workbook.xml",
            '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            '<sheets><sheet name="Review" sheetId="1" r:id="rId1"/></sheets></workbook>',
        )
        z.writestr(
            "xl/_rels/workbook.xml.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/worksheets/sheet1.xml",
            '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            '<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Item</t></is></c></row>'
            '<row r="2"><c r="A2" t="inlineStr"><is><t>Gasket</t></is></c></row></sheetData></worksheet>',
        )
        z.writestr(
            "xl/worksheets/_rels/sheet1.xml.rels",
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>'
            "</Relationships>",
        )
        z.writestr(
            "xl/comments1.xml",
            '<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            "<authors><author>Inspector</author></authors>"
            '<commentList><comment ref="A2" authorId="0"><text><t>Torque to 40 Nm</t></text></comment></commentList>'
            "</comments>",
        )

    doc_leg = doctwill.load(leg_path)
    assert doc_leg.metadata["hidden_content"] == {"notes": 1}
    assert "Torque to 40 Nm" not in doc_leg.content
    ing_leg = next(doctwill.ingest(leg_path))
    assert "Torque to 40 Nm" in " ".join(text for text, _ in ing_leg.records())


def test_threaded_and_plain_comments_read_without_legacy_vml_drawing(tmp_path):
    import zipfile

    writer = pytest.importorskip("xlsxwriter")
    base = tmp_path / "base.xlsx"
    with writer.Workbook(base) as out:
        sheet = out.add_worksheet("Review")
        sheet.write_row("A1", ["Item", "Status"])
        sheet.write_row("A2", ["Pump", "Hold"])
        sheet.write_row("A3", ["Valve", "Hidden"])
        sheet.set_row(2, None, None, {"hidden": True})

    rels = (
        b'<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
        b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
        b'<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments" Target="../comments1.xml"/>'
        b'<Relationship Id="rId2" Type="http://schemas.microsoft.com/office/2017/10/relationships/threadedComment" Target="../threadedComments/threadedComment1.xml"/>'
        b"</Relationships>"
    )
    comments = (
        b'<?xml version="1.0" encoding="UTF-8"?>'
        b'<comments xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
        b'<commentList><comment ref="A2"><text><t>Legacy note without VML</t></text></comment></commentList>'
        b"</comments>"
    )
    threaded = (
        b'<?xml version="1.0" encoding="UTF-8"?>'
        b'<ThreadedComments xmlns="http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments">'
        b'<threadedComment ref="B2"><text>Threaded reply: wait for sign-off</text></threadedComment>'
        b'<threadedComment ref="A3"><text>Hidden row comment</text></threadedComment>'
        b"</ThreadedComments>"
    )
    target = tmp_path / "no_vml_comments.xlsx"
    with zipfile.ZipFile(base, "r") as zin, zipfile.ZipFile(target, "w", zipfile.ZIP_DEFLATED) as zout:
        for info in zin.infolist():
            zout.writestr(info, zin.read(info.filename))
        zout.writestr("xl/worksheets/_rels/sheet1.xml.rels", rels)
        zout.writestr("xl/comments1.xml", comments)
        zout.writestr("xl/threadedComments/threadedComment1.xml", threaded)

    loaded = doctwill.load(target)
    assert loaded.metadata["hidden_content"]["notes"] == 3
    (ingested,) = doctwill.ingest(target)
    assert ingested.hidden_content["notes"] == 1
    note_text = "\n".join(c["text"] for c in ingested.chunks if c["kind"] == "note")
    assert "Legacy note without VML" in note_text
    assert "Threaded reply: wait for sign-off" in note_text
    assert "Hidden row comment" not in note_text
