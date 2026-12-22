"""Worksheet evidence must agree across XML encodings within a workbook."""

import hashlib
import json
import zipfile

import doctwill
import pytest
import xlsxwriter
from test_package_xml import parts as package_parts
from test_part_bounds import pack
from test_sheet_shapes import book as workbook
from test_sheet_shapes import control, vml


@pytest.mark.parametrize(
    "parts,codec,label,bom",
    [
        (("xl/workbook.xml",), "utf-16-be", "UTF-16BE", b""),
        (("xl/workbook.xml",), "latin-1", "ISO-8859-1", b""),
        (("xl/_rels/",), "utf-16-le", "UTF-16", b"\xff\xfe"),
        (("xl/worksheets/_rels/",), "utf-16-be", "UTF-16BE", b""),
        (("xl/tables/",), "utf-16-le", "UTF-16LE", b""),
        (("xl/comments",), "utf-16-be", "UTF-16", b"\xfe\xff"),
        (("xl/drawings/",), "utf-16-le", "UTF-16", b"\xff\xfe"),
        (("xl/",), "utf-16-be", "UTF-16BE", b""),
    ],
)
def test_workbook_evidence_uses_the_encoding_of_each_xml_part(tmp_path, parts, codec, label, bom):
    plain = tmp_path / "original.xlsx"
    path = tmp_path / "encoded.xlsx"
    with xlsxwriter.Workbook(plain) as book:
        sheet = book.add_worksheet("Marché")
        hidden = book.add_worksheet("Hidden")
        hidden.write("B4", 72943)
        hidden.hide()
        sheet.add_table("A1:B3", {"name": "Sales", "columns": [{"header": "Item"}, {"header": "Coût"}]})
        sheet.write_row("A2", ["Pomme", 4])
        sheet.write_row("A3", ["Poire", 7])
        sheet.write_comment("B2", "Prix du marché")
        sheet.insert_textbox("D1", "Montants vérifiés")
        book.define_name("UnitPrice", "='Marché'!$B$2")
        book.define_name("Secret", "=Hidden!$B$4")
        sheet.write_formula("B5", "=UnitPrice+1", None, 5)
        sheet.write_formula("B6", "=SUM(Sales[Coût])", None, 11)
        sheet.write_formula("B7", "=Secret*0", None, 0)
        sheet.write_formula("B8", "=Hidden!B4*0", None, 0)
    with zipfile.ZipFile(plain) as src, zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as dst:
        for name in src.namelist():
            data = src.read(name)
            if name == "xl/workbook.xml":
                data = data.replace(b'name="Secret"', b'name="Secret" hidden="1"')
            if name.startswith(parts) and name.endswith((".xml", ".rels")):
                xml = data.decode().replace('encoding="UTF-8"', f'encoding="{label}"')
                data = bom + xml.encode(codec)
            dst.writestr(name, data)

    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    assert doc.sha256 == hashlib.sha256(path.read_bytes()).hexdigest()
    found = {f["cell"]: f for p in doc.chunks if p["kind"] == "formula" for f in p["program"]["formulas"]}
    (price,) = found["B5"]["inputs"]
    assert (price["sheet"], price["range"], price["value"]) == ("Marché", "B2", "4")
    assert found["B6"]["inputs"][0]["range"] == "B2:B3"
    for cell in ("B7", "B8"):
        assert found[cell]["inputs"][0]["hidden"]
    text = "\n".join(p["text"] for p in doc.chunks)
    assert "Prix du marché" in text and "Montants vérifiés" in text
    # The hash of the file can hold these digits by chance.
    assert "72943" not in json.dumps([dict(p) for p in doc.chunks]).replace(doc.sha256, "")


def test_legacy_control_captions_follow_their_own_xml_encoding(tmp_path):
    files = package_parts(workbook(controls=vml(control("Button", "Réinitialiser")), fmt="xlsm"))
    part = next(name for name in files if name.endswith(".vml"))
    files[part] = files[part].decode().encode("utf-16-le")
    path = tmp_path / "form.xlsm"
    path.write_bytes(pack(files))
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok", doc.warnings
    assert any("Réinitialiser" in p["text"] for p in doc.chunks)


def test_a_broken_wide_note_costs_only_the_note(tmp_path):
    path = tmp_path / "note.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Prices")
        sheet.write("A1", 12)
        sheet.write_comment("A1", "Unusable note")
        book.define_name("Rate", "=Prices!$A$1")
        sheet.write_formula("B1", "=Rate*2", None, 24)
    files = package_parts(path.read_bytes())
    part = "xl/comments1.xml"
    files[part] = files[part].decode().replace("UTF-8", "UTF-16").encode("utf-16")[:-1]
    path.write_bytes(pack(files))
    (doc,) = doctwill.ingest(path)
    assert doc.status == "partial" and any(part in warning for warning in doc.warnings)
    assert any("Rate (A1)" in p["text"] for p in doc.chunks)
    assert all("Unusable note" not in p["text"] for p in doc.chunks)
