"""Recover XML fragments without inventing values or displaying uncertain content."""

import hashlib
import zipfile

import doctwill
import pytest
from test_ocr_objects import opendocument
from test_office_text import deck, paragraph, run, shape, word
from test_opendocument import p, row, table
from test_package_salvage import damaged
from test_package_xml import parts
from test_part_bounds import pack


@pytest.mark.parametrize(
    ("tail", "kept"),
    [
        ("<p>départ 東京", "départ 東京"),
        ("<p>départ <tag a='unfin", "départ"),
        ("<p><![CDATA[été 4 < 7", "été 4 < 7"),
        ("<p>3 &amp; 4 &quo", "3 & 4"),
        ("<p>last</p><!-- invisible", "last"),
        ("<p>last</p><?change incomplete", "last"),
    ],
)
def test_cut_shows_only_source_content(tmp_path, tail, kept):
    name = "рецепт.xml"
    path = tmp_path / name
    raw = ("<set>\n<p>before</p>\n" + tail).encode()
    path.write_bytes(raw)
    doc = doctwill.load(path)
    assert "before" in doc.content and kept in doc.content
    assert not any(s in doc.content for s in ("unfin", "invisible", "incomplete", "&quo"))
    assert doc.metadata["incomplete"] and doc.metadata["filename"] == name
    assert doc.metadata["sha256"] == hashlib.sha256(raw).hexdigest()
    assert len(doc.warnings) == 1 and "line 3 column" in doc.warnings[0]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and item.chunks
    assert all("partial document" in c["limitations"] for c in item.chunks)


def test_forbidden_characters_and_valid_whitespace():
    text = "<set>\n<p>Rive\x00\x03Gauche</p>\n<p>雪\uffff梅</p></set>"
    doc = doctwill.load_bytes("r.xml", text.encode())
    assert "Rive Gauche" in doc.content and "雪 梅" in doc.content
    assert doc.metadata["incomplete"] and "3 forbidden" in str(doc.warnings)
    healthy = doctwill.load_bytes("r.xml", b"<set>\n<p>Rive\tGauche</p>\r\n</set>")
    assert not healthy.warnings and not healthy.metadata.get("incomplete")


def test_forbidden_numeric_references_leave_a_boundary_and_cdata_is_literal():
    raw = b"<r><p>12&#0;34&#xB;56</p><p><![CDATA[&#xB;]]></p></r>"
    doc = doctwill.load_bytes("values.xml", raw)
    assert "12 34 56" in doc.content and "&#xB;" in doc.content
    assert doc.metadata["incomplete"] and "2 forbidden" in str(doc.warnings)


@pytest.mark.parametrize("gap", ["<bad! = >", "<x id='bad", "</wrong>", "<left>32</right>"])
def test_resume_after_damaged_tag(gap):
    text = f"<entries><p>avant</p>{gap}<p>après</p></entries>"
    doc = doctwill.load_bytes("m.xml", text.encode())
    assert "avant" in doc.content and "après" in doc.content and doc.metadata["incomplete"]
    assert "id='bad" not in doc.content and "wrong" not in doc.content
    assert doc.warnings


def test_uncertain_visibility_and_entities_are_not_rescued():
    for text in [
        '<html xmlns="http://www.w3.org/1999/xhtml"><p hid\x00den="hidden">secret</p></html>',
        '<!DOCTYPE r [<!ENTITY x SYSTEM "file:///unavailable">]><r>before&x;',
        "<r><p>start</p><hidden x=broken>secret</hidden></r>",
        '<r><p a="1" a="2">ambiguous</p></r>',
        "<r>" * 300 + "secret",
    ]:
        with pytest.raises(doctwill.DocumentError):
            doctwill.load_bytes("x.xml", text.encode())
    html = '<html xmlns="http://www.w3.org/1999/xhtml"><body><p>public</p><p hidden="hidden">secret'
    doc = doctwill.load_bytes("page.xml", html.encode())
    assert "public" in doc.content and "secret" not in doc.content and doc.metadata["incomplete"]


@pytest.mark.parametrize(
    "xml",
    [
        '<html xmlns="http://www.w3.org/1999/xhtml"><body><p hidden="hidden">secret',
        '<html><p style="visibility:hidden">secret',
        '<r><p hidden="true">secret',
        '<r><p>Shown</p><p style="display:none">secret',
        "<r><p>Shown</p><script>secret",
    ],
)
def test_cut_away_all_visible_content_leaves_hidden_text_hidden(xml):
    doc = doctwill.load_bytes("page.xml", xml.encode())
    assert doc.metadata["incomplete"] and doc.warnings
    assert "secret" not in doc.content and ("Shown" in doc.content) == ("Shown" in xml)


