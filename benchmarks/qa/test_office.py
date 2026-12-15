"""Source reader invariants. Fixtures use no document conversion engine."""

import gzip
import hashlib
import json
from zipfile import ZipFile

import pytest
from lxml import etree as ET

from benchmarks.qa import office


def package(path, parts):
    with ZipFile(path, "w") as z:
        for key, value in parts.items():
            z.writestr(key, value)
    return path


def test_word_sdt_grid_before_and_nested_table(tmp_path):
    doc = """<document><body><tbl>
    <sdt><sdtContent><tr><trPr><gridBefore val="1"/></trPr>
    <tc><tcPr><gridSpan val="2"/><vMerge val="restart"/></tcPr>
    <p><r><t>Outer</t></r><del><r><t>Deleted</t></r></del></p>
    <tbl><tr><tc><p><r><t>Inner</t></r></p></tc></tr></tbl></tc>
    </tr></sdtContent></sdt>
    <tr><tc/><tc><tcPr><vMerge/><gridSpan val="2"/></tcPr></tc></tr>
    </tbl></body></document>"""
    path = package(tmp_path / "tiny.docx", {"word/document.xml": doc})
    outer, inner = office.source(path)
    assert (outer.rows, outer.cols) == (2, 3)
    assert outer.cells[0].value == "Outer"
    assert inner.cells[0].value == "Inner"
    found = {q.kind: q for q in office.grids(outer)}
    assert found["table_span"].answer == "R1C2:R2C3"
    value = found["table_covered_value"]
    assert "row 2, column 3" in value.question
    assert value.locator.endswith("R1C2")


def test_odt_repetitions_and_covered_columns():
    obj = ET.fromstring("""<table><table-row>
        <table-cell number-columns-spanned="2"><p>Red <span>leaf</span></p></table-cell>
        <covered-table-cell/><table-cell number-columns-repeated="2"><p>c</p></table-cell>
        </table-row></table>""")
    t = office.table(obj, "body/table:1", "odf")
    assert t.cols == 4
    assert [(c.address, c.value) for c in t.cells] == [("R1C1", "Red leaf"), ("R1C3", "c"), ("R1C4", "c")]


def test_relationship_order_hidden_slides_and_skip_external(tmp_path):
    path = package(
        tmp_path / "deck.pptx",
        {
            "ppt/presentation.xml": '<presentation xmlns:r="urn:r"><sldIdLst><sldId id="8" r:id="rid2"/><sldId id="9" r:id="rid1"/></sldIdLst></presentation>',
            "ppt/_rels/presentation.xml.rels": '<rels><r Id="rid1" Type="any/slide" Target="slides/slide1.xml"/><r Id="rid2" Type="any/slide" Target="slides/slide2.xml"/></rels>',
            "ppt/slides/slide1.xml": '<sld show="0"><sp><txBody><p><t>Secret</t></p></txBody></sp></sld>',
            "ppt/slides/slide2.xml": '<sld><sp><txBody><p><t>Welcome</t></p></txBody></sp><pic><blip embed="img"/></pic></sld>',
            "ppt/slides/_rels/slide2.xml.rels": '<rels><r Id="img" TargetMode="External" Target="http://invalid.example/file"/></rels>',
        },
    )
    assert office.source(path) == [office.Paragraph("slide:1/shape:1/p:1", "Welcome")]


def test_powerpoint_covered_cells_are_not_duplicate_anchors():
    node = ET.fromstring("""<tbl><tr>
    <tc gridSpan="2" rowSpan="2"><p><t>Combined</t></p></tc><tc hMerge="1"/></tr>
    <tr><tc vMerge="1" gridSpan="2"/><tc hMerge="1" vMerge="1"/></tr>
    </tbl>""")
    grid = office.table(node, "slide:2/table:1", "ppt")
    assert len(grid.cells) == 1
    assert grid.cells[0].end == "R2C2"
    assert [q.answer for q in office.grids(grid) if q.kind == "table_covered_value"] == ["Combined"]


