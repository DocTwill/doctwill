"""Proved white grounds in Word 6, 95, 97 and OOXML. Every document is generated."""

import struct

import doctwill
import pytest
from test_office_text import paragraph, run, table, word
from test_table_titles import IN_TABLE
from test_word_6 import MACINTOSH, WINDOWS, style, styled, word_6
from test_word_97_paper import BLACK, BODY, PALE, WHITE, cells, shading, word_97
from test_word_paper import DARK, cell, tables
from test_word_paper import WHITE as PALE_XML


def evidence(path, data, count):
    path.write_bytes(data)
    doc = doctwill.load(path)
    (result,) = doctwill.ingest(path)
    for view in (doc.content, str(list(result.records()))):
        assert "LEAK" not in view and "Visible" in view
    assert doc.metadata.get("hidden_content", {}).get("text", 0) == count
    assert result.hidden_content.get("text", 0) == count
    return doc


OLD_WHITE = bytes([98, 8])
OLD_BLACK = bytes([98, 1])
OLD_FILL = struct.pack("<BH", 47, 1 << 5)


@pytest.mark.parametrize(("magic", "wide"), [(WINDOWS, False), (MACINTOSH, False), (MACINTOSH, True)])
def test_old_word_hides_only_white_runs_over_proved_paper(tmp_path, magic, wide):
    styles = [
        style("Normal"),
        style("Light", OLD_WHITE, character=True),
        style("Band", OLD_WHITE, lines=OLD_FILL),
        style("Inset", base=2),
    ]
    body = [
        (0, [("Start", b""), ("LEAK", OLD_WHITE), ("end", b"")]),
        (0, [("LEAK", styled(1))]),
        (2, [("Visible band", b"")]),
        (3, [("Visible inherited", b"")]),
        (0, [("Visible direct", OLD_WHITE)], OLD_FILL),
        (0, [("Visible outline", OLD_WHITE + bytes([88, 1]))]),
        (0, [("Visible override", styled(1) + OLD_BLACK)]),
    ]
    doc = evidence(tmp_path / "paper.doc", word_6(body, styles, magic, wide), 2)
    assert "Start end" in doc.content and doc.content.count("Visible") == 5


@pytest.mark.parametrize(
    ("styles", "body"),
    [
        ([], [(0, [("Visible", OLD_WHITE)])]),
        ([style("Normal")], [(8, [("Visible", OLD_WHITE)])]),
        ([style("Normal")], [(0, [("Visible", OLD_WHITE)], bytes([24, 1]))]),
        ([style("Normal")], [(0, [("Visible", OLD_WHITE)], struct.pack("<BH", 26, 40))]),
        ([style("Normal")], [(0, [("Visible", OLD_WHITE + bytes([89, 1]))])]),
    ],
)
def test_old_word_unproved_grounds_remain_visible(tmp_path, styles, body):
    evidence(tmp_path / "uncertain.doc", word_6(body, styles), 0)


def legacy_row(fills, first="LEAK", wide=False, merged=False):
    # A two-cell row with the complete borders and both cell descriptors.
    descriptors = struct.pack("<H18xH18x", 1, 2) if merged else bytes(40)
    shape = struct.pack("<B3h", 2, 0, 1440, 2880) + descriptors
    row = struct.pack("<HBHH", 0x2417, 1, 0xD608, len(shape) + 1) + shape + fills
    marks = [(0, IN_TABLE), (0, IN_TABLE), (0, IN_TABLE + row), (0, b"")]
    body = [(first + "\x07", PALE), ("Visible\x07", PALE), ("\x07After\r", b"")]
    return word_97({BODY: body}, styles=[(0, "Normal")], marks=marks, wide=wide)


@pytest.mark.parametrize("wide", [False, True])
@pytest.mark.parametrize(
    "fills",
    [
        cells(0xD612, shading(0, WHITE)[3:], shading(0, BLACK)[3:]),
        cells(0xD609, struct.pack("<HH", 8 << 5, 1 << 5)),
    ],
)
def test_word_97_uses_the_fill_of_each_cell(tmp_path, wide, fills):
    evidence(tmp_path / "cells.doc", legacy_row(fills, wide=wide), 1)


@pytest.mark.parametrize(
    "fills",
    [
        b"",
        cells(0xD612, shading(0, WHITE)[3:]),
        cells(0xD612, shading(0, WHITE, 3)[3:], shading(0, BLACK)[3:]),
    ],
)
def test_word_97_never_infers_missing_or_patterned_cell_grounds(tmp_path, fills):
    doc = evidence(tmp_path / "cells.doc", legacy_row(fills, "Visible too"), 0)
    assert "Visible too" in doc.content


@pytest.mark.parametrize("edge", ["firstRow", "lastRow"])
@pytest.mark.parametrize(
    "band",
    [
        f"<w:pPr>{DARK}</w:pPr>",
        '<w:pPr><w:shd w:themeFill="accent1"/></w:pPr>',
        "<w:rPr><w:outline/></w:rPr>",
    ],
)
def test_only_the_conditional_row_can_have_its_style_band(tmp_path, edge, band):
    styles = tables(band).replace("firstRow", edge)

    def line(text):
        return [cell("FFFFFF", paragraph(run(text, PALE_XML))), paragraph("Details")]

    rows = [line("Visible"), line("LEAK"), line("LEAK")]
    body = table(*(rows if edge == "firstRow" else reversed(rows)))
    props = f'<w:tblPr><w:tblStyle w:val="T"/><w:tblLook w:{edge}="1"/></w:tblPr>'
    package = word(body.replace("<w:tbl>", "<w:tbl>" + props), styles=styles)
    evidence(tmp_path / "band.docx", package, 2)


def test_explicit_cell_condition_flags_prevent_assuming_an_ordinary_row(tmp_path):
    styles = tables(f"<w:pPr>{DARK}</w:pPr>")
    text = paragraph(run("Visible", PALE_XML))
    flagged = cell("FFFFFF", text).replace("<w:tcPr>", '<w:tcPr><w:cnfStyle w:firstRow="1"/>')
    grid = table([paragraph("Heading"), paragraph("Item")], [flagged, paragraph("Body")])
    evidence(tmp_path / "overrides.docx", word(grid, styles=styles), 0)


def test_ambiguous_merged_backgrounds_do_not_hide_the_anchor(tmp_path):
    fills = cells(0xD612, shading(0, WHITE)[3:], shading(0, BLACK)[3:])
    doc = evidence(tmp_path / "merged.doc", legacy_row(fills, "Visible too", merged=True), 0)
    assert "Visible too" in doc.content
