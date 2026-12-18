"""Notes of cells, on workbooks built here.

Excel shows a note when somebody points at its cell. The text of a sheet leaves notes out, and says how
many cells of its shown sheets hold one, also in hidden rows and columns. The passages hold the notes of
shown cells and count those of hidden rows and columns. A hidden sheet counts as a whole.
"""

import json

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
