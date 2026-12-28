import doctwill
import openpyxl
import pytest


@pytest.mark.parametrize("hidden", [False, True])
def test_only_hidden_coordinates_are_named_on_request(tmp_path, hidden):
    path = tmp_path / "roster.xlsx"
    book = openpyxl.Workbook()
    sheet = book.active
    sheet["A1"] = "Staff"
    if hidden:
        sheet.row_dimensions[5].hidden = True
        sheet.row_dimensions[6].hidden = True
        sheet.column_dimensions["AA"].hidden = True
        sheet["A5"] = sheet["AA1"] = "Confidential"
        book.create_sheet("Confidential").sheet_state = "veryHidden"
    book.save(path)
    default = doctwill.load(path).content
    marked = doctwill.load(path, location_markers=True).content
    assert "Confidential" not in default + marked
    for label in ["Hidden rows 5-6", "Hidden columns AA", "Hidden sheets 1"]:
        assert label not in default
        assert (label in marked) == hidden
