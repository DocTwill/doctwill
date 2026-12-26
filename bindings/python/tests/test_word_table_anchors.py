"""A floating Word table can stand before the short paragraph that anchors it."""

import doctwill
import pytest
from test_office_text import paragraph, run, table, word
from test_table_titles import ALBA, BREST, CAPTION, NORTH, SOUTH, STYLES, TEXT, docx, titles

ANCHOR = "Vessels on station"
SEPARATE = "Table 7. Boats counted"
PLACE = '<w:tblpPr w:vertAnchor="text" w:horzAnchor="margin" w:tblpX="120" w:tblpY="240"/>'


def box(rows, props):
    grid = table(*([paragraph(cell) for cell in row] for row in rows))
    return grid.replace("<w:tbl>", f"<w:tbl><w:tblPr>{props}</w:tblPr>", 1)


def file(*parts):
    return "boats.docx", word("".join(parts), styles=STYLES)


@pytest.mark.parametrize("label", [SEPARATE, "Vessels counted"])
def test_floating_table_can_take_its_title_after_a_short_anchor(tmp_path, label):
    rows = [["Port", "Count"], *[[f"Alba {n}", str(n + 20)] for n in range(32)]]
    prepared = file(box(rows, PLACE), paragraph(ANCHOR), paragraph(label, CAPTION), paragraph(TEXT))
    assert titles(tmp_path, prepared) == {"Alba": label}
    path = tmp_path / prepared[0]
    doc = doctwill.load(path)
    assert doc.content.index("Alba") < doc.content.index(ANCHOR) < doc.content.index(label)
    assert "floating" not in str(doc.to_dict())
    (item,) = doctwill.ingest(path, chunk_size=96)
    parts = [packet["text"] for packet in item.chunks if "Alba" in packet["text"]]
    assert len(parts) > 2 and all(text.count(label) == 1 and ANCHOR not in text for text in parts)
    assert sum(ANCHOR in packet["text"] for packet in item.chunks) == 1


@pytest.mark.parametrize(
    "props", ["", PLACE.replace('="text"', '="page"'), PLACE.replace('="240"', '="-120"')]
)
def test_no_reach_across_an_anchor_without_proof_of_text_position(tmp_path, props):
    prepared = file(box(ALBA, props), paragraph(ANCHOR), paragraph(SEPARATE, CAPTION), paragraph(TEXT))
    assert titles(tmp_path, prepared) == {"Alba": None}


@pytest.mark.parametrize("barrier", [TEXT, "A complete sentence.", "Figure 2. Layout"])
def test_prose_and_picture_captions_block_an_anchor(tmp_path, barrier):
    prepared = file(box(ALBA, PLACE), paragraph(barrier), paragraph(SEPARATE, CAPTION), paragraph(TEXT))
    assert titles(tmp_path, prepared).get("Alba") != SEPARATE


def test_hidden_table_caption_never_returns_as_a_title(tmp_path):
    caption = paragraph(run(SEPARATE, "<w:vanish/>"), CAPTION)
    prepared = file(box(ALBA, PLACE), paragraph(ANCHOR), caption, paragraph(TEXT))
    assert titles(tmp_path, prepared) == {"Alba": None}
    path = tmp_path / prepared[0]
    assert SEPARATE not in str(doctwill.load(path).to_dict())
    (item,) = doctwill.ingest(path)
    assert all(SEPARATE not in str(p) for p in item.chunks)


def test_a_title_already_on_the_floating_table_wins(tmp_path):
    prepared = file(
        paragraph(NORTH),
        box(ALBA, PLACE),
        paragraph(ANCHOR),
        paragraph(SOUTH),
        box(BREST, ""),
    )
    assert titles(tmp_path, prepared) == {"Alba": NORTH, "Brest": SOUTH}


