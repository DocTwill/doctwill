"""The shapes of a deck are read natively, and are what ElementTree makes of the same part."""

import io
import random
import zipfile

import pytest
from doctwill import _deck
from test_deck_outline import SPACES, A, P
from test_office_text import deck, group, picture, shape

R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships"
FRAME = '<a:xfrm rot="-60000"><a:off x="12700" y="-5"/><a:ext cx="25400" cy="1"/>{}</a:xfrm>'
GROUP = FRAME.format('<a:chOff x="1"/><a:chExt cx="7" cy="9"/>')


def part(shapes, show=' show="0"'):
    return (
        f'<?xml version="1.0" encoding="UTF-8"?>\n<p:sld {SPACES} xmlns:r="{R}"{show}><p:cSld><p:spTree>'
        f'<p:nvGrpSpPr><p:cNvPr id="1" name=""/></p:nvGrpSpPr><p:grpSpPr/>{shapes}</p:spTree></p:cSld></p:sld>'
    )


def named(kind, number, more="", mark=""):
    return f'<p:nv{kind}Pr><p:cNvPr id="{number}" name="n"{more}/><p:cNv{kind}Pr/><p:nvPr>{mark}</p:nvPr></p:nv{kind}Pr>'


SHAPES = f"""
<p:sp>{named("Sp", 4, ' descr="1 &lt; 2 &#x4e00;&#10;x"', '<p:ph type="body" idx="7"/>')}<p:spPr/>
<p:txBody><a:bodyPr/><a:p><a:r><a:t>Pump &amp; valve </a:t></a:r><a:br/><a:fld><a:t>7</a:t></a:fld></a:p><a:p/></p:txBody></p:sp>
<p:grpSp>{named("GrpSp", 5, ' hidden="1"')}<p:grpSpPr>{GROUP}</p:grpSpPr>
<p:sp>{named("Sp", 6, mark="<p:ph/>")}<p:spPr>{FRAME.format("")}</p:spPr><p:txBody><a:p><a:r><a:t>In
it</a:t></a:r></a:p></p:txBody></p:sp>
<p:grpSp>{named("GrpSp", 7)}<p:grpSpPr/><p:pic>{named("Pic", 8, ' descr="Pump" hidden="true"')}<p:blipFill><a:blip r:embed="rId3"/></p:blipFill></p:pic></p:grpSp></p:grpSp>
<p:pic>{named("Pic", 9, mark='<a:videoFile r:link="rId1"/>')}<p:blipFill><a:blip/></p:blipFill><p:spPr>{FRAME.format("")}</p:spPr></p:pic>
<p:pic>{named("Pic", 10, mark='<p:ph type="pic"/>')}</p:pic>
<p:graphicFrame>{named("GraphicFrame", 11)}<p:xfrm><a:off x="1" y="2"/><a:ext cx="3" cy="4"/></p:xfrm></p:graphicFrame>
<p:cxnSp><p:nvCxnSpPr><p:cNvPr id="12"/><p:cNvCxnSpPr><a:stCxn id="4" idx="0"/><a:endCxn id="6" idx="1"/></p:cNvCxnSpPr><p:nvPr/></p:nvCxnSpPr></p:cxnSp>
<p:contentPart><p:nvContentPartPr/><p:xfrm><a:off x="8"/></p:xfrm></p:contentPart><p:sp/><p:other/><a:sp/>
""".replace("\n<", "<")


def slide(xml, native=True):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as package:
        package.writestr("s.xml", xml)
    package = _deck._Package(io.BytesIO(data.getvalue()))
    if not native:
        package.shapes = lambda name: None
    return _deck.Slide(package, "s.xml")


def told(shapes):
    """All that the slide graph asks of the shapes, and of those in them."""
    return [
        (
            (s.shape_id, s.hidden, s.description, s.bounds(), s.rotation, s.child_frame),
            (s.is_group, s.is_picture, s.is_line, s.has_text_frame),
            s.ends if s.is_line else None,
            s.text,
            told(s.shapes) if s.is_group else None,
        )
        for s in shapes
    ]


