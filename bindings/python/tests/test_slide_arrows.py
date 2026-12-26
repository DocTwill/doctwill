"""Slide reading order follows unambiguous connectors with explicit endpoints."""

import struct

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_holder, ppt_record
from test_odp_slides import COMMON, STYLES, box, deck
from test_office_text import shape
from test_opendocument import package
from test_ppt_hidden_shapes import CLEAR, MASTER, SLIDE, chars, document, drawing, fopt, text_header
from test_ppt_order import SIZE, anchor
from test_slide_order import numbered
from test_slide_sight import slides

LABELS = ["Plan", "Deliver", "Assemble"]
CHAIN = [(0, 2), (2, 1)]


def powerpoint(edges, end, hide=False):
    boxes = [
        numbered(10 + i, shape(label, (500 + 2750 * i, 2100, 1800, 600))) for i, label in enumerate(LABELS)
    ]
    for i, (a, b) in enumerate(edges):
        heads = "".join(
            f'<a:{side}End type="triangle"/>' for side in ("head", "tail") if side == end or end == "both"
        )
        boxes.append(
            f'<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="{40 + i}" name="edge" hidden="{int(hide)}"/>'
            f'<p:cNvCxnSpPr><a:stCxn id="{10 + a}" idx="0"/><a:endCxn id="{10 + b}" idx="1"/></p:cNvCxnSpPr>'
            '<p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm><a:off x="800000" y="3200000"/><a:ext cx="1400000" cy="120000"/></a:xfrm>'
            '<a:prstGeom prst="line"><a:avLst/></a:prstGeom><a:ln><a:solidFill><a:srgbClr val="000000"/></a:solidFill>'
            f"{heads}</a:ln></p:spPr></p:cxnSp>"
        )
    return slides("".join(boxes))


def presentation(edges, end, decoration="Arrow"):
    frames = [box(label, (1 + i * 9, 6, 6, 2), more=f' draw:id="node{i}"') for i, label in enumerate(LABELS)]
    marker = " ".join(
        f'draw:marker-{side}="{decoration}"'
        for side, key in (("start", "head"), ("end", "tail"))
        if end in (key, "both")
    )
    styles = (
        STYLES
        + f'<style:style style:name="flow" style:family="graphic"><style:graphic-properties {marker}/></style:style>'
    )
    for a, b in edges:
        frames.append(
            f'<draw:connector draw:style-name="flow" draw:start-shape="node{a}" draw:end-shape="node{b}" svg:x1="2cm" svg:y1="9cm" svg:x2="5cm" svg:y2="11cm"/>'
        )
    return package("odp", deck(frames), styles, COMMON)


def legacy(edges, end):
    shapes, rules = [], []

    def form(identifier, connector):
        data = struct.pack("<II", identifier, 0xB00 if connector else 0xA00)
        return ppt_record(0xF00A, data, instance=32 if connector else 1, version=2)

    for i, label in enumerate(LABELS):
        box = ppt_holder(0xF00D, text_header(4), chars(label))
        shapes.append(
            ppt_holder(0xF004, form(1100 + i, False), anchor((200 + 1800 * i, 1800, 1300, 400)), box)
        )
    for i, (a, b) in enumerate(edges):
        props = [(key, 1) for key, side in ((0x01D0, "head"), (0x01D1, "tail")) if end in (side, "both")]
        shapes.append(ppt_holder(0xF004, form(1200 + i, True), anchor((400, 2400, 1000, 120)), fopt(props)))
        rules.append(
            ppt_record(0xF012, struct.pack("<6I", i + 1, 1100 + a, 1100 + b, 1200 + i, 0, 1), version=1)
        )
    tree = drawing(*shapes)[16:]
    geometry = ppt_holder(0x040C, ppt_holder(0xF002, tree, ppt_holder(0xF005, *rules)))
    atom = ppt_record(0x03EF, struct.pack("<I8sIIHH", 0, bytes(8), MASTER, 0, 1, 0), version=2)
    part = document([3], size=SIZE)
    master = ppt_holder(0x03F8, drawing())
    slide = ppt_holder(0x03EE, atom, geometry)
    stream = part + master + slide
    directory = len(stream)
    stream += ppt_record(0x1772, struct.pack("<4I", 1 | (3 << 20), 0, len(part), len(part + master)))
    edit = len(stream)
    stream += ppt_record(0x0FF5, struct.pack("<IHBBIIIIHH", SLIDE, 0, 0, 3, 0, directory, 1, 4, 1, 0))
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    return compound_file({"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")})


