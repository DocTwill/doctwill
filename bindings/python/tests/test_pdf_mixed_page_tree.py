"""A missing table of offsets must not replace a packed page tree with loose page numbers."""

import re
import struct

import doctwill
import pytest
from test_pdf_characters import stream
from test_pdf_lost_objects import FONT, packed
from test_pdf_object_streams import modern


def shipment(*, rotate=0, hidden=False, mixed=False, count=7, loose=True):
    # The interior damage moves both xref streams. It leaves every page,
    # page-tree branch, content stream and catalog dictionary intact.
    filler = b"R" * 320
    objects = {1: b"<</Type/Catalog/Pages 901 0 R>>", 2: b"(" + filler + b")", 3: FONT}
    refs = [30 + 2 * i for i in reversed(range(count))]
    nodes = {}
    groups = []
    for i in range(0, count, 3):
        group = 601 + i
        groups.append(b"%d 0 R" % group)
        kids = b" ".join(b"%d 0 R" % ref for ref in refs[i : i + 3])
        node = b"<</Type/Pages/Parent 901 0 R/Kids[%s]/Count %d>>" % (kids, min(3, count - i))
        (objects if mixed and not i else nodes)[group] = node
    nodes[901] = b"<</Type/Pages/Kids[%s]/Count %d>>" % (b" ".join(groups), count)
    for i, ref in enumerate(refs + ([6] if loose else [])):
        parent = 601 + (i // 3) * 3 if i < count else 901
        page = b"<</Type/Page/Parent %d 0 R/Rotate %d/MediaBox[0 0 612 792]" % (parent, rotate)
        page += b"/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R>>" % (ref + 1)
        (nodes if mixed and i == 4 else objects)[ref] = page
        message = b"Shipment notice %d" % (7520 + i) if i < count else b"Detached filing copy"
        shown = b"BT /F 11 Tf 42 448 Td (%s) Tj ET\n" % message
        if hidden:
            shown += b"q 1 1 1 rg BT /F 11 Tf 44 180 Td (Retired record) Tj ET Q\n"
        if rotate:
            shown = b"q 0 1 -1 0 612 0 cm " + shown + b"Q"
        objects[ref + 1] = stream(shown)
    objects[10] = packed(nodes)
    whole = modern(objects, {ref: (10, i) for i, ref in enumerate(nodes)})
    previous = int(whole.rsplit(b"startxref\n", 1)[1].splitlines()[0])
    current = len(whole)
    whole += (
        b"902 0 obj\n<</Type/XRef/Size 903/Root 1 0 R/Prev %d/Index[902 1]/W[1 4 2]/Length 7>>\nstream\n"
        % previous
    )
    whole += struct.pack(">BIH", 1, current, 0)
    whole += b"\nendstream\nendobj\nstartxref\n%d\n%%%%EOF\n" % current
    damaged = whole.replace(filler, b"R")
    return whole, damaged


def order(doc, count):
    raw = doc.content.encode()
    seen = [
        (block["source"]["page"], int(number))
        for block in doc.blocks
        for number in re.findall(rb"Shipment notice (\d+)", raw[block["start"] : block["end"]])
    ]
    assert seen == [(i + 1, 7520 + i) for i in range(count)]
    assert doc.metadata["page_count"] == count
    assert not doc.metadata.get("unread_pages")
    assert "Detached" not in doc.content
    assert "Retired" not in doc.content
    return doc.content, doc.blocks, doc.metadata.get("block_boxes")


@pytest.mark.parametrize(
    "rotate,hidden,mixed,count,loose",
    [
        (0, False, False, 7, False),
        (0, False, False, 70, True),
        (0, True, False, 8, True),
        (90, False, False, 8, True),
        (90, True, True, 10, True),
        (0, False, True, 10, True),
    ],
)
def test_recovered_catalog_reaches_only_its_own_pages_in_kids_order(
    tmp_path, rotate, hidden, mixed, count, loose
):
    whole, damaged = shipment(rotate=rotate, hidden=hidden, mixed=mixed, count=count, loose=loose)
    expected = order(doctwill.load_bytes("complete.pdf", whole), count)
    path = tmp_path / "shifted.pdf"
    path.write_bytes(damaged)
    for _ in range(3):
        assert order(doctwill.load(path), count) == expected


def revisions(tree, *, catalog=True, generation=0):
    """An obsolete packed branch is physically before a lower-numbered, current one."""

    def leaf(contents):
        return (
            b"<</Type/Page/Parent 492 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R>>"
            % contents
        )

    def note(message):
        return stream(b"BT /F 11 Tf 42 448 Td (" + message + b") Tj ET")

    def index(kids):
        return b"<</Type/Pages/Count 2/Kids[" + kids + b"]>>"

    # Even if an old packed copy has the same number, a later loose
    # page (including its generation) comes from its own file position.
    stale = {492: index(b"28 0 R 29 0 R"), 28: leaf(19), 29: leaf(19)}
    current = {492: index(b"24 0 R 21 %d R" % generation), 24: leaf(14), 21: leaf(19)}
    objects = [(3, FONT), (19, note(b"Superseded entry")), (41, packed(stale))]
    if catalog:
        objects.append((1, b"<</Type/Catalog/Pages 492 0 R/Outlines 7 0 R>>"))
        objects += [(7, b"<</First 8 0 R>>"), (8, b"<</Title(First notice)/Dest[24 0 R /Fit]>>")]
    if tree in ("packed", "array"):
        data = packed(current)
        if tree == "array":
            data = data.replace(b"/Filter/FlateDecode", b"/Filter[/FlateDecode]")
        objects.append((15, data))
    elif tree == "explicit":
        objects.extend([(492, current[492]), (24, current[24])])
    objects.extend([(14, note(b"Shipment notice 7520")), (16, note(b"Shipment notice 7521"))])
    data = b"%PDF-1.7\n" + b"".join(b"%d 0 obj\n%s\nendobj\n" % pair for pair in objects)
    return data + b"21 %d obj\n%s\nendobj\n" % (generation, leaf(16))


@pytest.mark.parametrize("tree", ["packed", "array", "explicit"])
@pytest.mark.parametrize("generation", [0, 3])
def test_later_live_objects_win_over_obsolete_packed_copies(tree, generation):
    doc = doctwill.load_bytes("revision.pdf", revisions(tree, generation=generation))
    assert "Superseded" not in doc.content
    order(doc, 2)
    assert doc.metadata.get("bookmarks") == [{"title": "First notice", "page": 1, "level": 1}]


def test_an_unclaimed_compressed_tree_cannot_introduce_superseded_pages():
    # The catalog and new tree were lost. There is only one independent
    # page. The detached stream contains incompatible earlier leaves.
    doc = doctwill.load_bytes("tail.pdf", revisions("absent", catalog=False))
    assert doc.metadata["page_count"] == 1
    assert "Shipment notice 7521" in doc.content
    assert "Superseded" not in doc.content


@pytest.mark.parametrize("earlier_trailer", [True, False])
def test_newer_trailer_may_name_a_different_catalog_with_a_packed_root(earlier_trailer):
    header = b"%PDF-1.7\n"
    old = (
        b"93 0 obj\n<</Type/Catalog/Pages 94 0 R>>\nendobj\n"
        b"94 0 obj\n<</Type/Pages/Kids[95 0 R]/Count 1>>\nendobj\n"
        b"95 0 obj\n<</Type/Page/Parent 94 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>/Contents 19 0 R>>\nendobj\n"
        b"trailer\n<</Root 93 0 R/Size 96>>\n"
    )
    if not earlier_trailer:
        old = old[: old.index(b"trailer")]
    current = revisions("packed").removeprefix(header)
    revised = header + old + current + b"trailer\n<</Root 1 0 R/Size 493>>\n"
    doc = doctwill.load_bytes("revised.pdf", revised)
    assert "Superseded" not in doc.content
    order(doc, 2)


@pytest.mark.parametrize("stale", [b"492 1 R", b"491 0 R"])
def test_a_missing_or_stale_reference_does_not_claim_a_packed_tree(stale):
    data = revisions("packed").replace(b"/Pages 492 0 R", b"/Pages " + stale)
    doc = doctwill.load_bytes("dangling.pdf", data)
    assert doc.metadata["page_count"] == 1
    assert "Shipment notice 7521" in doc.content
    assert "Superseded" not in doc.content
    assert not doc.metadata.get("bookmarks")


def test_unreadable_new_directory_does_not_restore_an_obsolete_branch():
    # The newer stream's directory cannot be read within the recovery limit.
    head, tail = revisions("packed").split(b"15 0 obj\n")
    revised = head + b"15 0 obj\n" + tail.replace(b"/N 3/", b"/N 99999999/", 1)
    doc = doctwill.load_bytes("lost-index.pdf", revised)
    assert "Shipment notice 7521" in doc.content
    assert "Superseded" not in doc.content
