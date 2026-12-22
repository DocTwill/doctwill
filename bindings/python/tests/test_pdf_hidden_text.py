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
"""

import zlib

import doctwill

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
        b"\x80\x80\x80",
        b"/Type/XObject/Subtype/Image/Width 1/Height 1/ColorSpace/DeviceRGB/BitsPerComponent 8",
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
