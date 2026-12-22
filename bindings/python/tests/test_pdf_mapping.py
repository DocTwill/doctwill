"""A painted character needs a mapping. A glyph index alone has no spelling."""

import re
from struct import pack

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write


def page(path, font, shown, more=None):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 500]/Contents 4 0 R"
            b"/Resources<</Font<</Ink 5 0 R/Plain 6 0 R>>>>>>"
        ),
        4: stream(b"BT /Ink 14 Tf 40 380 Td " + shown + b" ET"),
        5: b"<</Type/Font" + font + b">>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    }
    return write(path, objects | (more or {}))


def composite(registry=b"Adobe", ordering=b"Identity", extra=b"", descriptor=b""):
    return (
        b"/Subtype/Type0/BaseFont/Orchid/Encoding/Identity-H"
        + extra
        + b"/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/Orchid/DW 600"
        + b"/CIDSystemInfo<</Registry(%s)/Ordering(%s)/Supplement 0>>" % (registry, ordering)
        + descriptor
        + b">>]"
    )


@pytest.mark.parametrize(
    "font, shown",
    [
        (composite(), b"<004100424E2D0041> Tj"),
        (composite(), b"[<0041> 10 <00420043>] TJ"),
        (composite(ordering=b"Japan1", registry=b"Local"), b"<0cd40e8a> Tj"),
        (composite(descriptor=b"/CIDToGIDMap/Identity"), b"<004100420043> Tj"),
    ],
)
def test_a_cid_is_not_a_codepoint(tmp_path, font, shown):
    doc = doctwill.load(page(tmp_path / "unknown.pdf", font, shown), estimate_ocr=True)
    assert not doc.content.strip()
    assert doc.metadata["page_routes"] == ["unread"]
    assert doc.metadata["ocr_candidates"] == 1
    assert any("Page 1" in w and "Orchid" in w for w in doc.warnings)


def test_partial_mapping_keeps_other_runs_and_offers_the_whole_page_to_ocr(tmp_path):
    font = composite(extra=b"/ToUnicode 7 0 R")
    mapping = to_unicode(b"1 beginbfchar\n<0041> <03A9>\nendbfchar", width=2)
    shown = b"<004100420043> Tj 0 -40 Td /Plain 14 Tf (Batch 417) Tj"
    path = page(tmp_path / "partial.pdf", font, shown, {7: stream(mapping)})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.split() == ["Ω", "Batch", "417"]
    assert doc.metadata["ocr_candidates"] == 1
    assert any("Page 1" in w and "Orchid" in w and "2 glyphs " in w for w in doc.warnings)

    class Reader:
        provider = "stand-in"
        model = "counted"

        def recognize(self, picture, neighbors):
            return {"text": "Recovered page", "confidence": 95.0}

    doc = doctwill.load(path, ocr=Reader())
    assert doc.metadata["page_routes"] == ["ocr"]
    assert doc.content.strip() == "Recovered page"


def test_collection_and_tounicode_are_independent_per_code(tmp_path):
    # Adobe-Japan1 CIDs 3284 and 3722 represent 日 and 本.
    font = composite(ordering=b"Japan1", extra=b"/ToUnicode 7 0 R")
    mapping = to_unicode(b"1 beginbfchar\n<0CD4> <898B>\nendbfchar", width=2)
    path = page(tmp_path / "collection.pdf", font, b"<0CD40E8A> Tj", {7: stream(mapping)})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.strip() == "見本"
    assert doc.metadata["ocr_candidates"] == 0
    assert not doc.warnings


def type3(names):
    return (
        b"/Subtype/Type3/FontBBox[0 0 550 760]/FontMatrix[.001 0 0 .001 0 0]"
        b"/CharProcs<<"
        + b"".join(b"/" + name + b" 7 0 R" for name in names)
        + b">>/Encoding<</Type/Encoding/BaseEncoding/WinAnsiEncoding/Differences[65 /"
        + b"/".join(names)
        + b"]>>/FirstChar 65/LastChar %d/Widths[" % (64 + len(names))
        + b"600 " * len(names)
        + b"]/Resources<<>>"
    )


@pytest.mark.parametrize(
    "names, expected",
    [
        ([b"uni0E01", b"uni0E32"], "กา"),
        ([b"Alpha_beta.alt", b"uni039403B5"], "ΑβΔε"),
        ([b"u65E5", b"uni672C"], "日本"),
    ],
)
def test_type3_difference_names_override_the_base_encoding(tmp_path, names, expected):
    shape = stream(b"600 0 d0 0 0 550 760 re f")
    path = page(tmp_path / "shapes.pdf", type3(names), b"(AB) Tj", {7: shape})
    doc = doctwill.load(path)
    assert doc.content.strip() == expected
    assert not doc.warnings


def test_an_unknown_difference_does_not_reveal_the_overridden_byte(tmp_path):
    shape = stream(b"600 0 d0 0 0 550 760 re f")
    font = type3([b"unknownShape", b"uni0E01"])
    doc = doctwill.load(page(tmp_path / "unknown.pdf", font, b"(AB) Tj", {7: shape}))
    assert doc.content.strip() == "ก"
    assert any("Page 1" in w and "Ink" in w for w in doc.warnings)


def program(mapping, names, *, outlines=None):
    """A tiny sfnt, with just the tables used to locate and name glyphs."""
    count = len(names) + 1
    head = bytearray(54)
    head[18:20] = pack(">H", 1000)
    tables = {
        b"head": bytes(head),
        b"hhea": pack(">I", 65536) + bytes(30) + pack(">H", count),
        b"maxp": pack(">IH", 0x5000, count),
    }
    if outlines is not None:
        tables.update(outlines)
    if mapping:
        groups = b"".join(pack(">III", code, code, gid) for code, gid in mapping)
        fmt = pack(">IIII", 12 << 16, len(groups) + 16, 0, len(mapping))
        tables[b"cmap"] = pack(">HHHHI", 0, 1, 3, 10, 12) + fmt + groups
    post = pack(">I", 2 << 16) + bytes(28) + pack(">HH", count, 0)
    indices = b"".join(pack(">H", i + 258) for i in range(len(names)))
    tables[b"post"] = post + indices + b"".join(bytes([len(name)]) + name for name in names)
    directory = pack(">IHHHH", 65536, len(tables), 64, 2, 16 * (len(tables) - 4))
    payload = b""
    for tag, data in sorted(tables.items()):
        offset = 12 + 16 * len(tables) + len(payload)
        directory += pack(">4sIII", tag, 0, offset, len(data))
        payload += data + bytes(-len(data) % 4)
    return directory + payload


