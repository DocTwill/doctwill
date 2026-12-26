"""Distinct CJK fields, spaced headings and vertical writing order."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas
from test_pdf_ideographs import SERIF, read, ruled, show


@pytest.mark.parametrize(
    ("font", "amounts", "names", "dates", "status"),
    [
        (
            SERIF,
            ("１４２円", "６７８円"),
            ("田中太郎", "佐藤花子"),
            [("令和６年", "４月８日"), ("令和六年", "四月八日")],
            "確認済",
        ),
        (
            "STSong-Light",
            ("１５６元", "７８９元"),
            ("陈嘉文", "李秀芬"),
            [("二零二六年", "十月七日")],
            "已核对",
        ),
    ],
)
def test_short_names_and_amounts_with_units_do_not_merge(tmp_path, font, amounts, names, dates, status):
    pdfmetrics.registerFont(UnicodeCIDFont(font))
    path = tmp_path / "names.pdf"
    p = Canvas(str(path), invariant=1)
    examples = [amounts, names, *dates]
    ruled(p, (72, 200, 350), tuple(706 - 45 * i for i in range(len(examples) + 1)))
    for r, values in enumerate(examples):
        for n, value in enumerate(values):
            show(p, 75, 690 - 45 * r - 17 * n, value, font=font)
        show(p, 206, 690 - 45 * r, status, font=font)
    for text in read(p):
        assert " ".join(amounts) in text
        assert " ".join(names) in text
        assert all("".join(date) in text for date in dates)


def test_a_compound_that_fills_the_drawn_cell_stays_whole(tmp_path):
    pdfmetrics.registerFont(UnicodeCIDFont(SERIF))
    path = tmp_path / "terms.pdf"
    p = Canvas(str(path), invariant=1)
    ruled(p, (72, 124, 266), (706, 661, 616))
    for i, word in enumerate(["沿岸公園", "運営計画"]):
        show(p, 75, 690 - 17 * i, word)
    show(p, 134, 690, "新規")
    show(p, 75, 640, "施設")
    show(p, 134, 640, "既存")
    p.save()
    assert "沿岸公園運営計画" in doctwill.load(path).content


@pytest.mark.parametrize(
    ("printed", "wanted"),
    [
        ("公 園 整 備 計 画", "公園整備計画"),
        ("工 事 記 録", "工事記録"),
        ("承　認　記　録", "承認記録"),
        ("日 月 火 水 木 金 土", "日 月 火 水 木 金 土"),
    ],
)
def test_a_spaced_title_is_searchable_but_calendar_labels_stay_separate(tmp_path, printed, wanted):
    pdfmetrics.registerFont(UnicodeCIDFont(SERIF))
    path = tmp_path / "heading.pdf"
    p = Canvas(str(path), invariant=1)
    show(p, 112, 728, printed, size=22)
    for n in range(5):
        show(p, 72, 650 - 16 * n, "本計画の概要について連絡いたします。")
    for text in read(p):
        assert wanted in text


@pytest.mark.parametrize("across", [False, True])
def test_vertical_glyphs_read_down_rightmost_column_first(tmp_path, across):
    path = tmp_path / "vertical.pdf"
    pdfmetrics.registerFont(UnicodeCIDFont(SERIF, isVertical=True))
    columns = ["左側第一枚", "中央の内容", "右側の説明"]
    try:
        p = Canvas(str(path), invariant=1)
        if across:
            for r in range(5):
                for i, text in enumerate(columns):
                    show(p, 245 + i * 28, 714 - r * 12, text[r])
        else:
            for i, text in enumerate(columns):
                show(p, 245 + i * 28, 714, text)
        p.save()
    finally:
        pdfmetrics.registerFont(UnicodeCIDFont(SERIF))
    doc = doctwill.load(path)
    assert not doc.tables
    text = doc.content
    assert "".join(text.split()) == "".join(reversed(columns))
    assert all(text.count(word) == 1 for word in columns)
