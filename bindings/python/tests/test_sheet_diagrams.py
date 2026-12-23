"""The text of a diagram (SmartArt) on a worksheet is text of the sheet, in the order in which the diagram is read. A
hidden one is counted and not told. The workbooks are built here; HIDDEN marks what nobody sees in Excel."""

import io
import time
import zipfile

import doctwill
import pytest
from test_hidden_pictures import HIDDEN_ROWS, RELATIONSHIP, group, one_cell, relationships, two_cell
from test_sheet_shapes import book, box, hidden, passages, told

DGM = "http://schemas.openxmlformats.org/drawingml/2006/diagram"
MAIN = "http://schemas.openxmlformats.org/drawingml/2006/main"


def frame(number, hide=False):
    """The place of the diagram whose text stands in part `number`."""
    flag = ' hidden="1"' if hide else ""
    return (
        f'<xdr:graphicFrame macro=""><xdr:nvGraphicFramePr><xdr:cNvPr id="{number}" name="NAME-OF-SHAPE"{flag}/>'
        '<xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/></xdr:xfrm>'
        f'<a:graphic><a:graphicData uri="{DGM}"><dgm:relIds xmlns:dgm="{DGM}" xmlns:r="{RELATIONSHIP}" '
        f'r:dm="rId{number}1" r:lo="rId{number}2" r:qs="rId{number}3" r:cs="rId{number}4"/></a:graphicData></a:graphic>'
        "</xdr:graphicFrame>"
    )


def data(points, below):
    """The part with the text of a diagram: `points` have an id and paragraphs, `below` says what hangs where."""

    def point(name, paragraphs):
        lines = "".join(
            f"<a:p>{''.join(f'<a:r><a:rPr/><a:t>{piece}</a:t></a:r>' for piece in pieces)}</a:p>"
            for pieces in paragraphs
        )
        return f'<dgm:pt modelId="{name}"><dgm:prSet/><dgm:spPr/><dgm:t><a:bodyPr/><a:lstStyle/>{lines}</dgm:t></dgm:pt>'

    ties = "".join(
        f'<dgm:cxn modelId="c{n}" srcId="{upper}" destId="{lower}" srcOrd="{n}" destOrd="0"/>'
        for n, (upper, lower) in enumerate(below)
    )
    return (
        f'<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{MAIN}"><dgm:ptLst><dgm:pt modelId="top" type="doc"/>'
        f"{''.join(point(*one) for one in points)}</dgm:ptLst><dgm:cxnLst>{ties}</dgm:cxnLst></dgm:dataModel>"
    )


def workbook(anchors, parts, **options):
    """The workbook of the other tests, with these parts for the diagrams of its drawing."""
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(book(anchors, **options))) as old, zipfile.ZipFile(out, "w") as new:
        for name in old.namelist():
            new.writestr(name, old.read(name))
        links = [(f"rId{n}1", "diagramData", f"../diagrams/data{n}.xml") for n in parts]
        new.writestr("xl/drawings/_rels/drawing1.xml.rels", relationships(links))
        for n, xml in parts.items():
            if xml is not None:
                new.writestr(f"xl/diagrams/data{n}.xml", xml)
    return out.getvalue()


STEPS = data(
    # The file has them in another order than the diagram.
    [
        ("b", [["Weigh the ", "sample"]]),
        ("a", [["Take a sample"], ["from each boat"]]),
        ("a1", [["Label it"]]),
    ],
    [("top", "a"), ("a", "a1"), ("top", "b")],
)


@pytest.mark.parametrize("fmt", ["xlsx", "xlsm"])
def test_a_diagram_is_read_in_its_own_order_and_place(tmp_path, fmt):
    anchors = [two_cell((9, 1), (20, 6), frame(1)), one_cell(4, 2, box("Read me first"))]
    made = workbook(anchors, {1: STEPS}, fmt=fmt)
    doc = doctwill.load_bytes(f"book.{fmt}", made)
    lines = ["Take a sample", "from each boat", "Label it", "Weigh the sample"]
    assert told(doc) == [(5, 3, "Read me first"), *((10, 2, line) for line in lines)]
    assert not doc.warnings and not hidden(doc) and "NAME-OF" not in doc.content
    (chunk,) = [chunk for chunk in passages(tmp_path, made, fmt).chunks if chunk["kind"] == "text"]
    assert all(line in chunk["text"] for line in lines)
    assert any(cite.get("cell") == "B10" for cite in chunk["evidence"])


def test_a_hidden_diagram_is_counted_and_not_told(tmp_path):
    secret = data([("a", [["HIDDEN words"]])], [("top", "a")])
    anchors = [
        one_cell(1, 5, frame(1, hide=True)),
        two_cell((4, 1), (5, 2), frame(2)),
        one_cell(12, 5, group(frame(3))),
        one_cell(20, 1, frame(4)),
    ]
    parts = {1: secret, 2: secret, 3: secret, 4: STEPS}
    made = workbook(anchors, parts, extra="", rows=HIDDEN_ROWS)
    doc = doctwill.load_bytes("book.xlsx", made)
    assert "HIDDEN" not in doc.content and "Label it" in doc.content
    assert hidden(doc) == 3
    assert not any("HIDDEN" in chunk["text"] for chunk in passages(tmp_path, made).chunks)


def test_a_diagram_that_cannot_be_read_costs_a_warning_and_nothing_else():
    anchors = [
        one_cell(3, 1, frame(1)),
        one_cell(9, 1, frame(2)),
        one_cell(12, 1, frame(3)),
        one_cell(15, 1, box("Below")),
    ]
    made = workbook(anchors, {1: "<dgm:dataModel", 2: None, 3: STEPS})
    doc = doctwill.load_bytes("book.xlsx", made)
    assert "Label it" in doc.content and "Below" in doc.content and "| Pump | 7 |" in doc.content
    assert [warning for warning in doc.warnings if "data1.xml" in warning]
    assert [warning for warning in doc.warnings if "data2.xml" in warning]


def test_the_same_text_is_told_once_and_very_many_points_take_no_time():
    many = data(
        [(f"p{n}", [[f"step {n}"]]) for n in range(20_000)], [("top", f"p{n}") for n in range(20_000)]
    )
    made = workbook([one_cell(n, 1, frame(1)) for n in range(300)], {1: many})
    start = time.perf_counter()
    doc = doctwill.load_bytes("book.xlsx", made)
    assert time.perf_counter() - start < 5
    assert doc.content.count("step 19999") == 1
