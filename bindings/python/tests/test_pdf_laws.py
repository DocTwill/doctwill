"""Chapters and articles of laws in Chinese, Japanese and Korean. Word makes their numbers bold by an outline around each
letter, and all lines of a page can stand equally far apart."""

import doctwill
import pytest
from test_pdf_characters import stream, write

SMALL = [
    "（二〇〇四年八月二十八日第十届代表大会常务委员会第十一次会议通过根据二〇一五年四月",
    "二十四日第十二届代表大会常务委员会第十四次会议关于修改港口法等六部法律的决定修正",
    "二〇一九年四月二十三日第十三届代表大会常务委员会第十次会议第二次修正并重新公布）",
]


def law(tmp_path, lines, small=SMALL):
    """A page with small print at its head. A line has its height and its pieces: the left edge, the text, and whether it is
    bold by an outline."""
    lines = [(740 - 14 * n, [(72, text, False)], 9) for n, text in enumerate(small)] + [
        (*line, 14) for line in lines
    ]
    used = sorted({c for _, pieces, _ in lines for _, text, _ in pieces for c in text})
    table = b"".join(b"<%04X><%04X>\n" % (ord(c), ord(c)) for c in used)
    unicode = (
        b"/CIDInit/ProcSet findresource begin begincmap /CMapType 2 def\n"
        b"1 begincodespacerange <0000><FFFF> endcodespacerange\n"
        b"%d beginbfchar\n%sendbfchar endcmap end" % (len(used), table)
    )
    content = b"0 g 0 G\n"
    for y, pieces, size in lines:
        for x, text, bold in pieces:
            state = b"2 Tr 0.4 w" if bold else b"0 Tr"
            code = text.encode("utf-16-be").hex().encode()
            content += b"BT %s /F %d Tf %d %d Td <%s> Tj ET\n" % (state, size, x, y, code)
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type0/BaseFont/SimSun/Encoding/Identity-H/ToUnicode 6 0 R/DescendantFonts[<</Type/Font"
        b"/Subtype/CIDFontType2/BaseFont/SimSun/DW 1000/W[32 126 500]"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>",
        6: stream(unicode),
    }
    return doctwill.load(write(tmp_path / "law.pdf", objects)).content


@pytest.mark.parametrize(
    "titles",
    [
        ["Our goals", "Method", "Findings"],
        ["目標", "方法", "結果"],
        ["はじめに", "取引先に関する調査", "結果の概要"],
        ["Setup", "Design", "Procedure", "Analysis"],
    ],
)
def test_distinct_short_headings_keep_their_own_lines(tmp_path, titles):
    lines = [(640 - 40 * n, [(72, title, True)]) for n, title in enumerate(titles)]
    text = law(tmp_path, lines)
    assert [line.lstrip("# ") for line in text.splitlines() if line.startswith("#")] == titles


def test_each_chapter_and_each_article_begins_a_paragraph(tmp_path):
    chapters = ["第一章", "第二章", "第三章", "第四章"]
    names = ["总则", "港口的规划", "港口的安全与船舶的管理", "法律责任"]
    lines = [
        (640 - 36 * n, [(160, chapter, True), (202, "    ", True), (230, name, True)])
        for n, (chapter, name) in enumerate(zip(chapters, names))
    ]
    lines += [
        (460, [(250, "第一章", True), (292, "    ", True), (320, "总则", True)]),
        (400, [(100, "第一条", True), (170, "为了规范港口的管理，确立港口的法律地位，保护各方", False)]),
        (380, [(72, "的合法权益，制定本法。", False)]),
        (344, [(100, "第二条", True), (170, "本法所称港口，是指船舶可以出入的水域和陆域的", False)]),
        (324, [(72, "总和，由一个或者多个港区组成。", False)]),
    ]
    text = law(tmp_path, lines)
    # Only where a paragraph begins and ends is asked here, not its blanks.
    paragraphs = [part.lstrip("#").replace("*", "").replace(" ", "") for part in text.split("\n\n")]
    for chapter, name in zip(chapters, names):
        assert chapter + name in paragraphs
    assert "第一条为了规范港口的管理，确立港口的法律地位，保护各方的合法权益，制定本法。" in paragraphs
    assert "第二条本法所称港口，是指船舶可以出入的水域和陆域的总和，由一个或者多个港区组成。" in paragraphs
    # The number of an article before its text is a label and no title.
    assert not [line for line in text.split("\n") if line.startswith("#") and "条" in line]


@pytest.mark.parametrize("inside", ["第三条的规定", "第三条 第一款的规定"])
def test_a_sentence_that_names_an_article_goes_on(tmp_path, inside):
    lines = [
        "违反本法规定，未经批准在港口建设设施的，由港口的主管部门依照",
        f"{inside}责令改正，并处以罚款；造成损失的，应当赔偿所有的",
        "损失。港口的主管部门应当把决定告诉当事人，并且说明理由和依据。",
        "当事人对决定不服的，可以在六十日以内申请复议，也可以起诉。",
    ]
    text = law(tmp_path, [(600 - 20 * n, [(72, line, False)]) for n, line in enumerate(lines)])
    assert f"由港口的主管部门依照{inside}责令改正" in text.replace("\n", "")


@pytest.mark.parametrize(
    "articles",
    [
        [
            "第１条（目的）この規則は港の使い方を定める。",
            "第２条（定義）この規則で船とは水に浮かぶものをいう。",
            "第３条（届出）船の長は港に入る前に届け出る。",
        ],
        [
            "제1조(목적) 이 규칙은 항구의 사용을 정한다",
            "제2조(정의) 이 규칙에서 배란 물에 뜨는 것을 말한다",
            "제3조(신고) 선장은 항구에 들어오기 전에 신고한다",
        ],
    ],
    ids=["Japanese", "Korean"],
)
def test_articles_with_their_names_in_brackets(tmp_path, articles):
    text = law(tmp_path, [(600 - 20 * n, [(72, line, False)]) for n, line in enumerate(articles)], small=[])
    lines = [line for line in text.split("\n") if line]
    assert [line[:3] for line in lines] == [line[:3] for line in articles]
