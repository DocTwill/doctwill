"""Code lengths in a PDF CMap belong to both encoding and ToUnicode."""

import doctwill
import pytest
from test_pdf_characters import stream
from test_pdf_mapping import composite, page


def mixed(tmp_path, entries, draw, *, ordering=b"Japan1"):
    spaces = b"2 begincodespacerange\n<20><20>\n<0000><0FFF>\nendcodespacerange\n"
    enc = b"begincmap\n" + spaces + b"3 begincidchar\n<20> 1\n<0020> 3284\n<0021> 3722\nendcidchar\nendcmap"
    font = composite(ordering=ordering).replace(b"/Identity-H", b" 7 0 R")
    objects = {7: stream(enc, b"/Type/CMap/CMapName/Mixed")}
    if entries:
        font += b"/ToUnicode 8 0 R"
        objects[8] = stream(b"begincmap\n" + spaces + entries + b"\nendcmap")
    return doctwill.load(page(tmp_path / "overlap.pdf", font, draw, objects))


@pytest.mark.parametrize("reverse", [True, False])
def test_leading_zero_is_part_of_the_tounicode_key(tmp_path, reverse):
    pairs = [b"<20><0020>", b"<0020><0394>", b"<0021><03A9>"]
    if reverse:
        pairs.reverse()
    entries = b"3 beginbfchar\n" + b"\n".join(pairs) + b"\nendbfchar"
    doc = mixed(tmp_path, entries, b"<00202000210020> Tj")
    assert doc.content.split() == ["Δ", "ΩΔ"]
    assert not doc.warnings


def test_a_bfrange_for_two_bytes_does_not_cover_a_single_byte(tmp_path):
    entries = b"1 beginbfchar\n<20><0020>\nendbfchar\n1 beginbfrange\n<0020><0021><0E01>\nendbfrange"
    doc = mixed(tmp_path, entries, b"[<0020> 0 <20> 0 <00210020>] TJ")
    assert doc.content.split() == ["ก", "ขก"]
    assert not doc.warnings


def test_cid_collection_uses_the_code_width_of_the_encoding(tmp_path):
    doc = mixed(tmp_path, None, b"<00202000210020> Tj")
    assert doc.content.split() == ["日", "本日"]
    assert not doc.warnings


@pytest.mark.parametrize("dst", [b"FFFD", b"FFFE", b"0001"])
def test_a_replacement_character_cannot_fall_through_to_the_other_width(tmp_path, dst):
    entries = b"2 beginbfchar\n<20><03A6>\n<0020><" + dst + b">\nendbfchar"
    doc = mixed(tmp_path, entries, b"<20002020> Tj")
    assert "".join(doc.content.split()) == "ΦΦ"
    assert any("1 glyph " in w for w in doc.warnings)


def test_a_partial_map_uses_only_the_matching_cid_for_the_missing_slot(tmp_path):
    entries = b"1 beginbfchar\n<20><0391>\nendbfchar"
    doc = mixed(tmp_path, entries, b"<20002020> Tj")
    assert doc.content.strip() == "Α日Α"
    assert not doc.warnings


def test_invalid_range_cannot_supply_a_different_width(tmp_path):
    entries = b"1 beginbfchar\n<20><0391>\nendbfchar\n1 beginbfrange\n<20><0021><0392>\nendbfrange"
    doc = mixed(tmp_path, entries, b"<20002020> Tj", ordering=b"Identity")
    assert "".join(doc.content.split()) == "ΑΑ"
    assert any("1 glyph " in w for w in doc.warnings)


def test_a_wrapped_cmap_preserves_width_when_repaired(tmp_path):
    entries = b"2 beginbfchar\n<20> % short\n<03A8><0020>\n<0E01>\nendbfchar"
    doc = mixed(tmp_path, entries, b"<20002020> Tj")
    assert doc.content.strip() == "ΨกΨ"
    assert not doc.warnings


