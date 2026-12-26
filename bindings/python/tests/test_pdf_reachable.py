"""A damaged type may not erase a reachable page or admit an unrelated dictionary."""

import json
import re

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_forms import text as field_text


def generated(
    path,
    size,
    *,
    at=0,
    leaf=b"/Type /Page",
    first_branch=b"/Type /Pages",
    branch_parent=2,
    bad_parent=False,
    omit=False,
    hole=None,
    extra=False,
    indirect=False,
    rewrite=False,
    xref="table",
):
    # Object order is deliberately the reverse of the printed order.
    refs = [20 + 2 * (size - i) for i in range(size)]
    middle = size // 2

    def children(start, end):
        return b" ".join(
            b"null" if i == hole else b"%d 0 R" % refs[i]
            for i in range(start, end)
            if not (omit and i == middle - 1)
        )

    kids = b"4 0 R 5 0 R" if size >= 4 else children(0, size)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]/MediaBox[0 0 600 760]/Resources<</Font<</F 3 0 R>>>>>>"
        % (size, kids),
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    }
    if size >= 4:
        objects[4] = b"<<%s\r/Parent %d 0 R\n/Count %d\r\n/Kids[%s]>>" % (
            first_branch,
            branch_parent,
            middle,
            children(0, middle),
        )
        objects[5] = b"<</Type/Pages/Parent 2 0 R/Count %d/Kids[%s]>>" % (
            size - middle,
            children(middle, size),
        )
        if indirect:
            objects[11] = b"[" + children(0, middle) + b"]"
            objects[4] = objects[4].replace(objects[11], b" 11 0 R")
    if extra:
        objects[6] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 500 700]/Resources<</Font<</F 3 0 R>>>>/Contents 7 0 R>>"
        )
        objects[7] = stream(b"BT /F 10 Tf 60 380 Td (Detached annotation) Tj ET")
    for i, ref in enumerate(refs):
        parent = 2 if size < 4 else (4 if i < middle else 5)
        kind = leaf if i == at else b"/Type /Page"
        if bad_parent and i == at:
            parent = 12
        contents = b"%d 0 R" % (ref + 1)
        if rewrite and i == 0:
            from test_pdf_budget import packed

            objects[9] = packed(b"0 0 m 1 1 l S\n" * 20000)
            contents = b"[" + b"9 0 R " * 300 + contents + b"]"
        eol = [b"\r", b"\n", b"\r\n"][i % 3]
        objects[ref] = b"<<" + eol + kind + eol + b"/Parent %d 0 R/Contents " % parent + contents + b">>"
        objects[ref + 1] = stream(
            b"BT /F 12 Tf 44 420 Td (Dispatch slip %d for this route.) Tj ET" % (5300 + i)
        )
    return write(path, objects, xref=xref)


def check(doc, size, missing=()):
    raw = doc.content.encode()
    observed = [
        (block["source"]["page"], int(n) - 5300)
        for block in doc.blocks
        for n in re.findall(rb"slip (\d+)", raw[block["start"] : block["end"]])
    ]
    assert "Detached" not in doc.content
    assert observed == [(i + 1, i) for i in range(size) if i not in missing]
    assert doc.metadata["page_count"] == size
    assert doc.metadata.get("unread_pages", []) == [i + 1 for i in sorted(missing)]
    if missing:
        assert doc.metadata["incomplete"]
        for i in missing:
            assert any(f"Page {i + 1} not read" in note for note in doc.warnings)


@pytest.mark.parametrize(
    "leaf", [b"/Type /P\xb3ge", b"/Type /Pag\x91", b"/Type qPage", b"/Type !Page", b"/Type \xb8Page"]
)
@pytest.mark.parametrize(("size", "at", "xref"), [(1, 0, "table"), (7, 2, "stream"), (69, 64, "missing")])
def test_a_referenced_leaf_with_a_damaged_type_keeps_its_inherited_resources(tmp_path, leaf, size, at, xref):
    path = generated(tmp_path / "leaf.pdf", size, at=at, leaf=leaf, xref=xref)
    check(doctwill.load(path), size)


