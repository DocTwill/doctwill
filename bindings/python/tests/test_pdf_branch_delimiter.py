"""An extra high byte following a page-node type needs a complete child list to identify it."""

import re

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_lost_objects import FONT


def directory(
    path, size=3, *, nested=False, mark=b"/Type /Pages\x9f", order=0, damage=None, xref="table", hide=False
):
    owner = 4 if nested else 2
    refs = [20 + 2 * (size - i) for i in range(size)]
    kids = [b"%d 0 R" % p for p in refs]
    if damage == "duplicate":
        kids[-1] = kids[0]
    elif damage == "missing":
        kids[-1] = b"500 0 R"
    elif damage == "wrong generation":
        kids[-1] = b"%d 1 R" % refs[-1]
    elif damage == "null":
        kids[-1] = b"null"
    resources = b"/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>"
    entries = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 11 0 R>>",
        3: FONT,
        7: b"<</Type/Page/Parent %d 0 R/Contents 8 0 R%s>>" % (owner, resources),
        8: stream(b"BT /F 11 Tf 40 390 Td (Detached consignment) Tj ET"),
        11: b"<</First 12 0 R>>",
        12: b"<</Title(Closing run)/Dest[%d 0 R /Fit]>>" % refs[-1],
    }
    if nested:
        entries[2] = b"<</Type/Pages/Count %d/Kids[5 0 R 4 0 R 9 0 R]%s>>" % (size + 2, resources)
        for id, word in [(5, b"Opening manifest"), (9, b"Final manifest")]:
            entries[id] = b"<</Type/Page/Parent 2 0 R/Contents %d 0 R>>" % (id + 1)
            entries[id + 1] = stream(b"BT /F 12 Tf 60 390 Td (%s) Tj ET" % word)
        if damage == "count":
            entries[2] = entries[2].replace(b"/Count %d" % (size + 2), b"/Count %d" % (size + 3))
        if damage == "two candidates":
            entries[9] = b"<</Type/Pages\xf1/Parent 2 0 R/Count 1/Kids[14 0 R]>>"
            entries[14] = b"<</Type/Page/Parent 9 0 R/Contents 10 0 R>>"
        if damage == "sibling":
            entries[9] = b"<</Type/Pages/Parent 2 0 R/Count 1/Kids[22 0 R]>>"
        if damage == "catalog":
            entries[1] = entries[1].replace(b"/Catalog", b"/Library")
    for i, ref in enumerate(refs):
        role = b"/Type/Page"
        parent = owner
        if i == size - 1:
            if damage == "conflict":
                parent = 71
            if damage == "untyped":
                role = b""
            if damage == "unknown":
                role = b"/Type/Mark"
            if damage == "wrong role":
                role = b"/Type/Pages"
            if damage == "ambiguous":
                role = b"/Type/Page\x92"
            if damage == "page with kids":
                role += b"/Kids[]"
            if damage == "widget":
                role += b"/Subtype/Widget"
            if damage == "duplicate parent":
                role += b"/Parent 77 0 R"
            if damage == "duplicate role":
                role = b"/Type/Mark/Type/Page"
        entries[ref] = b"<<%s/Parent %d 0 R/Contents %d 0 R>>" % (role, parent, ref + 1)
        body = b"BT /F 11 Tf 40 430 Td (Waybill batch %d was logged.) Tj ET\n" % (7301 + i)
        if hide:
            body += b"q 1 1 1 rg BT /F 12 Tf 40 310 Td (Suppressed account) Tj ET Q"
        entries[ref + 1] = stream(body)
    count = b"/Count %d" % (size + int(damage == "too many") - int(damage == "too few"))
    listing = b"/Kids[" + b" ".join(kids) + b"]"
    link = b"/Parent 2 0 R" if nested else resources
    if damage == "bad parent":
        link = b"/Parent 66 0 R" + resources
    pieces = [mark, count, listing, link]
    if order == 1:
        pieces = [listing, mark, link, count]
    if order == 2:
        pieces = [count, link, mark, listing]
    if order == 3:
        pieces = [link, count, listing, mark]
    entries[owner] = b"<<" + b"".join(pieces) + b">>"
    return write(path, entries, xref=xref)


def labels(doc):
    raw = doc.content.encode()
    return [
        (b["source"]["page"], int(n))
        for b in doc.blocks
        for n in re.findall(rb"Waybill batch (\d+)", raw[b["start"] : b["end"]])
    ]