def embedded(path, gids, mapping, names, shown=b"<00010002> Tj", data=None):
    data = data or program(mapping, names)
    font = composite(descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap 9 0 R")
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>"
    return page(path, font, shown, {7: descriptor, 8: stream(data), 9: stream(gids)})


def test_cid_to_gid_precedes_reverse_cmap_then_post(tmp_path):
    # CID 1 selects GID 2 (cmap wins), CID 2 selects GID 1 (only a post name).
    path = embedded(tmp_path / "font.pdf", pack(">HHH", 0, 2, 1), [(0x03A9, 2)], [b"uni03B2", b"K"])
    doc = doctwill.load(path)
    assert doc.content.strip() == "Ωβ"
    assert not doc.warnings


def test_the_tables_of_a_font_program_in_any_order(tmp_path):
    # Their list must be sorted by name (OpenType 1.9, "Table Directory"), but some writers leave it as it comes.
    data = program([(0x03A9, 2)], [b"uni03B2", b"K"])
    end = 12 + 16 * data[5]
    records = [data[at : at + 16] for at in range(12, end, 16)]
    data = data[:12] + b"".join(reversed(records)) + data[end:]
    doc = doctwill.load(embedded(tmp_path / "font.pdf", pack(">HHH", 0, 2, 1), None, None, data=data))
    assert doc.content.strip() == "Ωβ"
    assert not doc.warnings


@pytest.mark.parametrize("gids", [b"", b"\0\0\0", b"\0\0", b"\0" * 6])
def test_an_invalid_or_short_map_does_not_mean_identity(tmp_path, gids):
    path = embedded(tmp_path / "short.pdf", gids, [(0x4E00, 1)], [b"A", b"B"])
    doc = doctwill.load(path)
    assert not doc.content
    assert any("Orchid" in w for w in doc.warnings)


def test_ambiguous_cmap_without_a_name_does_not_choose_a_letter(tmp_path):
    path = embedded(tmp_path / "aliases.pdf", pack(">HHH", 0, 1, 2), [(65, 1), (66, 1)], [b"g001", b"g002"])
    doc = doctwill.load(path)
    assert not doc.content
    assert any("Orchid" in w for w in doc.warnings)


def test_actual_text_prevents_a_spurious_mapping_warning(tmp_path):
    shown = b"/Span <</ActualText <FEFF0E010E32>>> BDC <0041> Tj EMC"
    doc = doctwill.load(page(tmp_path / "replacement.pdf", composite(), shown), estimate_ocr=True)
    assert doc.content.strip() == "กา"
    assert not doc.warnings
    assert doc.metadata["ocr_candidates"] == 0


def cff_program(*, blank=False, names=(b"uni0E01", b"uni0E32"), box=False):
    """Name-keyed Type 1C, custom Encoding bytes 80 and 81, custom charset SIDs 391 and 392.
    Glyph 0 draws nothing, or something where `box` is set."""

    def index(*items):
        offsets = [1]
        for item in items:
            offsets.append(offsets[-1] + len(item))
        return pack(">HB", len(items), 1) + bytes(offsets) + b"".join(items)

    prefix = bytes([1, 0, 4, 4]) + index(b"Orchid")
    strings = index(*names) + b"\0\0"
    encoding = bytes([0, 2, 80, 81])
    charset = pack(">BHH", 0, 391, 392)
    # A move and three lines, so an unmapped glyph is visibly distinct from a space.
    ink = bytes([139, 139, 21, 239, 139, 139, 239, 39, 139, 5, 14])
    glyphs = index(ink if box else b"\x0e", b"\x0e" if blank else ink, ink)
    start = len(prefix + index(bytes(6)) + strings)
    top = index(bytes([139 + start, 16, 139 + start + 4, 15, 139 + start + 9, 17]))
    return prefix + top + strings + encoding + charset + glyphs


@pytest.mark.parametrize("encoding, expected", [(b"", "กา"), (b"/Encoding/WinAnsiEncoding", "PQ")])
def test_cff_charset_without_and_with_a_pdf_encoding(tmp_path, encoding, expected):
    font = b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R" + encoding
    data = stream(cff_program(), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    doc = doctwill.load(page(tmp_path / "cff.pdf", font, b"(PQ) Tj", {7: descriptor, 8: data}))
    assert doc.content.strip() == expected
    assert not doc.warnings


@pytest.mark.parametrize("size", [7, 14, 28])
@pytest.mark.parametrize("box", [False, True])
def test_the_blank_that_a_file_names_notdef(tmp_path, size, box):
    # Ghostscript 8 gives the blank the name .notdef. A change of font ends the
    # run, so that the blank is the first or the last glyph of its run.
    font = (
        b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R/FirstChar 32/LastChar 81"
        b"/Widths[%s]/Encoding<</Type/Encoding/Differences[32/.notdef 80/P/Q]>>"
    ) % b" ".join([b"250"] + [b"600"] * 49)
    data = stream(cff_program(box=box), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile3 8 0 R>>"
    shown = b"/Plain %d Tf (The) Tj /Ink %d Tf ( PQ QP ) Tj /Plain %d Tf (fox) Tj" % ((size,) * 3)
    path = page(tmp_path / "blank.pdf", font, shown, {7: descriptor, 8: data})
    doc = doctwill.load(path)
    if box:
        assert any("Omitted 3 glyphs with no Unicode mapping" in w for w in doc.warnings)
    else:
        assert re.findall(r"\w+", doc.content) == ["The", "PQ", "QP", "fox"]
        assert not doc.warnings


def cff_predefined_program(*, num_glyphs=229, encoding_id=None, charset_id=None):
    """Name-keyed Type 1C with predefined (or omitted default) Encoding and charset."""

    def index(*items):
        if not items:
            return b"\x00\x00"
        offsets = [1]
        for item in items:
            offsets.append(offsets[-1] + len(item))
        off_size = 1 if offsets[-1] < 256 else 2
        fmt = ">B" if off_size == 1 else ">H"
        return pack(">HB", len(items), off_size) + b"".join(pack(fmt, o) for o in offsets) + b"".join(items)

    def cff_int(val):
        return b"\x1d" + pack(">i", val)

    prefix = bytes([1, 0, 4, 2]) + index(b"PredefFace")
    strings_and_subrs = b"\x00\x00\x00\x00"
    ink = bytes([139, 139, 21, 239, 139, 139, 239, 39, 139, 5, 14])
    glyphs = index(b"\x0e", *(ink for _ in range(num_glyphs - 1)))

    def top_dict(charstrings_offset):
        body = b""
        if encoding_id is not None:
            body += bytes([139 + encoding_id, 16])
        if charset_id is not None:
            body += bytes([139 + charset_id, 15])
        body += cff_int(charstrings_offset) + b"\x11"
        return index(body)

    dummy_top = top_dict(0)
    charstrings_offset = len(prefix) + len(dummy_top) + len(strings_and_subrs)
    return prefix + top_dict(charstrings_offset) + strings_and_subrs + glyphs


@pytest.mark.parametrize(
    "encoding, expected",
    [
        (b"", "§ 1307.22 Disposal"),
        (b"/Encoding<</Differences[68/Alpha]>>", "§ 1307.22 Αisposal"),
    ],
)
def test_cff_default_isoadobe_and_standard_encoding(tmp_path, encoding, expected):
    font = b"/Subtype/Type1/BaseFont/PredefFace/FontDescriptor 7 0 R" + encoding
    data = stream(cff_predefined_program(), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/PredefFace/Flags 34/FontFile3 8 0 R>>"
    doc = doctwill.load(
        page(tmp_path / "cff-isoadobe.pdf", font, b"(\\247 1307.22 Disposal) Tj", {7: descriptor, 8: data})
    )
    assert doc.content.strip() == expected
    assert not doc.warnings


def test_cff_predefined_expert_encoding_and_charset(tmp_path):
    # Predefined ExpertEncoding (1) + Expert charset (1): 0x57='fi', 0x58='fl', 0x2C=',', 0x3A=':'.
    font = b"/Subtype/Type1/BaseFont/PredefExpert/FontDescriptor 7 0 R"
    data = stream(cff_predefined_program(num_glyphs=166, encoding_id=1, charset_id=1), b"/Subtype/Type1C")
    descriptor = b"<</Type/FontDescriptor/FontName/PredefExpert/Flags 34/FontFile3 8 0 R>>"
    doc = doctwill.load(page(tmp_path / "cff-expert.pdf", font, b"<572C583A> Tj", {7: descriptor, 8: data}))
    assert doc.content.strip() == "fi,fl:"
    assert not doc.warnings


def test_an_explicit_unicode_value_wins_over_a_punctuation_name(tmp_path):
    font = type3([b"period"]) + b"/ToUnicode 8 0 R"
    shape = stream(b"600 0 d0 0 0 300 700 re f")
    mapping = stream(to_unicode(b"1 beginbfchar\n<41> <2191>\nendbfchar"))
    doc = doctwill.load(page(tmp_path / "arrow.pdf", font, b"(A) Tj", {7: shape, 8: mapping}))
    assert doc.content.strip() == "↑"
    assert not doc.warnings


def test_math_names_in_the_embedded_program_require_a_complete_glyph(tmp_path):
    encoding = (
        b"%!PS-AdobeFont-1.0: Estimate\n/Encoding 256 array\n"
        b"dup 65 /lessdblequal put\ndup 66 /greaterdblequal put\n"
        b"dup 67 /parenleftbigg put\ndup 68 /radicalBig put\ndup 69 /parenrightbigg put\n"
        b"dup 70 /Qbig put\nreadonly def\ncurrentfile eexec\n"
    )
    font = b"/Subtype/Type1/BaseFont/Estimate/FontDescriptor 7 0 R"
    desc = b"<</Type/FontDescriptor/FontName/Estimate/Flags 4/FontFile 8 0 R>>"
    path = page(tmp_path / "relations.pdf", font, b"(ABCDEF) Tj", {7: desc, 8: stream(encoding)})
    doc = doctwill.load(path)
    assert doc.content.strip() == "≦≧(√)"
    assert any("Estimate" in w for w in doc.warnings)


def test_winansi_bullets_and_second_hyphen(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
    path = page(tmp_path / "bullets.pdf", font, b"<4181428D4390449D45AD46> Tj")
    doc = doctwill.load(path)
    assert doc.content.strip() == "A•B•C•D•E-F"
    assert not doc.warnings


def test_a_named_tounicode_and_an_identity_encoding_mean_different_things(tmp_path):
    font = composite(extra=b"/ToUnicode/Identity-H")
    doc = doctwill.load(page(tmp_path / "named.pdf", font, b"<03A903B2> Tj"))
    assert doc.content.strip() == "Ωβ"
    assert not doc.warnings


def test_identity_tounicode_stream_with_explicit_unicode_cidtogidmap(tmp_path):
    """Producers (e.g. JasperReports/iText/PDFBox-4322) sometimes embed Adobe's
    Identity-H CMap (`begincidrange <0000> <FFFF> 0`) as the `/ToUnicode` stream
    when CIDs are Unicode code points remapped to subset GIDs via an explicit
    `/CIDToGIDMap` stream. Decode those Unicode CIDs while continuing to reject
    Identity-H `/ToUnicode` streams paired with `/CIDToGIDMap /Identity`."""
    identity_tu = stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n"
        b"/CMapName /Identity-H def /CMapType 1 def /WMode 0 def\n"
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
        b"1 begincidrange <0000> <FFFF> 0 endcidrange\n"
        b"endcmap CMapName currentdict /CMap defineresource pop end end\n"
    )
    # Explicit CIDToGIDMap mapping ASCII letters of "Justin" (0x4A..0x75) to subset GIDs 1..6.
    gids = [0] * 128
    for gid, ch in enumerate("Justin", 1):
        gids[ord(ch)] = gid
    cid_to_gid = stream(b"".join(pack(">H", g) for g in gids))
    font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/CIDToGIDMap 8 0 R")
    doc = doctwill.load(
        page(
            tmp_path / "identity_stream_explicit.pdf",
            font,
            b"<004A0075007300740069006E> Tj",
            {7: identity_tu, 8: cid_to_gid},
        )
    )
    assert doc.content.strip() == "Justin"
    assert not doc.warnings

    # Guard: with /CIDToGIDMap /Identity, CIDs are raw GIDs (like issue5801),
    # not Unicode code points, so an Identity-H /ToUnicode stream must not emit garbage.
    raw_font = composite(extra=b"/ToUnicode 7 0 R", descriptor=b"/CIDToGIDMap/Identity")
    raw_doc = doctwill.load(
        page(
            tmp_path / "identity_stream_raw_gids.pdf",
            raw_font,
            b"<004A0075007300740069006E> Tj",
            {7: identity_tu},
        )
    )
    assert not raw_doc.content.strip()
    assert any("Orchid" in w for w in raw_doc.warnings)


def test_a_mixed_width_cmap_uses_its_cids_and_preserves_tounicode_priority(tmp_path):
    font = composite(ordering=b"Japan1", extra=b"/ToUnicode 8 0 R")
    font = font.replace(b"/Identity-H", b" 7 0 R")
    mapping = (
        b"begincmap\n2 begincodespacerange\n<00><7F>\n<8100><81FF>\nendcodespacerange\n"
        b"1 begincidrange\n<8100><8101> 3284\nendcidrange\n"
        b"2 begincidchar\n<41> 3722\n<42> 843\nendcidchar\nendcmap"
    )
    enc = stream(mapping, b"/Type/CMap/CMapName/Mixed")
    tu = stream(to_unicode(b"1 beginbfchar\n<42> <8A9E>\nendbfchar"))
    doc = doctwill.load(page(tmp_path / "codes.pdf", font, b"<81004142> Tj", {7: enc, 8: tu}))
    assert doc.content.strip() == "日本語"
    assert not doc.warnings


def test_an_unrecognized_encoding_name_uses_the_actual_font_encoding(tmp_path):
    encoding = b"%!PS-AdobeFont-1.0: Estimate\n/Encoding 256 array\ndup 65 /Beta put\nreadonly def"
    font = b"/Subtype/Type1/BaseFont/Estimate/FontDescriptor 7 0 R/Encoding/NonStandard"
    desc = b"<</Type/FontDescriptor/FontName/Estimate/Flags 4/FontFile 8 0 R>>"
    doc = doctwill.load(page(tmp_path / "built-in.pdf", font, b"(AA) Tj", {7: desc, 8: stream(encoding)}))
    assert doc.content.strip() == "ΒΒ"
    assert not doc.warnings


@pytest.mark.parametrize("operand", [b"<%s> Tj", b"[<%s>] TJ"])
@pytest.mark.parametrize(
    "text, codec",
    [
        ("Лист номер", "utf-8"),
        ("Διάγραμμα", "utf-8"),
        ("A12ΔΓ", "utf-8"),
        ("3F回廊", "utf-8"),
        ("庭の壁", "utf-8"),
        ("テラスー", "utf-8"),
        ("판재 φ15", "utf-8"),
        ("Résumé", "latin-1"),
    ],
)
def test_a_whole_utf8_operand_in_a_simple_latin_font(tmp_path, operand, text, codec):
    font = b"/Subtype/TrueType/BaseFont/Sign/Encoding/WinAnsiEncoding"
    doc = doctwill.load(page(tmp_path / "label.pdf", font, operand % text.encode(codec).hex().encode()))
    assert doc.content.strip() == text
    if codec == "utf-8":
        assert any("UTF-8" in w and "Sign" in w for w in doc.warnings)
    else:
        assert not doc.warnings


@pytest.mark.parametrize(
    "encoding, raw, text",
    [
        (b"MacRomanEncoding", b"l\xd5\x8equipe", "l’équipe"),
        (b"MacRomanEncoding", b"d\xd5\x83tat", "d’État"),
        (b"WinAnsiEncoding", b"MONTR\xc9\x92AL", "MONTRÉ’AL"),
        (b"WinAnsiEncoding", b"caf\xe9\x92\x94", "café’”"),
        (b"WinAnsiEncoding", b"\xc5\x9f", "ÅŸ"),
        (b"WinAnsiEncoding", b"\xc9\x85 \xc9\x85", "É… É…"),
        (b"WinAnsiEncoding", b"\xc5\xbe\xc5\xa1", "Å¾Å¡"),
        (b"WinAnsiEncoding", b"caf\xe9\x92\x94 caf\xe9\x92\x94", "café’” café’”"),
        (b"WinAnsiEncoding", b"Road\xce\x94\xce\x94", "RoadÎ”Î”"),
        (b"WinAnsiEncoding", b"\xce\x94\xd0\x92", "Î”Ð’"),
    ],
)
def test_valid_utf8_is_not_enough_to_replace_a_latin_encoding(tmp_path, encoding, raw, text):
    font = b"/Subtype/Type1/BaseFont/Helvetica/Encoding/" + encoding
    doc = doctwill.load(page(tmp_path / "quoted.pdf", font, b"<%s> Tj" % raw.hex().encode()))
    assert doc.content.strip() == text
    assert not doc.warnings


@pytest.mark.parametrize("operand", [b"<%s> Tj", b"[<%s>] TJ"])
@pytest.mark.parametrize(
    "base_font, text",
    [
        (b"/#CB#CE#CC#E5", "目录 红色原则"),
        (b"/#B7#C2#CB#CE_GB2312", "仿宋中文测试"),
        (b"/SimSun", "关于报告（一九三七）"),
    ],
)
def test_gbk_bytes_in_simple_cjk_truetype_font_with_winansi(tmp_path, operand, base_font, text):
    widths = b"[%s]" % b" ".join([b"500"] * 256)
    font = (
        b"/Subtype/TrueType/BaseFont"
        + base_font
        + b"/Encoding/WinAnsiEncoding/FirstChar 0/LastChar 255/Widths"
        + widths
    )
    raw = text.encode("gbk").hex().encode()
    doc = doctwill.load(page(tmp_path / "gbk.pdf", font, operand % raw))
    assert doc.content.strip() == text
    assert any("GBK" in w for w in doc.warnings)


def test_winansi_latin_in_simple_cjk_font_stays_winansi(tmp_path):
    font = b"/Subtype/TrueType/BaseFont/SimSun/Encoding/WinAnsiEncoding"
    doc = doctwill.load(
        page(tmp_path / "cafe.pdf", font, b"<%s> Tj" % "Café".encode("cp1252").hex().encode())
    )
    assert doc.content.strip() == "Café"
    assert not doc.warnings


def test_unembedded_identity_cidfonttype2_uses_width_proven_opentype_post_gids(tmp_path):
    # OpenType post Format 1.0 standard GIDs: 1=.null(0), 3=space, 19..28=0..9,
    # 36..61=A..Z, 68..93=a..z, 106=agrave, 112=eacute, 113=egrave.
    w = [500] * 136
    w[0], w[1], w[2], w[3] = 778, 0, 250, 250
    w[10] = 180  # quotesingle
    w[15], w[17] = 250, 250  # comma, period
    w[48], w[58], w[80] = 889, 944, 778  # M, W, m
    w[36], w[38], w[40] = 722, 667, 611  # A, C, E
    w[68], w[72], w[76], w[79], w[81], w[82], w[88] = 444, 444, 278, 278, 500, 500, 500
    for g in (98, 99, 102, 103, 104):
        w[g] = 722
    w[100], w[101] = 667, 611
    for g in range(105, 116):
        w[g] = 444
    for g in range(116, 120):
        w[g] = 278
    for g in range(120, 130):
        w[g] = 500
    w_arr = b"[0[%s]]" % b" ".join(b"%d" % v for v in w)
    desc = (
        b"<</Type/Font/Subtype/CIDFontType2/BaseFont/TimesNewRoman"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>"
        b"/DW 1000/W" + w_arr + b">>"
    )
    font = b"/Subtype/Type0/BaseFont/TimesNewRoman/Encoding/Identity-H/DescendantFonts[" + desc + b"]"
    text = "Je certifie, à l'assuré (père) 2026."
    gid_map = {"à": 106, "é": 112, "è": 113}
    hex_codes = "".join(f"{gid_map.get(ch, ord(ch) - 29):04X}" for ch in text).encode()
    doc = doctwill.load(page(tmp_path / "post258.pdf", font, b"<%s> Tj" % hex_codes))
    assert doc.content.strip() == text

    # Subsetted font (ABCDEF+ prefix) must NOT guess GIDs from standard order.
    sub_desc = desc.replace(b"/TimesNewRoman", b"/ABCDEF+TimesNewRoman")
    sub_font = (
        b"/Subtype/Type0/BaseFont/ABCDEF+TimesNewRoman/Encoding/Identity-H/DescendantFonts[" + sub_desc + b"]"
    )
    sub_doc = doctwill.load(page(tmp_path / "post258_sub.pdf", sub_font, b"<%s> Tj" % hex_codes))
    assert sub_doc.content.strip() == ""


def test_a_utf8_looking_string_cannot_override_explicit_mappings(tmp_path):
    font = b"/Subtype/TrueType/BaseFont/Sign/Encoding/WinAnsiEncoding/ToUnicode 7 0 R"
    tu = to_unicode(b"2 beginbfchar\n<CE> <0041>\n<91> <0042>\nendbfchar")
    doc = doctwill.load(page(tmp_path / "mapped.pdf", font, b"<CE91> Tj", {7: stream(tu)}))
    assert doc.content.strip() == "AB"


def test_an_unembedded_symbolic_font_can_use_a_substitute_for_unmapped_bytes(tmp_path):
    font = b"/Subtype/TrueType/BaseFont/Sign/FontDescriptor 7 0 R/ToUnicode 8 0 R"
    descriptor = b"<</Type/FontDescriptor/Flags 4/FontName/Sign>>"
    table = stream(to_unicode(b"1 beginbfchar\n<41> <0394>\nendbfchar"))
    support = {7: descriptor, 8: table}
    doc = doctwill.load(page(tmp_path / "substitute.pdf", font, b"(ABC) Tj", support))
    assert doc.content.strip() == "ΔBC"
    assert any("Page 1" in w and "Sign" in w and "substitute" in w for w in doc.warnings)
    mapped = doctwill.load(page(tmp_path / "explicit.pdf", font, b"(AA) Tj", support))
    assert mapped.content.strip() == "ΔΔ"
    assert not mapped.warnings


def test_notdef_has_no_glyph_in_the_substitute_font(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Helvetica/Encoding<</Differences[65/.notdef/Delta]>>"
    doc = doctwill.load(page(tmp_path / "missing.pdf", font, b"(ABA) Tj"))
    assert doc.content.strip() == "∆"
    assert any("Helvetica" in w and "2 glyphs" in w for w in doc.warnings)


@pytest.mark.parametrize("explicit, reversed_names", [(True, False), (False, False), (True, True)])
def test_a_complete_set_of_code_aliases_needs_the_named_base(tmp_path, explicit, reversed_names):
    names = [b"C%d" % i for i in range(256)]
    if reversed_names:
        names.reverse()
    font = type3(names).replace(b"/FirstChar 65/LastChar 320", b"/FirstChar 0/LastChar 255")
    font = font.replace(b"Differences[65", b"Differences[0")
    if not explicit:
        font = font.replace(b"/BaseEncoding/WinAnsiEncoding", b"")
    shape = stream(b"600 0 d0 0 0 550 760 re f")
    doc = doctwill.load(page(tmp_path / "aliases.pdf", font, b"<418042> Tj", {7: shape}))
    if explicit and not reversed_names:
        assert doc.content.strip() == "A€B"
    else:
        assert not doc.content.strip()
        assert any("Ink" in w for w in doc.warnings)


def test_distinct_capital_and_lowercase_sharp_s_names(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Serif/Encoding<</Differences[65/Germandbls/germandbls]>>"
    doc = doctwill.load(page(tmp_path / "names.pdf", font, b"(AB) Tj"))
    assert doc.content.strip() == "SSß"
    assert not doc.warnings


def test_a_bare_standard_face_has_no_composite_encoding(tmp_path):
    plain = b"/Subtype/Type0/BaseFont/Courier"
    doc = doctwill.load(page(tmp_path / "damaged.pdf", plain, b"(Visible words) Tj"))
    # The monospace face can be presented as a fenced code block.
    assert doc.content.strip("`\n ") == "Visible words"
    assert any("substitute" in w and "Courier" in w for w in doc.warnings)
    cid = composite().replace(b"Orchid", b"Courier")
    doc = doctwill.load(page(tmp_path / "composite.pdf", cid, b"<00410042> Tj"))
    assert not doc.content
    assert any("2 glyphs" in w for w in doc.warnings)


def test_an_unidentified_sign_cannot_join_numbers_or_change_other_pages(tmp_path):
    font = composite(extra=b"/ToUnicode 7 0 R")
    tu = stream(to_unicode(b"1 beginbfrange\n<0001> <0002> <0031>\nendbfrange", width=2))
    path = page(tmp_path / "price.pdf", font, b"<0001004A0002> Tj", {7: tu})
    doc = doctwill.load(path)
    assert doc.content.split() == ["1", "2"]
    assert any("1 glyph " in w for w in doc.warnings)

    names = stream(to_unicode(b"1 beginbfrange\n<0001> <0002> <0391>\nendbfrange", width=2))
    doc = doctwill.load(page(tmp_path / "labels.pdf", font, b"<0001004A0002> Tj", {7: names}))
    assert doc.content.split() == ["Α", "Β"]

    outside = b"900 0 Td <00410042> Tj /Plain 14 Tf 1 0 0 1 40 380 Tm (Inside) Tj"
    doc = doctwill.load(page(tmp_path / "outside.pdf", font, outside, {7: tu}), estimate_ocr=True)
    assert doc.content.strip() == "Inside"
    assert not doc.warnings
    assert doc.metadata["ocr_candidates"] == 0


def test_ligatures_are_searchable_and_utf8_block_offsets_still_locate_text(tmp_path):
    mapping = to_unicode(b"1 beginbfrange\n<01> <07> <FB00>\nendbfrange")
    font = b"/Subtype/Type1/BaseFont/Helvetica/ToUnicode 7 0 R"
    shown = (
        b"[(o)<04>(ce )<02>(les )<03>(ow)] TJ 0 -60 Td "
        b"[(cli)<01>( )<05>( )<06>( )<07>] TJ 0 -60 Td (Last line) Tj"
    )
    path = page(tmp_path / "search.pdf", font, shown, {7: stream(mapping)})
    doc = doctwill.load(path, location_markers=True)
    assert "office files flow" in doc.content
    assert "cliff ffl st st" in doc.content
    body = doc.content.encode()
    parts = [body[b["start"] : b["end"]].decode() for b in doc.blocks]
    assert "Last line" in parts[-1]
    assert all("<!--" not in part for part in parts)
    assert all(b["source"]["page"] == 1 for b in doc.blocks)


@pytest.mark.parametrize("style", [b"", b",Bold", b"-Italic"])
@pytest.mark.parametrize("face, codes, shown", [(b"Symbol", b"abg", "αβγ"), (b"ZapfDingbats", b'!"#', "✁✂✃")])
def test_standard_symbol_faces_keep_their_encoding_under_latin_names(tmp_path, style, face, codes, shown):
    font = b"/Subtype/Type1/BaseFont/" + face + style + b"/Encoding/WinAnsiEncoding"
    doc = doctwill.load(page(tmp_path / "style.pdf", font, b"(" + codes + b") Tj"))
    assert doc.content.strip("# *\n") == shown
    assert not doc.warnings


def test_a_symbolic_looking_name_is_not_a_standard_symbol_face(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Symbolize/Encoding/WinAnsiEncoding"
    doc = doctwill.load(page(tmp_path / "other.pdf", font, b"(abg) Tj"))
    assert doc.content.strip() == "abg"
    assert not doc.warnings


@pytest.mark.parametrize("name", [b"Identity-H", b"ISOLatin1Encoding", b"winansiencoding"])
@pytest.mark.parametrize("dictionary", [False, True])
def test_unknown_simple_encoding_inherits_a_substitute_or_a_program(tmp_path, name, dictionary):
    encoding = b"/" + name
    if dictionary:
        encoding = b"<</BaseEncoding" + encoding + b"/Differences[65/Alpha]>>"
    font = b"/Subtype/TrueType/BaseFont/Ink/Encoding" + encoding
    doc = doctwill.load(page(tmp_path / "fallback.pdf", font, b"(AB) Tj"))
    assert doc.content.strip() == ("ΑB" if dictionary else "AB")
    assert any("substitute" in w and "Ink" in w for w in doc.warnings)

    data = program([(65, 1), (66, 2)], [b"none", b"none"])
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 32/FontFile2 8 0 R>>"
    font += b"/FontDescriptor 7 0 R"
    doc = doctwill.load(page(tmp_path / "own.pdf", font, b"(AB) Tj", {7: desc, 8: stream(data)}))
    assert doc.content.strip() == ("ΑB" if dictionary else "AB")
    assert not doc.warnings


@pytest.mark.parametrize("cff", [True, False])
@pytest.mark.parametrize(
    "encoding, expected",
    [
        (b"", ""),
        (b"/Encoding<</Differences[0/g0]>>", ""),
        (b"/Encoding<</BaseEncoding/Unknown/Differences[1/g1]>>", ""),
        (b"/Encoding<</Differences[80/Alpha]>>", "Α"),
        (b"/Encoding<</BaseEncoding/WinAnsiEncoding/Differences[80/g1]>>", "Q"),
    ],
)
def test_an_empty_program_encoding_is_still_the_base(tmp_path, cff, encoding, expected):
    if cff:
        data = cff_program().replace(b"uni0E01", b"g000001").replace(b"uni0E32", b"g000002")
        desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile3 8 0 R>>"
        binary = stream(data, b"/Subtype/Type1C")
    else:
        data = b"%!PS-AdobeFont-1.0: Ink\n/Encoding 256 array\ndup 80 /g80 put\ndup 81 /g81 put\nreadonly def"
        desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile 8 0 R>>"
        binary = stream(data)
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R" + encoding
    path = page(tmp_path / "unassigned.pdf", font, b"(PQ) Tj", {7: desc, 8: binary})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.strip() == expected
    assert any("Ink" in w and "Omitted" in w for w in doc.warnings)
    assert doc.metadata["ocr_candidates"] == int(not expected)


def test_standard_encoding_in_a_type1_program_remains_explicit(tmp_path):
    data = b"%!PS-AdobeFont-1.0: Ink\n/Encoding StandardEncoding def"
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile 8 0 R>>"
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R/Encoding<</Differences[80/Alpha]>>"
    path = page(tmp_path / "standard.pdf", font, b"(PQ) Tj", {7: desc, 8: stream(data)})
    assert doctwill.load(path).content.strip() == "ΑQ"


def test_embedded_subset_with_a_symbol_name_keeps_its_encoding(tmp_path):
    program_data = program([(0xB5, 1)], [b"mu"])
    font = b"/Subtype/TrueType/BaseFont/ABCDEF+Symbol/Encoding/MacRomanEncoding/FontDescriptor 7 0 R"
    descriptor = b"<</Type/FontDescriptor/FontName/ABCDEF+Symbol/Flags 4/FontFile2 8 0 R>>"
    doc = doctwill.load(
        page(tmp_path / "micro.pdf", font, b"<B5> Tj", {7: descriptor, 8: stream(program_data)})
    )
    assert doc.content.strip() == "µ"
    assert not doc.warnings


def test_oversized_glyph_names_and_unicode_destinations_are_counted(tmp_path):
    name = b"uni" + b"0041" * 32
    font = b"/Subtype/Type1/BaseFont/Story/Encoding<</Differences[65/" + name + b"]>>/ToUnicode 7 0 R"
    table = to_unicode(b"1 beginbfchar\n<42><" + b"0042" * 257 + b">\nendbfchar")
    path = page(tmp_path / "limits.pdf", font, b"(ABABC) Tj", {7: stream(table)})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.strip() == "C"
    assert doc.metadata["ocr_candidates"] == 1
    assert any("Story" in w and "Omitted 4 glyphs" in w for w in doc.warnings)


@pytest.mark.parametrize("cff", [True, False])
@pytest.mark.parametrize(
    "encoding, expected",
    [
        (b"", "fiTh"),
        (b"/Encoding<</Differences[80/Alpha]>>", "ΑTh"),
        (b"/Encoding<</BaseEncoding/WinAnsiEncoding/Differences[80/Alpha]>>", "ΑQ"),
    ],
)
def test_a_program_can_name_multiple_letters_per_code(tmp_path, cff, encoding, expected):
    if cff:
        data = cff_program().replace(b"uni0E01", b"f_i.alt").replace(b"uni0E32", b"T_h.alt")
        desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile3 8 0 R>>"
        binary = stream(data, b"/Subtype/Type1C")
    else:
        data = b"%!PS-AdobeFont-1.0: Ink\n/Encoding 256 array\ndup 80 /f_i put\ndup 81 /T_h put\nreadonly def"
        desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile 8 0 R>>"
        binary = stream(data)
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R" + encoding
    doc = doctwill.load(page(tmp_path / "pair.pdf", font, b"(PQ) Tj", {7: desc, 8: binary}))
    assert doc.content.strip() == expected
    assert not doc.warnings


def test_named_math_operators_are_complete_in_both_sizes(tmp_path):
    font = (
        b"/Subtype/Type1/BaseFont/Ink/Encoding<</Differences[65"
        b"/summationtext/productdisplay/integraldisplay/uniontext/intersectiondisplay"
        b"/angbracketleftbig/rho1/angbracketright/lessorequalslant/owner/Qdisplay]>>"
    )
    doc = doctwill.load(page(tmp_path / "operators.pdf", font, b"(ABCDEFGHIJK) Tj"))
    assert doc.content.strip() == "∑∏∫⋃⋂⟨ϱ⟩⩽∋"
    assert any("1 glyph " in w for w in doc.warnings)


def test_blank_procedures_do_not_require_ocr(tmp_path):
    font = type3([b"empty", b"unknown"])
    font = font.replace(b"/unknown 7 0 R", b"/unknown 8 0 R")
    shapes = {7: stream(b"600 0 d0"), 8: stream(b"600 0 d0 0 0 550 760 re f")}
    label = b" /Plain 14 Tf (Readable) Tj"
    doc = doctwill.load(page(tmp_path / "blank.pdf", font, b"(AA) Tj" + label, shapes))
    assert doc.content.strip() == "Readable"
    assert not doc.warnings
    doc = doctwill.load(page(tmp_path / "ink.pdf", font, b"(AB) Tj" + label, shapes))
    assert any("1 glyph " in w for w in doc.warnings)


def test_an_empty_cff_outline_is_a_gap(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R"
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile3 8 0 R>>"
    data = cff_program(blank=True).replace(b"uni0E01", b"g000001")
    path = page(tmp_path / "space.pdf", font, b"(QPQ) Tj", {7: desc, 8: stream(data, b"/Subtype/Type1C")})
    doc = doctwill.load(path)
    assert doc.content.split() == ["า", "า"]
    assert not doc.warnings


def test_an_unassigned_control_is_not_a_missing_ink_mark(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding"
    doc = doctwill.load(page(tmp_path / "control.pdf", font, b"(Alpha\\011Beta\\001) Tj"))
    assert doc.content.split() == ["Alpha", "Beta"]
    assert not doc.warnings


def test_an_odd_length_cid_map_keeps_complete_pairs(tmp_path):
    path = embedded(tmp_path / "odd.pdf", b"\0\0\0\1\0", [(0x0394, 1)], [b"g1"])
    doc = doctwill.load(path)
    assert doc.content.strip() == "Δ"
    assert any("1 glyph " in w for w in doc.warnings)


def test_a_low_numbered_program_slot_can_hold_a_real_glyph(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R"
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile3 8 0 R>>"
    data = cff_program().replace(bytes([0, 2, 80, 81]), bytes([0, 2, 1, 2])).replace(b"uni0E01", b"g000001")
    path = page(tmp_path / "low.pdf", font, b"<0102> Tj", {7: desc, 8: stream(data, b"/Subtype/Type1C")})
    doc = doctwill.load(path)
    assert doc.content.strip() == "า"
    assert any("1 glyph " in w for w in doc.warnings)


@pytest.mark.parametrize(
    "show, calls",
    [
        (b"<0041> Tj", 0),
        (b"<0041> Tj 50 0 Td <0042> Tj", 0),
        (b"<0041> Tj 0 -30 Td <0042> Tj", 0),
        (b"<0041> Tj <0042> Tj", 1),
        (b"[<0041> 0 <0042>] TJ", 1),
    ],
)
def test_only_a_missing_run_replaces_good_native_text(tmp_path, show, calls):
    op = b"/Plain 12 Tf (Batch 1234) Tj 0 -30 Td /Ink 14 Tf " + show
    path = page(tmp_path / "reading.pdf", composite(), op)
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.metadata["ocr_candidates"] == calls
    assert any("Orchid" in w for w in doc.warnings)

    class Reader:
        provider = "stand-in"
        model = "counted"
        count = 0

        def recognize(self, picture, neighbors):
            self.count += 1
            return {"text": "New reading", "confidence": 99.0}

    recognizer = Reader()
    doc = doctwill.load(path, ocr=recognizer)
    assert recognizer.count == calls
    assert doc.content.strip() == ("New reading" if calls else "Batch 1234")
    assert any("Orchid" in w for w in doc.warnings)


@pytest.mark.parametrize(
    "aliases, expected", [([(0x2F00, 1), (0x4E00, 1)], "一"), ([(0x628, 1), (0xFE91, 1)], "ب")]
)
def test_compatibility_forms_are_one_letter_in_a_pdf_subset(tmp_path, aliases, expected):
    path = embedded(tmp_path / "one.pdf", b"\0\0\0\1", aliases, [b"shape"], shown=b"<0001> Tj")
    doc = doctwill.load(path)
    assert doc.content.strip() == expected
    assert not doc.warnings


@pytest.mark.parametrize("kind", ["cff", "ttf", "type1", "type1-with-glyph"])
def test_embedded_control_slots_without_ink_do_not_require_ocr(tmp_path, kind):
    subtype, key = b"Type1", b"FontFile"
    if kind == "cff":
        key, data = b"FontFile3", stream(cff_program(), b"/Subtype/Type1C")
    elif kind == "ttf":
        key, subtype = b"FontFile2", b"TrueType"
        data = stream(program([(65, 1), (66, 2)], [b"A", b"B"]))
    else:
        entry = b"dup 9 /shape9 put\n" if kind == "type1-with-glyph" else b""
        header = b"%!PS-AdobeFont-1.0: Ink\n/Encoding 256 array\ndup 65 /A put\n"
        data = stream(header + entry + b"readonly def")
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 32/%s 8 0 R>>" % key
    font = b"/Subtype/" + subtype + b"/BaseFont/Ink/FontDescriptor 7 0 R/Encoding/WinAnsiEncoding"
    path = page(tmp_path / "tab.pdf", font, b"<4109420D00> Tj", {7: desc, 8: data})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.split() == ["A", "B"]
    assert doc.metadata["ocr_candidates"] == 0
    if kind == "type1-with-glyph":
        assert any("1 glyph " in w for w in doc.warnings)
    else:
        assert not doc.warnings


@pytest.mark.parametrize("advance, expected", [(0, "QQ"), (500, "Q Q")])
def test_a_blank_glyph_needs_an_advance_to_divide_a_word(tmp_path, advance, expected):
    font = b"/Subtype/Type1/BaseFont/Ink/FontDescriptor 7 0 R"
    font += b"/FirstChar 80/LastChar 81/Widths[%d 600]" % advance
    desc = b"<</Type/FontDescriptor/FontName/Ink/Flags 4/FontFile3 8 0 R>>"
    data = cff_program(blank=True).replace(b"uni0E01", b"g000001").replace(b"uni0E32", b"uni0051")
    path = page(tmp_path / "gap.pdf", font, b"(QPQ) Tj", {7: desc, 8: stream(data, b"/Subtype/Type1C")})
    doc = doctwill.load(path)
    assert doc.content.strip() == expected
    assert not doc.warnings


@pytest.mark.parametrize("named", [False, True])
def test_a_replacement_entry_in_a_control_slot_needs_a_glyph(tmp_path, named):
    font = b"/Subtype/Type1/BaseFont/Ink/ToUnicode 7 0 R"
    if named:
        font += b"/Encoding<</Differences[9/shape9]>>"
    table = to_unicode(b"1 beginbfchar\n<09><FFFD>\nendbfchar")
    path = page(tmp_path / "control.pdf", font, b"<410942> Tj", {7: stream(table)})
    doc = doctwill.load(path)
    assert doc.content.split() == ["A", "B"]
    assert bool(doc.warnings) == named
