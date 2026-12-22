"""Legacy Word DOCX <w:ffData> form fields: FORMTEXT default vs result and FORMDROPDOWN result precedence."""

import io
import re
import zipfile

import doctwill
import pytest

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


PICTURE = '<w:pict><v:shape xmlns:v="urn:schemas-microsoft-com:vml" style="width:9pt;height:9pt"/></w:pict>'


def fields(line):
    """A paragraph in which `{`, `|` and `}` begin a field, end its code and end the field.

    From `=` to `;` it is code. A text behind `/` begins a new paragraph, and `#` is a picture."""
    marks = {"{": "begin", "|": "separate", "}": "end"}
    out = []
    for part in re.findall(r"[{|}#]|=[^{|}#;]+;?|[^{|}#]+", line):
        if part in marks:
            out.append(f'<w:r><w:fldChar w:fldCharType="{marks[part]}"/></w:r>')
        elif part == "#":
            out.append(f"<w:r>{PICTURE}</w:r>")
        elif part[0] == "=":
            out.append(f'<w:r><w:instrText xml:space="preserve">{part[1:].rstrip(";")}</w:instrText></w:r>')
        else:
            texts = [f'<w:r><w:t xml:space="preserve">{text}</w:t></w:r>' for text in part.split("/")]
            out.append("</w:p><w:p>".join(texts))
    return f"<w:p>{''.join(out)}</w:p>"


@pytest.mark.parametrize(
    "line, shown",
    [
        ("Pay {= IF {= MERGEFIELD State |Texas}== 1 |no} tax", "Pay no tax"),
        ("Pay {= IF {= IF {= REF a |one}== 1 |two}== 2 |no} tax", "Pay no tax"),
        ("Pay {= SET a {= REF b |one}= c }no tax", "Pay no tax"),
        ("Pay {= IF 1 = 1 ;typed|no} tax", "Pay no tax"),
        ("Pay {= IF 1 = 1 {= REF a |one/two}== 2 |no} tax", "Pay\n\nno tax"),
        # A result has fields of its own, and theirs have some in the code.
        ("See {= REF x |page {= PAGEREF y |7} below} too", "See page 7 below too"),
        ("See {= TOC |page {= IF {= REF a |one}== 1 |7} below} too", "See page 7 below too"),
        # A field without an end hides nothing.
        ("Pay {= IF {= REF a |no} tax", "Pay no tax"),
        ("Pay {= IF {= REF a |no tax", "Pay no tax"),
        ("Pay } no {= IF {= REF a |one}== 1 |more} tax", "Pay  no more tax"),
        # Word shows what stands in the code of these.
        ("Press {= MACROBUTTON Go {= REF a |here}} now", "Press here now"),
        ("Area {= QUOTE ;x²|#} here", "Area x² here"),
        ("Area {= QUOTE ;x²|{= REF a |x²}} here", "Area x² here"),
        ("Area x²{= QUOTE ;x²} here", "Area x² here"),
        ("See {= GOTOBUTTON ZEqnNum7 \\* MERGEFORMAT {= REF ZEqnNum7 |(2.1)}} too", "See (2.1) too"),
        ("Press {= GOTOBUTTON page2 Go to page 2 ;} here", "Press Go to page 2 here"),
        ("Press {= MACROBUTTON Go Page {= REF a |two}= now;} here", "Press Page two now here"),
        # MathType writes the number of an equation this way.
        (
            "Eq. {= MACROBUTTON MTPlaceRef \\* MERGEFORMAT {= SEQ MTEqn \\h }=(;{= SEQ MTSec |2}=.;{= SEQ MTEqn |7}=);}",
            "Eq. (2.7)",
        ),
        ("Press {= GOTOBUTTON page2 ;}here", "Press here"),
    ],
)
def test_the_code_of_a_field_does_not_show(line, shown):
    doc = doctwill.load_bytes("body.docx", make_docx(fields(line)))
    assert doc.content.strip() == shown
    header = doctwill.load_bytes("header.docx", make_docx("<w:p/>", header=fields(line)))
    assert header.content.strip() == shown


def test_hidden_words_in_a_button_stay_out():
    body = fields("Go {= GOTOBUTTON a SEEN one, ;=LEAK a, ;{= REF a |LEAK b}{= REF b |SEEN two}} now")
    body = re.sub(r'<w:r>(<\S+ xml:space="preserve">LEAK)', r"<w:r><w:rPr><w:vanish/></w:rPr>\1", body)
    assert body.count("<w:vanish/>") == 2
    doc = doctwill.load_bytes("a.docx", make_docx(body, header=body))
    assert doc.content.split("\n\n") == ["Go SEEN one, SEEN two now"] * 2
