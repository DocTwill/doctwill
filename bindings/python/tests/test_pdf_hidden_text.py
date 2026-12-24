"""Hidden PDF content must never leak into load(), ingest() passages, or search units.

Covers:
  a. Optional Content Groups (/D /OFF vs /ON) and /OCMD visibility policies
     (/AllOn, /AnyOn, /AllOff, /AnyOff, /VE /Not, including when no OCG is off).
  b. Annotations and form widgets with /F Invisible (1), Hidden (2), NoView (32)
     (both direct and indirect /F), annotation/widget /OC pointing to an off OCG,
     hidden choice fields with /V and /Opt, and visible combo boxes (selected
     display label SEEN; unselected /Opt labels never emitted).
  c. Recovery paths: incremental updates that delete a page or replace a content
     stream (both valid xref and broken xref triggering xref reconstruction,
     including a new /Catalog object in a later revision), stale /StructTreeRoot
     /Pg references outside /Pages, and corrupt Adler-32 deflate recovery with
     hidden OCG content.
  d. Render mode 3 (3 Tr) OCR text painted over an image stays SEEN.
  e. Text that the page paints but does not show: in the colour of what lies
     under it, under a shape painted later, clipped away, outside the crop box
     or as small as dots. The same for the text of fields, notes and stamps,
     and for text under shapes that annotations draw.
"""

import re
import time
import zlib

import doctwill
import pytest

FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"


def _stream(data: bytes, extra: bytes = b"") -> bytes:
    return b"<<%s/Length %d>>\nstream\n%s\nendstream" % (extra, len(data), data)


def _write_pdf(path, objects: dict[int, bytes], root: int = 1):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for num in sorted(objects):
        offsets[num] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (num, objects[num])
    start = len(out)
    size = max(objects) + 1
    out += b"xref\n0 %d\n0000000000 65535 f \n" % size
    for num in range(1, size):
        if num in offsets:
            out += b"%010d 00000 n \n" % offsets[num]
        else:
            out += b"0000000000 65535 f \n"
    out += b"trailer\n<</Size %d/Root %d 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (size, root, start)
    path.write_bytes(out)
    return path


def _assert_no_leak(path, expected_seen: list[str]):
    doc = doctwill.load(path)
    load_text = doc.content
    ingested = next(doctwill.ingest(path))
    passages_text = "\n".join(p["text"] for p in ingested.chunks)
    units_text = "\n".join(u["text"] for p in ingested.chunks for u in p.units)

    for surface, text in (
        ("load()", load_text),
        ("ingest() passages", passages_text),
        ("search units", units_text),
    ):
        assert "LEAK" not in text, f"Hidden text leaked into {surface}: {text!r}"
        for token in expected_seen:
            assert token in text, f"Expected {token!r} missing from {surface}: {text!r}"


def test_hidden_ocg_off_and_ocmd_policies(tmp_path):
    # Case (a1): direct OCG /D /OFF vs /ON
    stream_a1 = (
        b"BT /F1 12 Tf 72 720 Td (SEEN_BASE_TEXT) Tj ET\n"
        b"/OC /LOff BDC BT /F1 12 Tf 72 700 Td (LEAK_OCG_OFF) Tj ET EMC\n"
        b"/OC /LOn BDC BT /F1 12 Tf 72 680 Td (SEEN_OCG_ON) Tj ET EMC\n"
    )
    p1 = _write_pdf(
        tmp_path / "ocg_off.pdf",
        {
            1: (
                b"<</Type/Catalog/Pages 2 0 R"
                b"/OCProperties<</OCGs[6 0 R 7 0 R]/D<</BaseState/ON/OFF[6 0 R]/ON[7 0 R]>>>>>>"
            ),
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>/Properties<</LOff 6 0 R/LOn 7 0 R>>>>>>"
            ),
            4: _stream(stream_a1),
            5: FONT,
            6: b"<</Type/OCG/Name(HiddenLayer)>>",
            7: b"<</Type/OCG/Name(VisibleLayer)>>",
        },
    )
    _assert_no_leak(p1, ["SEEN_BASE_TEXT", "SEEN_OCG_ON"])

    # Case (a2): OCMD policies (/AllOn, /AnyOn, /AllOff, /AnyOff, /VE /Not)
    stream_a2 = (
        b"/OC /MAllOn BDC BT /F1 12 Tf 72 720 Td (LEAK_OCMD_ALLON) Tj ET EMC\n"
        b"/OC /MAnyOn BDC BT /F1 12 Tf 72 700 Td (SEEN_OCMD_ANYON) Tj ET EMC\n"
        b"/OC /MAllOff BDC BT /F1 12 Tf 72 680 Td (LEAK_OCMD_ALLOFF) Tj ET EMC\n"
        b"/OC /MAnyOff BDC BT /F1 12 Tf 72 660 Td (SEEN_OCMD_ANYOFF) Tj ET EMC\n"
        b"/OC /MVeNot BDC BT /F1 12 Tf 72 640 Td (LEAK_OCMD_VE_NOT) Tj ET EMC\n"
    )
    p2 = _write_pdf(
        tmp_path / "ocmd_policies.pdf",
        {
            1: (
                b"<</Type/Catalog/Pages 2 0 R"
                b"/OCProperties<</OCGs[6 0 R 7 0 R]/D<</BaseState/ON/OFF[6 0 R]/ON[7 0 R]>>>>>>"
            ),
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>/Properties"
                b"<</MAllOn 8 0 R/MAnyOn 9 0 R/MAllOff 10 0 R/MAnyOff 11 0 R/MVeNot 12 0 R>>>>>>"
            ),
            4: _stream(stream_a2),
            5: FONT,
            6: b"<</Type/OCG/Name(OffOne)>>",
            7: b"<</Type/OCG/Name(OnOne)>>",
            8: b"<</Type/OCMD/OCGs[6 0 R 7 0 R]/P/AllOn>>",
            9: b"<</Type/OCMD/OCGs[6 0 R 7 0 R]/P/AnyOn>>",
            10: b"<</Type/OCMD/OCGs[6 0 R 7 0 R]/P/AllOff>>",
            11: b"<</Type/OCMD/OCGs[6 0 R 7 0 R]/P/AnyOff>>",
            12: b"<</Type/OCMD/VE[/Not 7 0 R]>>",
        },
    )
    _assert_no_leak(p2, ["SEEN_OCMD_ANYON", "SEEN_OCMD_ANYOFF"])

    # Case (a3): OCMD /P /AllOff when ALL OCGs are ON (empty default-off set!)
    stream_a3 = (
        b"BT /F1 12 Tf 72 720 Td (SEEN_WHEN_ALL_ON) Tj ET\n"
        b"/OC /MOnlyOff BDC BT /F1 12 Tf 72 700 Td (LEAK_OCMD_ALLOFF_EMPTY_OFF) Tj ET EMC\n"
    )
    p3 = _write_pdf(
        tmp_path / "ocmd_all_on.pdf",
        {
            1: (b"<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[6 0 R]/D<</BaseState/ON/ON[6 0 R]>>>>>>"),
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>/Properties<</MOnlyOff 7 0 R>>>>>>"
            ),
            4: _stream(stream_a3),
            5: FONT,
            6: b"<</Type/OCG/Name(AlwaysOn)>>",
            7: b"<</Type/OCMD/OCGs[6 0 R]/P/AllOff>>",
        },
    )
    _assert_no_leak(p3, ["SEEN_WHEN_ALL_ON"])


def test_hidden_annotations_widgets_indirect_f_oc_and_combo_opt(tmp_path):
    # Case (b): Invisible (1), Hidden (2), NoView (32), indirect /F, /OC off,
    # hidden /Ch with /V and /Opt, visible combo box (/Opt selected vs unselected),
    # and widget dedup with hidden button.
    p = _write_pdf(
        tmp_path / "widgets_annots_hidden.pdf",
        {
            1: (
                b"<</Type/Catalog/Pages 2 0 R"
                b"/OCProperties<</OCGs[18 0 R]/D<</BaseState/ON/OFF[18 0 R]>>>>"
                b"/AcroForm<</Fields[6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 15 0 R 16 0 R 19 0 R 20 0 R]>>>>"
            ),
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>>>"
                b"/Annots[6 0 R 7 0 R 8 0 R 9 0 R 10 0 R 11 0 R 12 0 R 13 0 R 14 0 R "
                b"15 0 R 16 0 R 17 0 R 19 0 R 20 0 R]>>"
            ),
            4: _stream(
                b"BT /F1 12 Tf 72 740 Td (SEEN_PAGE_BODY) Tj ET\nBT /F1 12 Tf 72 410 Td (SEEN_BUTTON) Tj ET\n"
            ),
            5: FONT,
            6: b"<</Type/Annot/Subtype/Widget/FT/Tx/T(inv)/F 1/Rect[72 700 200 720]/V(LEAK_WIDGET_INV)>>",
            7: b"<</Type/Annot/Subtype/Widget/FT/Tx/T(hid)/F 2/Rect[72 670 200 690]/V(LEAK_WIDGET_HID)>>",
            8: b"<</Type/Annot/Subtype/Widget/FT/Tx/T(nov)/F 32/Rect[72 640 200 660]/V(LEAK_WIDGET_NOV)>>",
            9: (
                b"<</Type/Annot/Subtype/Widget/FT/Ch/T(hid_ch)/F 2/Rect[72 610 200 630]"
                b"/V(c1)/Opt[[(c1)(LEAK_OPT_HID_SEL)][(c2)(LEAK_OPT_HID_UNSEL)]]>>"
            ),
            10: (
                b"<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/T(vis_ch)/F 4/Rect[72 580 260 600]"
                b"/V(sel)/Opt[[(sel)(SEEN_COMBO_SELECTED)][(other)(LEAK_COMBO_UNSELECTED)]]>>"
            ),
            11: b"<</Type/Annot/Subtype/FreeText/F 1/Rect[72 540 200 560]/Contents(LEAK_FT_INV)>>",
            12: b"<</Type/Annot/Subtype/FreeText/F 2/Rect[72 510 200 530]/Contents(LEAK_FT_HID)>>",
            13: b"<</Type/Annot/Subtype/FreeText/F 32/Rect[72 480 200 500]/Contents(LEAK_FT_NOV)>>",
            14: b"<</Type/Annot/Subtype/FreeText/F 4/Rect[72 450 260 470]/Contents(SEEN_FREETEXT)>>",
            15: b"<</Type/Annot/Subtype/Widget/FT/Tx/T(indf)/F 21 0 R/Rect[300 700 420 720]/V(LEAK_INDIRECT_F)>>",
            16: b"<</Type/Annot/Subtype/Widget/FT/Tx/T(woc)/F 4/OC 18 0 R/Rect[300 670 420 690]/V(LEAK_WIDGET_OC)>>",
            17: b"<</Type/Annot/Subtype/FreeText/F 4/OC 18 0 R/Rect[300 640 420 660]/Contents(LEAK_FT_OC)>>",
            18: b"<</Type/OCG/Name(OffAnnotLayer)>>",
            19: b"<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b1)/F 4/Rect[70 405 180 425]/MK<</CA(SEEN_BUTTON)>>>>",
            20: b"<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/T(b2)/F 2/Rect[300 610 420 630]/MK<</CA(LEAK_HID_BTN)>>>>",
            21: b"2",
        },
    )
    _assert_no_leak(p, ["SEEN_PAGE_BODY", "SEEN_COMBO_SELECTED", "SEEN_FREETEXT", "SEEN_BUTTON"])


