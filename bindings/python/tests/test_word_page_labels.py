"""Page-numbered headings and frame tables in generated Word files."""

import doctwill
import pytest
from test_office_text import paragraph, read, run, word
from test_word_2003 import read as legacy
from test_word_2003 import table as legacy_table
from test_word_headings import old

HEADING = '<w:outlineLvl w:val="0"/>'


def test_only_a_typed_page_number_is_not_a_heading(tmp_path):
    rows = [("Report", 1), ("42", 1), ("42. Methods", 1), ("2026", 1), ("Results", 0)]
    docx = read(word("".join(paragraph(text, HEADING if level else "") for text, level in rows)))
    xml = legacy("".join(paragraph(text, HEADING if level else "") for text, level in rows))
    for lines in (docx.content.splitlines(), old(tmp_path, *rows), xml.content.splitlines()):
        assert "42" in lines and "# 42" not in lines
        assert "# 42. Methods" in lines and "# 2026" in lines


def test_word_2003_frame_keeps_the_paragraphs_and_an_inner_table():
    frame = paragraph("Title", HEADING)
    frame += paragraph(run("Body ") + run("LEAK", "<w:vanish/>") + run("here"))
    frame += legacy_table([paragraph("Label"), paragraph("3")])
    doc = legacy(legacy_table([frame]) + paragraph("After"))
    assert doc.content.split("\n\n") == ["# Title", "Body here", "| Label | 3 |\n| --- | --- |", "After"]
    assert len(doc.tables) == 1 and doc.metadata["hidden_content"] == {"text": 1}


@pytest.mark.parametrize("cached", ["7", ""])
def test_page_in_a_numbered_heading_uses_a_saved_value_or_an_explicit_marker(cached):
    field = (
        '<w:r><w:fldChar w:fldCharType="begin"/></w:r>'
        "<w:r><w:instrText> PAGE </w:instrText></w:r>"
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
        + run(cached)
        + '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
    )
    doc = read(word(paragraph(run("12.4-") + field, HEADING) + paragraph("Continue.")))
    assert doc.content.startswith("# 12.4-" + (cached or "(page)"))
    assert any("page number" in warning for warning in doc.warnings) == (not cached)


def test_a_page_placeholder_in_an_old_heading_does_not_invent_a_page(tmp_path):
    rows = [("12.4-\0", 1), ("End.", 0), ("Note-\0", 1), ("Before\0after", 0)]
    assert old(tmp_path, *rows) == ["# 12.4-(page)", "End.", "# Note-", "Before after"]


def test_a_resultless_simple_page_field_cannot_reveal_hidden_data():
    simple = '<w:fldSimple w:instr="PAGE">{}</w:fldSimple>'
    body = paragraph(run("1.4-") + simple.format(""), HEADING)
    body += paragraph(run("2.8-") + simple.format(run("LEAK", "<w:vanish/>")), HEADING)
    body += paragraph(run("Page ") + simple.format(""))
    doc = read(word(body))
    assert doc.content.count("(page)") == 1
    assert "LEAK" not in doc.content and "1.4-(page)" in doc.content


def test_opening_a_word_2003_frame_preserves_table_limits_and_explicit_headers():
    cell = legacy_table([paragraph("Summary")])
    header = cell.replace("<w:tr>", "<w:tr><w:trPr><w:tblHeader/></w:trPr>")
    assert len(legacy(header).tables) == 1
    for _ in range(18):
        cell = legacy_table([paragraph("Nested") + cell])
    with pytest.raises(doctwill.LimitError, match="table nesting"):
        legacy(cell)