def test_every_kind_of_shape_is_as_elementtree_gives_it():
    read = slide(part(SHAPES))
    found = told(read.shapes)
    assert read._element is None
    assert [s[0][0] for s in found] == [4, 5, 9, 10, 11, 12, 0, 0]
    assert found[0][0][2] == "1 < 2 一\nx" and found[0][3] == "Pump & valve \v7\n"
    assert found[1][0][4:] == (359.0, (1, 0, 7, 9)) and found[1][4][0][3] == "In\nit"
    assert [s[1][1] for s in found] == [False] * 8 and found[1][4][1][4][0][1][1]
    assert found[5][2] == (4, 6) and found[6][0][3] == [8, 0, 0, 0]
    other = slide(part(SHAPES), native=False)
    assert other._element is not None and other.show == read.show == "0"
    assert told(other.shapes) == found
    assert slide(part("", "")).show == slide(part("", ""), native=False).show == "1"


STRICT = "http://purl.oclc.org/ooxml/"
EDITIONS = [
    (P, f"{STRICT}presentationml/main"),
    (A, f"{STRICT}drawingml/main"),
    (R, f"{STRICT}officeDocument/relationships"),
]


def strict(xml, editions=EDITIONS):
    """The same part in the names of the strict edition of the standard, or in some of them."""
    for old, new in editions:
        xml = xml.replace(old, new)
    return xml


@pytest.mark.parametrize(
    "editions", [EDITIONS, EDITIONS[:1], EDITIONS[1:2], EDITIONS[2:], EDITIONS[:2], EDITIONS[1:]]
)
def test_the_strict_edition_of_the_standard_names_the_same_shapes(editions):
    xml = strict(part(SHAPES), editions)
    assert STRICT in xml
    read, other = slide(xml), slide(xml, native=False)
    assert read._element is None and other._element is not None
    assert (read.show, told(read.shapes)) == (other.show, told(other.shapes))
    whole = slide(part(SHAPES))
    assert (read.show, told(read.shapes)) == (whole.show, told(whole.shapes))


@pytest.mark.parametrize(
    ("old", "new"),
    [
        ('x="8"', 'x="2.5in"'),
        ('x="8"', 'x=" 8 "'),
        ('id="12"', 'id="1_2"'),
        ('idx="7"', 'idx=""'),
        ('cx="7"', 'cx="99999999999999999999"'),
        ('rot="-60000"', 'rot="1.0"'),
        ('<a:stCxn id="4"', "<a:stCxn"),
        ("<p:other/>", "<p:other><![CDATA[x]]></p:other>"),
        ("<p:other/>", "<p:other>"),
    ],
)
def test_a_part_that_python_reads_in_its_own_way_is_left_to_it(old, new):
    xml = part(SHAPES.replace(old, new, 1))
    assert xml != part(SHAPES)

    def answer(native):
        try:
            return told(slide(xml, native).shapes)
        except ValueError as error:
            return str(error)

    package = _deck._Package(io.BytesIO(_packed({"s.xml": xml})))
    assert package.shapes("s.xml") is None
    assert answer(True) == answer(False)


def _packed(parts):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as package:
        for name, xml in parts.items():
            package.writestr(name, xml)
    return data.getvalue()


def test_damaged_and_unusual_parts_are_read_as_elementtree_reads_them():
    rng = random.Random(4711)
    pieces = [
        *"<>/=\"'& 0-",
        *(
            'id="3"',
            ' x="4"',
            ' idx="2"',
            ' type="title"',
            ' show="1"',
            ' hidden="0"',
            ' rot="5"',
            ' xmlns:p="u"',
            f' xmlns:p="{STRICT}presentationml/main"',
            f' xmlns:a="{STRICT}drawingml/main"',
        ),
        *("<a:p>", "</a:p>", "<a:t>w</a:t>", "<a:t/>", "<a:br/>", "<p:ph/>", "<p:sp/>", "<p:sp>", "</p:sp>"),
        *(
            "<p:nvPr/>",
            "<p:cNvPr id='77'/>",
            "<p:grpSp>",
            "</p:grpSp>",
            "<a:xfrm/>",
            "<a:off y='6'/>",
            "<p:spTree/>",
        ),
        *(
            "&#9;",
            "&amp;",
            "&#8232;",
            "\r\n",
            "\t",
            "é",
            "<p:txBody/>",
            "<p:spPr/>",
            "<a:stCxn id='1'/>",
            "in",
        ),
    ]
    whole = part(SHAPES)
    tags = [i for i, c in enumerate(whole) if c in '<>"']
    taken = 0
    for _ in range(6000):
        xml = whole
        for _ in range(rng.choice((1, 1, 2, 3))):
            at = rng.choice(tags) + rng.randrange(2) if rng.random() < 0.7 else rng.randrange(len(xml))
            until = at + rng.choice((0, 0, 1, 2, 9, 40))
            xml = xml[:at] + rng.choice(("", *pieces)) + xml[until:]
        package = _deck._Package(io.BytesIO(_packed({"s.xml": xml})))
        if package.shapes("s.xml") is None:
            continue
        taken += 1
        read, other = _deck.Slide(package, "s.xml"), slide(xml, native=False)
        assert (read.show, told(read.shapes)) == (other.show, told(other.shapes)), xml
    assert 500 < taken < 5500