@pytest.mark.parametrize("kind", [b"", b"/Type null", b"/Type /Pa\x86es", b"/Type qPages"])
@pytest.mark.parametrize(("size", "xref"), [(9, "missing"), (74, "table")])
def test_surviving_subtree_without_a_readable_type_keeps_all_its_places(tmp_path, kind, size, xref):
    path = generated(tmp_path / "node.pdf", size, first_branch=kind, xref=xref, extra=True)
    check(doctwill.load_bytes("node.pdf", path.read_bytes()), size)


@pytest.mark.parametrize(
    ("kind", "bad_parent"),
    [
        (b"/Type /Pag", False),
        (b"/Type /Mark", False),
        (b"/Type /Path", False),
        (b"/Type /qPage", False),
        (b"/Type /PageX", False),
        (b"/Type /PaXe", False),
        (b"/Type (Page)", False),
        (b"/Type /P\x84ge", True),
        (b"/Type qPage", True),
        (b"/Type /P\xd8ge/Subtype/Text", False),
    ],
)
def test_explicit_other_types_and_unconfirmed_parents_never_supply_page_text(tmp_path, kind, bad_parent):
    path = generated(tmp_path / "unknown.pdf", 9, at=2, leaf=kind, bad_parent=bad_parent, extra=True)
    check(doctwill.load(path), 9, {2})


@pytest.mark.parametrize(
    ("kind", "parent"), [(b"/Type/Group", 2), (b"/Type/Pag", 2), (b"/Type/Pa\xd5es", 17), (b"", 17)]
)
def test_an_unconfirmed_branch_is_not_a_source_of_pages(tmp_path, kind, parent):
    path = generated(tmp_path / "unrelated.pdf", 8, first_branch=kind, branch_parent=parent, extra=True)
    check(doctwill.load(path), 8, set(range(4)))


