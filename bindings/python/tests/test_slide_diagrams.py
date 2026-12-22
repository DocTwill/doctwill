"""The lines of a SmartArt diagram stand below the ones that they belong to."""

import re

import doctwill
from test_office_text import block_text, read, replaced
from test_passage_parity import diagram

MARK = '<a:rPr><a:latin typeface="Wingdings"/></a:rPr>'


def point(name, *lines, kind="node", look=""):
    lines = "".join(f"<a:p>{f'<a:r>{look}<a:t>{line}</a:t></a:r>' if line else ''}</a:p>" for line in lines)
    return f'<dgm:pt modelId="{name}" type="{kind}"><dgm:t><a:bodyPr/>{lines}</dgm:t></dgm:pt>'


def tree(points, links):
    """A slide whose diagram has these points. `links` names what hangs below each one, in the order that shows."""
    lines = (
        f'<dgm:cxn modelId="{above}-{name}" srcId="{above}" destId="{name}" srcOrd="{n}" destOrd="0"/>'
        for above, below in links.items()
        for n, name in enumerate(below)
    )
    model = f"<dgm:ptLst>{''.join(points)}</dgm:ptLst><dgm:cxnLst>{''.join(lines)}</dgm:cxnLst>"
    return replaced(
        diagram(),
        "ppt/diagrams/data1.xml",
        lambda xml: re.sub(r"<dgm:ptLst>.*</dgm:ptLst>", lambda _: model, xml),
    )


# The file lists the points in the order in which they were made.
POINTS = [
    point("all", kind="doc"),
    point("line", "Line 1"),
    point("works", "Works"),
    point("staff", "Staff", "two shifts"),
    point("sales", "Sales"),
    point("blank", ""),
    point("quality", "Quality"),
    point("done", "\u00fc", look=MARK),
    point("then", "leads to", kind="sibTrans"),
]
LINKS = {
    "all": ["works", "sales", "blank"],
    "works": ["staff", "line"],
    "staff": ["done"],
    "blank": ["quality"],
}
SHOWN = """- Works
  - Staff  
two shifts
    - ✓
  - Line 1
- Sales
- Quality

leads to"""


def blocks(doc):
    """The text and the shape of each block below the title."""
    texts = [block_text(doc, block) for block in doc.blocks]
    return list(zip(texts, doc.metadata["block_shapes"], strict=True))[1:]


def test_the_lines_of_a_diagram_stand_below_the_ones_they_belong_to(tmp_path):
    path = tmp_path / "works.pptx"
    path.write_bytes(tree(POINTS, LINKS))
    doc = doctwill.load(path)
    outline, between = SHOWN.split("\n\n")
    assert blocks(doc) == [(outline, 9), (between, 9)] and not doc.warnings
    (passage,) = doctwill.convert(path, to="chunks")
    lines = [line.rstrip() for line in SHOWN.split("\n") if line]
    assert [line.rstrip() for line in passage["text"].split("\n")][1:] == lines


def test_a_diagram_without_levels_stays_as_it_is():
    # Nothing shows that an empty point hangs below another one.
    links = {"all": ["works", "sales", "blank"], "blank": ["quality", "line"], "works": ["empty"]}
    flat = read(tree([*POINTS, point("empty", " ")], links), "a.pptx")
    assert [text for text, _ in blocks(flat)][:4] == ["Works", "Sales", "Quality", "Line 1"]


def test_each_diagram_has_a_list_of_its_own():
    def twice(xml):
        frame = re.search(r"<p:graphicFrame>.*</p:graphicFrame>", xml)[0]
        return xml.replace(frame, frame + frame.replace('id="9"', 'id="10"'))

    links = {"all": ["works"], "works": ["line"]}
    doc = read(replaced(tree(POINTS[:3], links), "ppt/slides/slide1.xml", twice), "a.pptx")
    assert blocks(doc) == [("- Works\n  - Line 1", 9), ("- Works\n  - Line 1", 10)]
