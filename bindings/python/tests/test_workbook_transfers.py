"""Binary transfers into text mode and incomplete legacy workbook containers."""

import hashlib
import io

import doctwill
import pytest
from test_damaged_xls import packed, wages, workbook


def source(kind):
    if kind == "xls":
        return workbook(wages())
    xlsxwriter = pytest.importorskip("xlsxwriter")
    destination = io.BytesIO()
    with xlsxwriter.Workbook(destination) as file:
        sheet = file.add_worksheet("Parts")
        sheet.write_row("A1", ["Tool", "Charge"])
        sheet.write_row("A2", ["Clamp\nRetail", 12.5])
        sheet.write_formula("B3", "=B2*2", value=25)
        sheet.write_row("A4", ["secret-row", 92])
        sheet.set_row(3, None, None, {"hidden": True})
        if kind == "xlsm":
            from test_macro_passages import project

            file.add_vba_project(io.BytesIO(project("Sub Show()\r\nEnd Sub")), is_stream=True)
    return destination.getvalue()


def compared(path, original, damaged, word):
    clean = doctwill.load_bytes(path.name, original, include_table_cells=True, include_formulas=True)
    path.write_bytes(damaged)
    recovered = doctwill.load(path, include_table_cells=True, include_formulas=True)
    assert recovered.content == clean.content and recovered.tables == clean.tables
    assert recovered.metadata.get("formulas") == clean.metadata.get("formulas")
    assert "secret" not in recovered.content and "92000" not in recovered.content
    assert recovered.metadata["sha256"] == hashlib.sha256(damaged).hexdigest()
    assert any(word in note.lower() for note in recovered.warnings)
    assert recovered.metadata["size_bytes"] == len(damaged)
    assert recovered.metadata["filename"] == path.name
    assert recovered.metadata["package_recovered"]
    assert bool(recovered.metadata.get("incomplete")) == (word == "directory")
    assert recovered.metadata.get("hidden_content") == clean.metadata.get("hidden_content")

    def metadata(doc):
        transfer = {"sha256", "size_bytes", "incomplete", "package_recovered"}
        return {name: value for name, value in doc.metadata.items() if name not in transfer}

    assert metadata(recovered) == metadata(clean)
    with doctwill.read_workbook(path, include_formulas=True) as typed:
        assert any(word in note.lower() for note in typed.warnings)
        assert typed.sheets[0].hidden_rows == ((5,) if path.suffix == ".xls" else (4,))
        if path.suffix != ".xls":
            assert typed.sheets[0].formulas["B3"] == "=B2*2"
        else:
            assert typed.sheets[-1].state == "hidden"
    if path.suffix == ".xlsm":
        recovered = doctwill.load(path, include_workflows=True)
        assert "Show" in str(recovered.metadata["workflows"])
    assert path.read_bytes() == damaged
    for input_file in [path, damaged]:
        (result,) = doctwill.ingest(input_file)
        assert any(word in note.lower() for note in result.warnings)
        assert result.chunks and "secret" not in str(result.chunks)
        assert "Person 1" in str(result.chunks) if path.suffix == ".xls" else "Clamp" in str(result.chunks)


@pytest.mark.parametrize("kind", ["xls", "xlsx", "xlsm"])
def test_every_lf_in_a_workbook_was_transferred_as_crlf(tmp_path, kind):
    original = source(kind)
    damaged = original.replace(b"\n", b"\r\n")
    assert len(damaged) > len(original)
    from doctwill import _native

    restored, warning = _native._recover_package(damaged, f"prices.{kind}", 1 << 22)
    assert restored == original and "transfer" in warning
    compared(tmp_path / f"prices.{kind}", original, damaged, "transfer")


def test_complete_biff_worksheets_can_outlast_their_compound_directory(tmp_path):
    original = source("xls")
    end = 512 + len(packed(wages()))
    compared(tmp_path / "costs.xls", original, original[:end], "directory")


