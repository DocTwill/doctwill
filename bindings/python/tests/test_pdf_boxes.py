"""Boxes are measured from the top left corner of the page that a reader sees.

That corner is the one of the crop box, cut to the media box. A page drawn in a
media box that does not start at 0 0, or with a crop box inside its media box,
looks like the same page without them, and has the same boxes.
"""

import doctwill
import pytest
from test_pdf_characters import stream, write

FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"
BOLD = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>"


def text(x, y, words, font=b"F1", size=9):
    return b"BT /%s %d Tf 1 0 0 1 %d %d Tm (%s) Tj ET\n" % (font, size, x, y, words.encode())


def pages():
    """A table of 46 rows on two pages, continued under the same columns."""
    rows = [(f"District {i}", f"{i + 1},{i * 37 % 1000:03d}", f"{i % 7 + 0.5:.1f}%") for i in range(46)]
    columns = (72, 250, 400)
    out = []
    for chunk, title, top, number in (
        (rows[:36], "Table 1. Water use by district", 680, "1"),
        (rows[36:], "Table 1 (continued)", 720, "2"),
    ):
        content = text(72, top + 20, title, b"F2", 10)
        content += b"".join(text(x, top, h, b"F2") for x, h in zip(columns, ("District", "Litres", "Change")))
        for k, row in enumerate(chunk, 1):
            content += b"".join(text(x, top - 16 * k, v) for x, v in zip(columns, row))
        out.append(content + text(300, 40, number))
    return out


def build(path, origin=(0, 0), crop=0):
    ox, oy = origin
    media = b"%d %d %d %d" % (ox - crop, oy - crop, ox + 612 + crop, oy + 792 + crop)
    seen = b"/CropBox[%d %d %d %d]" % (ox, oy, ox + 612, oy + 792) if crop else b""
    objects = {1: b"<</Type/Catalog/Pages 2 0 R>>", 5: FONT, 6: BOLD}
    kids = []
    for i, content in enumerate(pages()):
        n = 10 + 2 * i
        objects[n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[%s]%s/Contents %d 0 R/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>"
            % (media, seen, n + 1)
        )
        objects[n + 1] = stream(b"q 1 0 0 1 %d %d cm\n%s Q" % (ox, oy, content))
        kids.append(b"%d 0 R" % n)
    objects[2] = b"<</Type/Pages/Kids[%s]/Count 2>>" % b" ".join(kids)
    return write(path, dict(sorted(objects.items())))


def boxes(path):
    meta = doctwill.load(path).metadata
    parts = [(p["previous_box"], p["box"]) for p in meta.get("table_parts", [])]
    return parts, meta["block_boxes"]


def test_a_page_keeps_its_boxes_where_its_media_box_starts_elsewhere(tmp_path):
    parts, blocks = boxes(build(tmp_path / "plain.pdf"))
    # The plain page is measured as before: from its top left corner.
    assert parts and parts[0][0][0] == 72.0
    assert blocks["0"][:2] == [72.0, pytest.approx(82.0)]
    for name, shape in (("origin", {"origin": (100, 200)}), ("crop", {"crop": 50})):
        moved_parts, moved_blocks = boxes(build(tmp_path / f"{name}.pdf", **shape))
        assert moved_parts == parts, name
        assert moved_blocks.keys() == blocks.keys(), name
        for key, box in blocks.items():
            assert moved_blocks[key] == pytest.approx(box, abs=0.01), (name, key)


@pytest.mark.parametrize("parent_box", [b"", b"/MediaBox[0 0 450 680]"])
def test_a_missing_page_size_keeps_the_text_and_reports_any_assumption(tmp_path, parent_box):
    data = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2" + parent_box + b">>",
        3: b"<</Type/Page/Parent 2 0 R/Resources<</Font<</F1 5 0 R>>>>/Contents 6 0 R>>",
        4: (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 500 700]"
            b"/Resources<</Font<</F1 5 0 R>>>>/Contents 7 0 R>>"
        ),
        5: FONT,
        6: stream(text(85, 430, "Measured rainfall")),
        7: stream(text(85, 430, "Seasonal averages")),
    }
    doc = doctwill.load(write(tmp_path / "pages.pdf", data))
    assert "Measured rainfall" in doc.content and "Seasonal averages" in doc.content
    boxes = doc.metadata["block_boxes"]
    height = 680 if parent_box else 792
    assert boxes["0"][1] - boxes["1"][1] == pytest.approx(height - 700)
    messages = [str(w) for w in doc.warnings if "MediaBox" in str(w)]
    if parent_box:
        assert messages == []
    else:
        assert len(messages) == 1 and "Page 1" in messages[0] and "Letter" in messages[0]
