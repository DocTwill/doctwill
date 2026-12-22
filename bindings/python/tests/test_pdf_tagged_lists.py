"""Lists of a PDF file whose tags name the items."""

from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_symbol_fonts import BEFORE, GOODS

AFTER = "They are counted on the last day of each month."


def page(path: Path, items):
    """The Markdown of a page with a list between two paragraphs. Each item has a label in Zapf Dingbats, or
    none, and words."""
    content, tree = [], {}

    def element(role, x, font, words):
        n = len(content)
        text = words.encode("cp1252")
        y = 720 - 14 * len(rows)
        content.append(
            b"/%s<</MCID %d>>BDC BT /%s 11 Tf %d %d Td (%s) Tj ET EMC" % (role, n, font, x, y, text)
        )
        tree[20 + n] = b"<</Type/StructElem/S/%s/Pg 3 0 R/K %d>>" % (role, n)
        return b"%d 0 R" % (20 + n)

    rows = []
    rows.append(element(b"P", 72, b"F", BEFORE))
    for n, (label, words) in enumerate(items):
        parts = [element(b"Lbl", 90, b"Z", label)] if label else []
        parts.append(element(b"LBody", 108, b"F", words))
        tree[100 + n] = b"<</Type/StructElem/S/LI/P 8 0 R/K[%s]>>" % b" ".join(parts)
        rows.append(b"%d 0 R" % (100 + n))
    after = element(b"P", 72, b"F", AFTER)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0"
        b"/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>>>",
        4: stream(b"\n".join(content)),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats>>",
        7: b"<</Type/StructTreeRoot/K[%s 8 0 R %s]>>" % (rows[0], after),
        8: b"<</Type/StructElem/S/L/P 7 0 R/K[%s]>>" % b" ".join(rows[1:]),
        **tree,
    }
    return doctwill.load(write(path / "a.pdf", dict(sorted(objects.items())))).content


def test_a_blank_paragraph_of_a_list_is_no_item(tmp_path: Path):
    text = page(tmp_path, [*(("l", words) for words in GOODS), ("", " "), ("", " "), ("", " ")])
    items = "\n".join(f"- {words}" for words in GOODS)
    assert text.strip() == f"{BEFORE}\n\n{items}\n\n{AFTER}"


@pytest.mark.parametrize(("label", "shown"), [("%", ""), ("\u00ac", "\u2460 ")], ids=["telephone", "number"])
def test_any_picture_can_be_the_label_of_an_item(tmp_path: Path, label, shown):
    text = page(tmp_path, [(label, words) for words in GOODS])
    assert f"\n- {shown}{GOODS[0]}\n" in text