def test_incremental_update_and_recovery_never_leak_deleted_content(tmp_path):
    # Case (c1 & c2): Incremental update deleting page 2 & replacing page 1's stream,
    # both with valid xref and with broken startxref forcing xref reconstruction.
    rev1_objs = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 2/Kids[3 0 R 6 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        4: _stream(b"BT /F1 12 Tf 72 700 Td (LEAK_OLD_P1_STREAM) Tj ET"),
        5: FONT,
        6: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 7 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        7: _stream(b"BT /F1 12 Tf 72 700 Td (LEAK_DELETED_PAGE2) Tj ET"),
    }
    p_valid = _write_pdf(tmp_path / "inc_valid.pdf", rev1_objs)
    raw = bytearray(p_valid.read_bytes())
    prev_xref = raw.index(b"xref\n")
    off2 = len(raw)
    raw += b"2 0 obj\n<</Type/Pages/Count 1/Kids[3 0 R]>>\nendobj\n"
    off4 = len(raw)
    raw += b"4 0 obj\n" + _stream(b"BT /F1 12 Tf 72 700 Td (SEEN_NEW_P1_STREAM) Tj ET") + b"\nendobj\n"
    xref2 = len(raw)
    raw += (
        b"xref\n2 1\n%010d 00000 n \n4 1\n%010d 00000 n \n"
        b"trailer\n<</Size 8/Root 1 0 R/Prev %d>>\nstartxref\n%d\n%%%%EOF\n" % (off2, off4, prev_xref, xref2)
    )
    p_valid.write_bytes(raw)
    _assert_no_leak(p_valid, ["SEEN_NEW_P1_STREAM"])

    p_broken = tmp_path / "inc_broken_xref.pdf"
    p_broken.write_bytes(bytes(raw).replace(b"startxref\n%d" % xref2, b"startxref\n9999999"))
    _assert_no_leak(p_broken, ["SEEN_NEW_P1_STREAM"])

    # Case (c3): Incremental update introducing a NEW /Catalog (obj 8) and NEW /Pages (obj 9)
    # with no plain trailer dictionary and broken startxref: reconstruction must pick
    # the newest live Catalog (highest byte offset), not the stale revision 1 Catalog.
    no_trailer = bytearray(b"%PDF-1.7\n")
    for num, body in sorted(rev1_objs.items()):
        no_trailer += b"%d 0 obj\n%s\nendobj\n" % (num, body)
    no_trailer += b"10 0 obj\n" + _stream(b"BT /F1 12 Tf 72 700 Td (SEEN_REV2_NEW_CAT) Tj ET") + b"\nendobj\n"
    no_trailer += (
        b"3 0 obj\n<</Type/Page/Parent 9 0 R/MediaBox[0 0 612 792]/Contents 10 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>>>\nendobj\n"
    )
    no_trailer += b"9 0 obj\n<</Type/Pages/Count 1/Kids[3 0 R]>>\nendobj\n"
    no_trailer += b"8 0 obj\n<</Type/Catalog/Pages 9 0 R>>\nendobj\n"
    no_trailer += b"startxref\n999999\n%%EOF\n"
    p_newcat = tmp_path / "inc_new_catalog_broken.pdf"
    p_newcat.write_bytes(no_trailer)
    _assert_no_leak(p_newcat, ["SEEN_REV2_NEW_CAT"])

    # Case (c3b): Revision 1 has a plain `trailer << /Root 1 0 R >>` with deleted page 2,
    # and Revision 2 appends a PDF 1.5 `/Type /XRef` object with `/Root 8 0 R` and
    # broken `startxref`: reconstruction must honor the newer `/Type /XRef` dict.
    hybrid = bytearray(_write_pdf(tmp_path / "inc_hybrid_base.pdf", rev1_objs).read_bytes())
    hybrid += b"10 0 obj\n" + _stream(b"BT /F1 12 Tf 72 700 Td (SEEN_HYBRID_XREF) Tj ET") + b"\nendobj\n"
    hybrid += (
        b"3 0 obj\n<</Type/Page/Parent 9 0 R/MediaBox[0 0 612 792]/Contents 10 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>>>\nendobj\n"
    )
    hybrid += b"9 0 obj\n<</Type/Pages/Count 1/Kids[3 0 R]>>\nendobj\n"
    hybrid += b"8 0 obj\n<</Type/Catalog/Pages 9 0 R>>\nendobj\n"
    hybrid += (
        b"11 0 obj\n" + _stream(b"\x00\x00\x00", b"/Type/XRef/Size 12/W[1 1 1]/Root 8 0 R") + b"\nendobj\n"
    )
    hybrid += b"startxref\n999999\n%%EOF\n"
    p_hybrid = tmp_path / "inc_hybrid_broken.pdf"
    p_hybrid.write_bytes(hybrid)
    _assert_no_leak(p_hybrid, ["SEEN_HYBRID_XREF"])

    # Case (c4): Stale /StructTreeRoot /Pg pointing outside /Pages with /ActualText LEAK
    p_stale = _write_pdf(
        tmp_path / "stale_struct.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 8 0 R>>",
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
            4: _stream(b"/P<</MCID 0>>BDC BT /F1 12 Tf 72 700 Td (SEEN_LIVE_MCID0) Tj ET EMC"),
            5: FONT,
            8: b"<</Type/StructTreeRoot/K[9 0 R 10 0 R]>>",
            9: b"<</Type/StructElem/S/P/Pg 99 0 R/ActualText(LEAK_STALE_PG)/K 0>>",
            10: b"<</Type/StructElem/S/P/Pg 3 0 R/K 0>>",
        },
    )
    _assert_no_leak(p_stale, ["SEEN_LIVE_MCID0"])

    # Case (c5): Corrupt Adler-32 deflate stream recovery still honors OFF OCG
    raw_c5 = (
        b"BT /F1 12 Tf 72 720 Td (SEEN_FLATE_OK) Tj ET\n"
        b"/OC /LOff BDC BT /F1 12 Tf 72 700 Td (LEAK_FLATE_OCG_OFF) Tj ET EMC\n"
    )
    bad_z = bytearray(zlib.compress(raw_c5))
    bad_z[-1] ^= 0xFF
    p_flate = _write_pdf(
        tmp_path / "flate_bad_adler_ocg.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[6 0 R]/D<</BaseState/ON/OFF[6 0 R]>>>>>>",
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>/Properties<</LOff 6 0 R>>>>>>"
            ),
            4: _stream(bytes(bad_z), b"/Filter/FlateDecode"),
            5: FONT,
            6: b"<</Type/OCG/Name(HiddenFlate)>>",
        },
    )
    _assert_no_leak(p_flate, ["SEEN_FLATE_OK"])


def test_render_mode_3_ocr_layer_over_image_is_seen(tmp_path):
    # Case (d): Invisible OCR text (3 Tr) painted over an image stays SEEN in
    # load(), ingest() passages, and search units.
    img = _stream(
        b"\x80" * 7500,
        b"/Type/XObject/Subtype/Image/Width 100/Height 25/ColorSpace/DeviceRGB/BitsPerComponent 8",
    )
    body = (
        b"q 200 0 0 50 72 690 cm /Im1 Do Q\n"
        b"BT /F1 12 Tf 3 Tr 85 Tz 72 700 Td (SEEN_OCR) Tj 70 0 Td (LAYER_TEXT) Tj ET\n"
    )
    p = _write_pdf(
        tmp_path / "ocr_tr3.pdf",
        {
            1: b"<</Type/Catalog/Pages 2 0 R>>",
            2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
            3: (
                b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
                b"/Resources<</Font<</F1 5 0 R>>/XObject<</Im1 6 0 R>>>>>>"
            ),
            4: _stream(body),
            5: b"<</Type/Font/Subtype/Type1/BaseFont/Courier/Encoding/WinAnsiEncoding>>",
            6: img,
        },
    )
    _assert_no_leak(p, ["SEEN_OCR", "LAYER_TEXT"])


def _page(path, content, resources="", page="", more=None, catalog="", media="0 0 612 792", fonts=""):
    """A document of one page with its content in object 4 and its font in object 5."""
    objects = {
        1: f"<</Type/Catalog/Pages 2 0 R{catalog}>>",
        2: "<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: f"<</Type/Page/Parent 2 0 R/MediaBox[{media}]/Contents 4 0 R{page}"
        f"/Resources<</Font<</F1 5 0 R{fonts}>>{resources}>>>>",
        4: _stream(content.encode()),
        5: FONT,
        **(more or {}),
    }
    return _write_pdf(path, {n: o.encode() if isinstance(o, str) else o for n, o in objects.items()})


def _t(x, y, text, size=12):
    return f"BT /F1 {size} Tf {x} {y} Td ({text}) Tj ET\n"


def _form(content, box="0 0 612 792", more=""):
    head = f"/Type/XObject/Subtype/Form/BBox[{box}]/Resources<</Font<</F1 5 0 R>>{more}>>"
    return _stream(content.encode(), head.encode())


def _picture(shade, more=b""):
    head = b"/Type/XObject/Subtype/Image/Width 8/Height 8/BitsPerComponent 8/ColorSpace/DeviceGray"
    return _stream(bytes([shade] * 64), head + more)


def _scan():
    """A picture with pixels enough for the letters of a page."""
    head = b"/Type/XObject/Subtype/Image/Width 300/Height 400/BitsPerComponent 1/ColorSpace/DeviceGray"
    return _stream(b"\x5a" * 38 * 400, head)


def _over_scan(content, notes=""):
    """A page with a scan and more on it, a text layer in a font whose letters are 7.2 wide, and a picture of one pixel."""
    pixel = b"/Type/XObject/Subtype/Image/Width 1/Height 1/BitsPerComponent 8/ColorSpace/DeviceGray"
    pictures = {10: _scan(), 11: _stream(b"\x00", pixel)}
    names = "/XObject<</X1 10 0 R/X2 11 0 R>>"
    return SCAN + content, names, notes, WIDE_FONT | pictures, "", "0 0 612 792", "/F2 6 0 R"


# A spot colour whose values are given by a profile for Lab, in object 6.
SPOT = "[/Separation/Spot[/ICCBased 6 0 R]<</FunctionType 2/Domain[0 1]/C0[100 0 0]/C1[55 78 52]/N 1>>]"


def _profile(space, says=b"/N 3/Alternate[/Lab<</WhitePoint[.9642 1 .8249]>>]"):
    """The header of a colour profile for a space, whatever the file says of it."""
    header = bytes(12) + b"spac" + space + b"XYZ " + bytes(12) + b"acsp" + bytes(88)
    return _stream(header, says)


def _hex(text):
    return "<" + "".join(f"{ord(c):04X}" for c in text) + ">"


# A font with two bytes for each letter, in objects 6 to 9.
WIDE_FONT = {
    6: "<</Type/Font/Subtype/Type0/BaseFont/Arial/Encoding/Identity-H/DescendantFonts[7 0 R]/ToUnicode 9 0 R>>",
    7: "<</Type/Font/Subtype/CIDFontType2/BaseFont/Arial/DW 600/FontDescriptor 8 0 R"
    "/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>",
    8: "<</Type/FontDescriptor/FontName/Arial/Flags 4/FontBBox[0 -200 1000 900]/ItalicAngle 0/Ascent 900"
    "/Descent -200/CapHeight 700/StemV 80>>",
    9: _stream(
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /X def /CMapType 2 def "
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0020> <007E> <0020> endbfrange "
        b"endcmap end end"
    ),
}


def _wide(x, y, text):
    """The same with a font of two bytes for each letter, and the words where the test finds them."""
    return f"% {text}\nBT /F2 12 Tf {x} {y} Td {_hex(text)} Tj ET\n"


