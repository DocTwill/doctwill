"""Legacy Word DOCX <w:ffData> form fields: FORMTEXT default vs result and FORMDROPDOWN result precedence."""

import io
import zipfile

import doctwill

W = "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"


def make_docx(body: str, *, header: str | None = None) -> bytes:
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as zf:
        ct_extra = ""
        rel_extra = ""
        sect_pr = ""
        if header is not None:
            ct_extra = (
                '<Override PartName="/word/header1.xml" '
                'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>'
            )
            rel_extra = (
                '<Relationship Id="rIdHdr1" '
                'Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/header" '
                'Target="header1.xml"/>'
            )
            sect_pr = '<w:sectPr><w:headerReference w:type="default" r:id="rIdHdr1"/></w:sectPr>'
            zf.writestr(
                "word/header1.xml",
                f'<?xml version="1.0" encoding="UTF-8"?><w:hdr xmlns:w="{W}">{header}</w:hdr>',
            )
        zf.writestr(
            "[Content_Types].xml",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/word/document.xml" '
            'ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>'
            f"{ct_extra}</Types>",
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
            "word/_rels/document.xml.rels",
            '<?xml version="1.0" encoding="UTF-8"?>'
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            f"{rel_extra}</Relationships>",
        )
        zf.writestr(
            "word/document.xml",
            f'<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="{W}" xmlns:r="{R}">'
            f"<w:body>{body}{sect_pr}</w:body></w:document>",
        )
    return buf.getvalue()


def formtext(default: str, result: str | None) -> str:
    res = ""
    if result is not None:
        res = f'<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>{result}</w:t></w:r>'
    return (
        "<w:p>"
        '<w:r><w:fldChar w:fldCharType="begin"><w:ffData>'
        f'<w:name w:val="Txt"/><w:enabled/><w:textInput><w:default w:val="{default}"/></w:textInput>'
        "</w:ffData></w:fldChar></w:r>"
        '<w:r><w:instrText xml:space="preserve"> FORMTEXT </w:instrText></w:r>'
        f'{res}<w:r><w:fldChar w:fldCharType="end"/></w:r>'
        "</w:p>"
    )


def dropdown(entries: list[str], *, result: int | None, default: int | None) -> str:
    r_tag = f'<w:result w:val="{result}"/>' if result is not None else ""
    d_tag = f'<w:default w:val="{default}"/>' if default is not None else ""
    opts = "".join(f'<w:listEntry w:val="{e}"/>' for e in entries)
    return (
        "<w:p>"
        '<w:r><w:fldChar w:fldCharType="begin"><w:ffData>'
        f'<w:name w:val="Dd"/><w:enabled/><w:ddList>{r_tag}{d_tag}{opts}</w:ddList>'
        "</w:ffData></w:fldChar></w:r>"
        '<w:r><w:instrText xml:space="preserve"> FORMDROPDOWN </w:instrText></w:r>'
        '<w:r><w:fldChar w:fldCharType="end"/></w:r>'
        "</w:p>"
    )


def test_formtext_does_not_prepend_default_when_result_exists():
    body = (
        # Replaced default -> only result shown
        formtext("Enter your name", "Alice Mercer")
        # Unchanged default also present as result -> shown once, not doubled
        + formtext("Unchanged Value", "Unchanged Value")
        # Template field without result -> default still shown
        + formtext("Template Placeholder", None)
        # Field whose only result text is tracked-deleted -> default still shown
        + "<w:p>"
        '<w:r><w:fldChar w:fldCharType="begin"><w:ffData>'
        '<w:name w:val="TDel"/><w:textInput><w:default w:val="FallbackDefault"/></w:textInput>'
        "</w:ffData></w:fldChar></w:r>"
        "<w:r><w:instrText> FORMTEXT </w:instrText></w:r>"
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r>'
        '<w:del w:id="1" w:author="A" w:date="2026-01-01T00:00:00Z"><w:r><w:delText>Old</w:delText></w:r></w:del>'
        '<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>'
    )
    header = formtext("HeaderDefault", "HeaderFilled")
    raw = make_docx(body, header=header)
    doc = doctwill.load_bytes("formtext.docx", raw)

    assert "Alice Mercer" in doc.content
    assert "Enter your name" not in doc.content
    assert doc.content.count("Unchanged Value") == 1
    assert "Template Placeholder" in doc.content
    assert "FallbackDefault" in doc.content
    assert "HeaderFilled" in doc.content
    assert "HeaderDefault" not in doc.content


def test_formdropdown_result_takes_precedence_over_default():
    body = (
        # Both <w:result> and <w:default> present (ECMA-376 schema order: result then default)
        dropdown(["OPT_ZERO", "OPT_ONE", "OPT_TWO"], result=2, default=0)
        # Only <w:default> present -> default used
        + dropdown(["DEF_ZERO", "DEF_ONE"], result=None, default=1)
    )
    raw = make_docx(body)
    doc = doctwill.load_bytes("dropdown.docx", raw)

    assert "OPT_TWO" in doc.content
    assert "OPT_ZERO" not in doc.content
    assert "DEF_ONE" in doc.content
    assert "DEF_ZERO" not in doc.content