def test_chart_cache_preserves_sparse_indices_and_series_scope():
    data = ET.fromstring("""<chartSpace><chart><title><p><t>Crops</t></p><p><t>2026</t></p></title>
    <ser><tx><v>Mass</v></tx><cat><strLit>
    <pt idx="7"><v>Orange</v></pt><pt idx="4"><v>Kiwi</v></pt>
    </strLit></cat><val><numLit><pt idx="4"><v>13.4000</v></pt></numLit></val></ser>
    </chart></chartSpace>""")
    title, label, point = list(office.chart_questions(data, "slide:2/chart:1"))
    assert title.answer == "Crops 2026"
    assert label.answer == "Mass"
    assert point.answer == "13.4000" and "(Kiwi)" in point.question and "Orange" not in point.question
    assert point.locator.endswith("/series:1/val:4")


def test_mismatched_or_tied_sections():
    data = [
        office.Paragraph(f"body/p:{i}", s)
        for i, s in enumerate(
            ["Section 1 Town", "Item 4", "Section 2 Forest", "Item 8", "Section 3 Field", "Item 4"], 1
        )
    ]
    grouped = list(office.repeated_sections(data))
    assert [q.answer for q in grouped if q.kind == "section_comparison"] == ["Section 2 Forest"]
    data[-1].text = "Other 2"
    assert not list(office.repeated_sections(data))


def test_sparse_and_reviewed_questions_do_not_get_padded():
    para = office.Paragraph("body/p:1", "Weight: 12 kg")
    assert len(office.select([para], [])) == 1
    q = office.Question("body/p:1", "What is the given mass?", "12 kg", "reading", origin="agent")
    assert office.select([para], [q]) == [q]
    q.answer = "120 kg"
    with pytest.raises(ValueError, match="Check reviewer source"):
        office.select([para], [q])


def test_stream_fallback_for_deep_document(tmp_path):
    text = "<document>" + "<tbl>" * 1000 + "<p><t>One</t></p>" + "</tbl>" * 1000 + "</document>"
    path = package(tmp_path / "deep.docx", {"word/document.xml": text})
    assert office.source(path) == [office.Paragraph("body/xml-paragraph:1", "One")]
    path = package(
        tmp_path / "untrusted.docx", {"word/document.xml": '<!DOCTYPE a [<!ENTITY b "bad">]>' + text}
    )
    with pytest.raises(ValueError, match="no document types"):
        office.source(path)


def test_reproducible_caps_and_hash_verification(tmp_path):
    root = tmp_path / "all"
    files = root / "files"
    files.mkdir(parents=True)
    doc = "<document>" + "".join(f"<p><t>Item: {i + 123}</t></p>" for i in range(80)) + "</document>"
    temp = package(files / "tmp.docx", {"word/document.xml": doc})
    digest = hashlib.sha256(temp.read_bytes()).hexdigest()
    name = digest + ".docx"
    path = temp.rename(files / name)
    (root / "manifest.jsonl").write_text(json.dumps({"file": name, "sha256": digest, "format": "docx"}))
    output = tmp_path / "q.jsonl.gz"
    office.generate(root, tmp_path, None, output, None)
    first = output.read_bytes()
    office.generate(root, tmp_path, None, output, None)
    assert first == output.read_bytes()
    with gzip.open(output, "rt") as f:
        questions = list(map(json.loads, f))
    assert len({record["question"] for record in questions}) == len(questions) == 50
    assert all(record["origin"] == "rule" and record["file"] == name for record in questions)
    path.write_bytes(b"modified")
    with pytest.raises(ValueError, match=digest):
        office.inventory(root)


def test_headers_follow_relationships_exclude_dynamic_values_and_fallbacks(tmp_path):
    path = package(
        tmp_path / "words.docx",
        {
            "word/document.xml": '<document><body><headerReference id="head"/></body></document>',
            "word/_rels/document.xml.rels": '<rels><r Id="head" Target="header1.xml"/></rels>',
            "word/header1.xml": "<hdr><p><r><t>Fixed header</t></r></p><p><r><instrText>PAGE</instrText><t>17</t></r></p><Fallback><p><t>Duplicate</t></p></Fallback></hdr>",
        },
    )
    assert [item.answer for item in office.source(path)] == ["Fixed header"]