def _named_cmap(name, ordering, first):
    """A font that only the name of its CMap describes. The widths of the letters are given from the CID `first` on."""
    return {
        6: f"<</Type/Font/Subtype/Type0/BaseFont/Song/Encoding/{name}/DescendantFonts[7 0 R]>>",
        7: "<</Type/Font/Subtype/CIDFontType0/BaseFont/Song/DW 1000/FontDescriptor 8 0 R"
        f"/W[{first}[{'500 ' * 95}]]/CIDSystemInfo<</Registry(Adobe)/Ordering({ordering})/Supplement 0>>>>",
        8: "<</Type/FontDescriptor/FontName/Song/Flags 4/FontBBox[0 -200 1000 900]/ItalicAngle 0/Ascent 900"
        "/Descent -200/CapHeight 700/StemV 80>>",
    }


# The same font without a width for all letters. Those of each letter are in an object of their own.
LISTED_FONT = WIDE_FONT | {
    7: WIDE_FONT[7].replace("/DW 600", "/W[32 10 0 R]"),
    10: f"[{'500 ' * 95}]",
}

# As wide as the page if a letter takes half of the size, and twice as wide if it takes all of it.
LONG_LINE = " ".join(
    f"SEEN_{word}" for word in ("one", "two", "three", "four", "five", "six", "seven", "eight")
)
# Words of narrow letters. In Times they take 281 of the page at a size of 12, and 416 if every letter is 550 wide.
NARROW_LINE = " ".join(f"SEEN_{word}" for word in ("illitillit", "tillitilli", "littlelilt", "filtifilti"))
# The words of the second and third mark, in the tree of the document.
TREE = {
    6: "<</Type/StructTreeRoot/K[7 0 R]/ParentTree<</Nums[0[8 0 R 9 0 R 10 0 R]]>>>>",
    7: "<</Type/StructElem/S/Document/P 6 0 R/K[8 0 R 9 0 R 10 0 R]>>",
    8: "<</Type/StructElem/S/P/P 7 0 R/Pg 3 0 R/K 0>>",
    9: "<</Type/StructElem/S/Span/P 7 0 R/Pg 3 0 R/K 1/ActualText(LEAK_tree)>>",
    10: "<</Type/StructElem/S/Span/P 7 0 R/Pg 3 0 R/K 2/ActualText(SEEN_tree)>>",
}


def _halves(border, *parts):
    """The same content painted through the left and through the right part of the page."""
    left, right = parts if len(parts) == 2 else parts * 2
    return f"q 0 0 {border} 792 re W n\n{left}Q\nq {border} 0 {612 - border} 792 re W n\n{right}Q\n"


def _part(x, y, text, first, last):
    """Some letters of a text at their place. Each is 7.2 wide."""
    return f"BT /F2 12 Tf {x + 7.2 * first:.1f} {y} Td {_hex(text[first:last])} Tj ET\n"


