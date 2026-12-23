"""Chinese and Japanese words have no blank inside, however wide a line is set. A gap that stands out among those beside
it is one, as between a name and a title."""

import doctwill
import pytest
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas
from test_pdf_characters import stream, to_unicode, write

SERIF, SANS = "HeiseiMin-W3", "HeiseiKakuGo-W5"
SIZE = 12
LEFT = 72
# The lines of one paragraph, each as wide as the others.
TEXT = [
    "港の事務所は令和7年の春に川の向こう側へ移り、窓口の数も二",
    "倍になりました。古い建物は町の人たちが集まる場所として使わ",
    "れ、毎月15日には市が立ちます。船の時刻は入口の板に書いて",
    "あります。",
]


@pytest.fixture
def canvas(tmp_path):
    for font in (SERIF, SANS):
        pdfmetrics.registerFont(UnicodeCIDFont(font))
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for i, line in enumerate(TEXT):
        show(canvas, LEFT, 760 - 18 * i, line)
    return canvas


def show(canvas, x, y, text, *, room=0.0, font=SERIF, size=SIZE):
    """Draws a text whose characters stand `room` sizes apart and returns where it ends."""
    line = canvas.beginText(x, y)
    line.setFont(font, size)
    line.setCharSpace(room * size)
    line.textOut(text)
    canvas.drawText(line)
    return x + (len(text) * (1 + room) - room) * size


def read(canvas):
    """The text of the file, and that of its passages."""
    canvas.save()
    (document,) = doctwill.ingest(canvas._filename)
    return doctwill.load(canvas._filename).content, "\n".join(chunk["text"] for chunk in document.chunks)


@pytest.mark.parametrize("room", [0.16, 0.5, 1.5, 2.5])
def test_a_word_that_is_set_wider_is_one_word(canvas, room):
    show(canvas, LEFT, 640, "港の事務所", room=room)
    for text in read(canvas):
        assert "\n港の事務所" in text


@pytest.mark.parametrize("room", [0.16, 0.5])
def test_a_word_in_an_array_or_in_runs_of_its_own(canvas, room):
    font = pdfmetrics.getFont(SERIF)
    line = canvas.beginText(LEFT, 640)
    line.setFont(SERIF, SIZE)
    codes = [f"({font.formatForPdf(c)})" for c in "川の向こう側"]
    line._code.append(f"[{f' {-1000 * room:.0f} '.join(codes)}] TJ")
    canvas.drawText(line)
    x = LEFT
    for i, c in enumerate("町の人たち"):
        x = show(canvas, x, 600, c, font=(SERIF, SANS)[i % 2]) + room * SIZE
    for text in read(canvas):
        assert "川の向こう側" in text
        assert "町の人たち" in text.replace("*", "")


@pytest.mark.parametrize("room", [0.4, 0.8])
def test_a_word_whose_last_character_is_a_run_of_its_own(canvas, room):
    """A matrix places each character. The last one has a text object of its own, and its gap is that of the others."""

    def place(line, at, c):
        line._code.append(f"1 0 0 1 {LEFT + at * (1 + room) * SIZE:.2f} 640 Tm")
        line.textOut(c)

    line = canvas.beginText(LEFT, 640)
    line.setFont(SERIF, SIZE)
    for at, c in enumerate("上場会社"):
        place(line, at, c)
    canvas.drawText(line)
    line = canvas.beginText(LEFT, 640)
    line.setFont(SERIF, SIZE)
    place(line, 4, "名")
    canvas.drawText(line)
    show(canvas, LEFT + 13 * SIZE, 640, "株式会社川岸製作所")
    for text in read(canvas):
        assert text.split()[-2:] == ["上場会社名", "株式会社川岸製作所"]


def test_a_paragraph_has_no_blank_where_a_line_ends(canvas):
    for text in read(canvas):
        assert "".join(TEXT) in text


@pytest.mark.parametrize(
    "words, gap",
    [
        (("谷藤幹子", "看護部長"), 1.0),
        (("総会資料", "令和七年度"), 0.5),
        (("第１四半期末", "第２四半期末"), 0.4),
        (("１２", "３４"), 0.4),
        (("議事録（案）", "総務課"), 1.2),
    ],
    ids=lambda value: "-".join(value) if isinstance(value, tuple) else str(value),
)
def test_a_gap_that_stands_out_is_a_blank(canvas, words, gap):
    x = LEFT
    for word in words:
        x = show(canvas, x, 640, word) + gap * SIZE
    for text in read(canvas):
        assert " ".join(words) in text


def test_the_empty_half_of_a_sign_is_no_blank(canvas):
    x = show(canvas, LEFT, 640, "其中：", font=SANS)
    x = show(canvas, x + 0.4 * SIZE, 640, "基本支出。")
    show(canvas, x + 0.5 * SIZE, 640, "項目支出")
    for text in read(canvas):
        assert "其中：基本支出。項目支出" in text.replace("*", "")


