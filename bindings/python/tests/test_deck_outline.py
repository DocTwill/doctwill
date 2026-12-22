"""The slide graph reads the parts of a deck without what it never looks at. The rest is as it was."""

import ast
import inspect
import io
import random
import zipfile
from xml.etree import ElementTree as ET

import pytest
from doctwill import _deck
from doctwill._native import _DeckArchive

A = "http://schemas.openxmlformats.org/drawingml/2006/main"
P = "http://schemas.openxmlformats.org/presentationml/2006/main"
MC = "http://schemas.openxmlformats.org/markup-compatibility/2006"
GONE = {
    A: "bodyPr custGeom effectLst endParaRPr extLst gradFill graphic ln lstStyle pPr prstGeom rPr solidFill",
    P: "bg clrMap clrMapOvr custDataLst extLst style timing transition txStyles",
    MC: "AlternateContent",
}
GONE = {f"{{{space}}}{name}" for space, names in GONE.items() for name in names.split()}
SHAPES = {"sp", "grpSp", "graphicFrame", "cxnSp", "pic", "contentPart"}
SPACES = f'xmlns:a="{A}" xmlns:p="{P}" xmlns:mc="{MC}"'

SLIDE = f"""<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<p:sld {SPACES} xmlns:r="urn:r" show="1"><p:cSld><p:bg><p:bgPr><a:solidFill/></p:bgPr></p:bg><p:spTree>
<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/>
<p:sp><p:nvSpPr><p:cNvPr id="4" name='a "b"' descr="1 &lt; 2 &#x4e00;&#10;"/><p:cNvSpPr/><p:nvPr><p:ph idx="1"/></p:nvPr></p:nvSpPr>
<p:spPr><a:xfrm rot="60000"><a:off x="12700" y="0"/><a:ext cx="25400" cy="1"/></a:xfrm><a:custGeom><a:pathLst/></a:custGeom></p:spPr>
<p:style><a:lnRef idx="1"/></p:style><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:pPr lvl="1"/><a:r><a:rPr lang="en"><a:solidFill/></a:rPr>
<a:t>Pump &amp; valve <!----></a:t></a:r><a:br><a:rPr/></a:br><a:endParaRPr/></a:p></p:txBody></p:sp>
<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="6" name="c"/><p:cNvCxnSpPr><a:stCxn id="4" idx="0"/><a:endCxn id="4" idx="1"/></p:cNvCxnSpPr>
<p:nvPr/></p:nvCxnSpPr><p:spPr><a:ln w="1"/></p:spPr></p:cxnSp><mc:AlternateContent><mc:Choice Requires="p14"/></mc:AlternateContent>
</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr><p:timing><p:tnLst/></p:timing></p:sld>
""".replace("<!---->", "")


def outlines(parts):
    """What is left of each part, or None where a parser has to see it whole."""
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as package:
        for i, part in enumerate(parts):
            package.writestr(f"{i}.xml", part)
    archive = _DeckArchive(data.getvalue())
    for i, part in enumerate(parts):
        found = archive.read_outline(f"{i}.xml", 1 << 26)
        assert found is None or found[0] == len(part)
        yield None if found is None else found[1]


def pruned(root):
    """The tree of the whole part without the same elements."""
    todo = [(root, False)]
    while todo:
        element, whole = todo.pop()
        name = element.tag.rpartition("}")[2]
        last = None
        for i, child in enumerate(list(element)):
            stays = whole or name == "t" or (name in SHAPES and i == 0)
            if child.tag in GONE and not stays:
                element.remove(child)
                if last is None:
                    element.text = (element.text or "") + (child.tail or "")
                else:
                    last.tail = (last.tail or "") + (child.tail or "")
            else:
                last = child
                todo.append((child, False))
    return root