def test_invalid_namespace_after_a_broken_tag_reads_only_character_data():
    raw = b"<r><p>start</p><broken = ?><q:item code='attr'>end</q:item></r>"
    doc = doctwill.load_bytes("bad.xml", raw)
    assert "start" in doc.content and "end" in doc.content
    assert "attr" not in doc.content and "item" not in doc.content and "<" not in doc.content
    assert doc.metadata["incomplete"] and "outside the tags" in str(doc.warnings)


def test_an_ordinary_xml_template_element_is_a_field():
    raw = b"<data><template>March</template><row x='\x00'/><row price='42'/></data>"
    doc = doctwill.load_bytes("prices.xml", raw)
    assert "March" in doc.content and "42" in doc.content and doc.metadata["incomplete"]


def test_ambiguous_legacy_bytes_and_malformed_markup_do_not_prove_a_letter():
    raw = b'<?xml version="1.0" encoding="windows-1252"?><r><a>\xe9</a><x = ><b>q</b></r>'
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("bytes.xml", raw)


def test_limit_on_xml_prefix():
    raw = ("<root>" + "<p>東京</p>" * 100).encode()
    for option in ("max_input_bytes", "max_output_bytes", "max_blocks"):
        with pytest.raises(doctwill.LimitError, match=option):
            doctwill.load_bytes("feed.xml", raw, **{option: 1})


def body(fmt):
    if fmt == "docx":
        data = word(paragraph(run("Visible") + run("Concealed", "<w:vanish/>")) + paragraph("Broken"))
        return data, "word/document.xml"
    if fmt == "pptx":
        return deck(
            shape("Visible") + shape("Concealed", hidden=True) + shape("Broken")
        ), "ppt/slides/slide1.xml"
    if fmt == "odt":
        xml = (
            p("Visible")
            + '<text:section text:display="none">'
            + p("Concealed")
            + "</text:section>"
            + p("Broken")
        )
    elif fmt == "ods":
        xml = table(row("Visible"), row("Concealed", visibility="collapse"), row("Broken"))
    else:

        def frame(text, attr=""):
            return f"<draw:frame{attr}><draw:text-box>{p(text)}</draw:text-box></draw:frame>"

        xml = (
            '<draw:page draw:name="A">'
            + frame("Visible")
            + frame("Concealed", ' draw:display="none"')
            + frame("Broken")
            + "</draw:page>"
        )
    return opendocument(fmt, xml), "content.xml"


@pytest.mark.parametrize("fmt", ["docx", "pptx", "ods", "odt", "odp"])
def test_cut_body_keeps_completed_content_and_visibility(tmp_path, fmt):
    data, part = body(fmt)
    files = parts(data)
    last = files.pop(part)
    raw = pack({**files, part: last}, zipfile.ZIP_STORED)
    cut = raw[: raw.index(b"Broken") + 2]
    path = tmp_path / f"partial.{fmt}"
    path.write_bytes(cut)
    doc = doctwill.load(path)
    assert doc.metadata["sha256"] == hashlib.sha256(cut).hexdigest() and doc.metadata["incomplete"]
    assert "Visible" in doc.content and "Concealed" not in doc.content and "Bro" not in doc.content
    assert any(part in w and "cut" in w for w in doc.warnings)
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and "Visible" in str(item.chunks)
    assert "Concealed" not in str(item.chunks)
    assert all("partial document" in chunk["limitations"] for chunk in item.chunks)


@pytest.mark.parametrize("fmt", ["ods", "odt", "odp"])
def test_control_in_a_package_body_is_counted(fmt):
    data, part = body(fmt)
    files = parts(data)
    files[part] = files[part].replace(b"Visible", b"North\x01\x00South")
    doc = doctwill.load_bytes(f"export.{fmt}", pack(files))
    assert "North South" in doc.content and "Concealed" not in doc.content
    assert doc.metadata["incomplete"] and any("2 forbidden" in w and part in w for w in doc.warnings)


def test_a_picture_is_not_reported_as_an_xml_limit():
    raw, part = body("docx")
    data = pack({**parts(raw), "word/media/flood.png": b"\x00" * (5 << 20)})
    with pytest.raises(doctwill.DocumentError, match="EOCD"):
        doctwill.load_bytes("flood.docx", damaged(data, "directory", part))