@pytest.mark.parametrize("size", [9, 72])
def test_a_shortened_subtree_leaves_a_gap_before_the_next_branch(tmp_path, size):
    path = generated(tmp_path / "cut.pdf", size, omit=True, extra=True)
    check(doctwill.load(path), size, {size // 2 - 1})


@pytest.mark.parametrize("rewrite", [False, True])
def test_content_repair_on_another_page_preserves_a_gap_and_a_surviving_damaged_leaf(tmp_path, rewrite):
    path = generated(
        tmp_path / "mixed.pdf", 7, at=3, leaf=b"/Type /\xf2age", hole=1, extra=True, rewrite=rewrite
    )
    doc = doctwill.load(path)
    check(doc, 7, {1})
    if rewrite:
        assert any("paths omitted" in note for note in doc.warnings)


def test_a_recovered_page_keeps_its_live_widget_and_source(tmp_path):
    from test_pdf_forms import HEAD, form, text

    path = form(
        tmp_path / "request.pdf", [HEAD, (72, 650, 10, "District:")], [text(145, 646, 120, "Garden Hill")]
    )
    normal = doctwill.load(path)
    raw = path.read_bytes().replace(b"/Type/Page/Parent", b"/Type/Pa\x84e/Parent")
    doc = doctwill.load_bytes("request.pdf", raw)
    assert "Garden Hill" in doc.content and doc.content == normal.content
    assert {b["source"]["page"] for b in doc.blocks} == {1}
    path.write_bytes(raw)
    (item,) = doctwill.ingest(path)
    assert "Garden Hill" in " ".join(p["text"] for p in item.chunks)


@pytest.mark.parametrize(
    "syntax",
    [
        b"/Memo(/Type qPage)/Type /Mark",
        b"/Settings<</Type qPage>>/Type/Pag",
        b"/Type/Mark% /Type qPage\r\n",
        b"/Type /Mark/Type /Pa\x90e",
        b"/Type /X\x95YZ",
        b"/Type /Pa#A9e",
    ],
)
def test_only_the_outer_dictionary_can_establish_a_damaged_page_type(tmp_path, syntax):
    path = generated(tmp_path / "markers.pdf", 5, at=1, leaf=syntax, extra=True)
    check(doctwill.load(path), 5, {1})


def test_an_incomplete_root_does_not_pull_in_an_unreferenced_page(tmp_path):
    path = generated(tmp_path / "trailing.pdf", 3, extra=True)
    data = path.read_bytes()
    source = b"/Kids[26 0 R 24 0 R 22 0 R]"
    shortened = b"/Kids[26 0 R 24 0 R]"
    assert source in data
    check(doctwill.load_bytes("trailing.pdf", data.replace(source, shortened.ljust(len(source)))), 3, {2})


@pytest.mark.parametrize("kind", [b"", b"/Type /Pa\x81es"])
def test_recovered_branches_require_reciprocal_child_links(tmp_path, kind):
    path = generated(tmp_path / "conflict.pdf", 9, first_branch=kind, at=1, bad_parent=True, extra=True)
    check(doctwill.load(path), 9, {1})


def test_a_missing_type_and_wrong_parent_are_not_proof_of_a_page(tmp_path):
    path = generated(tmp_path / "no-type.pdf", 7, leaf=b"", at=2, bad_parent=True, extra=True)
    check(doctwill.load(path), 7, {2})


@pytest.mark.parametrize("role", [b"/TypeqPage", b"/Type\xddPage", b"/TypePage"])
@pytest.mark.parametrize("xref", ["table", "missing"])
def test_a_compact_dictionary_can_lose_the_name_delimiter(tmp_path, role, xref):
    path = generated(tmp_path / "compact.pdf", 7, at=1, leaf=role, xref=xref, extra=True)
    check(doctwill.load(path), 7)


@pytest.mark.parametrize("first", [b"/Type\xf2Pages", b"/TypePages"])
def test_an_internal_node_can_lose_a_delimiter_in_a_compact_dictionary(tmp_path, first):
    path = generated(tmp_path / "compact-branch.pdf", 9, first_branch=first, extra=True)
    check(doctwill.load(path), 9)


@pytest.mark.parametrize("missing", [b"null", b"[]", b"absent"])
def test_a_branch_that_lost_all_its_kids_cannot_displace_the_next_branch(tmp_path, missing):
    path = generated(tmp_path / "gone.pdf", 8, extra=True)
    raw = path.read_bytes()
    whole = b"/Kids[36 0 R 34 0 R 32 0 R 30 0 R]"
    assert whole in raw
    value = b"" if missing == b"absent" else b"/Kids " + missing
    data = raw.replace(whole, value.ljust(len(whole)))
    check(doctwill.load_bytes("gone.pdf", data), 8, set(range(4)))


@pytest.mark.parametrize("xref", ["table", "stream", "missing"])
def test_a_truncated_branch_and_a_separate_gap_survive_content_isolation(tmp_path, xref):
    path = generated(
        tmp_path / "split.pdf",
        11,
        at=7,
        leaf=b"/Type /Pa\x98e",
        omit=True,
        hole=8,
        extra=True,
        rewrite=True,
        xref=xref,
    )
    doc = doctwill.load(path)
    check(doc, 11, {4, 8})
    assert any("paths omitted" in note for note in doc.warnings)


def test_a_conflicting_root_cannot_recover_an_orphan_by_scanning(tmp_path):
    path = generated(tmp_path / "marker.pdf", 8, extra=True)
    data = path.read_bytes().replace(b"/Type/Pages/Count", b"/Type/Shape/Count", 1)
    doc = doctwill.load_bytes("marker.pdf", data)
    assert "Detached" not in doc.content


@pytest.mark.parametrize("rewrite", [True, False])
def test_inconsistent_sibling_counts_do_not_create_an_interior_hole(tmp_path, rewrite):
    path = generated(tmp_path / "stale.pdf", 8, extra=True, rewrite=rewrite)
    raw = path.read_bytes().replace(b"/Count 8/Kids", b"/Count 9/Kids", 1)
    raw = raw.replace(b"/Count 4\r\n/Kids", b"/Count 5\r\n/Kids", 1)
    raw = raw.replace(b"/Count 4/Kids", b"/Count 3/Kids", 1)
    doc = doctwill.load_bytes("stale.pdf", raw)
    check(doc, 9, {8})


@pytest.mark.parametrize("branch", [b"/Type/Pages", b"", b"/Type /P\xddges"])
def test_referenced_child_array_keeps_every_page_in_physical_order(tmp_path, branch):
    path = generated(tmp_path / "indirect.pdf", 9, first_branch=branch, indirect=True, extra=True)
    check(doctwill.load(path), 9)


def test_repairing_a_recovered_leaf_preserves_the_parent_it_inherited_from(tmp_path):
    path = generated(tmp_path / "nested.pdf", 7, at=0, first_branch=b"", leaf=b"/Type \xb8Page", rewrite=True)
    doc = doctwill.load(path)
    check(doc, 7)
    assert any("paths omitted" in note for note in doc.warnings)


def routes(path, *, gap=True, kind=b"/Type/Page", edit="none", hidden=False):
    from test_pdf_budget import packed

    prefix = b"BT /F 12 Tf 44 420 Td (First leg of the journey) Tj ET"
    if hidden:
        prefix += b"\nq 1 1 1 rg BT /F 10 Tf 52 510 Td (Retired record) Tj ET Q"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 12 0 R/AcroForm<</Fields[15 0 R]/DR<</Font<</Helv 6 0 R>>>>>>>>",
        2: b"<</Type/Pages/Count %d/Kids[3 0 R %s 4 0 R 5 0 R]/MediaBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>>>"
        % (4 if gap else 3, b"null" if gap else b""),
        3: b"<</Type/Page/Parent 2 0 R/Contents 7 0 R>>",
        4: b"<<%s/Parent 2 0 R/Contents 8 0 R/Annots[10 0 R 15 0 R 16 0 R]>>" % kind,
        5: b"<</Type/Page/Parent 2 0 R/Contents 9 0 R/Annots[11 0 R]>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        7: stream(prefix),
        8: stream(b"BT /F 12 Tf 44 420 Td (View route) Tj ET\nBT /F 10 Tf 44 340 Td (District:) Tj ET"),
        9: stream(b"BT /F 12 Tf 44 420 Td (Read timetable) Tj ET"),
        10: b"<</Type/Annot/Subtype/Link/Rect[42 416 136 436]/A<</S/URI/URI(https://example.org/garden)>>>>",
        11: b"<</Type/Annot/Subtype/Link/Rect[42 416 136 436]/A<</S/URI/URI(https://example.org/schedule)>>>>",
        12: b"<</First 13 0 R>>",
        13: b"<</Title(Travel plan)/Dest[4 0 R /Fit]>>",
        15: field_text(115, 336, 150, "New harbour", "/T(Area)").encode(),
        16: b"<</Type/Annot/Subtype/Link/F 2/Rect[42 416 136 436]/A<</S/URI/URI(https://example.org/old)>>>>",
    }
    if edit == "budget":
        objects[17] = packed(b"0 0 m 1 1 l S\n" * 20000)
        objects[3] = objects[3].replace(b"7 0 R", b"[" + b"17 0 R " * 300 + b"7 0 R]")
    return write(path, objects)


@pytest.mark.parametrize(
    ("gap", "kind", "edit", "hidden"),
    [
        (False, b"/Type/Page", "none", False),
        (True, b"/Type/Page", "none", False),
        (True, b"/Type /P\x95ge", "none", False),
        (True, b"/Type \xc2Page", "none", False),
        (True, b"/Type/Page", "budget", False),
        (True, b"/Type/Page", "none", True),
        (True, b"/TypeqPage", "budget", True),
    ],
)
def test_links_and_widgets_keep_their_page_after_a_missing_child(tmp_path, gap, kind, edit, hidden):
    path = routes(tmp_path / "navigation.pdf", gap=gap, kind=kind, edit=edit, hidden=hidden)
    first = 3 if gap else 2
    doc = doctwill.load(path)
    assert doc.metadata.get("unread_pages", []) == ([2] if gap else [])
    if edit == "budget":
        assert any("paths omitted" in note for note in doc.warnings)
    assert "Retired record" not in doc.content and "example.org/old" not in doc.content
    assert doc.metadata.get("bookmarks") == [{"page": first, "level": 1, "title": "Travel plan"}]
    expected = [
        {"page": first, "address": "https://example.org/garden", "text": "View route"},
        {"page": first + 1, "address": "https://example.org/schedule", "text": "Read timetable"},
    ]
    assert doc.metadata.get("links") == expected
    assert doc.metadata.get("form_fields") == [{"page": first, "name": "Area", "value": "New harbour"}]
    raw = doc.content.encode()
    for entry in expected:
        mark = f"[{entry['text']}]({entry['address']})".encode()
        assert [b["source"]["page"] for b in doc.blocks if mark in raw[b["start"] : b["end"]]] == [
            entry["page"]
        ]
    (item,) = doctwill.ingest(path)
    assert (
        item.metadata["links"]
        == json.loads(doctwill.convert(path, to="json"))["metadata"]["links"]
        == expected
    )


def landscapes(path, total, cut, damage, rewrite):
    """Draw each table on its side on a portrait sheet. Alternate the direction."""
    from test_pdf_budget import packed
    from test_pdf_turned import FONT, table

    def ref(index):
        return 20 + 2 * (total - index)

    kids = b" ".join(b"null" if i == cut and damage is None else b"%d 0 R" % ref(i) for i in range(total))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R>>",
        2: b"<</Type/Pages/Count %d/Kids[%s]>>" % (total, kids),
        5: FONT,
        7: b"<</First 8 0 R>>",
        8: b"<</Title(Closing balances)/Dest[%d 0 R /Fit]>>" % ref(total - 1),
    }
    if rewrite:
        objects[9] = packed(b"0 0 m 1 1 l S\n" * 20000)
    for index in range(total):
        kind = damage if index == cut and damage is not None else b"/Type/Page"
        contents = b"%d 0 R" % (ref(index) + 1)
        if rewrite and index == 0:
            contents = b"[" + b"9 0 R " * 300 + contents + b"]"
        objects[ref(index)] = (
            b"<</Contents %s%s/Parent 2 0 R/MediaBox[0 0 612 792]/Rotate %d/Resources<</Font<</F 5 0 R>>>>>>"
            % (contents, kind, 270 if index % 2 else 90)
        )
        body = table("down" if index % 2 else "up")
        objects[ref(index) + 1] = stream(body.replace(b"Table 4.", b"Table %d." % (1100 + index)))
    return write(path, objects)