def alike(a, b):
    todo = [(a, b)]
    while todo:
        a, b = todo.pop()
        if (a.tag, a.attrib, a.text or "", a.tail or "", len(a)) != (
            b.tag,
            b.attrib,
            b.text or "",
            b.tail or "",
            len(b),
        ):
            return False
        todo += zip(a, b, strict=True)
    return True


def test_only_what_no_shape_is_asked_for_is_left_out():
    slide = SLIDE.encode()
    (left,) = outlines([slide])
    assert alike(ET.fromstring(left), pruned(ET.fromstring(slide)))
    for name in (b"timing", b"custGeom", b"rPr", b"bodyPr", b"p:bg", b"p:style", b"AlternateContent>"):
        assert name in slide and name not in left
    for name in (b"stCxn", b"endCxn", b"p:ph", b"a:xfrm", b"&#x4e00;", b"Pump &amp; valve", b"<a:br>"):
        assert name in left


def test_the_deck_reader_asks_for_nothing_that_is_left_out():
    """Whoever makes `_deck.py` ask for one of these elements takes it from the list in `outline.rs`."""
    tree = ast.parse(inspect.getsource(_deck))
    notes = {id(node.value) for node in ast.walk(tree) if isinstance(node, ast.Expr)}
    texts = [
        node.value
        for node in ast.walk(tree)
        if isinstance(node, ast.Constant) and isinstance(node.value, str) and id(node) not in notes
    ]
    asked = {name for text in texts for name in text.replace("}", "/").split("/")}
    assert {"sldIdLst", "videoFile", "stCxn", "xfrm"} <= asked
    assert not asked & {name.rpartition("}")[2] for name in GONE}


@pytest.mark.parametrize(
    "part",
    [
        "<a xmlns:p='u'><p:b></p:c></a>",
        "<a><p:b/></a>",
        "<a b='1' b='2'/>",
        "<a xmlns:p='u' xmlns:q='u' p:b='1' q:b='2'/>",
        "<a b='1'c='2'/>",
        "<a b='<'/>",
        "<a b=1/>",
        "<a>&nbsp;</a>",
        "<a>&</a>",
        "<a>&#0;</a>",
        "<a>&#xD800;</a>",
        "<a>&#xFFFE;</a>",
        "<a>&#x110000;</a>",
        "<a>]]></a>",
        "<a>\x01</a>",
        "<a>\ufffe</a>",
        "<a/><a/>",
        "<a/>text",
        "text<a/>",
        "<a>",
        "",
        " <?xml version='1.0'?><a/>",
        "<?xml encoding='UTF-8'?><a/>",
        "<?xml version='1.0' standalone='maybe'?><a/>",
        "<a xmlns:xml='u'/>",
        "<a xmlns:p=''/>",
        "<a xmlns:p='http://www.w3.org/2000/xmlns/'/>",
        "<1a/>",
        "<a:b:c xmlns:a='u'/>",
        "<!DOCTYPE a><a/>",
        # Well formed, but not in the plain form.
        "<a><!-- c --></a>",
        "<a><![CDATA[x]]></a>",
        "<a><?pi?></a>",
        "<\u00e9/>",
        "<" + "a><" * 200 + "a/" + "></a" * 200 + ">",
        # A connector may say what it joins wherever it likes.
        f"<p:cxnSp {SPACES}><p:nvPr/><p:style><a:stCxn id='1'/></p:style></p:cxnSp>",
    ],
)
def test_a_parser_sees_every_part_that_is_not_plain(part):
    assert list(outlines([part.encode("utf-8", "surrogatepass")])) == [None]


@pytest.mark.parametrize(
    "part",
    [
        "\ufeff<a/>",
        "<?xml version='1.0' encoding='utf-8' standalone='no' ?>\n<a />\n",
        "<?xml version='1.0'?><a/>",
        "<a b='>' c=\"'\" xml:space='preserve'>] ]> &quot;&#9;</a>",
        "<a xmlns='u'><b xmlns=''/></a>",
        "<a xmlns:p='u' p:b='1' b='2'/>",
    ],
)
def test_every_plain_part_is_taken(part):
    part = part.encode()
    (left,) = outlines([part])
    assert left == part and alike(ET.fromstring(left), ET.fromstring(part))


