"""PDF navigation and visible form fields are structured evidence, independent of search terms."""

import json

import doctwill
import pytest
from test_pdf_bookmarks import made
from test_pdf_forms import HEAD, box, form, look, text
from test_pdf_paint import canvas


def facts(path, key):
    doc = doctwill.load(path)
    (one,) = doctwill.ingest(path)
    first, second = doctwill.ingest([path, path], workers=2)
    converted = json.loads(doctwill.convert(path, to="json"))
    chunks = doctwill.convert(path, to="chunks")
    assert chunks.metadata[key] == converted["metadata"][key]
    entries = doc.metadata[key]
    assert entries == one.metadata[key] == first.metadata[key] == second.metadata[key]
    assert converted["metadata"][key] == entries
    for item in (one, first, second):
        assert all("PrivateKeyName" not in t for t, _ in item.records())
    return entries


def test_outline_levels_and_destinations_stay_in_file_order(tmp_path):
    path = tmp_path / "parts.pdf"
    pdf = canvas(path)
    for i in range(1, 4):
        pdf.bookmarkPage(f"page{i}")
        if i == 3:
            pdf.bookmarkPage("appendix")
        pdf.drawString(72, 700, f"Printed maintenance instructions for part {i}.")
        pdf.showPage()
    pdf.addOutlineEntry("Index only", "page1", 0)
    pdf.addOutlineEntry("Annual ✓", "page3", 1)
    pdf.addOutlineEntry("Weekly", "page2", 1)
    pdf.addOutlineEntry("Appendix", "appendix", 0)
    pdf.save()
    entries = facts(path, "bookmarks")
    assert entries == [
        {"title": "Index only", "page": 1, "level": 1},
        {"title": "Annual ✓", "page": 3, "level": 2},
        {"title": "Weekly", "page": 2, "level": 2},
        {"title": "Appendix", "page": 3, "level": 1},
    ]
    (out,) = doctwill.ingest(path)
    assert "Index only" not in doctwill.load(path).content
    assert "Index only" not in str([c["text"] for c in out.chunks])
    assert "Index only" not in str([c.units for c in out.chunks])


@pytest.mark.parametrize(
    "target", [b"/Dest[99/Fit]", b"/A<</S/URI/URI(https://example.org)>>", b"/Dest 9 0 R"]
)
def test_bookmarks_with_no_page_are_not_invented(tmp_path, target):
    path = made(tmp_path / "invalid.pdf", target, b"", {9: b"9 0 R"})
    assert "bookmarks" not in doctwill.load(path).metadata


def test_visible_display_values_without_hidden_or_password_answers(tmp_path):
    choice = "<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/F 4/Rect[130 636 290 652]/DA(/Helv 10 Tf 0 g)/T(Ticket)/V(b)/Opt[[(a)(LEAK_other)][(b)(Second class)]]>>"
    inherited = "<</Type/Annot/Subtype/Widget/Parent 61 0 R/F 4/Rect[130 606 270 622]/T(Part)/V(Harbour)>>"
    path = form(
        tmp_path / "answers.pdf",
        [HEAD, (72, 700, 10, "Order"), (72, 670, 10, "Area"), (72, 640, 10, "Class")],
        [
            text(130, 696, 140, "Blue Harbour", "/T(PrivateKeyName)"),
            text(130, 666, 140, "LEAK_secret", "/T(Password)/Ff 8192"),
            choice,
            inherited,
            text(130, 576, 140, "LEAK_hidden", "/T(LEAK_name)").replace("/F 4", "/F 2"),
            text(130, 546, 140, "LEAK_noview", "/T(LEAK_name)").replace("/F 4", "/F 32"),
            text(130, 516, 140, "LEAK_blank", "/T(EmptyLook)", look=60),
            text(130, 486, 140, "", "/T(Empty)"),
            text(130, 450, 0, "LEAK_zero", "/T(LEAK_name)"),
            text(900, 450, 80, "LEAK_outside", "/T(LEAK_name)"),
            box(130, 420, "/T(Checked)/AS/Yes"),
        ],
        more={60: look("", 140), 61: "<</FT/Tx/T(Order)/DA(/Helv 10 Tf 0 g)>>"},
    )
    entries = facts(path, "form_fields")
    assert all(e["page"] == 1 for e in entries)
    # The appearance is blank even though a value is stored. The visibility pass drops this widget.
    assert "EmptyLook" not in str(entries)
    assert "LEAK" not in str(entries)
    assert {e["name"]: e["value"] for e in entries} == {
        "PrivateKeyName": "Blue Harbour",
        "Password": None,
        "Ticket": "Second class",
        "Order.Part": "Harbour",
        "Empty": None,
        "Checked": "☒",
    }


def test_uri_metadata_follows_the_printed_label_and_respects_visibility(tmp_path):
    link = "<</Type/Annot/Subtype/Link/Rect[70 698 134 713]/A<</S/URI/URI(https://example.org/guide)>>>>"
    path = form(
        tmp_path / "guide.pdf",
        [HEAD, (72, 700, 10, "View guide"), (72, 670, 10, "Other detail")],
        [
            link,
            link.replace("guide", "hidden").replace("/Rect", "/F 2/Rect"),
            link.replace("guide", "outside").replace("70 698 134 713", "800 700 900 730"),
            link.replace("https://example.org/guide", "javascript:alert"),
        ],
    )
    assert facts(path, "links") == [{"page": 1, "text": "View guide", "address": "https://example.org/guide"}]
    assert "example.org/hidden" not in doctwill.load(path).content


def test_many_widgets_do_not_expand_past_the_document_budget(tmp_path):
    # Empty widgets do not add any blocks to the text.
    fields = [text(120, 500, 60, "", f"/T(Input{i})") for i in range(60)]
    path = form(tmp_path / "many.pdf", [HEAD, (72, 670, 10, "Choose a product for the project.")], fields)
    doc = doctwill.load(path, max_blocks=8)
    assert [e["name"] for e in doc.metadata["form_fields"]] == [f"Input{i}" for i in range(8)]
    assert doc.metadata["references_truncated"]
    assert any("max_blocks" in w for w in doc.warnings)
    audit = doctwill.load(path, max_output_bytes=400)
    assert len(json.dumps(audit.metadata["form_fields"], separators=(",", ":")).encode()) <= 400
    assert audit.metadata["references_truncated"]


def test_an_image_only_page_keeps_a_clickable_address_without_running_ocr(tmp_path):
    image = pytest.importorskip("PIL.Image")
    path = tmp_path / "manual.pdf"
    pdf = canvas(path)
    pdf.drawInlineImage(image.new("RGB", (34, 50), "navy"), 40, 60, 200, 300)
    url = "https://example.org/manual"
    pdf.linkURL(url, (70, 90, 120, 180))
    pdf.save()
    expected = [{"page": 1, "text": "", "address": url}]
    assert doctwill.load(path).metadata["links"] == expected
    assert doctwill.load(path, image_references=True).metadata["links"] == expected
    (result,) = doctwill.ingest(path)
    assert result.metadata["links"] == expected
    assert result.status == "needs_ocr" and not result.readings