def order(raw, kind):
    doc = doctwill.load_bytes("process." + kind, raw)
    for label in LABELS:
        assert doc.content.count(label) == 1
    return sorted(LABELS, key=doc.content.index)


@pytest.mark.parametrize(("kind", "write"), [("pptx", powerpoint), ("odp", presentation), ("ppt", legacy)])
@pytest.mark.parametrize(
    ("edges", "end"), [(CHAIN, "tail"), ([(2, 0), (1, 2)], "head"), (CHAIN + [(1, 0)], "tail")]
)
def test_a_flow_or_cycle_follows_the_arrows_once(kind, write, edges, end):
    assert order(write(edges, end), kind) == ["Plan", "Assemble", "Deliver"]


@pytest.mark.parametrize(("kind", "write"), [("pptx", powerpoint), ("odp", presentation), ("ppt", legacy)])
def test_branching_or_undirected_connectors_leave_the_existing_order(kind, write):
    for edges, end in [
        (CHAIN, "none"),
        (CHAIN, "both"),
        ([(0, 2), (0, 1)], "tail"),
        ([(0, 2), (2, 9)], "tail"),
    ]:
        assert order(write(edges, end), kind) == LABELS


def test_hidden_connectors_do_not_change_the_order():
    assert order(powerpoint(CHAIN, "tail", True), "pptx") == LABELS


@pytest.mark.parametrize("place", ["left", "right", "before", "clear"])
def test_opaque_boxes_act_only_on_the_edge_they_cover(tmp_path, place):
    import io

    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from test_metafile_sight import FONT, everything
    from test_metafile_text import emf, picture, run, swapped

    file = Presentation()
    slide = file.slides.add_slide(file.slide_layouts[6])

    def cover():
        left = 0 if place == "left" else 1600000
        rect = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, left, 0, 1600000, 1600000)
        if place == "clear":
            rect.fill.background()
        else:
            rect.fill.solid()
            rect.fill.fore_color.rgb = RGBColor(255, 255, 255)
        rect.line.fill.background()

    if place == "before":
        cover()
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0, width=3200000, height=1600000)
    if place != "before":
        cover()
    buf = io.BytesIO()
    file.save(buf)
    drawing = emf(FONT, run(20, 20, "West"), run(200, 20, "East"))
    doc, texts, _ = everything(swapped(buf.getvalue(), [("emf", drawing)], "ppt"), tmp_path)
    for side, token in [("left", "West"), ("right", "East")]:
        if side == place:
            assert not any(token in text for text in texts)
        else:
            assert token in doc.content


@pytest.mark.parametrize("count", [1, 2])
def test_a_box_over_the_middle_of_a_picture_keeps_words_visible_on_both_sides(tmp_path, count):
    import io

    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from test_metafile_sight import FONT, everything
    from test_metafile_text import emf, picture, run, swapped

    file = Presentation()
    slide = file.slides.add_slide(file.slide_layouts[6])
    slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0, width=3200000, height=1600000)
    for top in [300000, 950000][:count]:
        rect = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, 950000, top, 1100000, 450000)
        rect.fill.solid()
        rect.fill.fore_color.rgb = RGBColor(225, 215, 195)
        rect.line.fill.background()
    buf = io.BytesIO()
    file.save(buf)
    vector = emf(
        FONT, run(10, 40, "West"), run(110, 40, "Upper"), run(225, 40, "East"), run(110, 110, "Lower")
    )
    doc, texts, _ = everything(swapped(buf.getvalue(), [("emf", vector)], "ppt"), tmp_path)
    assert "West" in doc.content and "East" in doc.content
    assert not any("Upper" in text for text in texts)
    if count == 2:
        assert not any("Lower" in text for text in texts)
    else:
        assert "Lower" in doc.content


