"""Where the lines of a running text go on: down the column in columns that were painted across the page, and below the
number in front of a paragraph. The lines of a table do neither."""

import doctwill
import pytest
from reportlab.lib.utils import simpleSplit
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas

SIZE = 10
JAPANESE = "HeiseiMin-W3"
CHINESE = "STSong-Light"
KOREAN = "HYSMyeongJo-Medium"

HARBOUR = {
    JAPANESE: (
        "港の事務所は春に川の向こう側へ移り窓口の数も二倍になったため朝の混雑はなくなり船の人たちは"
        "手続きをすぐに終えられるようになった。古い建物は町の人たちが集まる場所として使われ毎月の市には"
        "近くの村からも野菜や花を売る人たちが来て広場は昼まで人でいっぱいになる。"
    ),
    CHINESE: (
        "港口办公室今年春天搬到河对岸以后窗口增加了一倍早晨不再拥挤船员很快就能办完手续离开码头。"
        "旧楼现在是居民聚会的地方每个月的集市上附近村庄的人们也来出售蔬菜和鲜花广场上直到中午都挤满了人"
        "孩子们在河边玩耍老人们坐在树下聊天。"
    ),
    KOREAN: (
        "항구 사무소는 올해 봄에 강 건너편으로 옮겼고 창구도 두 배로 늘어나서 아침의 혼잡이 사라졌으며 "
        "선원들은 이제 서류를 금방 끝낼 수 있게 되었다. 오래된 건물은 마을 사람들이 모이는 장소로 쓰이고 "
        "매달 열리는 장날에는 가까운 마을에서도 채소와 꽃을 파는 사람들이 찾아온다."
    ),
}
LIGHTHOUSE = {
    JAPANESE: (
        "島の灯台は百年前に石で造られ嵐の夜にも船に道を示してきたが今では機械が明かりをともすので"
        "番人は週に一度だけ島へ渡り窓を拭いて油をさす。訪れる人は階段を上り海と町を一度に見渡すことが"
        "でき晴れた日には遠くの山まで見えると案内の人は話している。"
    ),
    CHINESE: (
        "岛上的灯塔是一百年前用石头建造的暴风雨的夜晚也为船只指明方向如今灯光由机器点亮看守人每周只上岛"
        "一次擦拭窗户并给机器上油。游客可以沿着楼梯走上塔顶同时看到大海和小镇天气晴朗的时候连远处的山"
        "也看得清清楚楚导游这样告诉大家。"
    ),
    KOREAN: (
        "섬의 등대는 백 년 전에 돌로 지어졌고 폭풍이 치는 밤에도 배에게 길을 알려 주었으나 지금은 기계가 "
        "불을 켜기 때문에 지기는 일주일에 한 번만 섬에 건너가 창문을 닦는다. 찾아오는 사람들은 계단을 올라 "
        "바다와 마을을 한눈에 볼 수 있고 맑은 날에는 먼 산까지 보인다고 한다."
    ),
}


@pytest.fixture
def canvas(tmp_path):
    for font in (JAPANESE, CHINESE, KOREAN):
        pdfmetrics.registerFont(UnicodeCIDFont(font))
    return Canvas(str(tmp_path / "a.pdf"), invariant=1)