@pytest.mark.parametrize("kind", ["xls", "xlsx"])
def test_an_intact_file_has_no_transfer_notice_and_cannot_skip_limits(kind):
    data = source(kind)
    assert not any("transfer" in str(w).lower() for w in doctwill.load_bytes(f"read.{kind}", data).warnings)
    transferred = data.replace(b"\n", b"\r\n")
    with pytest.raises(doctwill.LimitError, match="max_archive_bytes"):
        doctwill.load_bytes(f"read.{kind}", transferred, max_archive_bytes=len(data) // 2)


@pytest.mark.parametrize("change", ["partial", "mixed", "offset"])
def test_a_cut_sheet_or_an_ambiguous_change_does_not_guess_missing_bytes(change):
    original = source("xls")
    end = 512 + len(packed(wages()))
    if change == "partial":
        damaged = original[: end - 3]
    elif change == "mixed":
        damaged = original.replace(b"\n", b"\r\n").replace(b"\r\n", b"\n", 1)
    else:
        pieces = wages()
        at = 512 + len(packed(pieces[: next(i for i, (tag, _) in enumerate(pieces) if tag == 0x85)]))
        damaged = original[: at + 4] + bytes(4) + original[at + 8 : end]
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("cut.xls", damaged)


def test_repair_preserves_notes_and_legacy_calculations(tmp_path):
    from test_old_workbooks import STOCK, TIMES, book, formula, ref, rows, whole
    from test_xls_notes import notes

    lines = [*rows(STOCK), *formula(1, 3, 40, ref(1, 2), whole(2), TIMES), *notes({(1, 1): "Before duty"})]
    clean = book(("Stock", 0, lines))
    path = tmp_path / "stock.xls"
    path.write_bytes(clean)
    (original,) = doctwill.ingest(path)
    path.write_bytes(clean.replace(b"\n", b"\r\n"))
    (restored,) = doctwill.ingest(path)
    assert any("Before duty" in part["text"] for part in restored.chunks)
    assert [part["text"] for part in restored.chunks] == [part["text"] for part in original.chunks]


def test_open_document_spreadsheet_transfer_keeps_the_original_cell_text(tmp_path):
    from test_sheet_tables import ods

    path = tmp_path / "parts.ods"
    ods(path, {1: ["Tool", "Condition"], 2: ["Clamp\nRetail", "Ready"]})
    original = path.read_bytes()
    damaged = original.replace(b"\n", b"\r\n")
    assert len(damaged) > len(original)
    path.write_bytes(damaged)
    recovered = doctwill.load(path)
    assert recovered.content == doctwill.load_bytes(path.name, original).content
    assert any("transfer" in w.lower() for w in recovered.warnings)


def test_zip_entry_and_cell_limits_still_apply_after_transfer():
    data = source("xlsx")
    damaged = data.replace(b"\n", b"\r\n")
    with pytest.raises(doctwill.LimitError, match="max_entries"):
        doctwill.load_bytes("book.xlsx", damaged, max_entries=1)
    expected = doctwill.load_bytes("book.xlsx", data, max_cells=4)
    actual = doctwill.load_bytes("book.xlsx", damaged, max_cells=4)
    assert actual.content == expected.content
    assert any("max_cells" in warning for warning in actual.warnings)


def test_a_complete_excel_95_book_stream_keeps_its_code_page(tmp_path):
    from test_old_workbooks import book, rows

    source_rows = [["Typ", "Preis"], ["Schlüssel", 3.25]]
    whole = book(("Kosten", 0, rows(source_rows, page="cp1252")), early=True, page=1252)
    path = tmp_path / "early.xls"
    for payload in [whole.replace(b"\n", b"\r\n"), whole[:4096]]:
        path.write_bytes(payload)
        doc = doctwill.load(path)
        assert "Schlüssel" in doc.content and "3.25" in doc.content
        assert doc.metadata["package_recovered"] and doc.warnings
        with doctwill.read_workbook(path) as typed:
            assert typed.sheets[0].name == "Kosten" and typed.warnings


def test_original_crlf_and_lone_lf_round_trip_in_the_same_package():
    import zipfile

    from doctwill import _native
    from test_package_xml import parts
    from test_part_bounds import pack

    entries = parts(source("xlsx"))
    entries["customXml/item1.xml"] = b"<notes>\r\nLine two\nLine three\r\n</notes>"
    raw = pack(entries, zipfile.ZIP_STORED)
    copy, reason = _native._recover_package(raw.replace(b"\n", b"\r\n"), "prices.xlsx", 1 << 22)
    assert copy == raw and "transfer" in reason