@pytest.mark.parametrize("covered", [False, True])
def test_an_embedded_picture_can_use_its_authored_description_but_never_attachment_data(tmp_path, covered):
    from test_embedded_directory import workbook
    from test_package_xml import parts
    from test_part_bounds import pack
    from test_slide_sight import BOX, OVER, box, embedded

    description = "Pump head at normal pressure"
    frame = embedded(BOX).replace("name='t'", f"name='t' descr='{description}'")
    data = slides(shape("Top line", (20, 20, 900, 500)) + frame + (box(OVER) if covered else ""))
    files = parts(data)
    files["ppt/embeddings/Inner.xlsx"] = workbook("Private attachment")
    path = tmp_path / "pumps.pptx"
    path.write_bytes(pack(files))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert doc.metadata["embedded_packages_omitted"]
    for text in (doc.content, str(item.chunks)):
        assert (description in text) != covered
        assert "Private attachment" not in text


def test_a_round_end_decoration_does_not_direct_a_flow():
    assert order(presentation(CHAIN, "tail", "Circle"), "odp") == LABELS


def paired(kind, distant):
    if kind == "odp":
        from test_odp_slides import TITLE, spot
        from test_opendocument import row, table

        def grid(x, place):
            data = table(row("Site", "Value"), row(place, "54"), row("Hill", "9"))
            rect = spot((x, 9 if distant else 5, 12, 8))
            return f"<draw:frame {rect}>{data}</draw:frame>"

        items = [
            box("Report", (1, 0.5, 26, 1.5), "large", TITLE),
            box("West team", (1, 3, 12, 1.4), "bold"),
            box("East team", (15, 3, 12, 1.4), "bold"),
            grid(1, "Lake"),
            grid(15, "Bay"),
        ]
        return package("odp", deck(items), STYLES, COMMON)

    from test_ppt_order import HEAD, TITLE, text
    from test_ppt_order import deck as legacy_deck
    from test_ppt_outline import ppt_table_group

    def binary_grid(x, place):
        cells = [
            ((0, 0, 100, 50), "Site"),
            ((100, 0, 200, 50), "Value"),
            ((0, 50, 100, 100), place),
            ((100, 50, 200, 100), "54"),
        ]
        space = ppt_record(0xF009, struct.pack("<4i", 0, 0, 200, 100), version=1)
        frame = anchor((x, 2200 if distant else 1450, 2400, 1600))
        return ppt_table_group(cells, place=(space, frame))

    return legacy_deck(
        [
            text("Report", HEAD, TITLE),
            text("West team", (300, 900, 2400, 400)),
            text("East team", (3000, 900, 2400, 400)),
            binary_grid(300, "Lake"),
            binary_grid(3000, "Bay"),
        ]
    )


@pytest.mark.parametrize("kind", ["ppt", "odp"])
@pytest.mark.parametrize("distant", [False, True])
def test_each_pair_of_nearby_grid_captions_precedes_its_own_table(tmp_path, kind, distant):
    path = tmp_path / f"results.{kind}"
    path.write_bytes(paired(kind, distant))
    doc = doctwill.load(path)
    assert len(doc.tables) == 2
    (item,) = doctwill.ingest(path)
    expected = (
        ["West team", "East team", "Lake", "Bay"] if distant else ["West team", "Lake", "East team", "Bay"]
    )
    for text in (doc.content, "\n".join(p["text"] for p in item.chunks)):
        assert sorted(expected, key=text.index) == expected
        assert text.count("Lake") == 1 and text.count("Bay") == 1


@pytest.mark.parametrize("obscured", [False, True])
def test_a_box_over_a_cropped_picture_uses_original_image_coordinates(tmp_path, obscured):
    import io

    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from test_metafile_sight import FONT, everything
    from test_metafile_text import emf, picture, run, swapped

    file = Presentation()
    slide = file.slides.add_slide(file.slide_layouts[6])
    image = slide.shapes.add_picture(io.BytesIO(picture(3)), 0, 0, width=3200000, height=1600000)
    image.crop_left = 0.25
    if obscured:
        cover = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, 0, 0, 1600000, 1600000)
        cover.fill.solid()
        cover.fill.fore_color.rgb = RGBColor(225, 225, 225)
        cover.line.fill.background()
    buf = io.BytesIO()
    file.save(buf)
    # Visible source x is 80..320. Half of the frame reaches x=200.
    vector = emf(FONT, run(5, 25, "Trimmed"), run(166, 25, "Mid"), run(230, 25, "Open"))
    doc, texts, _ = everything(swapped(buf.getvalue(), [("emf", vector)], "ppt"), tmp_path)
    assert "Open" in doc.content and ("Mid" in doc.content) != obscured
    for text in texts:
        assert "Trimmed" not in text
        if obscured:
            assert "Mid" not in text


