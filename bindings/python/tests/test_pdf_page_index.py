"""A complete read follows the page leaves even when one branch count is stale."""

import re

import doctwill
import pytest
from test_pdf_characters import stream, write


def branches(path, *, stale, rotated, padded, xref, split=64, total=72, broken=None, extra=False):
    # The root knows its total. A moved leaf can leave both child counts
    # stale while every actual page is still present in the right order.
    def page(i):
        return 6 + 2 * i

    broken = broken or {}

    def reference(i):
        if broken.get(i) == "null":
            return b"null"
        if broken.get(i) == "dangling":
            return b"%d 0 R" % page(total + i)
        if broken.get(i) == "repeat":
            return b"%d 0 R" % page(i - 1)
        return b"%d 0 R" % page(i)

    def kids(start, end):
        refs = [reference(i) for i in range(start, end)]
        if extra and start == 0:
            refs.insert(1, b"null")
        return b" ".join(refs)

    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count %d/Kids[4 0 R 5 0 R]>>" % total,
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        4: b"<</Type/Pages/Parent 2 0 R/Count %d/Kids[%s]>>" % (split - stale, kids(0, split)),
        5: b"<</Type/Pages/Parent 2 0 R/Count %d/Kids[%s]>>" % (total - split + stale, kids(split, total)),
    }
    for i in range(total):
        turn = i == 0 and rotated
        objects[page(i)] = (
            b"<</Type/Page/Parent %d 0 R/MediaBox[0 0 612 792]/Resources<</Font<</F 3 0 R>>>>/Contents %d 0 R%s>>"
            % (4 + (i >= split), page(i) + 1, b"/Rotate 90" if turn else b"")
        )
        if broken.get(i) == "wrong":
            objects[page(i)] = objects[page(i)].replace(b"/Type/Page", b"/Type/Mark")
        if broken.get(i) == "number":
            objects[page(i)] = b"17"
        label = f"Inventory batch {1700 + i} " + chr(65 + i % 26) * (i % 7 + 3)
        data = (
            b"BT /F 11 Tf 36 418 Td (%s) Tj ET\n"
            b"BT /F 11 Tf 36 390 Td (The measured value for the current order must be confirmed.) Tj ET\n"
            % label.encode()
        )
        if turn:
            data = b"q 0 1 -1 0 612 0 cm " + data + b"Q "
        # A longer stream also exercises the parallel running-header pass.
        objects[page(i) + 1] = stream(data + b" " * (580 if padded else 0))
    return write(path, objects, xref=xref)


@pytest.mark.parametrize(
    ("rotated", "padded", "xref"),
    [(False, False, "table"), (True, False, "table"), (True, True, "table"), (True, True, "missing")],
)
def test_stale_subtree_counts_do_not_change_pages_during_read_ahead(tmp_path, rotated, padded, xref):
    def load(stale):
        return doctwill.load(
            branches(tmp_path / f"labels-{stale}.pdf", stale=stale, rotated=rotated, padded=padded, xref=xref)
        )

    correct, stale = load(0), load(1)
    expected = [str(i) for i in range(1700, 1772)]
    assert re.findall(r"batch (\d+)", correct.content) == expected
    assert re.findall(r"batch (\d+)", stale.content) == expected
    assert stale.content == correct.content
    assert stale.metadata["page_count"] == correct.metadata["page_count"] == len(expected)
    assert [b["source"] for b in stale.blocks] == [b["source"] for b in correct.blocks]
    text = stale.content.encode()
    positions = [
        (b["source"]["page"], int(found.group(1)))
        for b in stale.blocks
        if (found := re.search(rb"batch (\d+)", text[b["start"] : b["end"]]))
    ]
    assert positions == [(n + 1, 1700 + n) for n in range(len(expected))]


@pytest.mark.parametrize("damage", ["null", "dangling", "wrong", "number", "repeat"])
@pytest.mark.parametrize(
    ("split", "total", "cut", "stale"), [(3, 6, 1, 0), (64, 72, 31, 0), (64, 72, 65, 0), (40, 73, 39, 1)]
)
def test_missing_leaf_keeps_the_page_numbers_on_both_sides(tmp_path, damage, split, total, cut, stale):
    path = branches(
        tmp_path / "gap.pdf",
        stale=stale,
        rotated=False,
        padded=False,
        xref="table",
        total=total,
        split=split,
        broken={cut: damage},
    )
    check_gaps(doctwill.load(path), total, {cut})