def test_a_character_below_wide_kana_is_part_of_its_word(canvas):
    """The small kana above a character are wider than it, so it has room at both sides."""
    x = show(canvas, LEFT, 640, "夏の間は")
    x = show(canvas, x + 0.45 * SIZE, 640, "貪")
    show(canvas, x + 0.45 * SIZE, 640, "り読む人")
    show(canvas, x - 1.45 * SIZE, 652, "むさぼ", size=0.63 * SIZE)
    for text in read(canvas):
        assert "夏の間は貪り読む人" in text


@pytest.mark.parametrize("blanks", [(" ", ""), ("", "  "), ("\u3000", "\u3000"), (" ", "  ")], ids=repr)
def test_written_blanks_where_a_line_ends_are_none(canvas, blanks):
    """The page does not show them: a writer sets the lines of an item in with blanks."""
    behind, before = blanks
    for i, line in enumerate(TEXT):
        if i and before:
            show(canvas, LEFT - len(before) * SIZE / 2, 600 - 18 * i, before, font=SANS)
        show(canvas, LEFT, 600 - 18 * i, line + behind)
    for text in read(canvas):
        assert text.count("".join(TEXT)) == 2


def test_a_sign_that_begins_no_line_takes_its_letter_along(canvas):
    show(canvas, LEFT, 640, TEXT[0][:-2])
    show(canvas, LEFT, 622, "倍」、" + TEXT[1][4:])
    show(canvas, LEFT, 604, TEXT[2])
    for text in read(canvas):
        assert TEXT[0][:-2] + "倍」、" + TEXT[1][4:] in text


@pytest.mark.parametrize("letters, blank", [(1, ""), (2, ""), (5, " ")])
def test_a_line_that_begins_far_to_the_right_had_room(canvas, letters, blank):
    """The date at the right edge above a name. The first line of a paragraph is set in as well, by a letter or two."""
    lines = ["令和三年五月七日金曜日午前"[: 14 - letters], "青空町立図書館本館受付係御中"]
    for i, line in enumerate(lines):
        show(canvas, 432 - SIZE * len(line), 640 - 18 * i, line)
    for text in read(canvas):
        assert blank.join(lines) in text


def test_the_number_of_an_item_begins_a_text_of_its_own(canvas):
    lines = [
        "この規約は会員の権利と義務を定め、会の運営に役立てるものと",
        "（２）会費は毎年四月の末日までに会計の係へ納め、領収の書を",
        "三、総会は年に一度、春の最初の日曜に開き、会の予算と決算を",
        "確かめる。会の歩みを記した本は平成二十三、四年に出し、平成二十",
        "五、六年に直した。",
    ]
    for i, line in enumerate(lines):
        show(canvas, LEFT, 640 - 18 * i, line)
    for text in read(canvas):
        assert "ものと（２）" not in text and "ものと" in text and "（２）会費" in text
        assert "の書を三、" not in text and "の書を" in text and "三、総会" in text
        assert "平成二十五、六年に直した。" in text


def ruled(canvas, xs, ys):
    for x in xs:
        canvas.line(x, ys[-1], x, ys[0])
    for y in ys:
        canvas.line(xs[0], y, xs[-1], y)


def test_a_word_cut_in_the_line_of_a_cell(canvas):
    ruled(canvas, (72, 126, 260), (650, 605, 560))
    for row, (name, rest, words) in enumerate(
        [("デイサー", "ビス", "週に三回"), ("訪問介護", "計画", "月に一回")]
    ):
        show(canvas, 75, 634 - 45 * row, name)
        show(canvas, 75, 618 - 45 * row, rest)
        show(canvas, 130, 634 - 45 * row, words)
    for text in read(canvas):
        assert "デイサービス" in text
        assert "訪問介護計画" in text


def test_the_items_of_a_cell_stay_apart(canvas):
    """Each of them had room for the first letter of the next one."""
    ruled(canvas, (72, 200, 330), (650, 590, 530))
    for row, items in enumerate(
        [("役員報酬", "給料手当", "賞与引当金繰入額"), ("旅費", "通信運搬費", "消耗什器備品費")]
    ):
        for line, item in enumerate(items):
            show(canvas, 75, 634 - 60 * row - 17 * line, item)
        show(canvas, 206, 634 - 60 * row, "前年度と同じ")
    for text in read(canvas):
        assert "役員報酬 給料手当 賞与引当金繰入額" in text
        assert "旅費 通信運搬費 消耗什器備品費" in text


