"""A column cut must not detach the ends of lines within a tagged paragraph."""

import itertools
import random
import re

import doctwill
import pytest
from test_pdf_characters import array, codes, stream, to_unicode, write
from test_pdf_mapping import composite
from test_pdf_order import FONTS, key, t, width


def tagged_page(path, data, order, fonts=FONTS, roles=None):
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 7 0 R/MarkInfo<</Marked true>>>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>/StructParents 0>>",
        7: b"<</Type/StructTreeRoot/K[%s]>>" % b" ".join(b"%d 0 R" % (8 + k) for k in order),
        **fonts,
    }
    for i in order:
        role = (roles or {}).get(i, b"P")
        objects[8 + i] = b"<</Type/StructElem/S/%s/P 7 0 R/Pg 3 0 R/K %d>>" % (role, i)
    objects[4] = stream(data)
    return write(path, dict(sorted(objects.items())))


def reports(path, *, count=13, gap=2.5):
    # The type changes at a word space, in the same place on every line.
    starts = [f"Le groupe de travail du secteur {i:02}" for i in range(count)]
    ends = [f"a remis son rapport le {i + 1:02} septembre." for i in range(count)]
    data = b"/P <</MCID 0>> BDC "
    for i, (a, b) in enumerate(zip(starts, ends, strict=True)):
        top = 80 + 14 * i
        data += t(45, top, a, 10)
        data += t(45 + width(a, 10) + gap, top, b, 10, b"F2")
    data += b"EMC"
    text = doctwill.load(tagged_page(path, data, [0])).content
    return text, starts, ends


@pytest.mark.parametrize("count", [13, 18])
def test_a_single_tag_does_not_turn_line_ends_into_a_second_column(tmp_path, count):
    text, starts, ends = reports(tmp_path / "reports.pdf", count=count)
    expected = " ".join(a + " " + b for a, b in zip(starts, ends, strict=True))
    assert key(text) == key(expected), text


def test_a_real_gutter_inside_one_tag_keeps_the_columns_separate(tmp_path):
    text, starts, ends = reports(tmp_path / "columns.pdf", gap=150)
    assert key(text) == key(" ".join(starts + ends)), text


@pytest.mark.parametrize("tags", [[0, 1], [1, 0, 3, 2]])
def test_do_not_cross_distinct_tags_even_when_the_tree_omits_some(tmp_path, tags):
    data = b""
    left = ["Late morning rain", "Strong winds"]
    right = ["arrived early", "blew all day"]
    for i, (a, b) in enumerate(zip(left, right, strict=True)):
        data += b"/P <</MCID %d>> BDC " % i + t(45, 85 + i * 20, a, 10) + b"EMC "
        data += b"/P <</MCID %d>> BDC " % (i + 2)
        data += t(45 + width(a + " ", 10), 85 + i * 20, b, 10, b"F2") + b"EMC "
    path = tagged_page(tmp_path / "distinct.pdf", data, tags)
    text = doctwill.load(path).content
    rows = left + right
    order = tags if len(tags) == 4 else range(4)
    assert key(text) == key(" ".join(rows[i] for i in order)), text


def test_the_rest_of_a_wrapped_note_must_not_be_left_behind(tmp_path):
    a = t(45, 80, "Crossing times", 10)
    first = t(45 + width("Crossing times ", 10), 80, "on the river", 10, b"F2")
    rest = t(55, 94, "in spring", 10, b"F2")
    b = t(45, 120, "Other notes", 10)
    data = b"/P <</MCID 0>> BDC " + a + b"EMC " + first + rest
    data += b"/P <</MCID 1>> BDC " + b + b"EMC "
    path = tagged_page(tmp_path / "wrap.pdf", data, [0, 1])
    text = doctwill.load(path).content
    assert key(text) == key("Crossing times Other notes on the river in spring"), text