LINKS = f"""<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="a" Type="{R}/slide" Target="../slides/a%20b.xml"/><Relationship Id="b" Target="http://x.org" TargetMode="External"/>
<Relationship Id="c" Target="/ppt/&#x4e00;&amp;.xml" TargetMode="Internal"/><Relationship Target=""/><Relationship Id="d"/>
<Relationship Type="t" Target="c.xml"/><Other Id="e" Target="c.xml"/></Relationships>"""


@pytest.mark.parametrize(
    "links", [LINKS, strict(LINKS), LINKS.replace("<Other", "<!-- c --><Other"), "<a/>", "<a>"]
)
def test_the_links_of_a_part_are_as_elementtree_gives_them(links):
    def answer(native):
        package = _deck._Package(
            io.BytesIO(_packed({"ppt/x/_rels/s.xml.rels": links, "ppt/slides/a b.xml": "<a/>"}))
        )
        if not native:
            package._native = lambda read, name: None
        try:
            return package.relationships("ppt/x/s.xml")
        except ValueError as error:
            return str(error)

    assert answer(True) == answer(False)
    if links == LINKS:
        assert answer(True) == [
            ("a", f"{R}/slide", "ppt/slides/a b.xml"),
            ("c", "", "ppt/一&.xml"),
            ("", "t", "ppt/x/c.xml"),
        ]


LISTED = f"""<p:presentation xmlns:p="{P}" xmlns:r="{R}"><p:sldMasterIdLst><p:sldMasterId r:id="m"/></p:sldMasterIdLst>
<p:sldIdLst><p:sldId id="256" r:id="a"/><p:sldId id="257"/><p:other r:id="x"/><p:sldId r:id="b"/></p:sldIdLst>
</p:presentation>"""
STRICT_SLIDE = '<q:sldId xmlns:q="http://purl.oclc.org/ooxml/presentationml/main" r:id="c"/>'
STRICT_LINK = '<p:sldId xmlns:s="http://purl.oclc.org/ooxml/officeDocument/relationships" s:id="c"/>'


@pytest.mark.parametrize(
    ("old", "new", "ids", "native"),
    [
        ("", "", ["a", None, "b"], True),
        (
            "<p:sldIdLst>",
            '<p:sldIdLst><p:sldId r:id="0"/></p:sldIdLst><p:sldIdLst>',
            ["0", "a", None, "b"],
            True,
        ),
        ("<p:sldIdLst>", "<p:sldIdLst/><p:o>", None, False),
        ("sldIdLst>", "sldLst>", [], True),
        ('<p:sldId id="257"/>', STRICT_SLIDE, ["a", "c", "b"], True),
        ('<p:sldId id="257"/>', STRICT_LINK, ["a", "c", "b"], True),
        ('<p:sldId id="257"/>', STRICT_LINK.replace("s:id", 'r:id="d" s:id'), ["a", "c", "b"], True),
        ('<p:sldId id="257"/>', STRICT_LINK.replace("/>", ' r:id="d"/>'), ["a", "d", "b"], True),
        ('<p:sldId id="257"/>', '<!-- c --><p:sldId r:id="c"/>', ["a", "c", "b"], False),
        ("p:presentation", "p:sld", None, False),
        ("</p:presentation>", "", None, False),
    ],
)
def test_the_slides_of_a_presentation_are_as_elementtree_gives_them(old, new, ids, native, monkeypatch):
    links = f"""<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="a" Type="{R}/officeDocument" Target="p.xml"/></Relationships>"""
    data = _packed({"_rels/.rels": links, "p.xml": LISTED.replace(old, new) if old else LISTED})

    def answer():
        try:
            return _deck.Presentation(io.BytesIO(data))._ids
        except ValueError:
            return None

    assert (_deck._Package(io.BytesIO(data))._native("read_slides", "p.xml") is not None) == native
    assert answer() == ids
    monkeypatch.setattr(_deck._Package, "_native", lambda self, read, name: None)
    assert answer() == ids