@pytest.mark.parametrize(
    ("total", "cut", "damage", "rewrite", "lost"),
    [
        (4, 1, b"/Type/Page", False, False),
        (6, 2, b"/Type\xb9Page", False, False),
        (7, 3, None, False, True),
        (6, 2, b"/Type/Mark", False, True),
        (69, 64, None, True, True),
        (68, 32, b"/TypeqPage", True, False),
    ],
)
def test_rotated_tables_stay_upright_on_both_sides_of_a_broken_page(
    tmp_path, total, cut, damage, rewrite, lost
):
    from test_pdf_turned import ROWS

    path = landscapes(tmp_path / "tables.pdf", total, cut, damage, rewrite)
    doc = doctwill.load(path)
    assert doc.metadata["page_count"] == total
    assert doc.metadata.get("unread_pages", []) == ([cut + 1] if lost else [])
    if rewrite:
        assert any("paths omitted" in warning for warning in doc.warnings)
    expected = [page for page in range(1, total + 1) if not lost or page != cut + 1]
    assert [b["source"]["page"] for b in doc.blocks if b["kind"] == "table"] == expected
    body = doc.content.encode()
    titles = []
    for i, block in enumerate(doc.blocks):
        text = body[block["start"] : block["end"]].decode()
        if "Nowcasts by district" in text:
            titles.append((block["source"]["page"], text))
            x, y, right, bottom = doc.metadata["block_boxes"][str(i)]
            assert right - x > 100 and 0 < bottom - y < 15
    assert titles == [(p, f"Table {1099 + p}. Nowcasts by district") for p in expected]
    for row in ROWS:
        assert doc.content.count(f"| {' | '.join(row)} |") == len(expected)
    assert doc.metadata.get("bookmarks") == [{"title": "Closing balances", "level": 1, "page": total}]