@pytest.mark.parametrize(
    "lines",
    [
        ["in kilograms", "East station"],
        ["year ending April", "in tonnes", "East station"],
        ["(In m³)", "Depot 12"],
    ],
)
def test_a_separate_line_after_the_unit_can_part_a_complete_caption_from_a_table(tmp_path, lines):
    assert titles(tmp_path, docx(TEXT, SEPARATE, *lines, BREST, TEXT)) == {"Brest": None}
    assert titles(tmp_path, docx(TEXT, ALBA, SEPARATE, *lines, BREST, TEXT)) == {
        "Alba": SEPARATE,
        "Brest": None,
    }
    found = titles(tmp_path, docx(TEXT, SEPARATE, "including launches", "in tonnes", BREST, TEXT))
    assert found == {"Brest": SEPARATE}


def test_anchored_titles_are_internal_and_survive_cache_hits(tmp_path):
    prepared = file(box(ALBA, PLACE), paragraph(ANCHOR), paragraph(SEPARATE, CAPTION), paragraph(TEXT))
    path = tmp_path / prepared[0]
    path.write_bytes(prepared[1])
    loader = doctwill.Loader(cache_dir=tmp_path / "cache")
    first, second = loader.load(path), loader.load(path)
    assert second.metadata["cache_hit"]
    assert first.passages(100) == second.passages(100)
    assert "floating_tables" not in str(second.to_dict())


@pytest.mark.parametrize(
    ("vertical", "offset", "expected"), [(2, 241, SEPARATE), (1, 241, None), (2, -4, None)]
)
@pytest.mark.parametrize("rows", [ALBA[-1:], ALBA])
def test_word_97_table_positions_distinguish_page_and_paragraph_anchors(
    tmp_path, vertical, offset, expected, rows
):
    import struct

    from test_table_titles import IN_TABLE, ROW
    from test_word_binary import BODY, word_97

    props = struct.pack("<HBHh", 0x360D, vertical << 4, 0x940F, offset)
    body = TEXT + "\r"
    marks = [(0, b"")]
    for row in rows:
        body += "".join(f"{cell}\x07" for cell in row) + "\x07"
        marks += [(0, IN_TABLE)] * 2 + [(0, IN_TABLE + ROW + props)]
    body += f"{ANCHOR}\r{SEPARATE}\r{TEXT}\r"
    marks += [(0, b"")] * 3
    raw = word_97({BODY: [(body, b"")]}, marks=marks)
    assert titles(tmp_path, ("tables.doc", raw)) == {"Alba": expected}


def test_a_removed_table_does_not_lend_its_position_to_the_next_one(tmp_path):
    removed = box(BREST, PLACE).replace("<w:tr>", '<w:tr><w:trPr><w:del w:id="2"/></w:trPr>')
    prepared = file(removed, box(ALBA, ""), paragraph(ANCHOR), paragraph(SEPARATE), paragraph(TEXT))
    assert titles(tmp_path, prepared).get("Alba") is None
    assert "Brest" not in doctwill.load(tmp_path / prepared[0]).content


def test_a_cropped_read_cannot_claim_a_later_caption():
    prepared = file(box(ALBA, PLACE), paragraph(ANCHOR), paragraph(SEPARATE), paragraph(TEXT))
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.load_bytes(*prepared, max_blocks=1)


def test_a_complete_title_three_lines_above_keeps_its_table(tmp_path):
    prepared = file(
        paragraph(NORTH),
        paragraph("by month"),
        paragraph("including launches"),
        paragraph("in tonnes"),
        box(ALBA, PLACE),
        paragraph(ANCHOR),
        paragraph(SEPARATE, CAPTION),
        paragraph(TEXT),
    )
    assert titles(tmp_path, prepared) == {"Alba": NORTH}


def test_placement_in_a_tracked_change_is_not_the_position_of_the_table(tmp_path):
    changed = f'<w:tblPrChange w:id="3"><w:tblPr>{PLACE}</w:tblPr></w:tblPrChange>'
    prepared = file(box(ALBA, changed), paragraph(ANCHOR), paragraph(SEPARATE, CAPTION), paragraph(TEXT))
    assert titles(tmp_path, prepared) == {"Alba": None}
