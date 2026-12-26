"""The number of children need not equal the number of direct page leaves."""

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_lost_objects import FONT


@pytest.mark.parametrize("depth", [0, 1, 3])
@pytest.mark.parametrize("first", [False, True])
def test_a_single_page_branch_keeps_its_bookmark(tmp_path, depth, first):
    branch = 11 if depth else 5
    kids = [3, branch]
    if first:
        kids.reverse()
    refs = b" ".join(b"%d 0 R" % n for n in kids)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/Outlines 9 0 R>>",
        2: b"<</Type/Pages/Count 2/Kids[%s]/MediaBox[0 0 612 792]/Resources<</Font<</F 6 0 R>>>>>>" % refs,
        3: b"<</Type/Page/Parent 2 0 R/Contents 7 0 R>>",
        5: b"<</Type/Page/Parent %d 0 R/Contents 8 0 R>>" % (10 + depth if depth else 2),
        6: FONT,
        7: stream(b"BT /F 11 Tf 48 412 Td (Station) Tj ET"),
        8: stream(b"BT /F 11 Tf 48 412 Td (Museum) Tj ET"),
        9: b"<</First 10 0 R>>",
        10: b"<</Title(Exhibit)/Dest[5 0 R /Fit]>>",
    }
    for i in range(depth):
        objects[11 + i] = b"<</Type/Pages/Parent %d 0 R/Count 1/Kids[%d 0 R]>>" % (
            10 + i if i else 2,
            12 + i if i + 1 < depth else 5,
        )
    path = write(tmp_path / "guide.pdf", objects)
    doc = doctwill.load(path)
    page = 1 if first else 2
    text = doc.content.encode()
    assert [b["source"]["page"] for b in doc.blocks if b"Museum" in text[b["start"] : b["end"]]] == [page]
    expected = [{"title": "Exhibit", "level": 1, "page": page}]
    assert doc.metadata.get("bookmarks") == expected
    (item,) = doctwill.ingest(path)
    assert item.metadata.get("bookmarks") == expected