@pytest.mark.parametrize(
    ("kind", "generation", "valid"),
    [(b"/TypeqPage", 0, True), (b"/Type/Mark", 0, False), (b"/Type/Pa\x94e", 1, False)],
)
def test_a_damaged_page_can_only_be_repaired_from_its_live_revision(tmp_path, kind, generation, valid):
    path = generated(tmp_path / "revision.pdf", 5, at=1, leaf=b"/Type /Pa\x96e")
    old = path.read_bytes()
    previous = int(old.split(b"startxref\n")[-1].splitlines()[0])
    current = b"28 %d obj\n<<%s/Parent 4 0 R/Contents 32 0 R>>\nendobj\n" % (generation, kind)
    message = b"32 0 obj\n%s\nendobj\n" % stream(b"BT /F 12 Tf 44 420 Td (Replacement schedule) Tj ET")
    body = old + current + message
    table = b"xref\n28 1\n%010d %05d n \n32 1\n%010d 00000 n \n" % (
        len(old),
        generation,
        len(old) + len(current),
    )
    table += b"trailer\n<</Root 1 0 R/Size 33/Prev %d>>\nstartxref\n%d\n%%%%EOF\n" % (previous, len(body))
    doc = doctwill.load_bytes("revision.pdf", body + table)
    assert "slip 5301" not in doc.content
    assert doc.content.count("Replacement schedule") == int(valid)
    assert doc.metadata.get("unread_pages", []) == ([] if valid else [2])