def _outlined(data, monkeypatch, *names):
    """The shapes of a deck, with these ways of the native reader closed."""
    with monkeypatch.context() as patch:
        native = _deck._Package._native
        patch.setattr(
            _deck._Package,
            "_native",
            lambda self, read, name: None if read in names else native(self, read, name),
        )
        slides = [(s.part, s.show, told(s.shapes)) for s in _deck.Presentation(io.BytesIO(data)).slides]
        spent = [s._package._spent for s in _deck.Presentation(io.BytesIO(data)).slides]
    return slides, spent


def test_a_deck_with_layouts_reads_the_same_either_way(monkeypatch):
    link = f'<Relationship Id="{{}}" Type="{R}/{{}}" Target="{{}}"/>'
    rels = '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">{}</Relationships>'
    title = '<p:ph type="title"/>'
    holders = "".join(
        f"<p:{kind}>{named('Sp', n, mark=mark)}<p:spPr>{frame}</p:spPr></p:{kind}>"
        for n, (kind, mark, frame) in enumerate(
            [
                ("sp", '<p:ph type="body" idx="7"/>', '<a:xfrm><a:off x="3" y="4"/></a:xfrm>'),
                ("sp", title, ""),
                ("pic", '<p:ph type="pic" idx="3"/>', ""),
                ("sp", '<p:ph type="odd" idx="4"/>', ""),
            ],
            20,
        )
    )
    body = '<p:ph type="body" idx="1"/>'
    master = "".join(
        f"<p:sp>{named('Sp', n, mark=mark)}<p:spPr>{FRAME.format('')}</p:spPr></p:sp>"
        for n, mark in enumerate((body, title), 30)
    )
    marks = [f'<p:ph idx="{n}"/>' for n in range(9)]
    own = "".join(f"<p:sp>{named('Sp', 40 + n, mark=mark)}<p:spPr/></p:sp>" for n, mark in enumerate(marks))
    data = _packed(
        {
            "_rels/.rels": rels.format(link.format("a", "officeDocument", "ppt/p.xml")),
            "ppt/p.xml": f'<p:presentation {SPACES} xmlns:r="{R}"><p:sldIdLst><p:sldId r:id="s"/><p:sldId r:id="t"/>'
            "</p:sldIdLst></p:presentation>",
            "ppt/_rels/p.xml.rels": rels.format("".join(link.format(n, "slide", f"{n}.xml") for n in "st")),
            **{f"ppt/{n}.xml": part(SHAPES + own) for n in "st"},
            **{
                f"ppt/_rels/{n}.xml.rels": rels.format(link.format("l", "slideLayout", "l.xml")) for n in "st"
            },
            "ppt/l.xml": part(holders),
            "ppt/_rels/l.xml.rels": rels.format(link.format("m", "slideMaster", "m.xml")),
            "ppt/m.xml": part(master),
        }
    )
    parsed = []
    xml = _deck._Package.xml
    with monkeypatch.context() as patch:
        patch.setattr(_deck._Package, "xml", lambda self, name: parsed.append(name) or xml(self, name))
        found = _outlined(data, monkeypatch)
    # No part is made a tree of objects.
    assert parsed == []
    assert found[0][0][2][0][0][3] == [3, 4, 25400, 1] and len(found[0]) == 2
    for closed in ("read_shapes", "read_links", "read_slides"):
        assert _outlined(data, monkeypatch, closed) == found
    assert _outlined(data, monkeypatch, "read_shapes", "read_links", "read_slides", "read_outline") == found


def test_pictures_and_groups_of_a_deck_either_way(monkeypatch):
    data = deck(group(shape("前"), shape("Après", hidden=True)) + picture("Cover"), shape("End"))
    for closed in ((), ("read_shapes",)):
        native = _deck._Package._native
        with monkeypatch.context() as patch:
            patch.setattr(
                _deck._Package,
                "_native",
                lambda self, read, name, closed=closed, native=native: (
                    None if read in closed else native(self, read, name)
                ),
            )
            first, last = _deck.Presentation(io.BytesIO(data)).slides
            grouped, image = first.shapes
            assert [(s.text, s.hidden) for s in grouped.shapes] == [("前", "0"), ("Après", "1")]
            assert image.image.blob == b"\x89PNG\r\n\x1a\n" and image.description == "Cover"
            assert [s.text for s in last.shapes] == ["End"]