@pytest.mark.parametrize("footer", [False, True])
@pytest.mark.parametrize("leading", [14, 25])
def test_a_number_inside_a_line_does_not_move_indented_lines_ahead_of_it(tmp_path, leading, footer):
    text = (
        "小河邊的樹林現在有了很多新的朋友每到春天就有遠方來的飛鳥在這裡休息"
        "等到秋天又會一起往南邊的島嶼飛去他們沿著海岸一路找尋安全的地方"
    )
    alphabet = "".join(sorted(set(text)))
    font = composite(extra=b"/ToUnicode 9 0 R").replace(b"/DW 600", b"/DW 1000")
    fonts = {
        5: b"<</Type/Font" + font + b">>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/Courier>>",
        9: stream(to_unicode(array(b" ", signs=alphabet, width=2), width=2)),
    }

    def piece(x, top, s):
        code = codes(s, alphabet, width=2)
        return b"BT /F1 12 Tf 1 0 0 1 %d %d Tm %s Tj ET\n" % (x, 792 - top, code)

    data = b"/P <</MCID 0>> BDC "
    if footer:
        # Some files put the body and the pagination artifact inside
        # the same marked item. Leave those to the page-level reader.
        data += b"/Artifact <</Type /Pagination /Subtype /Footer>> BDC "
        data += t(280, 745, "9842", 10, b"F2") + b"EMC "
    expected = []
    for i in range(18):
        line = text[i : i + (19 if i % 4 == 1 else 28)]
        x = 82 if i % 7 == 0 else 154 if i % 4 == 2 else 130
        top = 65 + i * leading
        if i % 3 == 0:
            first, last = line[:14], line[14:]
            number = str(10 + i)
            mid = x + 12 * len(first) + 1
            data += piece(x, top, first)
            data += t(mid, top, number, 12, b"F2")
            data += piece(mid + 15, top, last)
            expected.append(first + number + last)
        else:
            data += piece(x, top, line)
            expected.append(line)
    path = tagged_page(tmp_path / "indents.pdf", data + b"EMC", [0], fonts)
    doc = doctwill.load(path)
    assert key(doc.content) == key("".join(expected))
    if footer:
        assert doc.metadata["page_furniture"] == [{"page": 1, "place": "footer", "text": "9842"}]


@pytest.mark.parametrize("sign", ["$", "£"])
@pytest.mark.parametrize("gap", [2, 60, 250])
def test_the_sign_of_a_price_stays_in_its_tagged_row(tmp_path, sign, gap):
    """A sign in a type of its own. Its loss called for a reading of the page that has no headings."""
    data = b"/P <</MCID 0>> BDC " + t(72, 60, "Soups and starters", 20) + b"EMC "
    rows = [
        ("Tomato soup", "5.00"),
        ("Onion soup", "5.50"),
        ("Fried shrimps", "13.50"),
        ("Garlic bread", "4.00"),
    ]
    for i, (name, price) in enumerate(rows, 1):
        top, x = 70 + 40 * i, 72 + width("Fried shrimps", 10) + gap
        data += b"/P <</MCID %d>> BDC " % i + t(72, top, name, 10)
        data += t(x, top, sign, 10, b"F2") + t(x + width(sign, 10), top, price, 10)
        data += t(72, top + 12, "with bread and butter", 10) + b"EMC "
    path = tagged_page(tmp_path / "menu.pdf", data, range(5))
    text = doctwill.load(path).content.replace("\\", "").replace("*", "")
    assert "# Soups and starters\n" in text
    for name, price in rows:
        at = text.index(name)
        assert at < text.index(sign + price) < text.index("bread and butter", at), text


LEFT = """The bus leaves at eight in the
morning from the square before
the town hall. Bring your card
and a warm coat, since the wind
on the pier is cold in spring.
The first stop is the old port
with its market, where there is
time for a cup of coffee."""
RIGHT = """The second stop is the tower at
the end of the pier. Those who
climb it see the whole bay and
the islands behind it. The last
stop is the museum of ships at
the river. It closes at five in
the evening, and the bus goes
home at a quarter past five."""


@pytest.mark.parametrize("title", ["", "The journey to the coast"])
def test_one_tag_around_a_page_tells_nothing_of_its_columns(tmp_path, title):
    """Some programs put all of a page into one paragraph. Its lines were read across the columns."""
    data = b"/P <</MCID 0>> BDC " + t(72, 60, title, 20)
    for x, words in ((72, LEFT), (320, RIGHT)):
        data += b"".join(t(x, 100 + 12 * i, a, 10) for i, a in enumerate(words.split("\n")))
    text = doctwill.load(tagged_page(tmp_path / "columns.pdf", data + b"EMC", [0])).content
    assert key(text.replace("#", "")) == key(f"{title} {LEFT} {RIGHT}")
    assert text.startswith("# " + title if title else "The bus"), text


def test_one_tag_around_a_page_tells_nothing_of_its_boxes(tmp_path):
    lines = ["Donation:", "$40", "Casino", "playing", "discount:", "$25"]
    data = b"/P <</MCID 0>> BDC "
    for x in (60, 480):
        data += b"".join(t(x, 200 + 20 * i, a, 12) for i, a in enumerate(lines))
    notice = ["The charm of the famous pier and", "the shops around it are just too", "good to be missed!"]
    data += b"".join(t(180, 200 + 14 * i, a, 11) for i, a in enumerate(notice)) + b"EMC"
    one = doctwill.load(tagged_page(tmp_path / "one.pdf", data, [0])).content
    none = doctwill.load(tagged_page(tmp_path / "none.pdf", data, [])).content
    assert one == none and "Casino" in one


SYLLABLES = re.findall(
    "[a-z]+", "ky ri e e lei son chri ste do mi ne je su rex coe les tis de us pa ter om ni po tens"
)