def broken(text, font, width):
    """The lines of a paragraph: Chinese and Japanese ones break behind any letter."""
    if font not in (JAPANESE, CHINESE):
        return simpleSplit(text, font, SIZE, width)
    count = int(width // SIZE)
    return [text[i : i + count] for i in range(0, len(text), count)]


def draw(canvas, font, rows, columns, top=700, pitch=15):
    """Draws the fields of each row one after the other, across the page."""
    canvas.setFont(font, SIZE)
    for r, row in enumerate(rows):
        for x, text in zip(columns, row, strict=False):
            canvas.drawString(x, top - pitch * r, text)


def content(canvas):
    canvas.save()
    return doctwill.load(canvas._filename).content


def letters(text):
    return "".join(text.split())


def tables(text):
    return "|" in text or "<table" in text


@pytest.mark.parametrize("font", [JAPANESE, CHINESE, KOREAN])
@pytest.mark.parametrize("width", [140, 200])
def test_columns_of_a_script_without_capitals_painted_across_the_page_are_read_down(canvas, font, width):
    texts = HARBOUR[font], LIGHTHOUSE[font]
    left, right = (broken(text, font, width) for text in texts)
    count = min(len(left), len(right))
    rows = list(zip(left, right, strict=False))
    draw(canvas, font, rows, (60, 60 + width + 30))
    text = content(canvas)
    assert not tables(text), text
    read = letters(text)
    for lines in (left[:count], right[:count]):
        assert letters("".join(lines)) in read, text
    assert read.index(letters(left[count - 1])) < read.index(letters(right[0])), text


@pytest.mark.parametrize(
    "rows",
    [
        # Names as wide as each other fill their column to its edge.
        [
            ("東の港", "北の町"),
            ("西の港", "南の町"),
            ("古い橋", "川の家"),
            ("新しい", "山の家"),
            ("石の橋", "森の家"),
        ],
        # Longer texts end where they end.
        [
            ("港の事務所の窓口と待合室", "月曜日から金曜日までの午前九時から午後五時まで"),
            ("島の灯台の見学", "土曜日と日曜日の午後"),
            ("川の渡し船の乗り場と切符売り場", "毎日の朝七時から日の入りまで"),
            ("町の図書館", "火曜日から土曜日までの午前十時から"),
            ("古い水車小屋の展示室", "春と夏の間の日曜日"),
        ],
    ],
    ids=["short", "long"],
)
def test_a_table_without_lines_in_japanese_stays_a_table(canvas, rows):
    draw(canvas, JAPANESE, rows, (60, 290), pitch=16)
    text = content(canvas)
    assert tables(text), text
    for left, right in rows:
        assert any(left in line and right in line for line in text.splitlines()), text


ARTICLES = [
    " ".join(lines)
    for lines in (
        (
            "The office of the harbour keeps a list of all boats that lie at the quay during the night,",
            "of the names of their owners and of the day on which they came.",
        ),
        (
            "A boat that stays longer than three days pays the fee for each further day before it leaves",
            "the harbour again, also when it was moved to another place.",
        ),
        (
            "The master of the harbour may give a boat another place when the quay is needed for a",
            "larger one, or when the water at the wall is too low for it.",
        ),
        (
            "Nets and boxes are to be taken away from the quay on the same day on which they were",
            "unloaded there, so that the next boat finds room for its own.",
        ),
    )
]
LAW = [
    "为了维护港口的秩序保护船员和居民的安全根据国家有关规定并且结合本港口的实际情况制定本办法请所有船只认真遵守。",
    "在港口停留超过三天的船只应当在离开以前按照规定的标准向办公室缴纳费用逾期没有缴纳的船只不得离开港口的水域。",
    "码头需要停靠更大的船只的时候港口负责人可以为其他船只安排另外的位置船长应当在接到通知以后立即把船移到那里。",
    "渔网和箱子应当在卸货的当天从码头搬走不得影响其他船只的正常作业违反规定的由办公室负责清理费用由船主承担。",
]


def articles(texts, font, name, gap, *, own=False, width=400):
    """Paragraphs with a `name` in front of each. Their text goes on below it, or in a column of its `own`."""
    rows = []
    for n, text in enumerate(texts, 1):
        first = broken(text, font, width - gap)[0]
        rest = broken(text[len(first) :].strip(), font, width - gap if own else width)
        rows.append((name.format("一二三四"[n - 1] if font == CHINESE else n), first))
        rows.extend(("", line) if own else (line,) for line in rest)
    return rows


@pytest.mark.parametrize(
    "font, texts, name, gap",
    [("Helvetica", ARTICLES, "Art. {}", 70), (CHINESE, LAW, "第{}条", 60)],
    ids=["latin", "chinese"],
)
def test_a_paragraph_goes_on_below_its_number(canvas, font, texts, name, gap):
    rows = articles(texts, font, name, gap)
    draw(canvas, font, rows, (72, 72 + gap), pitch=14)
    text = content(canvas)
    assert not tables(text), text
    read = letters(text.replace("*", ""))
    numbers = [row[0] for row in rows if len(row) == 2]
    for number, article in zip(numbers, texts, strict=True):
        assert letters(number + article) in read, text


@pytest.mark.parametrize("font, texts, name", [("Helvetica", ARTICLES, "Art. {}"), (CHINESE, LAW, "第{}条")])
def test_a_text_that_goes_on_in_its_own_column_is_whole(canvas, font, texts, name):
    draw(canvas, font, articles(texts, font, name, 70, own=True), (72, 142), pitch=14)
    text = letters(content(canvas))
    for article in texts:
        assert letters(article) in text


def test_titles_of_groups_between_the_rows_stay_in_the_table(canvas):
    rows = [
        ("Boats", "Berths that are kept free for them in winter and in summer"),
        ("Boats under repair in the yard",),
        ("Trawlers", "Two at the northern quay and one below the bridge"),
        ("Ferries", "One at the northern quay while the river carries ice"),
        ("Boats that carry goods up the river",),
        ("Barges", "Four along the wall of the old mill and two at the lock"),
        ("Tugs", "One beside the office of the harbour at all times"),
    ]
    draw(canvas, "Helvetica", rows, (72, 200), pitch=16)
    text = content(canvas)
    assert tables(text), text
    assert text.count("<tr>") + text.count("\n|") >= len(rows), text


def test_labels_of_two_lines_that_reach_below_the_amounts_stay_in_the_table(canvas):
    rows = [
        ("Income for each share", "$ 1.20", "$ 1.10"),
        ("paid in the course of the year to the owners of all shares",),
        ("Income for each note", "$ 0.45", "$ 0.40"),
        ("paid in the course of the year to the owners of all notes",),
        ("Fees of the harbour", "$ 3.05", "$ 2.95"),
        ("taken from boats that stay longer than three days",),
        ("Fees of the bridge", "$ 0.75", "$ 0.70"),
        ("Rent of the yard", "$ 2.15", "$ 2.05"),
    ]
    draw(canvas, "Helvetica", rows, (72, 240, 320), pitch=14)
    text = content(canvas)
    assert tables(text), text
    for name, *amounts in (row for row in rows if len(row) == 3):
        assert any(name in line and all(a in line for a in amounts) for line in text.splitlines()), text