def test_a_word_that_fills_its_cell(canvas):
    ruled(canvas, (72, 180, 290), (650, 630, 610))
    for row, (name, words) in enumerate([("品名", "備考"), ("空気圧", "週に三回")]):
        x = 78
        for c in name:
            x = show(canvas, x, 635 - 20 * row, c) + 2 * SIZE
        x = 186
        for c in words:
            x = show(canvas, x, 635 - 20 * row, c) + (0 if row else 2 * SIZE)
    for text in read(canvas):
        assert all(word in text for word in ("品名", "備考", "空気圧"))


@pytest.mark.parametrize("room", [0.5, 0.8, 1.0, 1.4, 2.6])
def test_a_word_that_is_set_wider_in_a_cell(canvas, room):
    ruled(canvas, (72, 290, 420), (650, 630, 610))
    for row, (name, words) in enumerate([("電線の太さ", "二ミリから十九ミリ"), ("外形寸法", "二八〇ミリ")]):
        show(canvas, 78, 635 - 20 * row, name, room=room)
        show(canvas, 296, 635 - 20 * row, words)
    for text in read(canvas):
        assert "電線の太さ" in text
        assert "外形寸法" in text


def test_two_numbers_below_each_other_in_a_cell(canvas):
    """They fill their lines, as the number does that a text goes on with."""
    ruled(canvas, (72, 144, 260), (650, 605, 560))
    for row, (lines, words) in enumerate(
        [(("１２", "３４"), "週に三回"), (("令和元年１", "２月から"), "月に一回")]
    ):
        for line, text in enumerate(lines):
            show(canvas, 75, 634 - 45 * row - 16 * line, text)
        show(canvas, 150, 634 - 45 * row, words)
    for text in read(canvas):
        assert "１２ ３４" in text
        assert "令和元年１２月から" in text


def tagged(path, rows):
    """A table of tags: each cell is a list of paragraphs, each paragraph a list of lines of 12 points."""
    chars = sorted({c for row in rows for cell in row for lines in cell for line in lines for c in line})
    code = {c: 33 + i for i, c in enumerate(chars)}
    maps = [f"<{n:02x}><{ord(c):04x}>".encode() for c, n in code.items()]
    font = f"<</Type/Font/Subtype/TrueType/BaseFont/Gothic/FirstChar 33/LastChar {32 + len(chars)}"
    content, objects, number, mark, y = [], {}, 20, 0, 700
    table = []
    for row in rows:
        cells = []
        for column, cell in enumerate(row):
            down = y
            paragraphs = []
            for lines in cell:
                marks = []
                for line in lines:
                    text = "".join(f"{code[c]:02x}" for c in line)
                    content.append(
                        f"/P<</MCID {mark}>>BDC BT /F 12 Tf {72 + 140 * column} {down} Td <{text}> Tj ET EMC"
                    )
                    marks.append(str(mark))
                    mark += 1
                    down -= 16
                objects[number] = f"<</Type/StructElem/S/P/P 11 0 R/Pg 3 0 R/K[{' '.join(marks)}]>>".encode()
                paragraphs.append(f"{number} 0 R")
                number += 1
            objects[number] = f"<</Type/StructElem/S/TD/P 11 0 R/K[{' '.join(paragraphs)}]>>".encode()
            cells.append(f"{number} 0 R")
            number += 1
        objects[number] = f"<</Type/StructElem/S/TR/P 11 0 R/K[{' '.join(cells)}]>>".encode()
        table.append(f"{number} 0 R")
        number += 1
        y -= 60
    objects |= {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 10 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R>>>>>>",
        4: stream("\n".join(content).encode()),
        5: f"{font}/Widths[{'1000 ' * len(chars)}]/ToUnicode 6 0 R>>".encode(),
        6: stream(to_unicode(b"\n".join([b"%d beginbfchar" % len(maps), *maps, b"endbfchar"]))),
        10: b"<</Type/StructTreeRoot/K 11 0 R>>",
        11: f"<</Type/StructElem/S/Table/P 10 0 R/K[{' '.join(table)}]>>".encode(),
    }
    return write(path, objects)


def test_the_lines_of_a_cell_of_tags(tmp_path):
    """A full line goes on in the next one. Another paragraph and a line that had room are items of their own."""
    rows = [
        [[["委員会等に出席", "した委員への手当"]], [["会場借上料"], ["会場設営費"]]],
        [[["北海道", "京都府と大阪府"]], [["前年度と同じ"]]],
    ]
    path = tagged(tmp_path / "a.pdf", rows)
    (document,) = doctwill.ingest(path)
    for text in (doctwill.load(path).content, "\n".join(chunk["text"] for chunk in document.chunks)):
        for words in (
            "委員会等に出席した委員への手当",
            "会場借上料 会場設営費",
            "北海道 京都府と大阪府",
            "前年度と同じ",
        ):
            assert words in text
