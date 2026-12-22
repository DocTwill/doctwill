"""Word DOCX hidden DrawingML and VML text-box shapes are withheld and counted."""

import io
import zipfile

import doctwill

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
WP = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing"
A = "http://schemas.openxmlformats.org/drawingml/2006/main"
WPS = "http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
WPG = "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup"
MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"
V = "urn:schemas-microsoft-com:vml"


def make_docx(body: str) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        zf.writestr(
            "[Content_Types].xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/word/document.xml" '
            'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
            "</Types>",
        )
        zf.writestr(
            "_rels/.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" '
            'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" '
            'Target="word/document.xml"/>'
            "</Relationships>",
        )
        zf.writestr(
            "word/document.xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            f'<w:document xmlns:w="{W}" xmlns:wp="{WP}" xmlns:a="{A}" '
            f'xmlns:wps="{WPS}" xmlns:wpg="{WPG}" xmlns:mc="{MC}" xmlns:v="{V}">'
            f"<w:body>{body}</w:body></w:document>",
        )
    return buf.getvalue()


def wsp(shape_id: int, text: str, *, hidden: bool = False) -> str:
    flag = ' hidden="1"' if hidden else ""
    return (
        f'<wps:wsp><wps:cNvPr id="{shape_id}" name="S{shape_id}"{flag}/>'
        f'<wps:cNvSpPr txBox="1"/><wps:spPr/>'
        f"<wps:txbx><w:txbxContent><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent></wps:txbx>"
        "<wps:bodyPr/></wps:wsp>"
    )


def drawing(docpr_id: int, graphic_uri: str, inner: str, *, hidden: bool = False) -> str:
    flag = ' hidden="1"' if hidden else ""
    return (
        f'<w:drawing><wp:inline><wp:extent cx="2000000" cy="600000"/>'
        f'<wp:docPr id="{docpr_id}" name="D{docpr_id}"{flag}/>'
        f'<a:graphic><a:graphicData uri="{graphic_uri}">{inner}</a:graphicData></a:graphic>'
        "</wp:inline></w:drawing>"
    )


def test_hidden_drawingml_and_vml_textboxes_are_withheld():
    group_inner = (
        "<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr/>"
        + wsp(15, "GRP_VIS")
        + wsp(16, "GRP_HID", hidden=True)
        + "</wpg:wgp>"
    )
    body = (
        "<w:p><w:r><w:t>VISIBLE_BODY</w:t></w:r></w:p>"
        # Visible DrawingML text box
        f"<w:p><w:r>{drawing(1, WPS, wsp(11, 'VISIBLE_BOX'))}</w:r></w:p>"
        # Hidden via wp:docPr hidden="1"
        f"<w:p><w:r>{drawing(2, WPS, wsp(12, 'HIDDEN_DOCPR'), hidden=True)}</w:r></w:p>"
        # Hidden via wps:cNvPr hidden="1"
        f"<w:p><w:r>{drawing(3, WPS, wsp(13, 'HIDDEN_CNVPR', hidden=True))}</w:r></w:p>"
        # AlternateContent: hidden Choice must also suppress VML Fallback
        "<w:p><w:r><mc:AlternateContent>"
        f'<mc:Choice Requires="wps">{drawing(4, WPS, wsp(14, "HIDDEN_ALT_CHOICE"), hidden=True)}</mc:Choice>'
        '<mc:Fallback><w:pict><v:shape id="vf1" style="width:100pt;height:30pt">'
        "<v:textbox><w:txbxContent><w:p><w:r><w:t>HIDDEN_ALT_FALLBACK</w:t></w:r></w:p></w:txbxContent></v:textbox>"
        "</v:shape></w:pict></mc:Fallback></mc:AlternateContent></w:r></w:p>"
        # Visible group containing one visible shape and one hidden shape
        f"<w:p><w:r>{drawing(5, WPG, group_inner)}</w:r></w:p>"
        # Hidden VML text box
        '<w:p><w:r><w:pict><v:shape id="v2" style="width:100pt;height:30pt;visibility:hidden">'
        "<v:textbox><w:txbxContent><w:p><w:r><w:t>HIDDEN_VML_BOX</w:t></w:r></w:p></w:txbxContent></v:textbox>"
        "</v:shape></w:pict></w:r></w:p>"
    )
    raw = make_docx(body)
    doc = doctwill.load_bytes("hidden_boxes.docx", raw)
    for kept in ("VISIBLE_BODY", "VISIBLE_BOX", "GRP_VIS"):
        assert kept in doc.content
    for banned in (
        "HIDDEN_DOCPR",
        "HIDDEN_CNVPR",
        "HIDDEN_ALT_CHOICE",
        "HIDDEN_ALT_FALLBACK",
        "GRP_HID",
        "HIDDEN_VML_BOX",
    ):
        assert banned not in doc.content
    assert doc.metadata["hidden_content"] == {"shapes": 5}
    assert not doc.warnings

    ing = next(iter(doctwill.ingest(raw)))
    ing_text = "\n".join(c["text"] for c in ing.chunks)
    for kept in ("VISIBLE_BODY", "VISIBLE_BOX", "GRP_VIS"):
        assert kept in ing_text
    for banned in ("HIDDEN_DOCPR", "HIDDEN_CNVPR", "HIDDEN_ALT_FALLBACK", "GRP_HID", "HIDDEN_VML_BOX"):
        assert banned not in ing_text
    assert ing.hidden_content == {"shapes": 5}