def compressed(path, xref, edit):
    """The catalog and every leaf survive only inside an object stream."""
    from test_pdf_budget import packed as deflated
    from test_pdf_lost_objects import FONT, modern, packed, without_table

    entries = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R>>",
        2: b"<</Type/Pages/Count 4/Kids[4 0 R 5 0 R]/Resources<</Font<</F 3 0 R>>>>/MediaBox[0 0 612 792]>>",
        3: FONT,
        4: b"<</Type/Pages/Parent 2 0 R/Kids[10 0 R null]/Count 2>>",
        5: b"<</Type/Pages/Parent 2 0 R/Kids[11 0 R 12 0 R]/Count 2>>",
        6: b"<</Type/Page/Parent 2 0 R/Contents 16 0 R/Resources<</Font<</F 3 0 R>>>>>>",
        7: b"<</First 8 0 R>>",
        8: b"<</Title(Last trip)/Dest[12 0 R /Fit]>>",
    }
    streams = {16: stream(b"BT /F 12 Tf 40 420 Td (Loose cargo) Tj ET")}
    for index, ordinal in enumerate([1, 3, 4]):
        content = b"BT /F 12 Tf 40 440 Td (Freight route %d) Tj ET\n" % (3300 + ordinal)
        if edit == "all" or (edit == "one" and index == 0):
            content += b"q 1 1 1 rg BT /F 11 Tf 50 380 Td (Retired cargo) Tj ET Q\n"
        contents = b"%d 0 R" % (20 + index)
        if edit == "budget" and index == 0:
            streams[30] = deflated(b"0 0 m 1 1 l S\n" * 20000)
            contents = b"[" + b"30 0 R " * 300 + contents + b"]"
        entries[10 + index] = b"<</Type/Page/Parent %d 0 R/Contents %s>>" % (4 + (index > 0), contents)
        streams[20 + index] = stream(content)
    if xref in ("direct", "stale"):
        streams[1] = entries.pop(1)
        if xref == "stale":
            streams[1] = streams[1].replace(b"/Pages 2 0 R", b"/Pages 2 1 R")
    streams[40] = packed(entries)
    refs = {number: (40, i) for i, number in enumerate(entries) if xref != "free" or number != 11}
    if xref == "all-free":
        # A live object stream beside one whose entries are all marked
        # free. Looking for its children must not resurrect an old page.
        streams[41] = packed({64: b"null"})
        refs = {64: (41, 0)}
    raw = modern(streams, refs)
    path.write_bytes(without_table(raw) if xref in ("cut", "direct", "stale") else raw)
    return path