@pytest.mark.parametrize("seed", [3, 51, 73, 85, 122])
def test_the_rows_of_a_chant_in_one_tag_stay_whole(tmp_path, seed):
    """Signs of music are drawn over each syllable, and the syllables of a word stand far apart. The layout cut the rows
    into pieces and read them in another order."""
    draw = random.Random(seed)
    many, lead, signs = draw.choice((4, 6, 8, 11)), draw.choice((40, 50, 60)), draw.choice((1, 2, 3))
    gaps, end = draw.choice(((0.6, 1.2, 1.8), (1.2, 2.6, 4), (0.8, 3, 6))), draw.choice((330, 430, 520))
    data, rows, syllables = b"/P <</MCID 0>> BDC ", [], itertools.cycle(SYLLABLES)
    for top in range(90, 90 + lead * many, lead):
        x, row = 60, []
        while x < end:
            row.append(next(syllables))
            for i in range(signs):
                data += t(x + 2 + 6 * i, top - 14 - draw.choice((0, 3, 7, 12)), "~", 18)
            data += t(x, top, row[-1], 14)
            x += 7 * len(row[-1]) + 14 * draw.choice(gaps)
        rows.append(" ".join(row))
    text = doctwill.load(tagged_page(tmp_path / "chant.pdf", data + b"EMC", [0])).content
    text = " ".join(re.sub(r"[~|#*\\-]", " ", text).split())
    assert [row for row in rows if row not in text] == [], text


def test_one_tag_around_a_page_can_name_its_heading(tmp_path):
    data = b"/H1 <</MCID 0>> BDC " + t(72, 300, "Annual report", 10) + b"EMC"
    path = tagged_page(tmp_path / "title.pdf", data, [0])
    path.write_bytes(path.read_bytes().replace(b"/StructElem/S/P", b"/StructElem/S/H", 1))
    assert doctwill.load(path).content.strip() == "# Annual report"


@pytest.mark.parametrize("painted", ["first", "last", "rows"])
@pytest.mark.parametrize("size", [11, 14, 17])
@pytest.mark.parametrize("gap", [20, 68])
def test_two_lists_inside_one_tag_keep_their_own_titles(tmp_path, painted, size, gap):
    left = ["Sheltered waiting room", "Warm drinks available", "Reserved seating", "Assistance by request"]
    right = ["Pedestrian access", "Covered cycle racks", "Ticket machines", "Parking for visitors"]
    titles = ["On the vessel", "Near the terminal"]
    text = t(50, 70, "Local travel information", 18, b"F2")
    names = [t(50 + 260 * i, 135, title, size, b"F2") for i, title in enumerate(titles)]
    a = [t(50, 135 + gap + 15 * i, "• " + item, 11) for i, item in enumerate(left)]
    b = [t(310, 135 + gap + 15 * i, "• " + item, 11) for i, item in enumerate(right)]
    if painted == "rows":
        runs = names + [part for row in zip(a, b, strict=True) for part in row]
    else:
        runs = names + a + b if painted == "first" else a + b + names
    data = b"/P <</MCID 0>> BDC " + text + b"".join(runs) + b" EMC"
    doc = doctwill.load(tagged_page(tmp_path / "lists.pdf", data, [0]))
    expected = " ".join([titles[0], *left, titles[1], *right])
    assert key(doc.content).count(key(expected)) == 1
    assert not doc.tables


@pytest.mark.parametrize("painted", ["rows", "labels", "totals"])
@pytest.mark.parametrize(("size", "pitch"), [(11, 21), (11, 29), (15, 21)])
def test_the_labels_of_totals_inside_one_tag_belong_to_their_rows(tmp_path, painted, size, pitch):
    rows = [
        ["Item", "Cost", "Hours"],
        ["Component one", "95", "3"],
        ["Component two", "18", "2"],
        ["Shipping fee", "18", "1"],
        ["Laboratory work", "24", "6"],
        ["Before taxes", "155", "12"],
        ["Including taxes", "183", "12"],
    ]
    cells = []
    for i, row in enumerate(rows):
        for j, text in enumerate(row):
            strong = i == 0 or j == 0 and i >= len(rows) - 2
            face = b"F2" if strong else b"F1"
            run = t((54, 284, 402)[j], 132 + pitch * i, text, size if strong else 11, face)
            cells.append((i, j, run))
    if painted == "labels":
        cells.sort(key=lambda cell: cell[1] > 0)
    if painted == "totals":
        cells.sort(key=lambda cell: cell[1] == 0 and cell[0] >= len(rows) - 2)
    text = t(50, 72, "Schedule of costs", 18, b"F2") + b"".join(run for _, _, run in cells)
    text += t(50, 382, "This estimate remains valid for one month.", 11)
    data = b"/P <</MCID 0>> BDC " + text + b" EMC"
    doc = doctwill.load(tagged_page(tmp_path / "totals.pdf", data, [0]))
    for row in rows:
        assert key(doc.content).count(key(" ".join(row))) == 1