@pytest.mark.parametrize("change", ["unpainted", "two_markers", "duplicate_id"])
def test_an_unverified_connector_cannot_change_order(change):
    from test_slide_sight import replaced

    def alter(xml):
        if change == "unpainted":
            old = '<a:solidFill><a:srgbClr val="000000"/></a:solidFill>'
            new = "<a:noFill/>"
        elif change == "two_markers":
            old = '<a:tailEnd type="triangle"/>'
            new = old + '<a:tailEnd type="none"/>'
        else:
            old, new = 'id="11"', 'id="10"'
        assert old in xml
        return xml.replace(old, new, 1)

    raw = replaced(powerpoint(CHAIN, "tail"), "ppt/slides/slide1.xml", alter)
    assert order(raw, "pptx") == LABELS


@pytest.mark.parametrize(
    "label", ["Picture 12", "Description automatically generated", r"C:\Projects\private.xlsx"]
)
def test_non_descriptions_on_embedded_objects_stay_out(label):
    from test_slide_sight import BOX, embedded

    frame = embedded(BOX).replace("name='t'", f"name='t' descr='{label}'")
    doc = doctwill.load_bytes("example.pptx", slides(frame))
    assert label not in doc.content


@pytest.mark.parametrize("repeat", [False, True])
@pytest.mark.parametrize("kind", ["lines", "pdf"])
def test_an_opaque_cover_survives_clip_resets_and_duplicate_placements(tmp_path, repeat, kind):
    import io

    from pptx import Presentation
    from pptx.dml.color import RGBColor
    from pptx.enum.shapes import MSO_SHAPE
    from test_metafile_sight import COPY, FONT, everything, region
    from test_metafile_text import emf, multiformats, one_page_pdf, picture, run, swapped

    file = Presentation()
    for _ in range(2 if repeat else 1):
        slide = file.slides.add_slide(file.slide_layouts[6])
        slide.shapes.add_picture(io.BytesIO(picture(9)), 0, 0, width=3200000, height=1600000)
    rect = slide.shapes.add_shape(MSO_SHAPE.RECTANGLE, 0, 0, 1600000, 1600000)
    rect.fill.solid()
    rect.fill.fore_color.rgb = RGBColor(200, 220, 210)
    rect.line.fill.background()
    buf = io.BytesIO()
    file.save(buf)
    if kind == "lines":
        drawing = emf(FONT, region(COPY), run(20, 20, "Covered"), run(200, 20, "East"))
    else:
        drawing = emf(multiformats(one_page_pdf("Covered")))
    doc, texts, _ = everything(swapped(buf.getvalue(), [("emf", drawing)], "ppt"), tmp_path)
    assert all("Covered" not in text for text in texts)
    assert any("may be hidden" in warning for warning in doc.warnings)
    if kind == "lines":
        assert doc.content.count("East") == 1


@pytest.mark.parametrize("alteration", ["link", "hidden", "zero", "duplicate"])
def test_an_ambiguous_or_invisible_ole_frame_cannot_supply_a_caption(alteration):
    from test_slide_sight import BOX, embedded, picture

    frame = embedded(BOX).replace("name='t'", "name='t' descr='Internal rates'")
    if alteration == "link":
        frame = frame.replace("<p:embed/>", "<p:link/>")
    elif alteration == "hidden":
        frame = frame.replace("name='x'", "name='x' hidden='1'")
    elif alteration == "zero":
        frame = frame.replace("<p:oleObj ", "<p:oleObj imgH='0' ")
    else:
        frame = picture((1000, 500, 1000, 1000), number=5) + frame
    doc = doctwill.load_bytes("finance.pptx", slides(frame))
    assert "Internal rates" not in doc.content


@pytest.mark.parametrize("style", ['svg:stroke-opacity="0%"', 'draw:stroke="none"'])
def test_an_invisible_open_document_line_cannot_direct_a_flow(style):
    from test_slide_sight import replaced

    def invisible(xml):
        return xml.replace('draw:marker-end="Arrow"', f'draw:marker-end="Arrow" {style}')

    raw = replaced(presentation(CHAIN, "tail"), "content.xml", invisible)
    assert order(raw, "odp") == LABELS