def check_gaps(doc, total, missing):
    body = doc.content.encode()
    cited = [
        (block["source"]["page"], int(batch))
        for block in doc.blocks
        for batch in re.findall(rb"batch (\d+)", body[block["start"] : block["end"]])
    ]
    assert cited == [(i + 1, 1700 + i) for i in range(total) if i not in missing]
    assert doc.metadata["page_count"] == total
    assert doc.metadata["incomplete"]
    assert doc.metadata["unread_pages"] == [i + 1 for i in sorted(missing)]
    assert doc.metadata["page_routes"] == ["unread" if i in missing else "native" for i in range(total)]
    for i in missing:
        assert any(f"Page {i + 1} not read" in warning for warning in doc.warnings)


@pytest.mark.parametrize("xref", ["table", "missing"])
def test_missing_first_interior_and_final_leaves_keep_independent_slots(tmp_path, xref):
    missing = {0: "null", 32: "dangling", 62: "wrong", 63: "number", 71: "repeat"}
    path = branches(
        tmp_path / "gaps.pdf",
        stale=0,
        rotated=False,
        padded=True,
        xref=xref,
        broken=missing,
    )
    check_gaps(doctwill.load_bytes("gaps.pdf", path.read_bytes()), 72, set(missing))


def test_an_extra_non_page_in_a_complete_tree_does_not_push_out_a_real_leaf(tmp_path):
    options = {"stale": 1, "rotated": False, "padded": False, "xref": "table"}
    baseline = doctwill.load(branches(tmp_path / "baseline.pdf", **options))
    actual = doctwill.load(branches(tmp_path / "extra.pdf", extra=True, **options))
    assert actual.content == baseline.content
    assert [b["source"] for b in actual.blocks] == [b["source"] for b in baseline.blocks]
    assert not actual.metadata.get("unread_pages")


def test_damaged_root_is_not_itself_a_missing_leaf(tmp_path):
    path = branches(
        tmp_path / "root.pdf", stale=0, rotated=False, padded=False, xref="table", split=3, total=6
    )
    original = path.read_bytes()
    kind = b"/Type/Pages"
    damaged = original.replace(kind, b" " * len(kind), 1)
    doc = doctwill.load_bytes("damaged-root.pdf", damaged)
    assert re.findall(r"batch (\d+)", doc.content) == [str(i) for i in range(1700, 1706)]
    assert not doc.metadata.get("unread_pages")


@pytest.mark.parametrize("kind", [b"          ", b"/Type null"])
def test_a_referenced_page_without_a_type_keeps_its_own_contents(tmp_path, kind):
    path = branches(
        tmp_path / "untyped.pdf", stale=0, rotated=False, padded=False, xref="table", split=3, total=6
    )
    damaged = path.read_bytes().replace(b"/Type/Page/Parent", kind + b"/Parent", 1)
    doc = doctwill.load_bytes("untyped.pdf", damaged)
    assert re.findall(r"batch (\d+)", doc.content) == [str(i) for i in range(1700, 1706)]
    assert {b["source"]["page"] for b in doc.blocks} == set(range(1, 7))


def test_a_form_on_a_surviving_page_keeps_its_position(tmp_path):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 3/Kids[3 0 R null 4 0 R]/MediaBox[0 0 612 792]>>",
        3: b"<</Type/Page/Parent 2 0 R/Contents 5 0 R/Resources<</Font<</F 6 0 R>>>>>>",
        4: b"<</Type/Page/Parent 2 0 R/Contents 7 0 R/Resources<</XObject<</Note 8 0 R>>>>>>",
        5: stream(b"BT /F 12 Tf 40 400 Td (First message) Tj ET"),
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        7: stream(b"q /Note Do Q"),
        8: stream(
            b"BT /F 12 Tf 50 360 Td (Message from the form) Tj ET",
            b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>",
        ),
    }
    doc = doctwill.load(write(tmp_path / "with-form.pdf", objects))
    assert doc.metadata["page_routes"] == ["native", "unread", "native"]
    text = doc.content.encode()
    assert [(b["source"]["page"], text[b["start"] : b["end"]]) for b in doc.blocks] == [
        (1, b"First message"),
        (3, b"Message from the form"),
    ]


def test_gaps_survive_an_independent_page_content_repair(tmp_path):
    from test_pdf_budget import document, packed, text

    # A repeated drawing exceeds the path budget. The copy used to
    # isolate it must still have a hole before its last real page.
    path = document(
        tmp_path / "rewrite.pdf",
        b"[" + b"7 0 R " * 300 + b"8 0 R]",
        parts={
            2: b"<</Type/Pages/Kids[3 0 R null 4 0 R]/Count 3>>",
            7: packed(b"0 0 m 1 1 l S\n" * 20000),
            8: packed(text(20, 500, b"First note")),
        },
    )
    doc = doctwill.load(path)
    assert doc.metadata["page_routes"] == ["native", "unread", "native"]
    assert any("paths omitted" in w for w in doc.warnings)
    assert any("Page 2 not read" in w for w in doc.warnings)
    assert {b["source"]["page"] for b in doc.blocks} == {1, 3}
