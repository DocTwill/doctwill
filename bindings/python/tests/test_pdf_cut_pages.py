"""A physical cut through a page must not invalidate the earlier pages after an in-memory edit."""

import re

import doctwill
import pytest
from test_pdf_budget import packed
from test_pdf_characters import stream
from test_pdf_lost_objects import FONT


def prefix(path, *, root, total, end, edit, gap=False):
    """Leave the last dictionary at physical EOF, without a trailer or cross-reference table."""
    data = bytearray(b"%PDF-1.7\r\n")

    def entry(number, value):
        eol = [b"\n", b"\r", b"\r\n"][number % 3]
        data.extend(b"%d 0 obj" % number + eol + value + eol + b"endobj" + eol)

    entry(3, FONT)
    if root == "catalog":
        entry(1, b"<</Type/Catalog/Pages 2 0 R>>")
    refs = [20 + 2 * i for i in range(total)]
    if root != "lost":
        kids = b" ".join(b"null" if gap and i == 1 else b"%d 0 R" % ref for i, ref in enumerate(refs))
        entry(2, b"<</Type/Pages/Count %d/Kids[%s]>>" % (total, kids))
    if edit == "budget":
        entry(7, packed(b"0 0 m 1 1 l S\n" * 20000))
    # A complete but unclaimed stream just before the cut is not proof
    # that the final page was fully written.
    entry(9, stream(b"BT /F 11 Tf 44 420 Td (Private draft) Tj ET"))
    resources = b"/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>"
    for i, ref in enumerate(refs[:-1]):
        contents = b"%d 0 R" % (ref + 1)
        body = b"BT /F 11 Tf 44 440 Td (Arrival record %d) Tj ET\n" % (8100 + i)
        if edit == "all" or edit == "first" and i == 0:
            body += b"q 1 1 1 rg BT /F 11 Tf 44 180 Td (Retired record) Tj ET Q\n"
        if edit == "budget" and i == 0:
            contents = b"[" + b"7 0 R " * 300 + contents + b"]"
        rotate = b""
        if edit == "turn":
            rotate = b"/Rotate 90"
            body = b"q 0 1 -1 0 612 0 cm " + body + b"Q"
        entry(ref, b"<</Type/Page/Parent 2 0 R%s/Contents %s%s>>" % (resources, contents, rotate))
        entry(ref + 1, stream(body))
    marker = b"<</Type/Page"
    final = {
        "type": marker,
        "parent": marker + b"/Parent 2 0 R",
        "parent key": marker + b"/Parent",
        "kids": marker + b"/Parent 2 0 R/Kids",
        "contents": marker + resources + b"/Parent 2 0 R/Contents 9 0 R",
        "nested": marker + b"/Parent 2 0 R/Contents 9 0 R" + resources,
        "newline": marker + resources + b"/Parent 2 0 R/Contents 9 0 R\r\n",
        "closed": marker + resources + b"/Parent 2 0 R/Contents 9 0 R>>",
    }[end]
    path.write_bytes(data + b"%d 0 obj\n" % refs[-1] + final)
    return path


@pytest.mark.parametrize(
    ("root", "total", "gap"), [("lost", 6, False), ("node", 4, True), ("catalog", 7, False)]
)
@pytest.mark.parametrize(
    ("end", "edit"),
    [
        ("type", "first"),
        ("parent", "all"),
        ("parent key", "first"),
        ("kids", "first"),
        ("contents", "first"),
        ("nested", "none"),
        ("newline", "first"),
        ("contents", "none"),
        ("parent", "turn"),
        ("type", "budget"),
        ("closed", "all"),
    ],
)
def test_cut_dictionary_keeps_earlier_citations_without_its_unverified_contents(
    tmp_path, root, total, gap, end, edit
):
    path = prefix(tmp_path / "prefix.pdf", root=root, total=total, gap=gap, end=end, edit=edit)
    doc = doctwill.load(path)
    assert "Retired record" not in doc.content
    assert ("Private draft" in doc.content) == (end == "closed")
    assert doc.metadata["page_count"] == total
    lost = ([2] if gap else []) + ([total] if end != "closed" else [])
    assert doc.metadata.get("unread_pages", []) == lost
    content = doc.content.encode()
    seen = [
        (b["source"]["page"], int(n))
        for b in doc.blocks
        for n in re.findall(rb"Arrival record (\d+)", content[b["start"] : b["end"]])
    ]
    assert seen == [(i + 1, 8100 + i) for i in range(total - 1) if i + 1 not in lost]
    if end != "closed":
        assert doc.metadata["incomplete"]
        assert any(f"Page {total} not read" in warning for warning in doc.warnings)
    if edit == "budget":
        assert any("paths omitted" in warning for warning in doc.warnings)