def test_repeated_quotation_at_same_position_is_not_recounted():
    phrase = "Seven words are needed for this intro and the conclusion adds the other seven."
    para = office.Paragraph("body/p:1", phrase + " " + phrase)
    assert len(office.select([para], [])) == 1


def test_layout_blank_body_bookmark_is_not_text(tmp_path):
    case = package(
        tmp_path / "blank.docx",
        {
            "word/document.xml": '<document><body><p><bookmarkStart name="internal"/><bookmarkEnd/></p></body></document>'
        },
    )
    facts = office.layout_evidence(case)
    assert facts["word/document.xml/body/nonempty_text"] == "0"
    assert facts["word/document.xml/body/paragraphs"] == "1"


def test_layout_zero_slides_excludes_templates(tmp_path):
    case = package(
        tmp_path / "empty.pptx",
        {
            "ppt/presentation.xml": "<presentation><sldIdLst/></presentation>",
            "ppt/slideLayouts/slideLayout1.xml": "<layout><sp><p>Label</p></sp></layout>",
        },
    )
    assert office.layout_evidence(case) == {"ppt/presentation.xml/sldIdLst": "0"}


def test_master_and_notes_separation(tmp_path):
    case = package(
        tmp_path / "one.odp",
        {
            "content.xml": '<content><body><presentation><page master-page-name="chosen"><frame class="title"><text-box/></frame></page></presentation></body></content>',
            "styles.xml": '<styles><master-page name="other"><frame class="footer">skip</frame></master-page><master-page name="chosen"><notes><frame class="footer">private</frame></notes><frame class="footer"><p>public</p></frame></master-page></styles>',
        },
    )
    assert office.layout_evidence(case) == {
        "slide:1/styles.xml/master-page:chosen/footer": "public",
        "slide:1/content.xml/title": "0",
    }


def test_scoped_chart_metadata_orders_indices_and_avoids_flattening(tmp_path):
    chart = ET.fromstring("""<chartSpace><chart><plotArea>
    <lineChart><grouping val="standard"/><ser><cat><strLit>
    <pt idx="8"><v>East</v></pt><pt idx="2"><v>West</v></pt>
    </strLit></cat></ser></lineChart>
    <barChart><ser><cat><multiLvlStrCache><lvl><pt idx="0"><v>Life</v></pt>
    <pt idx="1"><v>Nonlife</v></pt></lvl></multiLvlStrCache></cat></ser></barChart>
    </plotArea></chart></chartSpace>""")
    rows = list(office.chart_layout(chart, "slide:4/chart:2"))
    assert [r.answer for r in rows] == ["lineChart", "standard", "West, East", "barChart"]
    assert rows[2].locator == "slide:4/chart:2/plot:1/series:1/cat"


def test_shapes_exclude_nested_hidden_groups_textboxes_and_placeholders():
    slide = ET.fromstring("""<sld>
    <grpSp><nvGrpSpPr><cNvPr hidden="true"/></nvGrpSpPr><sp><spPr><prstGeom prst="star"/></spPr></sp></grpSp>
    <sp><cNvSpPr txBox="1"/><spPr><prstGeom prst="rect"/></spPr></sp>
    <sp><ph/><spPr><prstGeom prst="triangle"/></spPr></sp>
    <sp><spPr><prstGeom prst="ellipse"/></spPr></sp>
    <grpSp><sp><spPr><prstGeom prst="ellipse"/></spPr></sp></grpSp></sld>""")
    assert [q.answer for q in office.shape_layout(slide, "slide:1")] == ["ellipse", "2"]


def test_duplicate_picture_occurrences_but_one_source_size(tmp_path):
    import base64

    one = base64.b64decode(
        "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+jRZkAAAAASUVORK5CYII="
    )
    case = package(
        tmp_path / "image.docx",
        {
            "word/document.xml": '<document><body><pic><blip embed="r1"/></pic><pic><blip embed="r1"/></pic></body></document>',
            "word/_rels/document.xml.rels": '<rels><r Id="r1" Target="media/image.png"/></rels>',
            "word/media/image.png": one,
        },
    )
    results = office.source(case)
    assert [(q.kind, q.answer) for q in results] == [("picture_size", "1x1"), ("image_occurrences", "2")]