def test_what_a_parser_refuses_is_never_taken():
    rng = random.Random(77123)
    pieces = [
        *"<>/=\"'& :;#x]![-?\t\n\x00a1é",
        *(
            "<a:t>",
            "</a:t>",
            "<a:rPr/>",
            "<a:pPr>",
            "</a:pPr>",
            "<p:sp>",
            "</p:sp>",
            "<p:extLst/>",
            "<a:stCxn/>",
            "]]>",
        ),
        *(
            "&amp;",
            "&#x41;",
            "&#1;",
            "&lt",
            " a:b='1'",
            ' b="2"',
            " xmlns:q='u'",
            " xmlns:a='u'",
            "<q:x/>",
            "<!--",
            "-->",
        ),
        *(
            f' xmlns:q="{A}"',
            "<q:rPr/>",
            "</p:spTree>",
            "<p:style>",
            "</p:style>",
            "<a:solidFill><a:srgbClr val='1'/></a:solidFill>",
        ),
    ]
    tags = [i for i, c in enumerate(SLIDE) if c in "<>"]
    parts = []
    for _ in range(6000):
        part = SLIDE
        for _ in range(rng.choice((1, 1, 1, 2, 3))):
            at = rng.choice(tags) + rng.randrange(2) if rng.random() < 0.6 else rng.randrange(len(part))
            until = at + rng.choice((0, 0, 1, 1, 2, 9, 40))
            part = part[:at] + rng.choice(("", *pieces)) + part[until:]
        parts.append(part.encode())
    taken = 0
    for part, left in zip(parts, outlines(parts), strict=True):
        if left is not None:
            taken += 1
            assert alike(ET.fromstring(left), pruned(ET.fromstring(part))), part
    assert 300 < taken < 5700


def test_a_deck_reads_the_same_with_and_without_outlines(monkeypatch):
    rels = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
    link = '<Relationship Id="{}" Type="{}{}" Target="{}"/>'
    space = 'xmlns="http://schemas.openxmlformats.org/package/2006/relationships"'
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as deck:
        deck.writestr(
            "_rels/.rels",
            f"<Relationships {space}>{link.format('a', rels, 'officeDocument', 'ppt/p.xml')}</Relationships>",
        )
        listed = '<p:sldIdLst><p:sldId id="256" r:id="s"/></p:sldIdLst><p:extLst/>'
        deck.writestr(
            "ppt/p.xml", f'<p:presentation {SPACES} xmlns:r="{rels[:-1]}">{listed}</p:presentation>'
        )
        deck.writestr(
            "ppt/_rels/p.xml.rels",
            f"<Relationships {space}>{link.format('s', rels, 'slide', 's.xml')}</Relationships>",
        )
        deck.writestr("ppt/s.xml", SLIDE)

    def read():
        (slide,) = _deck.Presentation(io.BytesIO(data.getvalue())).slides
        spent = slide._package._spent
        assert slide.show == "1"
        return spent, [
            (s.shape_id, s.bounds(), s.rotation, s.description, s.text, s.is_picture, s.is_line and s.ends)
            for s in slide.shapes
        ]

    found = read()
    assert found[1][0][4] == "Pump & valve \v"
    # The same through ElementTree: from what the outline leaves, then from the whole part.
    parts = []
    outline = _deck._Package._outline
    monkeypatch.setattr(_deck._Package, "shapes", lambda self, name: None)
    monkeypatch.setattr(
        _deck._Package, "_outline", lambda self, name: parts.append(name) or outline(self, name)
    )
    assert read() == found and "ppt/s.xml" in parts
    monkeypatch.setattr(_deck._Package, "_outline", lambda self, name: None)
    assert read() == found