def torn_node(path, *, branch, ending, edit, missing=None, bad=None):
    """Keep the object numbers backwards so that scanning loose pages is observable."""
    data = bytearray(b"%PDF-1.7\n")

    def put(number, body):
        data.extend(b"%d 0 obj\n%s\nendobj\n" % (number, body))

    put(1, b"<</Type/Catalog/Pages 2 0 R/Outlines 7 0 R>>")
    put(3, FONT)
    put(7, b"<</First 8 0 R>>")
    put(8, b"<</Title(Final dispatch)/Dest[24 0 R /Fit]>>")
    refs = [30, 28, 26, 24]
    names = [b"null" if i == missing else b"%d 0 R" % number for i, number in enumerate(refs)]
    if branch:
        put(2, b"<</Type/Pages/Count 4/Kids[%s 10 0 R]>>" % b" ".join(names[:2]))
        head = b"10 0 obj\n<</Type/Pages/Parent 2 0 R/Count 2/Kids"
        kids = names[2:]
    else:
        head = b"2 0 obj\n<</Type/Pages/Count 4/Kids"
        kids = names
    for i, number in enumerate(refs):
        parent = 10 if branch and i >= 2 else 2
        if bad == i:
            parent = 77
        put(
            number,
            b"<</Type/Page/Parent %d 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R>>"
            % (parent, number + 1),
        )
        body = b"BT /F 11 Tf 52 412 Td (Dispatch number %d) Tj ET\n" % (6201 + i)
        if edit:
            body += b"q 1 1 1 rg BT /F 10 Tf 40 390 Td (Hidden remark) Tj ET Q"
        put(number + 1, stream(body))
    if ending in ("absent", "key space"):
        put(
            4,
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>/Contents 5 0 R>>",
        )
        put(5, stream(b"BT /F 11 Tf 45 450 Td (Unrelated notice) Tj ET"))
        last = b" " if ending == "key space" else b""
    elif ending in ("partial", "array space"):
        last = b"[" + b" ".join(kids[:-1])
        if ending == "array space":
            last += b" "
    else:
        last = b"[" + b" ".join(kids) + b"]"
        if ending == "nested":
            last += b"/Resources<</Font<</F 3 0 R>>>>"
        if ending == "closed":
            last += b">>"
        if ending == "line break":
            last += b"\r\n"
    path.write_bytes(data + head + last)
    return path


@pytest.mark.parametrize("branch", [False, True])
@pytest.mark.parametrize(
    ("ending", "edit", "missing", "bad"),
    [
        ("closed", True, None, None),
        ("array", False, None, None),
        ("array", True, None, None),
        ("array", True, 1, None),
        ("nested", True, 1, None),
        ("partial", True, None, None),
        ("key space", False, None, None),
        ("array space", True, None, None),
        ("line break", True, 1, None),
        ("array", True, None, 2),
        ("array", False, None, 2),
        ("absent", False, None, None),
        ("absent", True, None, None),
    ],
)
def test_cut_parent_cannot_reorder_surviving_pages_or_introduce_a_hidden_sibling(
    tmp_path, branch, ending, edit, missing, bad
):
    path = torn_node(tmp_path / "cuts.pdf", branch=branch, ending=ending, edit=edit, missing=missing, bad=bad)
    doc = doctwill.load(path)
    assert "Hidden remark" not in doc.content and "Unrelated notice" not in doc.content
    absent = {i for i in (missing, bad) if i is not None}
    if ending in ("partial", "array space"):
        absent.add(3)
    if ending in ("absent", "key space"):
        absent.update(range(2 if branch else 0, 4))
    assert doc.metadata["page_count"] == 4
    assert doc.metadata.get("unread_pages", []) == [i + 1 for i in sorted(absent)]
    raw = doc.content.encode()
    seen = [
        (b["source"]["page"], int(num))
        for b in doc.blocks
        for num in re.findall(rb"Dispatch number (\d+)", raw[b["start"] : b["end"]])
    ]
    assert seen == [(i + 1, 6201 + i) for i in range(4) if i not in absent]
    bookmark = {"title": "Final dispatch", "level": 1, "page": 4}
    assert doc.metadata.get("bookmarks", []) == ([] if 3 in absent else [bookmark])


def test_a_long_cut_file_keeps_the_same_partial_result_during_conversion_and_ingestion(tmp_path):
    import json

    path = prefix(tmp_path / "long-cut.pdf", root="lost", total=68, end="contents", edit="all")
    doc = doctwill.load_bytes("long-cut.pdf", path.read_bytes())
    assert doc.metadata["unread_pages"] == [68]
    assert [int(n) for n in re.findall(r"Arrival record (\d+)", doc.content)] == list(range(8100, 8167))
    assert [b["source"]["page"] for b in doc.blocks] == list(range(1, 68))
    converted = json.loads(doctwill.convert(path, to="json"))
    (ingested,) = doctwill.ingest(path)
    assert ingested.status == "partial"
    assert converted["metadata"]["unread_pages"] == [68]
    assert any("Page 68 not read" in warning for warning in ingested.warnings)
    for surface in (doc.content, converted["content"], " ".join(c["text"] for c in ingested.chunks)):
        assert "Arrival record 8100" in surface and "Arrival record 8166" in surface
        assert "Retired record" not in surface and "Private draft" not in surface