def test_unknown_short_code_does_not_inherit_the_long_spelling(tmp_path):
    entries = b"1 beginbfchar\n<0020><0394>\nendbfchar"
    doc = mixed(tmp_path, entries, b"<0020200020> Tj", ordering=b"Identity")
    assert "".join(doc.content.split()) == "ΔΔ"
    assert any("1 glyph " in w for w in doc.warnings)


@pytest.mark.parametrize("advance, expected", [(0, "ΔΔ"), (300, "Δ Δ")])
def test_only_a_real_blank_advances_to_a_space(tmp_path, advance, expected):
    from struct import pack

    from test_pdf_font_weight import bar
    from test_pdf_mapping import program

    enc = (
        b"begincmap\n2 begincodespacerange\n<20><20>\n<0000><00FF>\nendcodespacerange\n"
        b"2 begincidchar\n<20> 1\n<0020> 2\nendcidchar\nendcmap"
    )
    font = composite(descriptor=b"/FontDescriptor 8 0 R/W[1[%d 600]]" % advance)
    font = font.replace(b"/Identity-H", b" 7 0 R")
    letter = bar(400)
    tables = {b"loca": pack(">HHHH", 0, 0, 0, len(letter) // 2), b"glyf": letter}
    binary = program([(0x0394, 2)], [b"g1", b"g2"], outlines=tables)
    desc = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 9 0 R>>"
    objects = {7: stream(enc), 8: desc, 9: stream(binary)}
    doc = doctwill.load(page(tmp_path / "blank.pdf", font, b"<0020200020> Tj", objects))
    assert doc.content.strip() == expected
    assert not doc.warnings


@pytest.mark.parametrize("damage", [b"<00><20>", b"<20><2000>"])
def test_ambiguous_encoding_does_not_forge_a_long_code(tmp_path, damage):
    spaces = b"2 begincodespacerange\n<20><20>\n<0000><0FFF>\nendcodespacerange\n"
    enc = b"begincmap\n" + spaces.replace(b"<20><20>", damage) + b"endcmap"
    entries = b"2 beginbfchar\n<20><0394>\n<0020><03A9>\nendbfchar"
    font = composite(extra=b"/ToUnicode 8 0 R").replace(b"/Identity-H", b" 7 0 R")
    objects = {
        7: stream(enc, b"/Type/CMap/CMapName/Mixed"),
        8: stream(b"begincmap\n" + spaces + entries + b"\nendcmap"),
    }
    doc = doctwill.load(page(tmp_path / "ambiguous.pdf", font, b"<0020> Tj", objects))
    assert not doc.content.strip()
    assert any("1 glyph " in w for w in doc.warnings)


@pytest.mark.parametrize(
    "local, draw, expected",
    [
        (b"/90ms-RKSJ-H usecmap", b"<41814042> Tj", "Α日Β"),
        (b"/90ms-RKSJ-H usecmap", b"<81408140> Tj", "日日"),
        (b"2 begincodespacerange <8140><9FFC><F00000><FFFFFF> endcodespacerange", b"<81408140> Tj", "日日"),
    ],
)
def test_inherited_or_wide_codespace_is_not_an_invalid_one(tmp_path, local, draw, expected):
    font = composite(extra=b"/ToUnicode 8 0 R").replace(b"/Identity-H", b" 7 0 R")
    cmap = (
        b"begincmap\n2 begincodespacerange\n<00><7F>\n<8140><9FFC>\nendcodespacerange\n"
        b"3 beginbfchar\n<41><0391>\n<42><0392>\n<8140><65E5>\nendbfchar\nendcmap"
    )
    objects = {
        7: stream(b"begincmap\n" + local + b"\nendcmap", b"/Type/CMap/CMapName/Inherited"),
        8: stream(cmap),
    }
    doc = doctwill.load(page(tmp_path / "inherited.pdf", font, draw, objects))
    assert doc.content.strip() == expected
    assert not doc.warnings
