"""The order, positions and group transforms of shapes must survive paragraph and list conversion."""

import doctwill
from test_office_text import deck, group, replaced, shape
from test_one_install import write_deck
from test_passage_parity import diagram


def spans(path):
    (item,) = doctwill.ingest(path)
    assert not any("Layout unavailable" in w for w in item.warnings)
    for packet in item.chunks:
        for where in packet["evidence"]:
            start, end = where["span"]
            yield packet["text"][start:end], where


def box(number, words, x, y, **options):
    return shape(words, (x, y, 127, 127), **options).replace('id="2"', f'id="{number}"')


def test_same_word_in_two_shapes_and_two_paragraphs(tmp_path):
    a = box(4, "Entrée\nValve\nEntrée", 127, 127)
    b = box(9, "Entrée\nValve\nEntrée", 508, 127)
    title = box(7, "Flow\nMap", 127, 0, kind="title")
    hidden = box(11, "Entrée", 254, 127, hidden=True)
    path = tmp_path / "places.pptx"
    # The second slide lists the shape on the right first.
    path.write_bytes(deck(a + hidden + b + title, b + a))
    shown = list(spans(path))
    assert [(text, ref["slide"], ref["shape"]) for text, ref in shown] == [
        (text, slide, id_)
        for slide in (1, 2)
        for id_ in (4, 9)
        for text in ["Entrée", "Valve", "Entrée"]
    ]
    for _, ref in shown:
        x = 10 if ref["shape"] == 4 else 40
        assert ref["bbox_pt"] == [x, 10, x + 10, 20]
    assert doctwill.load(path).metadata["block_shapes"] == [7, 4, 4, 4, 9, 9, 9, 4, 4, 4, 9, 9, 9]


def test_scaled_group_child_paragraphs_and_numbered_list(tmp_path):
    entry = '<a:p><a:pPr><a:buAutoNum type="arabicPeriod"/></a:pPr><a:r><a:t>{}</a:t></a:r></a:p>'.format
    body = "<a:p><a:r><a:t>動作</a:t></a:r></a:p>" + entry("Open") + entry("Close")
    child = box(4, "", 127, 254, paragraphs=body)
    shapes = group(child).replace(
        "<p:grpSpPr/>",
        '<p:grpSpPr><a:xfrm><a:off x="127000" y="254000"/><a:ext cx="508000" cy="762000"/>'
        '<a:chOff x="127000" y="127000"/><a:chExt cx="254000" cy="254000"/></a:xfrm></p:grpSpPr>',
    )
    path = tmp_path / "transform.pptx"
    path.write_bytes(deck(shapes))
    parts = list(spans(path))
    assert [text for text, _ in parts] == ["動作", "1. Open\n2. Close"]
    for _, ref in parts:
        assert ref["groups"] == [3] and ref["shape"] == 4
        assert ref["bbox_pt"] == [10, 50, 30, 80]


def test_a_group_is_one_shape_among_the_shapes_beside_it(tmp_path):
    words = ["Total", "Pumps", "Valves", "Seals", "Tanks"]
    column = [box(10 + i, text, 0, 300 * i) for i, text in enumerate(words)]
    # The places in the group are of its own scale. By them "12 %" would stand below the valves.
    pair = group(box(20, "12 %", 0, 700), box(21, "net", 0, 100)).replace(
        "<p:grpSpPr/>",
        '<p:grpSpPr><a:xfrm><a:off x="0" y="450000"/><a:ext cx="127000" cy="127000"/>'
        '<a:chOff x="0" y="100000"/><a:chExt cx="127000" cy="727000"/></a:xfrm></p:grpSpPr>',
    )
    path = tmp_path / "group.pptx"
    path.write_bytes(deck("".join([*reversed(column[2:]), pair, *reversed(column[:2])])))
    shown = ["Total", "Pumps", "net", "12 %", "Valves", "Seals", "Tanks"]
    assert doctwill.load(path).content.split("\n\n") == shown
    assert [(text, ref["shape"]) for text, ref in spans(path)] == list(
        zip(shown, [10, 11, 21, 20, 12, 13, 14], strict=True)
    )


def test_the_place_a_body_takes_from_its_layout(tmp_path):
    body = shape("Start\nFinish", kind="body")
    layout = box(8, "Prompt", 127, 381, kind="body")
    path = tmp_path / "layout.pptx"
    data = deck(body, body)
    path.write_bytes(
        replaced(
            data,
            "ppt/slideLayouts/slideLayout1.xml",
            lambda xml: xml.replace("</p:spTree>", layout + "</p:spTree>"),
        )
    )
    parts = list(spans(path))
    assert len(parts) == 4 and [ref["slide"] for _, ref in parts] == [1, 1, 2, 2]
    assert all(ref["bbox_pt"] == [10, 30, 20, 40] and ref["shape"] == 2 for _, ref in parts)


def test_all_nodes_of_smartart_cite_their_own_frame(tmp_path):
    data = replaced(
        diagram(),
        "ppt/slides/slide1.xml",
        lambda x: x.replace(
            "<p:xfrm/>", '<p:xfrm><a:off x="127000" y="127000"/><a:ext cx="381000" cy="508000"/></p:xfrm>'
        ),
    )
    path = tmp_path / "diagram.pptx"
    path.write_bytes(data)
    parts = list(spans(path))
    assert len(parts) == 2 and "Pumpe" in parts[0][0] and "入口" in parts[1][0]
    assert all(ref["shape"] == 9 and ref["bbox_pt"] == [10, 10, 40, 50] for _, ref in parts)


def test_a_table_and_each_chart_keep_their_rectangle(tmp_path):
    path = tmp_path / "deck.pptx"
    write_deck(path)
    (item,) = doctwill.ingest(path)
    # A merged table uses cell addresses in its text, so it has no literal
    # span in the layout block. Its evidence must still locate the table.
    refs = [ref for packet in item.chunks for ref in packet["evidence"]]
    lookup = {ref["shape"]: ref["bbox_pt"] for ref in refs if ref["type"] != "notes"}
    assert lookup[10] == [72, 252, 504, 324]
    # The speaker note is no shape of the slide: it cites the notes of its slide.
    assert [(ref["slide"], "shape" in ref) for ref in refs if ref["type"] == "notes"] == [(1, False)]
    for n, x in enumerate([72, 288, 504], 11):
        assert lookup[n][:2] == [x, 360]


def test_reused_id_is_no_basis_for_a_place(tmp_path):
    path = tmp_path / "ambiguous.pptx"
    path.write_bytes(deck(box(5, "Label", 127, 0) + box(5, "Label", 254, 0) + box(9, "Known", 381, 0)))
    first, second, last = list(spans(path))
    assert first[0] == second[0] == "Label"
    assert not any("bbox_pt" in where for _, where in [first, second])
    assert last[1]["shape"] == 9 and last[1]["bbox_pt"] == [30, 0, 40, 10]