def _pieces(x, y, text, count=8):
    """A text as a page without transparency paints it: again and again, each time the letters that one more
    part of the page meets, through a clip of small squares."""
    parts = [(i % 3, len(text) - i % 4) for i in range(count)]
    squares = [""] * count
    for a in range(12 * len(text)):
        holders = [i for i, (first, last) in enumerate(parts) if first <= a // 12 < last]
        for b in range(25):
            square = f"{x + a * 0.6:.1f} {y - 3 + b * 0.6:.1f} 0.6 0.6 re\n"
            squares[holders[(a + 3 * b) % len(holders)]] += square
    paint = zip(squares, parts)
    return f"% {text}\n" + "".join(f"q {clip}W n\n{_part(x, y, text, *part)}Q\n" for clip, part in paint)


# Letters of a plotter, on a grid of four by six. Each line of one is a path of its own.
STROKES = {
    "A": ["0 0 2 6 4 0", "1 2 3 2"],
    "D": ["0 0 0 6 2 6 4 4 4 2 2 0 0 0"],
    "E": ["4 0 0 0 0 6 4 6", "0 3 3 3"],
    "I": ["2 0 2 6"],
    "K": ["0 0 0 6", "4 6 0 3 4 0"],
    "L": ["0 6 0 0 4 0"],
    "N": ["0 0 0 6 4 0 4 6"],
    "O": ["1 0 0 2 0 4 1 6 3 6 4 4 4 2 3 0 1 0"],
    "R": ["0 0 0 6 3 6 4 5 4 4 3 3 0 3", "2 3 4 0"],
    "S": ["4 5 3 6 1 6 0 5 1 3 3 3 4 1 3 0 1 0 0 1"],
    "T": ["0 6 4 6", "2 6 2 0"],
    "W": ["0 6 1 0 2 4 3 0 4 6"],
    "_": ["0 0 4 0"],
    "d": ["4 6 4 0 1 0 0 2 1 4 4 4"],
    "e": ["0 2 4 2 3 4 1 4 0 2 1 0 4 0"],
    "i": ["2 0 2 3", "2 5 2 6"],
    "n": ["0 0 0 4 3 4 4 3 4 0"],
    "s": ["4 4 1 4 0 3 4 1 3 0 0 0"],
}


def _drawn(x, y, text, paint="S"):
    """A text that is drawn as lines. Each letter is 7.2 wide."""
    out = "0.6 w\n"
    for letter in text:
        for stroke in STROKES.get(letter, []):
            way = [float(v) * 1.35 for v in stroke.split()]
            points = [f"{x + a:.2f} {y + b:.2f}" for a, b in zip(way[::2], way[1::2])]
            out += f"{points[0]} m {' '.join(f'{point} l' for point in points[1:])} {paint}\n"
        x += 7.2
    return out


def _behind(drawing, text="LEAK_IN_A_LAYER"):
    """A page with a drawing, and a text at its place that is not painted, in a font whose letters are 7.2 wide."""
    content = f"{BODY}{drawing}q 3 Tr\n{_wide(72, 600, text)}Q\n"
    return content, "", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R"


def _row(count, shape, step=7.2, start=72.0):
    """A row of shapes at even distances. Their heights and widths are not all the same."""
    places = [start + step * n for n in range(count)]
    return "".join(
        shape.format(x=x, end=x + 5, high=3 + n * 7 % 6, wide=1 + n * 5 % 3) + "\n"
        for n, x in enumerate(places)
    )


LONG = "LEAK_IN_A_LAYER AND NO READER SEES IT AT ALL ON THIS SHEET"
BODY = _t(72, 720, "SEEN_first line of the page") + _t(72, 704, "and SEEN_second below it")
FORM = "/XObject<</X1 6 0 R>>"
SHEET = "1 g 0 0 612 792 re f 0 g\n"
SCAN = "q 612 0 0 792 0 0 cm /X1 Do Q\n"
WHITE_LAYER = "1 g\n" + "".join(
    _t(80, 640 - 16 * n, f"SEEN_{n} the words of a scan stand under its picture") for n in range(12)
)
LEFT, RIGHT = (f"q 306 0 0 792 {x} 0 cm /X1 Do Q\n" for x in (0, 306))
PANEL = "1 g 10 100 290 600 re f\n" + "".join(
    _t(20, 640 - 16 * n, f"LEAK_{n} the words of a white panel are white") for n in range(12)
)
LAYER_OFF = "/OCProperties<</OCGs[8 0 R]/D<</OFF[8 0 R]>>>>"
STRIPS = [f"60 {590 + i * 0.5} 400 0.5 re f\n" for i in range(60)]
LINES = "".join(f"{10 + i % 500} {20 + i % 300} m {15 + i % 500} {25 + i % 300} l S\n" for i in range(9000))
CROP = "/CropBox[100 100 500 700]"

# Every hidden word holds LEAK, and every word that shows holds SEEN.
UNSEEN = {
    # In the colour of what lies under it.
    "white": (BODY + "1 g\n" + _t(72, 600, "LEAK_white"),),
    "white in rgb": (BODY + "1 1 1 rg\n" + _t(72, 600, "LEAK_white"),),
    "white in cmyk": (BODY + "0 0 0 0 k\n" + _t(72, 600, "LEAK_white"),),
    "nearly white": (BODY + "0.99 g\n" + _t(72, 600, "LEAK_white"),),
    "light grey": (BODY + "0.85 g\n" + _t(72, 600, "SEEN_grey"),),
    "white on a bar": (BODY + "0.1 0.2 0.5 rg 60 590 300 24 re f 1 g\n" + _t(72, 598, "SEEN_white"),),
    "blue on a blue bar": (BODY + "0.1 0.2 0.5 rg 60 590 300 24 re f\n" + _t(72, 598, "LEAK_blue"),),
    "white over the end of a bar": (
        BODY + "0 0.3 0 rg 60 590 80 24 re f 1 g\n" + _t(72, 598, "SEEN_in") + _t(200, 598, "LEAK_beside"),
    ),
    "white under a later bar": (BODY + "1 g\n" + _t(72, 598, "LEAK_a") + "0 g 60 590 300 24 re f\n",),
    "white on a thick line": (BODY + "0.4 G 24 w 60 602 m 400 602 l S 1 g\n" + _t(72, 598, "SEEN_white"),),
    "white in and beside a triangle": (
        BODY
        + "0.5 0 0.5 rg 60 560 m 300 560 l 300 640 l h f 1 g\n"
        + _t(230, 566, "SEEN_in", 9)
        + _t(64, 625, "LEAK_beside", 9),
    ),
    "a dark page": ("0.1 g 0 0 612 792 re f 1 g\n" + BODY + "0.1 g\n" + _t(72, 600, "LEAK_dark"),),
    "white on a dark picture": ("q 500 0 0 200 50 560 cm /X1 Do Q 1 g\n" + BODY, FORM, "", {6: _picture(20)}),
    "white on a shading of strips": (
        BODY
        + "".join(f"0 0 {0.3 + i / 200} rg {strip}" for i, strip in enumerate(STRIPS))
        + "1 g\n"
        # Old printer drivers draw a shading in this way.
        + _t(72, 600, "SEEN_white"),
    ),
    "white on white strips": (BODY + "1 g\n" + "".join(STRIPS) + _t(72, 600, "LEAK_white"),),
    "white on a shading of lines": (
        BODY
        + "q 0.6 w "
        + "".join(f"{0.2 + i / 200} G 60 {590 + i / 2} m 300 {590 + i / 2} l S\n" for i in range(60))
        + "1 G "
        + "".join(f"60 {550 + i / 2} m 300 {550 + i / 2} l S\n" for i in range(60))
        + "0 G 60 503 m 300 503 l S 60 506 m 300 506 l S Q 1 g\n"
        + _t(72, 600, "SEEN_shaded")
        + _t(72, 560, "LEAK_white")
        + _t(72, 500, "LEAK_ruled"),
    ),
    "no ink of a spot colour": (
        BODY + "/C cs 0 scn\n" + _t(72, 600, "LEAK_none") + "1 scn\n" + _t(72, 580, "SEEN_full"),
        "/ColorSpace<</C[/Separation/Spot/DeviceCMYK<</FunctionType 2/Domain[0 1]/C0[0 0 0 0]/C1[0 1 0 0]/N 1>>]>>",
    ),
    "a spot colour by a profile for Lab": (
        BODY + "/C cs 0 scn\n" + _t(72, 600, "LEAK_none") + "1 scn\n" + _t(72, 580, "SEEN_full"),
        f"/ColorSpace<</C{SPOT}>>",
        "",
        {6: _profile(b"Lab ")},
    ),
    "a palette of spot colours by a profile for Lab": (
        BODY + "/C cs 0 scn\n" + _t(72, 600, "LEAK_none") + "1 scn\n" + _t(72, 580, "SEEN_full"),
        f"/ColorSpace<</C[/Indexed{SPOT}1<00FF>]>>",
        "",
        {6: _profile(b"Lab ")},
    ),
    "a profile for Lab": (
        BODY + "/C cs 100 0 0 scn\n" + _t(72, 600, "LEAK_white") + "55 78 52 scn\n" + _t(72, 580, "SEEN_red"),
        "/ColorSpace<</C[/ICCBased 6 0 R]>>",
        "",
        {6: _profile(b"Lab ")},
    ),
    # Viewers go by the profile and not by what the file says of it.
    "a profile for red, green and blue that is said to be for Lab": (
        BODY + "/C cs 1 1 1 scn\n" + _t(72, 600, "LEAK_white") + "1 0 0 scn\n" + _t(72, 580, "SEEN_red"),
        "/ColorSpace<</C[/ICCBased 6 0 R]>>",
        "",
        {6: _profile(b"RGB ")},
    ),
    "a profile whose count of numbers stands apart": (
        BODY + "/C cs 0 0 0 0 scn\n" + _t(72, 600, "LEAK_white") + "0 1 1 0 scn\n" + _t(72, 580, "SEEN_red"),
        "/ColorSpace<</C[/ICCBased 6 0 R]>>",
        "",
        {6: _profile(b"CMYK", b"/N 7 0 R"), 7: "4"},
    ),
    "a spot colour that is given in Lab": (
        BODY + "/C cs 0 scn\n" + _t(72, 600, "LEAK_none") + "1 scn\n" + _t(72, 580, "SEEN_full"),
        "/ColorSpace<</C[/Separation/Spot 6 0 R<</FunctionType 2/Domain[0 1]/C0[100 0 0]/C1[15 -2 -34]/N 1>>]>>",
        "",
        {6: "[/Lab<</WhitePoint[.9642 1 .8249]/Range[-128 127 -128 127]>>]"},
    ),
    "colours in Lab": (
        BODY
        + "/C cs 100 0 0 scn\n"
        + _t(72, 600, "LEAK_white")
        + "99 90 0 scn\n"
        + _t(72, 580, "LEAK_over")
        + "20 9 -50 scn\n"
        + _t(72, 560, "SEEN_blue")
        + "70 0 60 scn\n"
        + _t(72, 540, "SEEN_ochre"),
        "/ColorSpace<</C[/Lab<</WhitePoint[.9642 1 .8249]/Range[-50 0 -128 127]>>]>>",
    ),
    "a word before a row of dots that the cell cuts": (
        BODY
        + "q 70 590 200 20 re W n "
        + _t(72, 600, "SEEN_word" + "." * 200)
        + _t(100, 580, "LEAK_below")
        + "Q\nq 70 550 41 20 re W n "
        + _t(72, 560, "LEAK_cut_in_the_middle_of_the_word" + "." * 3 + "end")
        + "Q\n",
    ),
    "a palette of colours in Lab": (
        BODY + "/C cs 0 scn\n" + _t(72, 600, "LEAK_white") + "1 scn\n" + _t(72, 580, "SEEN_dark"),
        "/ColorSpace<</C[/Indexed[/Lab<</WhitePoint[.9642 1 .8249]/Range[-128 127 -128 127]>>]1<FF8080268080>]>>",
    ),
    "letters that the name of a CMap tells": (
        BODY + _wide(72, 600, LONG_LINE) + _wide(595, 580, "LEAK_off"),
        "",
        "",
        _named_cmap("UniCNS-UCS2-H", "CNS1", 1),
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "letters of half a width in a CMap with a name": (
        BODY + f"BT /F2 12 Tf 72 600 Td ({LONG_LINE}) Tj ET\nBT /F2 12 Tf 595 580 Td (LEAK_off) Tj ET\n",
        "",
        "",
        _named_cmap("90ms-RKSJ-H", "Japan1", 231),
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "letters with their widths in an object of their own": (
        BODY + _wide(72, 600, LONG_LINE) + _wide(595, 580, "LEAK_off"),
        "",
        "",
        LISTED_FONT,
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "a font without widths in a cell": (
        BODY
        + f"q 70 595 290 14 re W n BT /F2 12 Tf 72 600 Td ({NARROW_LINE}) Tj ET\n"
        + "BT /F2 12 Tf 362 600 Td (LEAK_off) Tj ET Q\n",
        "",
        "",
        {6: "<</Type/Font/Subtype/Type1/BaseFont/timesi/Encoding/WinAnsiEncoding>>"},
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "white on a sign of a symbol font": (
        BODY
        + "BT /F2 40 Tf 62 586 Td (n) Tj ET 1 g\n"
        + _t(66, 598, "SEEN_on", 4)
        + _t(200, 598, "LEAK_beside", 4),
        "",
        "",
        {6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats>>"},
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "white in a font of two bytes": (
        "% SEEN_wide LEAK SEEN_end\n"
        + BODY
        + f"BT /F2 12 Tf 72 600 Td {_hex('SEEN_wide')} Tj 1 g {_hex(' LEAK_wide')} Tj 0 g {_hex(' SEEN_end')} Tj ET\n",
        "",
        "",
        WIDE_FONT,
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "white with a black outline": (BODY + "1 g 0 G 2 Tr\n" + _t(72, 600, "SEEN_outline", 20),),
    "without opacity": (
        BODY + "/G0 gs\n" + _t(72, 600, "LEAK_clear") + "/G1 gs\n" + _t(72, 580, "SEEN_half"),
        "/ExtGState<</G0<</ca 0>>/G1<</ca 0.5>>>>",
    ),
    "white by the page in a form": (
        BODY + "1 g /X1 Do\n",
        FORM,
        "",
        {6: _form(_t(72, 600, "LEAK_white") + "0 g\n" + _t(72, 580, "SEEN_black"))},
    ),
    "a white word in a line": (
        BODY
        + "BT /F1 12 Tf 72 600 Td [(SEEN_a)-300(SEEN_b)] TJ 1 g [( LE)20(AK_c)-300(LEAK_d)] TJ 0 g ( SEEN_e) Tj ET\n",
    ),
    "white by other operators": (
        BODY
        + "BT /F1 12 Tf 14 TL 72 620 Td 1 g (LEAK_a) ' 0 g (SEEN_b) ' 1 g 0 0 (LEAK_c) \" 0 g (SEEN_d) ' ET\n",
    ),
    "a replacement of white text": (
        BODY
        + "/Span<</ActualText(LEAK_white)>>BDC 1 g\n"
        + _t(72, 600, "abc")
        + "EMC 0 g /Span<</ActualText(SEEN_black)>>BDC\n"
        + _t(72, 580, "5EEN_black")
        + "EMC\n",
    ),
    "a replacement in the structure tree": (
        "/P<</MCID 0>>BDC " + BODY + "EMC /Span<</MCID 1>>BDC 1 g " + _t(72, 600, "abc") + "EMC 0 g "
        "/Span<</MCID 2>>BDC " + _t(72, 580, "5EEN_tree") + "EMC\n",
        "",
        "/StructParents 0",
        TREE,
        "/MarkInfo<</Marked true>>/StructTreeRoot 6 0 R",
    ),
    "white in a large stream": (LINES + BODY + "1 g\n" + _t(72, 600, "LEAK_white"),),
    # Under a shape that is painted later.
    "blacked out": (BODY + _t(72, 600, "SEEN_name LEAK_name") + "149 595 120 18 re f\n",),
    "written over": (
        BODY + _t(72, 600, "LEAK_old") + "1 g 70 595 90 18 re f 0 g\n" + _t(72, 600, "SEEN_new"),
    ),
    "a highlighter": (
        BODY + _t(72, 600, "SEEN_marked") + "/G1 gs 1 1 0 rg 70 595 100 18 re f\n",
        "/ExtGState<</G1<</BM/Multiply>>>>",
    ),
    "a scan over its words": (
        _t(72, 720, "SEEN_words of a scan") + "q 612 0 0 792 0 0 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(230)},
    ),
    # Recognised text in white under the picture: NAPS2, press services.
    "a scan over its white words": (WHITE_LAYER + SCAN, FORM, "", {6: _picture(230)}),
    "a white sheet and a scan over white words": (WHITE_LAYER + SHEET + SCAN, FORM, "", {6: _picture(230)}),
    "a scan in strips over its white words": (
        WHITE_LAYER + "".join(f"q 612 0 0 99 0 {693 - 99 * i} cm /X1 Do Q\n" for i in range(8)),
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a cutting over its white words": (
        BODY.replace("704", "706")
        + WHITE_LAYER
        + _t(80, 40, "LEAK_below it")
        + "q 500 0 0 600 60 60 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a black bar over white words under a scan": (
        WHITE_LAYER + _t(72, 200, "LEAK_barred") + "0 g 70 195 200 20 re f\n" + SCAN,
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a photo over the white foot of a page": (
        "1 g\n" + _t(72, 40, "LEAK_foot of page 30") + SCAN + "1 g\n" + _t(72, 600, "SEEN_title"),
        FORM,
        "",
        {6: _picture(20)},
    ),
    "a small photo over white words": (
        BODY + WHITE_LAYER.replace("SEEN", "LEAK") + "q 500 0 0 300 60 380 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a picture that shines through over white words": (
        BODY + WHITE_LAYER.replace("SEEN", "LEAK") + SCAN,
        FORM,
        "",
        {6: _picture(230, b"/SMask 7 0 R"), 7: _picture(20)},
    ),
    # Only what is painted after the words lies over them.
    "a banner that touches the picture under a white panel": (
        "1 g\n" + _t(72, 20, "LEAK_foot") + SCAN + PANEL + "q 612 0 0 60 0 0 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a strip beside a white panel on another one": (
        "1 g\n" + _t(72, 20, "LEAK_foot") + LEFT + PANEL + RIGHT,
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a white panel on a scan with white words": (
        WHITE_LAYER.replace("BT /F1 12 Tf 80", "BT /F1 12 Tf 320")
        + SCAN
        + PANEL
        + "q 612 0 0 60 0 0 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(230)},
    ),
    "strips that come after their own white words": (
        "".join(
            f"1 g\n{_t(20, 760 - 99 * i, f'SEEN_{i} the words of a strip stand under it')}q 612 0 0 99 0 {693 - 99 * i} cm /X1 Do Q\n"
            for i in range(8)
        ),
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a white patch between the strips of a scan": (
        BODY + _t(72, 600, "LEAK_patched") + SHEET + LEFT + "1 g 60 590 200 30 re f\n" + RIGHT,
        FORM,
        "",
        {6: _picture(230)},
    ),
    # Pictures that a viewer does not show.
    "a picture in a layer that is off over white words": (
        BODY + WHITE_LAYER.replace("SEEN", "LEAK") + SCAN,
        FORM,
        "",
        {6: _picture(230, b"/OC 8 0 R"), 8: "<</Type/OCG/Name(off)>>"},
        LAYER_OFF,
    ),
    "a picture in a layer that is off over a white sheet": (
        _t(72, 600, "LEAK_old") + SHEET + SCAN + BODY,
        FORM,
        "",
        {6: _picture(230, b"/OC 8 0 R"), 8: "<</Type/OCG/Name(off)>>"},
        LAYER_OFF,
    ),
    "white words on a picture in a layer that is off": (
        BODY + SCAN + "1 g\n" + _t(72, 600, "LEAK_white"),
        FORM,
        "",
        {6: _picture(20, b"/OC 8 0 R"), 8: "<</Type/OCG/Name(off)>>"},
        LAYER_OFF,
    ),
    "a picture with its own alpha over white words": (
        BODY + WHITE_LAYER.replace("SEEN", "LEAK") + SCAN,
        FORM,
        "",
        {6: _picture(230, b"/SMaskInData 1")},
    ),
    "a picture with its own alpha over a white sheet": (
        _t(72, 600, "LEAK_old") + SHEET + SCAN + BODY,
        FORM,
        "",
        {6: _picture(230, b"/SMaskInData 1")},
    ),
    # Clipped away.
    "clipped": (BODY + "q 0 0 9 9 re W n\n" + _t(200, 600, "LEAK_out") + "Q\n" + _t(72, 580, "SEEN_after"),),
    "a clip without an inside": (BODY + "q 0 0 0 0 re W n\n" + _t(200, 600, "LEAK_out") + "Q\n",),
    "inside a clip": (BODY + "q 60 590 400 30 re W n\n" + _t(72, 600, "SEEN_in") + "Q\n",),
    # A path begins with a point or a rectangle. Viewers skip what stands before it, and without one they have no path.
    "a clip whose lines have no start": (BODY + "10 10 l 50 10 l 50 50 l h W n\n" + _t(72, 600, "SEEN_all"),),
    "a clip whose curves have no start": (
        BODY + "10 10 20 50 50 10 c 60 60 10 10 v 5 5 9 9 y W* n\n" + _t(72, 600, "SEEN_all"),
    ),
    "a clip of one point": (BODY + "60 590 m W n\n" + _t(72, 600, "LEAK_out"),),
    "lines without a start before a clip": (
        BODY + "60 590 l 400 590 l 400 640 l 60 640 l h 10 10 20 20 re W n\n" + _t(72, 600, "LEAK_out"),
    ),
    "white lines without a start over a text": (
        BODY + _t(72, 600, "SEEN_all") + "1 g 60 590 l 400 590 l 400 640 l 60 640 l h f\n",
    ),
    "white curves without a start over a text": (
        BODY + _t(72, 600, "SEEN_all") + "1 g 60 590 60 640 400 640 c 400 590 60 590 60 590 c f\n",
    ),
    "an end of an array in a string": (
        BODY + "BT /F1 12 Tf 72 660 Td [(LEAK) x (]) ET\n" + _t(72, 600, "SEEN_rest"),
    ),
    "a clip in a clip": (
        BODY
        + "q 60 590 400 30 re W n 300 0 99 792 re W n\n"
        + _t(72, 600, "LEAK_left")
        + _t(320, 600, "SEEN_right")
        + "Q\n",
    ),
    "a clip of two boxes": (
        BODY
        + "q 60 590 100 30 re 300 590 100 30 re W n\n"
        + _t(72, 600, "SEEN_one")
        + _t(200, 600, "LEAK_two")
        + _t(310, 600, "SEEN_three")
        + "Q\n",
    ),
    # The edge cuts the last letter of the second word.
    "a cell cuts its text": (BODY + "q 60 590 97 30 re W n\n" + _t(72, 600, "SEEN_a SEEN_b LEAK_c") + "Q\n",),
    "a cell cuts a word to its first letters": (
        BODY + "q 60 590 105 30 re W n\n" + _t(72, 600, "SEEN_a LEAK_abcdefghijkl") + "Q\n",
    ),
    "outside the box of a form": (
        BODY + "/X1 Do\n",
        FORM,
        "",
        {6: _form(_t(72, 600, "SEEN_in") + _t(72, 300, "LEAK_out"), "60 590 300 620")},
    ),
    "a form that shows at one of two places": (
        BODY
        + "/X1 Do % LEAK counts what the second place cuts off\nq 1 0 0 1 0 -400 cm 0 0 9 9 re W n /X1 Do Q\n",
        FORM,
        "",
        {6: _form("0 g\n" + _t(72, 600, "SEEN_form"))},
    ),
    # Outside the crop box.
    "cropped": (
        _t(120, 600, "SEEN_in")
        + _t(10, 750, "LEAK_above")
        + _t(510, 600, "LEAK_right")
        + _t(120, 50, "LEAK_below"),
        "",
        CROP,
    ),
    "cropped and turned": (_t(120, 600, "SEEN_in") + _t(10, 750, "LEAK_above"), "", CROP + "/Rotate 90"),
    "a line across the edge": (_t(120, 600, "SEEN_in") + _t(30, 550, "LEAK_left SEEN_edge"), "", CROP),
    # As small as dots.
    "a tenth of a point": (BODY + _t(72, 600, "LEAK_tiny", 0.1),),
    "half a point": (BODY + _t(72, 600, "LEAK_tiny", 0.5),),
    "no size": (BODY + _t(72, 600, "LEAK_none", 0),),
    "small by its matrix": (BODY + "BT /F1 12 Tf 0.02 0 0 0.02 72 600 Tm (LEAK_tiny) Tj ET\n",),
    "small by the page": (BODY + "0.03 0 0 0.03 0 0 cm\n" + _t(2400, 20000, "LEAK_tiny"),),
    "flat": (BODY + "BT /F1 12 Tf 1 0 0 0 72 600 Tm (LEAK_flat) Tj ET\n",),
    "without a width": (BODY + "BT /F1 12 Tf 0 Tz 72 600 Td (LEAK_flat) Tj ET\n",),
    "small print": (BODY + _t(72, 600, "SEEN_three points", 3),),
    "a size of one that is scaled up": (BODY + "BT /F1 1 Tf 12 0 0 12 72 600 Tm (SEEN_one) Tj ET\n",),
    "a large unit": (
        _t(10, 60, "SEEN_big", 0.4) + _t(10, 40, "LEAK_dots", 0.01),
        "",
        "/UserUnit 10",
        None,
        "",
        "0 0 61 79",
    ),
    # A page painted in two halves. The border cuts the third letter after the line.
    "two halves": (BODY + _halves(121, _t(72, 600, "SEEN_halves")),),
    "two halves with most in the first": (BODY + _halves(133, _t(72, 600, "SEEN_halves")),),
    "two halves with most in the second": (BODY + _halves(92, _t(72, 600, "SEEN_halves")),),
    "two halves of a dark page": (
        BODY + _halves(121, "0.1 g 0 580 612 40 re f 1 g\n" + _t(72, 600, "SEEN_halves")),
    ),
    "two halves in white": (BODY + "1 g\n" + _halves(121, _t(72, 600, "LEAK_halves")),),
    "two halves under a bar": (BODY + _halves(121, _t(72, 600, "LEAK_halves")) + "60 590 300 24 re f\n",),
    "two halves under a bar for the second word": (
        BODY + _halves(150, _t(72, 600, "SEEN_a LEAK_b")) + "115 590 300 24 re f\n",
    ),
    "two halves under a bar for the end of a word": (
        BODY + _halves(121, _t(72, 600, "SEEN_abcdef.LEAK")) + "151 590 80 24 re f\n",
    ),
    "a bar before the second half": (
        BODY
        + "q 0 0 121 792 re W n\n"
        + _t(72, 600, "LEAK_halves")
        + "Q 60 590 300 24 re f q 121 0 491 792 re W n\n"
        + _t(72, 600, "LEAK_halves")
        + "Q\n",
    ),
    "the same half twice": (
        BODY + ("q 60 590 55 30 re W n\n" + _t(72, 600, "SEEN_a LEAK_cut off") + "Q\n") * 2,
    ),
    # The second font shows other letters for the same bytes. The border lies
    # in the middle of the first word, so neither copy shows most of it.
    "two halves in two fonts of one name": (
        BODY
        + _halves(98, _t(72, 600, "abc_LEAK"), _t(72, 600, "abc_LEAK").replace("/F1", "/F2"))
        + _halves(121, _t(72, 580, "SEEN_halves"), _t(72, 580, "SEEN_halves").replace("/F1", "/F3")),
        "",
        "",
        {
            6: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding<</Type/Encoding"
            "/BaseEncoding/WinAnsiEncoding/Differences[65/E 75/N 76/S]>>>>",
            7: FONT,
        },
        "",
        "0 0 612 792",
        "/F2 6 0 R/F3 7 0 R",
    ),
    "three strings through three clips": (
        BODY
        + "% SEEN_three\nq 0 0 100 792 re W n\n"
        + _part(72, 600, "SEEN_three", 0, 7)
        + "Q\n"
        + "q 100 0 22 792 re W n\n"
        + _part(72, 600, "SEEN_three", 3, 10)
        + "Q\n"
        + "q 122 0 490 792 re W n\n"
        + _part(72, 600, "SEEN_three", 5, 10)
        + "Q\n",
        "",
        "",
        WIDE_FONT,
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "two halves, one as a picture in the form of the letters": (
        BODY
        + "q 0 0 92 792 re W n BT 7 Tr /F1 12 Tf 72 600 Td (SEEN_halves) Tj ET 0 0.3 0 rg 60 590 300 30 re f Q\n"
        + "q 92 0 520 792 re W n\n"
        + _t(72, 600, "SEEN_halves")
        + "Q\n",
    ),
    "picture data that begins like its end": (
        "1 g q 0 g\nq 100 0 0 100 300 300 cm\nBI /W 2 /H 2 /BPC 8 /CS /G /F /A85 ID\n"
        "EI)\nQ\nQ~>\nEI Q\n" + _t(72, 600, "SEEN_after") + "Q\n",
        FORM,
        "",
        {6: _picture(200)},
    ),
    "a scan on a white sheet over its text": (
        BODY + SHEET + "q 612 0 0 792 0 -0.4 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(200)},
    ),
    "a scan in strips on a white sheet over its text": (
        BODY + SHEET + "".join(f"q 612 0 0 99 0 {693 - 99 * i} cm /X1 Do Q\n" for i in range(8)),
        FORM,
        "",
        {6: _picture(200)},
    ),
    "a black bar under the white sheet of a scan": (
        BODY
        + _t(72, 600, "LEAK_barred")
        + "0 g 70 595 200 20 re f\n"
        + SHEET
        + "q 612 0 0 792 0 0 cm /X1 Do Q\n",
        FORM,
        "",
        {6: _picture(200)},
    ),
    "pictures on a white sheet over an old page": (
        _t(72, 600, "LEAK_old")
        + _t(72, 200, "LEAK_older")
        + SHEET
        + "q 612 0 0 300 0 450 cm /X1 Do Q q 612 0 0 200 0 100 cm /X1 Do Q\n"
        + _t(72, 400, "SEEN_new"),
        FORM,
        "",
        {6: _picture(200)},
    ),
    "a picture that shines through on a white sheet over an old page": (
        _t(72, 600, "LEAK_old") + SHEET + "q 612 0 0 792 0 0 cm /X1 Do Q\n" + _t(72, 400, "SEEN_new"),
        FORM,
        "",
        {
            6: _picture(200).replace(b"/DeviceGray", b"/DeviceGray/SMask 7 0 R", 1),
            7: _picture(100),
        },
    ),
    "an address across the edge": (
        BODY
        + "q 72 590 300 30 re W n\n"
        + _t(
            72, 600, "SEEN_at.example.org/a/long/way/to/the/page/of/a/list/that/goes/on/and/on/up/to/the/LEAK"
        )
        + "Q\n",
    ),
    "many small pieces": (
        BODY + _pieces(72, 600, "SEEN_pieces") + _pieces(72, 560, "LEAK_pieces") + "60 550 300 24 re f\n",
        "",
        "",
        WIDE_FONT,
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "many small pieces that show": (
        BODY + _pieces(72, 600, "SEEN_pieces"),
        "",
        "",
        WIDE_FONT,
        "",
        "0 0 612 792",
        "/F2 6 0 R",
    ),
    "other words in the second half": (
        BODY + _halves(121, _t(72, 600, "SEEN_a LEAK_a"), _t(72, 600, "LEAK_b SEEN_b")),
    ),
    "painted over, and one word of it once more": (
        BODY
        + _t(72, 600, "LEAK SEEN_new LEAK")
        + "1 g 60 590 400 30 re f 0 g q 103 590 58 30 re W n "
        + _t(72, 600, "LEAK SEEN_new LEAK")
        + "Q\n",
    ),
    # Not painted at all, and no picture that shows it.
    "not painted": (BODY + "BT 3 Tr /F1 12 Tf 72 600 Td (LEAK_unpainted) Tj ET\n",),
    # Letters drawn as lines, with their text behind them.
    "drawn letters": _behind(_drawn(72, 600, "SEEN_DRAWN LINES"), "SEEN_DRAWN LINES"),
    "drawn letters in single strings": (
        "% SEEN_DRAWN\n"
        + BODY
        + _drawn(72, 600, "SEEN_DRAWN LINES")
        + "3 Tr "
        + "".join(_t(72 + 7.2 * n, 600, letter) for n, letter in enumerate("SEEN_DRAWN LINES")),
    ),
    # Each string alone tells little, and the text is wider than what is drawn.
    "drawn letters in single strings that are wider": (
        "% SEEN_DRAWN SEEN_NOTES\n"
        + BODY
        + "q 0.8 0 0 1 14.4 0 cm "
        + _drawn(72, 600, "SEEN_DRAWN LINES AND SEEN_NOTES")
        + "Q 3 Tr "
        + "".join(
            f"BT /F2 12 Tf {72 + 7.2 * n:.1f} 600 Td {_hex(letter)} Tj ET\n"
            for n, letter in enumerate("SEEN_DRAWN LINES AND SEEN_NOTES")
        ),
        *("", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R"),
    ),
    "drawn letters of a word in three strings": (
        "% SEEN_DRAWN SEEN_NOTES\n"
        + BODY
        + _drawn(72, 600, "SEEN_DRAWN LINES AND SEEN_NOTES")
        + "3 Tr BT /F2 12 Tf 72 600 Td "
        + "".join(f"{_hex(part)} Tj\n" for part in ("SEEN_DRA", "W", "N LINES AND SEEN_NOTES"))
        + "ET\n",
        *("", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R"),
    ),
    "drawn letters in white on black": _behind(
        "60 590 300 30 re f 1 G " + _drawn(72, 600, "SEEN_DRAWN LINES"), "SEEN_DRAWN LINES"
    ),
    # A curve has as many corners as a sentence has letters, but it is no letter.
    "a curve": _behind(
        "0.6 w 60 604 m " + " ".join(f"{60 + n} {604 + n % 7} l" for n in range(300)) + " S\n"
    ),
    "a curve in pieces": _behind(
        "0.6 w " + "".join(f"{60 + n} {604 + n % 7} m {61 + n} {604 + (n + 1) % 7} l S\n" for n in range(300))
    ),
    "a row of dashes": _behind("".join(f"{70 + 7.2 * n:.1f} 603 5 1 re f\n" for n in range(20))),
    "drawn letters in the colour of the page": _behind("1 G " + _drawn(72, 600, "LEAK_IN_A_LAYER")),
    "drawn letters under a sheet": _behind(_drawn(72, 600, "LEAK_IN_A_LAYER") + "1 g 60 590 300 30 re f\n"),
    "drawn letters under a picture of one point": _behind(
        _drawn(72, 600, "LEAK_IN_A_LAYER")
        + "q 300 0 0 30 60 590 cm BI /W 1 /H 1 /CS /G /BPC 8 /F /AHx ID 80> EI Q\n"
    ),
    "drawn letters without paint": _behind(_drawn(72, 600, "LEAK_IN_A_LAYER", "n")),
    "drawn letters that are cut off": _behind(
        "q 60 640 300 30 re W n " + _drawn(72, 600, "LEAK_IN_A_LAYER") + "Q\n"
    ),
    # A row of small shapes has one for each letter, but the same letter has not the same shape each time.
    "a row of squares": _behind(_row(15, "{x:.1f} 600 5 5 re f")),
    "a row of squares under a text": _behind("0.9 g " + _row(15, "{x:.1f} 600 5 8 re f") + "0 g ", LONG),
    "a row of squares for a long text": _behind(_row(60, "{x:.1f} 600 5 5 re f"), LONG),
    "the cells of a form": _behind("0.5 w " + _row(60, "{x:.1f} 599 7.2 10 re S"), LONG),
    "the bars of a chart": _behind(_row(60, "{x:.1f} 599 5 {high} re f"), LONG),
    "the bars of a barcode": _behind(_row(60, "{x:.1f} 598 {wide} 12 re f", 3.6), LONG),
    "a hatch": _behind("0.5 w " + _row(90, "{x:.1f} 598 m {end:.1f} 610 l S", 4.8), LONG),
    "a row of triangles": _behind(_row(60, "{x:.1f} 600 m {end:.1f} 608 l {end:.1f} 600 l f"), LONG),
    # Nor are the letters of another sentence its own ones.
    "another text that is drawn": _behind(_drawn(72, 600, "ROOTS AND STONES ON THE WET ROAD"), "LEAK " * 6),
    "drawn letters of a text that is wider": _behind(
        "q 0.8 0 0 1 14.4 0 cm " + _drawn(72, 600, "SEEN_DRAWN LINES AND SEEN_NOTES") + "Q ",
        "SEEN_DRAWN LINES AND SEEN_NOTES",
    ),
    "drawn letters of a text that is narrower": _behind(
        "q 1.2 0 0 1 -14.4 0 cm " + _drawn(72, 600, "SEEN_DRAWN LINES AND SEEN_NOTES") + "Q ",
        "SEEN_DRAWN LINES AND SEEN_NOTES",
    ),
    "drawn letters of a text that begins before them": _behind(
        _drawn(90, 600, "SEEN_DRAWN LINES AND SEEN_NOTES"), "SEEN_DRAWN LINES AND SEEN_NOTES"
    ),
    "drawn letters of a text whose second word comes first": (
        "% SEEN_DRAWN SEEN_NOTES\n"
        + BODY
        + _drawn(72, 600, "SEEN_DRAWN SEEN_NOTES")
        + f"q 3 Tr BT /F2 12 Tf 151.2 600 Td [{_hex('SEEN_NOTES')} 12600 {_hex('SEEN_DRAWN ')}] TJ ET Q\n",
        *("", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R"),
    ),
    "a word more after drawn letters": _behind(
        _drawn(72, 600, "SEEN_DRAWN LINES AND SEEN_NOTES"), "SEEN_DRAWN LINES AND SEEN_NOTES LEAK"
    ),
    "a word more between drawn letters": _behind(
        _drawn(72, 600, "SEEN_DRAWN LINES AND      SEEN_NOTES"), "SEEN_DRAWN LINES AND LEAK SEEN_NOTES"
    ),
    "a word more over squares between drawn letters": _behind(
        _drawn(72, 600, "SEEN_DRAWN LINES AND      SEEN_NOTES") + _row(4, "{x:.1f} 600 5 8 re f", 7.2, 223.2),
        "SEEN_DRAWN LINES AND LEAK SEEN_NOTES",
    ),
    "a text that goes on after its drawn letters": _behind(
        _drawn(72, 600, "SEEN_TOTAL LINES"), "SEEN_TOTAL LINES " + "LEAK " * 3
    ),
    # Some words of a long line lie at the figures of a chart.
    "a text with two words at drawn letters": _behind(_drawn(72, 600, "LINE NOTE"), "LEAK " * 9),
    # The line under a link is no letter, and a space without width has none.
    "a space without width over a line": (
        BODY + "% LEAK\n72 598 3 5 re f q 3 Tr\n" + _wide(72, 600, "\u200b") + "Q\n",
        *("", "", WIDE_FONT | {9: WIDE_FONT[9].replace(b"<0020> <007E> <0020>", b"<0020> <200B> <0020>")}),
        *("", "0 0 612 792", "/F2 6 0 R"),
    ),
    # Where nothing is drawn nobody sees anything.
    "not painted on an empty page": (
        "1 g 0 0 612 792 re f BT 3 Tr /F1 12 Tf 72 600 Td (LEAK_layer) Tj ET\n",
    ),
    "drawn letters alone on a page": (
        "% SEEN_DRAWN\n" + _drawn(72, 600, "SEEN_DRAWN LINES") + "3 Tr " + _wide(72, 600, "SEEN_DRAWN LINES"),
        *("", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R"),
    ),
    "other lines alone on a page": ("0.6 w 60 604 m 400 640 l S 3 Tr " + _t(72, 600, "LEAK_layer"),),
    # The text layer of a scan, where the scan is what a reader sees.
    "a text layer over a scan": _over_scan("3 Tr " + _t(72, 600, "SEEN_layer of a scan")),
    "a text layer before its scan": (
        "q 3 Tr\n" + _t(72, 600, "SEEN_layer of a scan") + "Q\n" + SCAN,
        FORM,
        "",
        {6: _scan()},
    ),
    "a text layer over an inline scan": (
        "q 612 0 0 792 0 0 cm BI /W 300 /H 400 /BPC 1 /CS /G /F /AHx ID "
        + "5a" * 38 * 400
        + "> EI Q 3 Tr "
        + _t(72, 600, "SEEN_layer of a scan"),
    ),
    "a text layer under a bar": _over_scan(
        "q 3 Tr\n" + _t(72, 600, "LEAK_name") + _t(72, 560, "SEEN_rest") + "Q 70 594 200 20 re f\n"
    ),
    "a text layer over a bar": _over_scan(
        "70 594 200 20 re f 3 Tr\n" + _t(72, 600, "LEAK_name") + _t(72, 560, "SEEN_rest")
    ),
    "a word of a text layer under a bar": _over_scan(
        "134 594 70 20 re f 3 Tr\n" + _wide(72, 600, "SEEN_the LEAK_name SEEN_rest")
    ),
    "a part of a word of a text layer under a bar": _over_scan(
        "160 594 40 20 re f 3 Tr\n" + _wide(72, 600, "SEEN_the LEAK_name SEEN_rest")
    ),
    "a text layer under a bar of one pixel": _over_scan(
        "q 200 0 0 20 70 594 cm /X2 Do Q 3 Tr\n" + _t(72, 600, "LEAK_name") + _t(72, 560, "SEEN_rest")
    ),
    "a text layer under a white sheet": _over_scan(SHEET + BODY + "3 Tr " + _t(72, 600, "LEAK_layer")),
    "a text layer under a note": _over_scan(
        "3 Tr " + _t(72, 600, "LEAK_name") + _t(72, 560, "SEEN_rest"),
        "/Annots[<</Type/Annot/Subtype/Square/F 4/Rect[70 594 270 614]/IC[0 0 0]>>]",
    ),
    # A scan that begins at two thirds of the height of the letters does not show them.
    "a text layer beside a scan": (
        BODY + "q 612 0 0 180 0 606 cm /X1 Do Q 3 Tr " + _t(72, 600, "LEAK_layer"),
        FORM,
        "",
        {6: _scan()},
    ),
    "a text layer at the edge of a scan": (
        BODY + "q 612 0 0 184 0 602 cm /X1 Do Q 3 Tr " + _t(72, 600, "SEEN_layer"),
        FORM,
        "",
        {6: _scan()},
    ),
    # No letter of twelve points shows in a pixel of a hundred, nor on a box, a shading or a pattern.
    "a text layer over a few pixels": (
        BODY + SCAN + "3 Tr " + _t(72, 600, "LEAK_layer"),
        FORM,
        "",
        {6: _picture(230)},
    ),
    "a text layer over an inline pixel": (
        BODY + "q 612 0 0 792 0 0 cm BI /W 1 /H 1 /BPC 8 /CS /G ID a EI Q 3 Tr " + _t(72, 600, "LEAK_layer"),
    ),
    "a text layer over a box": (BODY + "0.5 g 60 590 400 40 re f 3 Tr " + _t(72, 600, "LEAK_layer"),),
    "a text layer over a shading": (
        BODY + "q 60 590 400 40 re W n /S1 sh Q 3 Tr " + _t(72, 600, "LEAK_layer"),
        (
            "/Shading<</S1<</ShadingType 2/ColorSpace/DeviceGray/Coords[60 0 460 0]/Extend[true true]"
            "/Function<</FunctionType 2/Domain[0 1]/C0[0]/C1[1]/N 1>>>>>>"
        ),
    ),
    "a text layer over a pattern": (
        BODY + "/Pattern cs /P1 scn 60 590 400 40 re f 3 Tr " + _t(72, 600, "LEAK_layer"),
        "/Pattern<</P1 6 0 R>>",
        "",
        {
            6: _stream(
                b"0.5 g 0 0 4 8 re f",
                b"/Type/Pattern/PatternType 1/PaintType 1/TilingType 1/BBox[0 0 8 8]/XStep 8/YStep 8/Resources<<>>",
            )
        },
    ),
}


def test_a_rule_of_a_text_layer_may_lie_at_the_edge_of_its_scan(tmp_path):
    # The scan ends right above the rule, below most points that stand for a sign.
    content = BODY + "q 612 0 0 180 0 423 cm /X1 Do Q 3 Tr " + _t(72, 600, "____")
    path = _page(tmp_path / "page.pdf", content, FORM, "", {6: _scan()})
    assert "____" in doctwill.load(path).content


def test_a_dash_of_a_text_layer_may_be_as_small_as_its_ink(tmp_path):
    # Some programs that read scans give each sign the size of its ink.
    dash = "BT /F1 1.4 Tf 1 0 0 1 142 604 Tm (-) Tj ET\n"
    content, *others = _over_scan("3 Tr\n" + _t(72, 600, "SEEN_rest") + dash + _t(150, 600, "380 014"))
    path = _page(tmp_path / "page.pdf", content, *others)
    assert "SEEN_rest - 380 014" in doctwill.load(path).content


@pytest.mark.parametrize("name", UNSEEN)
def test_only_text_that_the_page_shows_is_read(tmp_path, name):
    content, *others = UNSEEN[name]
    path = _page(tmp_path / "page.pdf", content, *others)
    words = [word.decode() for word in re.findall(rb"SEEN_\w+|LEAK", path.read_bytes())]
    _assert_no_leak(path, [word for word in words if word != "LEAK"])
    counted = doctwill.load(path).metadata.get("hidden_content", {})
    assert ("text" in counted) == ("LEAK" in words), counted


@pytest.mark.parametrize("array", ["[x <42(43>]", "[x % (\n3]", "[x (]) 3]", "[x << /A (]) >> 3]"])
def test_a_bracket_that_opens_no_string_leaves_an_array_its_end(tmp_path, array):
    # It stands among digits or in a comment. What follows the array is shown.
    content = f"{BODY}{array} 0 d\n" + _t(72, 600, "SEEN_rest")
    assert "SEEN_rest" in doctwill.load(_page(tmp_path / "page.pdf", content)).content


@pytest.mark.parametrize("wide", [150, 200, 250])
def test_drawn_letters_are_narrower_than_their_font(tmp_path, wide):
    # Each letter is a string of its own, and the next one begins before its end.
    text = "SEEN DRAWN LINES AND SEEN NOTES"
    strings = (f"BT /F2 12 Tf {72 + 7.2 * n:.1f} 600 Td {_hex(c)} Tj ET\n" for n, c in enumerate(text))
    content = f"{BODY}{_drawn(72, 600, text)}3 Tr {wide} Tz " + "".join(strings)
    path = _page(tmp_path / "page.pdf", content, "", "", WIDE_FONT, "", "0 0 612 792", "/F2 6 0 R")
    assert text in doctwill.load(path).content


def test_a_drawn_word_can_begin_with_the_capital_of_one_of_its_letters(tmp_path):
    # The I and the i are two shapes. The s comes again with its own.
    path = _page(tmp_path / "page.pdf", *_behind(_drawn(72, 600, "Insides"), "Insides"))
    assert "Insides" in doctwill.load(path).content.split()


def test_a_word_in_capitals_goes_with_its_drawn_line(tmp_path):
    # Their small letters stand in the line with other shapes.
    line = "side inside needs seeds end DINS"
    path = _page(tmp_path / "page.pdf", *_behind(_drawn(72, 600, line), line))
    assert line in doctwill.load(path).content


def test_a_label_painted_twice_keeps_its_words(tmp_path):
    # The second clip takes a corner off the first letter, which still shows.
    label = "BT /F1 12 Tf 72 600 Td (O) Tj (ther) Tj ( fam) Tj (ilies) Tj ET\n"
    corner = "q 60 590 m 400 590 l 400 620 l 78 620 l 78 605 l 60 605 l h W n "
    path = _page(tmp_path / "label.pdf", label + corner + label + "Q\n")
    assert set(doctwill.load(path).content.split()) == {"Other", "families"}


@pytest.mark.parametrize("kind", ["/Widget/FT/Tx/T(a)/V(SEEN_word)", "/Widget/FT/Btn/Ff 65536/T(a)"])
@pytest.mark.parametrize("clip, text", [("", "SEEN_word"), ("0 0 100 20 re W n ", "SEEN_word more")])
def test_a_field_takes_no_text_from_the_page(tmp_path, kind, clip, text):
    # A form that was made flat may keep its fields. Here a clip cuts the last letter on the page.
    note = f"/Annots[<</Type/Annot/Subtype{kind}/F 4/Rect[60 590 360 610]/AP<</N 6 0 R>>>>]"
    look = _form(clip + _t(12, 10, text), "0 0 300 20")
    content = BODY + "q 60 590 70 20 re W n " + _t(72, 600, "SEEN_word") + "Q\n"
    path = _page(tmp_path / "field.pdf", content, "", note, {6: look})
    assert "SEEN_word" in doctwill.load(path).content


RECT = "/Rect[72 600 300 620]"
FIELD = "/Subtype/Widget/FT/Tx/T(a)/V(%s)" + RECT
FREE = "/Subtype/FreeText/Contents(%s)" + RECT
STAMP = "/Subtype/Stamp" + RECT
BLUE = "0 0 0.5 rg 0 0 228 20 re f "
BLACK = "0 g 0 0 228 20 re f"
UNDER = _t(74, 605, "LEAK") + _t(320, 605, "SEEN_beside")
LABEL = _t(74, 605, "SEEN_label")


def _look(text, y=5, size=10):
    return _t(2, y, text, size)


# What the page draws, and its annotations: the entries of each, and its appearance if it has one.
NOTES = {
    "a white value": ("", (FIELD % "LEAK", "1 g " + _look("LEAK"))),
    "a white value on blue": ("", (FIELD % "SEEN_value", BLUE + "1 g " + _look("SEEN_value"))),
    "a blue value on blue": ("", (FIELD % "LEAK", BLUE + _look("LEAK"))),
    "a value in dots": ("", (FIELD % "LEAK", _look("LEAK", size=0.3))),
    "two lines in a field for one": (
        "",
        (FIELD % "SEEN_one\\nLEAK", "q 1 1 226 18 re W n " + _look("SEEN_one") + _look("LEAK", -9) + "Q "),
    ),
    "a value under a box": ("", (FIELD % "LEAK", _look("LEAK")), ("/Subtype/Square" + RECT, BLACK)),
    "a field outside the crop box": (CROP, (FIELD % "LEAK", _look("LEAK"))),
    "a white choice": (
        "",
        ("/Subtype/Widget/FT/Ch/T(a)/V(a)/Opt[[(a)(LEAK)][(b)(LEAK)]]" + RECT, "1 g " + _look("LEAK")),
    ),
    "a list with one line cut off": (
        "",
        (
            "/Subtype/Widget/FT/Ch/T(a)/V(a)/Opt[[(a)(SEEN_one)][(b)(b)][(c)(c)]]" + RECT,
            _look("SEEN_one") + _look("other", -9),
        ),
    ),
    "a white button": (
        "",
        ("/Subtype/Widget/FT/Btn/Ff 65536/T(a)/MK<</CA(LEAK)>>" + RECT, "1 g " + _look("LEAK")),
    ),
    "values without an appearance": (
        "",
        (FIELD % "LEAK" + "/DA(/F1 10 Tf 1 g)",),
        (FIELD.replace("600 300 620", "560 300 580") % "SEEN_a" + "/DA(/F1 10 Tf 1 g)/MK<</BG[0 0 0.5]>>",),
        (FIELD.replace("600 300 620", "520 300 540") % "SEEN_b" + "/DA(/F1 0 Tf 0 g)",),
        (FIELD.replace("600 300 620", "480 300 500") % "LEAK" + "/DA(/F1 0.2 Tf 0 g)",),
    ),
    "a white value that the appearance lacks": ("", (FIELD % "LEAK" + "/DA(/F1 10 Tf 1 g)", "")),
    "a value that the appearance lacks": (
        "",
        (FIELD % "LEAK" + "/DA(/F1 10 Tf 0 g)", "0.9 g 0 0 228 20 re f"),
    ),
    "a choice that the appearance lacks": (
        "",
        (
            "/Subtype/Widget/FT/Ch/Ff 131072/T(a)/V(a)/Opt[[(a)(LEAK)]]/DA(/F1 10 Tf 0 g)" + RECT,
            "/Tx BMC EMC",
        ),
    ),
    "a note with another text than its appearance": (
        "",
        (FREE % "LEAK for those who only read the entries", _look("SEEN_approved")),
    ),
    "a note whose appearance is a drawing": ("", (FREE % "LEAK", "1 0 0 RG 2 2 m 200 18 l S")),
    "a note in white and a note in red": (
        "",
        (FREE % "LEAK", "1 g " + _look("LEAK")),
        (FREE.replace("600 300 620", "560 300 580") % "SEEN_red", "1 0 0 rg " + _look("SEEN_red")),
    ),
    "a note cut off": ("", (FREE % "SEEN_one LEAK", _look("SEEN_one") + _t(300, 5, "LEAK"))),
    "a white stamp and a red one": (
        "",
        (STAMP, "1 g " + _look("LEAK")),
        (STAMP.replace("600 300 620", "560 300 580"), "1 0 0 rg " + _look("SEEN_red")),
    ),
    "a word under a box": (UNDER, ("/Subtype/Square" + RECT, BLACK)),
    "a word under a box without an appearance": (UNDER, ("/Subtype/Square/IC[0 0 0]" + RECT,)),
    "a word under a circle": (UNDER, ("/Subtype/Circle/IC[0 0 0]/Rect[40 560 200 650]",)),
    "a word under a polygon": (
        UNDER,
        ("/Subtype/Polygon/IC[0 0 0]/Vertices[60 590 60 620 200 625 200 590]" + RECT,),
    ),
    "a word under a pen": (UNDER, ("/Subtype/Ink" + RECT, "16 w 0 10 m 228 10 l S")),
    "a label under a value": (
        UNDER,
        (FIELD % "SEEN_value", "1 g 0 0 228 20 re f 0 g " + _look("SEEN_value")),
    ),
    # These hide nothing.
    "a mark drawn as a dot": (
        LABEL,
        ("/Subtype/Widget/FT/Btn/T(a)/V/Yes/Rect[320 640 340 660]", "0 g 0 0 228 20 re f"),
    ),
    "a value drawn as lines": (
        "",
        (FIELD % "SEEN_lines" + "/DA(/F1 10 Tf 0 g)", "0 g 20 4 m 26 4 l 23 14 l h f 112 4 4 12 re f"),
    ),
    "a note in two lines": (
        "",
        (
            FREE % "SEEN_first line and\nthe SEEN_other one",
            _look("SEEN_first line and", 11, 8) + _look("the SEEN_other one", 2, 8),
        ),
    ),
    "a value of blanks": (LABEL, (FIELD % "  ", "/Tx BMC EMC")),
    "a note of blanks": (LABEL, (FREE % "  ", "")),
    "a frame": (LABEL, ("/Subtype/Square/C[1 0 0]" + RECT,)),
    "a glass": (LABEL, ("/Subtype/Square/IC[0 0 0]/CA 0.3" + RECT,)),
    "a mark": (LABEL, ("/Subtype/Highlight" + RECT, "1 1 0 rg 0 0 228 20 re f")),
    "an empty field": (LABEL, ("/Subtype/Widget/FT/Tx/T(a)" + RECT, "/Tx BMC EMC")),
}


@pytest.mark.parametrize("name", NOTES)
def test_what_lies_over_the_page_counts_as_drawn(tmp_path, name):
    content, *notes = NOTES[name]
    page, content = (content, "") if content == CROP else ("", content)
    page = page.replace("[100 100", "[320 100")
    refs, more = [], {}
    for number, (entries, *look) in zip(range(20, 40, 2), notes):
        refs.append(f"{number} 0 R")
        if look:
            entries += f"/AP<</N {number + 1} 0 R>>"
            more[number + 1] = _form(look[0], "0 0 228 20")
        more[number] = f"<</Type/Annot/F 4{entries}>>"
    page += f"/Annots[{' '.join(refs)}]"
    path = _page(tmp_path / "notes.pdf", _t(330, 690, "SEEN_first") + content, page=page, more=more)
    words = [word.decode() for word in re.findall(rb"SEEN_[a-z]+|LEAK", path.read_bytes())]
    _assert_no_leak(path, [word for word in words if word != "LEAK"])
    counted = doctwill.load(path).metadata.get("hidden_content", {})
    assert ("text" in counted) == ("LEAK" in words), counted


@pytest.mark.parametrize("anew, seen", [("true", True), ("false", False)])
def test_a_form_can_ask_for_new_appearances(tmp_path, anew, seen):
    # A viewer then shows the value, whatever the old appearance shows.
    field = "<</Type/Annot/F 4" + FIELD % "the value" + "/DA(/F1 10 Tf 0 g)/AP<</N 21 0 R>>>>"
    form = f"/AcroForm<</NeedAppearances {anew}/Fields[20 0 R]>>"
    more = {20: field, 21: _form("/Tx BMC EMC", "0 0 228 20")}
    path = _page(tmp_path / "anew.pdf", BODY, "", "/Annots[20 0 R]", more, form)
    loaded = doctwill.load(path)
    assert ("the value" in loaded.content) == seen
    assert ("text" in loaded.metadata.get("hidden_content", {})) != seen


PAGE = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R/Resources<</Font<</F1 5 0 R>>>>>>"
WHITE = "1 g " + _t(72, 600, "LEAK_white") + "0 g " + _t(72, 580, "SEEN_last")
# Only the attachments are encrypted, and the password is not known.
ATTACHMENTS_ONLY = (
    "/Encrypt<</Filter/Standard/V 4/R 4/Length 128/P -4/O<"
    + "5a" * 32
    + ">/U<"
    + "a5" * 32
    + ">/StmF/Identity"
    "/StrF/Identity/EFF/StdCF/CF<</StdCF<</CFM/AESV2/Length 16/AuthEvent/EFOpen>>>>>>/ID[<00><00>]"
)


@pytest.mark.parametrize(
    "tree, trailer",
    [
        ("/Count 3/Kids[3 0 R 3 0 R 6 0 R]", ""),  # a page that stands there twice
        ("/Count 9/Kids[3 0 R 6 0 R]", ""),  # more pages than there are
        ("/Count 2/Kids[3 0 R 6 0 R]", ATTACHMENTS_ONLY),
    ],
)
def test_pages_of_unusual_files_hide_their_text_too(tmp_path, tree, trailer):
    objects = {
        1: "<</Type/Catalog/Pages 2 0 R>>",
        2: f"<</Type/Pages{tree}>>",
        3: PAGE % 4,
        4: _stream(BODY.encode()),
        5: FONT,
        6: PAGE % 7,
        7: _stream(WHITE.encode()),
    }
    path = tmp_path / "unusual.pdf"
    _write_pdf(path, {n: o.encode() if isinstance(o, str) else o for n, o in objects.items()})
    path.write_bytes(path.read_bytes().replace(b"trailer\n<<", b"trailer\n<<" + trailer.encode()))
    _assert_no_leak(path, ["SEEN_first", "SEEN_last"])


HIDDEN = "BT 3 Tr /F1 12 Tf 72 600 Td (LEAK_in_a_layer) Tj ET\n"
SHEET = "1 g 0 0 612 792 re f 0 g\n"


OCR = " OCR may be required."


@pytest.mark.parametrize(
    "pages, warnings",
    [
        # A person who gets nothing from a page learns that something was there.
        (
            [BODY, HIDDEN],
            ["No visible text on page 2: the text layer there does not show and was left out."],
        ),
        (
            [SCAN, SCAN + HIDDEN + SHEET, BODY, SCAN + HIDDEN + SHEET],
            [
                "No visible text on pages 2, 4: the text layer there does not show and was left out." + OCR,
                "No text layer on page 1: only pictures." + OCR,
            ],
        ),
        ([BODY + HIDDEN, BODY], []),
    ],
)
def test_a_page_whose_whole_text_is_left_out_says_so(tmp_path, pages, warnings):
    kids = " ".join(f"{10 + 2 * n} 0 R" for n in range(len(pages)))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: f"<</Type/Pages/Count {len(pages)}/Kids[{kids}]>>".encode(),
        5: FONT,
        6: _scan(),
    }
    for n, content in enumerate(pages):
        page = (PAGE % (11 + 2 * n)).replace("/Resources<<", "/Resources<</XObject<</X1 6 0 R>>")
        objects |= {10 + 2 * n: page.encode(), 11 + 2 * n: _stream(content.encode())}
    path = tmp_path / "layers.pdf"
    _write_pdf(path, objects)
    loaded, (packet,) = doctwill.load(path), doctwill.ingest(path)
    assert loaded.warnings == warnings
    assert [said for said in packet.warnings if "text layer" in said] == warnings
    assert loaded.metadata["hidden_content"]["text"] == packet.hidden_content["text"] > 0
    assert "LEAK" not in loaded.content + str(packet.chunks)


def test_a_large_drawing_is_followed_to_its_end(tmp_path):
    """Triangles over half of the words, as many as in a printed magazine, and one over the rest."""
    words = "".join(_t(10 + i % 58 * 10, 10 + i // 58 * 5, "LEAK", 4) for i in range(8700))
    half = "0.5 g " + "3 3 m 600 3 l 600 780 l h f\n" * 100 + "3 3 m 3 780 l 600 780 l h f\n"
    path = _page(tmp_path / "large.pdf", words + half + "0 g " + _t(72, 400, "SEEN_after", 12))
    _assert_no_leak(path, ["SEEN_after"])
    assert not doctwill.load(path).metadata.get("incomplete")


def test_a_drawing_with_a_state_and_a_colour_for_each_line_is_quick(tmp_path):
    """A plan of a building took 19 seconds, because each name was looked up in a copy of all of them."""

    def spent(count):
        lines = "".join(f"q /G{i} gs /C{i} cs 0 scn 9 9 m 9 {9 + i % 700} l S Q\n" for i in range(count))
        path = _page(
            tmp_path / f"{count}.pdf",
            _t(72, 600, "SEEN_before")
            + lines
            + _t(72, 580, "SEEN_after")
            + "1 g "
            + _t(72, 560, "LEAK_white"),
            "/ExtGState 6 0 R/ColorSpace 7 0 R",
            more={
                6: f"<<{''.join(f'/G{i}<</CA 1>>' for i in range(count))}>>",
                7: f"<<{''.join(f'/C{i}/DeviceGray' for i in range(count))}>>",
            },
        )
        seconds = []
        for _ in range(3):
            start = time.process_time()
            text = doctwill.load(path).content
            seconds.append(time.process_time() - start)
            assert "SEEN_before" in text and "SEEN_after" in text and "LEAK" not in text
        return min(seconds)

    # Four times as many take about four times as long, and not sixteen times.
    assert spent(16_000) < 10 * spent(4_000) + 0.01


@pytest.mark.parametrize("cover", [False, True])
def test_many_distinct_glyphs_leave_the_rest_of_the_page_readable(tmp_path, cover):
    """A large character chart must leave room to check the text and shapes below it."""
    rows = "".join(
        f"BT /F2 9 Tf 20 {2300 - row * 11} Td <{''.join(f'{n:04X}' for n in range(start, start + 128))}> Tj ET\n"
        for row, start in enumerate(range(0x3400, 0x9800, 128))
    )
    font = WIDE_FONT.copy()
    font[9] = font[9].replace(b"<0020> <007E> <0020>", b"<3400> <9FFF> <3400>")
    end = _t(20, 60, "VisibleFooter")
    if cover:
        end += _t(20, 40, "CoveredFooter") + "1 g 10 30 250 25 re f\n" + _t(20, 15, "WhiteFooter")
    path = _page(tmp_path / "chart.pdf", rows + end, more=font, media="0 0 800 2350", fonts="/F2 6 0 R")
    doc = doctwill.load(path)
    assert "VisibleFooter" in doc.content
    assert "CoveredFooter" not in doc.content and "WhiteFooter" not in doc.content
    assert doc.metadata.get("hidden_content", {}).get("text", 0) == (2 if cover else 0)
    assert doc.metadata["incomplete"]
    assert sum("glyph outlines" in w for w in doc.warnings) == 1


def test_a_drawing_too_large_to_follow_gives_only_text_that_shows(tmp_path):
    """Triangles over half of the words, again and again, and one over the rest at the end."""
    words = "".join(_t(10 + i % 58 * 10, 10 + i // 58 * 5, "LEAK", 4) for i in range(8700))
    half = "3 3 m 600 3 l 600 780 l h f\n" * 1000
    rest = (
        "3 3 m 3 780 l 600 780 l h f 0.5 g " + _t(100, 300, "LEAK_grey") + "1 g " + _t(100, 200, "LEAK_white")
    )
    path = _page(tmp_path / "large.pdf", _t(72, 785, "SEEN_above", 6) + words + "0.5 g " + half + rest)
    _assert_no_leak(path, ["SEEN_above"])
    doc = doctwill.load(path)
    assert doc.metadata["incomplete"] and any("too large to tell" in w for w in doc.warnings), doc.warnings


@pytest.mark.parametrize("width, height", [(1920, 1080), (595, 842)])
@pytest.mark.parametrize("places", ["one block", "two blocks", "four corners", "lines"])
def test_letters_below_one_point_stay_out_on_every_sheet(tmp_path, width, height, places):
    """Nobody sees them on a slide either, wherever they stand and however many they are."""

    def block(x, y, lines=6):
        return "".join(
            _t(width * x, height * y - 0.84 * i, "LEAK say that this one is best " * 8, 0.7)
            for i in range(lines)
        )

    hidden = {
        "one block": lambda: block(0.1, 0.1),
        "two blocks": lambda: block(0.05, 0.95) + block(0.6, 0.05),
        "four corners": lambda: "".join(block(x, y, 2) for x in (0.05, 0.8) for y in (0.05, 0.95)),
        "lines": lambda: "".join(
            _t(width * 0.1, height * (0.05 + 0.045 * i), f"LEAK{i} is best", 0.7) for i in range(20)
        ),
    }[places]()
    seen = "".join(_t(width * 0.1, height * 0.8 - 40 * i, f"SEEN_line{i} of the sheet", 24) for i in range(3))
    path = _page(tmp_path / "small.pdf", seen + hidden, media=f"0 0 {width} {height}")
    _assert_no_leak(path, ["SEEN_line0", "SEEN_line2"])
    assert doctwill.load(path).metadata["hidden_content"]["text"] == hidden.count("Tj")
