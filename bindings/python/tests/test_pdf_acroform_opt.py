"""AcroForm choice fields (/FT /Ch) emit their visible /Opt display labels (ISO 32000-1 §12.7.4.4)."""

from __future__ import annotations

import doctwill
from test_pdf_characters import stream, write


def build_form(path, annots: list[bytes], extra: dict[int, bytes] | None = None):
    first = 10
    annot_refs = b" ".join(b"%d 0 R" % (first + i) for i in range(len(annots)))
    objects: dict[int, bytes] = {
        1: b"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[%s]>>>>" % annot_refs,
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Annots[%s]/Resources<</Font<</F 5 0 R>>>>>>" % annot_refs
        ),
        4: stream(b"BT /F 12 Tf 72 720 Td (Application Form) Tj ET"),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    }
    for i, annot in enumerate(annots):
        objects[first + i] = annot
    if extra:
        objects.update(extra)
    return write(path, dict(sorted(objects.items())))


def test_choice_field_maps_export_value_to_opt_display_label(tmp_path):
    combo = (
        b"<</Type/Annot/Subtype/Widget/FT/Ch/T(region)/F 4/Rect[72 640 240 660]"
        b"/DA(/Helv 12 Tf 0 g)/V(exp_west)"
        b"/Opt[[(exp_east)(Eastern Region)][(exp_west)(Western Region)][(exp_north)(Northern Region)]]>>"
    )
    listbox = (
        b"<</Type/Annot/Subtype/Widget/FT/Ch/T(topics)/F 4/Rect[72 560 240 620]"
        b"/DA(/Helv 12 Tf 0 g)/V[(t1)(t3)]"
        b"/Opt[[(t1)(Safety Audit)][(t2)(Budget Review)][(t3)(Field Ops)]]>>"
    )
    editable = (
        b"<</Type/Annot/Subtype/Widget/FT/Ch/T(custom)/F 4/Rect[72 500 240 520]"
        b"/DA(/Helv 12 Tf 0 g)/V(Custom Entry)/Opt[[(a)(Alpha)][(b)(Beta)]]>>"
    )
    by_index = (
        b"<</Type/Annot/Subtype/Widget/FT/Ch/T(tier)/F 4/Rect[72 450 240 470]"
        b"/DA(/Helv 12 Tf 0 g)/I[1]/Opt[[(lo)(Standard Tier)][(hi)(Priority Tier)]]>>"
    )
    doc = doctwill.load(build_form(tmp_path / "choices.pdf", [combo, listbox, editable, by_index]))
    assert "Western Region" in doc.content and "exp_west" not in doc.content, doc.content
    assert "Safety Audit, Field Ops" in doc.content and "t1" not in doc.content, doc.content
    assert "Custom Entry" in doc.content, doc.content
    assert "Priority Tier" in doc.content, doc.content


def test_choice_field_inherits_opt_and_value_from_parent(tmp_path):
    parent = (
        b"<</FT/Ch/T(status)/V(s_ok)/Kids[10 0 R]"
        b"/Opt[[(s_pending)(Pending Review)][(s_ok)(Approved Final)]]>>"
    )
    widget = b"<</Type/Annot/Subtype/Widget/Parent 20 0 R/F 4/Rect[72 640 240 660]/DA(/Helv 12 Tf 0 g)>>"
    doc = doctwill.load(build_form(tmp_path / "inherited.pdf", [widget], extra={20: parent}))
    assert "Approved Final" in doc.content and "s_ok" not in doc.content, doc.content


def test_widget_does_not_duplicate_identical_page_text_at_same_rect(tmp_path):
    """A Pushbutton widget whose /MK /CA (or /AP /N) matches text already painted
    in the page stream inside the same /Rect must not produce 'SubmitSubmit'."""
    content = b"BT /F 10 Tf 155 603 Td (Submit) Tj ET"
    ap_stream = stream(
        b"BT /F 10 Tf 2 4 Td (Submit) Tj ET",
        b"/Type/XObject/Subtype/Form/BBox[0 0 40 16]/Resources<</Font<</F 5 0 R>>>>",
    )
    dup_btn = (
        b"<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65540/T(Submit)/F 4"
        b"/Rect[153 598 193 614]/MK<</CA(Submit)>>/AP<</N 20 0 R>>>>"
    )
    unique_btn = (
        b"<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65540/T(Reset)/F 4"
        b"/Rect[220 598 270 614]/MK<</CA(Reset Form)>>>>"
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[10 0 R 11 0 R]>>>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
            b"/Annots[10 0 R 11 0 R]/Resources<</Font<</F 5 0 R>>>>>>"
        ),
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        10: dup_btn,
        11: unique_btn,
        20: ap_stream,
    }
    doc = doctwill.load(write(tmp_path / "dup_btn.pdf", dict(sorted(objects.items()))))
    assert "SubmitSubmit" not in doc.content, doc.content
    assert doc.content.count("Submit") == 1, doc.content
    assert "Reset Form" in doc.content, doc.content
