"""Tables that the tags of a PDF state: their cells, their names and the text around them."""

import doctwill
from test_pdf_characters import stream, write


def test_a_chinese_mark_in_a_run_of_its_own_stays(tmp_path):
    """Marks are often set closer than their boxes are wide, so the runs overlap a little."""
    runs = ["該標誌是為了提醒使用者", "，", "產品機殼內存在著", "「", "危險電壓", "」", "請勿打開", "。"]
    x, content = 60.0, []
    for n, run in enumerate(runs):
        shown = "".join(f"{ord(c):04X}" for c in run)
        content.append(f"/Span<</MCID {n}>>BDC BT /F 12 Tf {x:.1f} 700 Td <{shown}> Tj ET EMC")
        x += 12 * len(run) - 2
    pairs = "\n".join(f"<{ord(c):04X}> <{ord(c):04X}>" for c in sorted(set("".join(runs))))
    count = pairs.count("\n") + 1
    cmap = f"1 begincodespacerange <0000> <FFFF> endcodespacerange\n{count} beginbfchar\n{pairs}\nendbfchar"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream("\n".join(content).encode()),
        5: b"<</Type/Font/Subtype/Type0/BaseFont/Sample/Encoding/Identity-H/DescendantFonts[9 0 R]"
        b"/ToUnicode 8 0 R>>",
        6: b"<</Type/StructTreeRoot/K 7 0 R>>",
        7: b"<</Type/StructElem/S/P/P 6 0 R/Pg 3 0 R/K[0 1 2 3 4 5 6 7]>>",
        8: stream(cmap.encode()),
        9: b"<</Type/Font/Subtype/CIDFontType2/BaseFont/Sample/DW 1000"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>",
    }
    doc = doctwill.load(write(tmp_path / "a.pdf", objects))
    assert doc.content.strip() == "".join(runs)