@pytest.mark.parametrize("xref", ["table", "cut", "direct", "free", "stale", "all-free"])
@pytest.mark.parametrize("edit", ["none", "one", "all", "budget"])
def test_a_reopened_copy_keeps_a_compressed_page_tree_and_hides_old_content(tmp_path, xref, edit):
    path = compressed(tmp_path / "freight.pdf", xref, edit)
    doc = doctwill.load(path)
    shown = doc.content.encode()
    assert "Retired cargo" not in doc.content and "Loose cargo" not in doc.content
    assert doc.metadata["page_count"] == 4
    assert doc.metadata["unread_pages"] == [2]
    cited = [
        (b["source"]["page"], int(n))
        for b in doc.blocks
        for n in re.findall(rb"Freight route (\d+)", shown[b["start"] : b["end"]])
    ]
    assert cited == [(1, 3301), (3, 3303), (4, 3304)]
    if edit == "budget":
        assert any("paths omitted" in note for note in doc.warnings)
    bookmark = {"title": "Last trip", "level": 1, "page": 4}
    assert doc.metadata.get("bookmarks", []) == ([] if xref == "stale" else [bookmark])


@pytest.mark.parametrize("live", [b"/Type/Page", b"/Type/Mark"])
def test_recovering_a_free_entry_does_not_overwrite_a_later_page_dictionary(live):
    from test_pdf_lost_objects import FONT, modern, packed

    def leaf(n, kind=b"/Type/Page"):
        return b"<<%s/Parent 2 0 R/Contents %d 0 R>>" % (kind, n)

    def story(text):
        return stream(b"BT /F 11 Tf 44 410 Td (" + text + b") Tj ET")

    entries = {4: leaf(11), 5: leaf(12), 18: b"null"}
    direct = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 2/Kids[4 0 R 5 0 R]/Resources<</Font<</F 3 0 R>>>>/MediaBox[0 0 612 792]>>",
        3: FONT,
        11: story(b"First cargo manifest"),
        12: story(b"Retired consignment"),
        13: story(b"Current consignment"),
        20: packed(entries),
        5: leaf(13, live),
    }
    doc = doctwill.load_bytes("revised.pdf", modern(direct, {18: (20, 2)}))
    assert "First cargo manifest" in doc.content
    assert "Retired consignment" not in doc.content
    assert ("Current consignment" in doc.content) == (live == b"/Type/Page")
    assert doc.metadata.get("unread_pages", []) == ([] if live == b"/Type/Page" else [2])