@pytest.mark.parametrize(
    ("size", "nested", "mark", "order", "xref", "hide"),
    [
        (3, False, b"/Type /Pages\xe8", 0, "table", False),
        (1, False, b"/Type/Pages\x81", 1, "missing", False),
        (1, True, b"/Type /Pages\x8f", 2, "table", False),
        (4, False, b"/Type\r/Pages\xff", 2, "stream", True),
        (5, True, b"/Type /Pages\x9a", 1, "table", True),
        (8, True, b"/Type/Pages\xab", 2, "missing", False),
        (69, True, b"/Type /Pages\xc2", 0, "table", False),
    ],
)
def test_one_damaged_space_after_a_proven_branch_type_keeps_every_page(
    tmp_path, size, nested, mark, order, xref, hide
):
    options = {"nested": nested, "order": order, "xref": xref, "hide": hide}
    intact = doctwill.load(directory(tmp_path / "intact.pdf", size, mark=b"/Type/Pages ", **options))
    path = directory(tmp_path / "directory.pdf", size, mark=mark, **options)
    doc = doctwill.load(path)
    expected = [(1 + i + int(nested), 7301 + i) for i in range(size)]
    assert labels(intact) == expected
    assert labels(doc) == expected
    assert doc.content == intact.content
    assert doc.metadata["page_count"] == size + 2 * int(nested)
    assert not doc.metadata.get("unread_pages")
    assert doc.metadata["bookmarks"] == [{"title": "Closing run", "level": 1, "page": size + int(nested)}]
    assert "Detached consignment" not in doc.content and "Suppressed account" not in doc.content
    if hide:
        (item,) = doctwill.ingest(path)
        text = " ".join(c["text"] for c in item.chunks)
        assert "Waybill batch" in text and "Suppressed" not in text and "Detached" not in text


@pytest.mark.parametrize(
    "damage",
    [
        "conflict",
        "duplicate",
        "missing",
        "wrong generation",
        "null",
        "untyped",
        "unknown",
        "wrong role",
        "ambiguous",
        "page with kids",
        "widget",
        "too many",
        "too few",
        "bad parent",
    ],
)
@pytest.mark.parametrize("nested", [False, True])
def test_a_conflicting_child_or_count_rules_out_the_entire_inference(tmp_path, damage, nested):
    doc = doctwill.load(directory(tmp_path / "conflict.pdf", nested=nested, damage=damage))
    assert not labels(doc) and "Detached" not in doc.content
    if nested:
        assert "Opening manifest" in doc.content and "Final manifest" in doc.content


@pytest.mark.parametrize(
    "mark",
    [
        b"/Type/Pagesx",
        b"/Type/PageX",
        b"/Type/Other",
        b"/Type/Pages#AB",
        b"/Type/Pag#65s\x81",
        b"/Ty#70e/Pages\x82",
        b"/Type/Pages\xdf\xa1",
        b"/Type/Pages\x92z",
        b"/Type/Pages\xa9 \r",
        b"/Type/Pages\xfa% not a key\n",
        b"/Type/Pages\x90/Type/Pages\x91",
        b"/Type/Mark/Type/Pages\x99",
        b"/Type/Pages\xb1/Count 99",
        b"/Type/Pages\xf1/Kids[7 0 R]",
        b"/Type/Pages\xb9/Contents 8 0 R",
        b"/Memo(/Type /Pages\x99/Count)/Type/Parts",
        b"/Options<</Type/Pages\x86/Count 3>>/Type/Group",
    ],
)
def test_explicit_names_and_duplicate_outer_keys_cannot_supply_a_branch(tmp_path, mark):
    doc = doctwill.load(directory(tmp_path / "name.pdf", mark=mark))
    assert not labels(doc) and "Detached" not in doc.content


def test_an_unexplained_suffix_before_the_dictionary_ends_is_not_a_lost_delimiter(tmp_path):
    doc = doctwill.load(directory(tmp_path / "ending.pdf", order=3))
    assert not labels(doc)


def test_a_leaf_with_a_high_suffix_is_not_a_branch(tmp_path):
    doc = doctwill.load(directory(tmp_path / "leaf.pdf", mark=b"/Type/Pages ", damage="ambiguous"))
    assert labels(doc) == [(1, 7301), (2, 7302)]
    assert doc.metadata["unread_pages"] == [3]


@pytest.mark.parametrize("header", [b"22 1 obj", b"75 0 obj"])
def test_stale_xref_cannot_confirm_the_last_child(tmp_path, header):
    raw = directory(tmp_path / "wrong.pdf").read_bytes()
    data = raw.replace(b"22 0 obj", header, 1)
    assert data != raw
    doc = doctwill.load_bytes("wrong.pdf", data)
    assert not labels(doc) and "Detached" not in doc.content


@pytest.mark.parametrize(
    "change", ["count", "two candidates", "sibling", "catalog", "duplicate parent", "duplicate role"]
)
def test_only_one_consistent_tree_can_supply_the_missing_delimiter(tmp_path, change):
    path = directory(tmp_path / "tree.pdf", nested=True, damage=change)
    doc = doctwill.load(path)
    assert not labels(doc) and "Detached" not in doc.content


def test_a_real_pages_name_with_a_damaged_s_still_has_a_complete_branch(tmp_path):
    doc = doctwill.load(directory(tmp_path / "last-letter.pdf", mark=b"/Type/Page\x87"))
    assert labels(doc) == [(1, 7301), (2, 7302), (3, 7303)]
