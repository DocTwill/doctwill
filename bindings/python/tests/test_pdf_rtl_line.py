"""A right-to-left line is read as a whole: its numbers, signs, brackets and Latin words stand where the reader finds
them, whatever fonts they are set in."""

import unicodedata

import doctwill
import pytest
from test_pdf_characters import stream, to_unicode, write

HEBREW = ["שלום עולם חברה", "דוח שנתי חדש", "ילדים בבית ספר"]
LATIN = ["The first line of this page is an English one.", "So is the second line of it."]
TURN = str.maketrans("()[]", ")(][")


def face(chars):
    cmap = [b"%d beginbfchar" % len(chars)]
    cmap += [b"<%02x><%s>" % (i, char.encode("utf-16-be").hex().encode()) for i, char in enumerate(chars, 65)]
    cmap.append(b"endbfchar")
    return stream(to_unicode(b"\n".join(cmap)))


def draw(tmp_path, lines, *, base="rtl", order="read", seen=False, told=False, step=20):
    """Each line holds its runs in the order in which they are read, `(font, text)`: R is set from right to left, L from left to
    right, S is a sign of a right-to-left run in a font of its own, and B is like R in bold type. `order` tells whether the runs are drawn as they are read
    or from left to right; `seen` whether the file names a bracket by its shape instead of by the sign that was written;
    `told` whether each run has a tag that tells its text."""
    chars = letters(lines)
    draws, tags = [], {}
    for row, line in enumerate(lines):
        x = 380 if base == "rtl" else 40
        shows = []
        for font, text in line:
            painted = text if font == "L" else text[::-1].translate(TURN if seen else {})
            width = 6 * len(text)
            x -= width if base == "rtl" else 0
            code = bytes(chars.index(c) + 65 for c in painted).hex().encode()
            show = b"BT /%s 10 Tf %d %d Td <%s> Tj ET" % (font.encode(), x, 260 - step * row, code)
            if told:
                show = b"/Span<</MCID %d>>BDC %s EMC" % (len(tags), show)
                tags[20 + len(tags)] = (
                    b"<</Type/StructElem/S/Span/P 11 0 R/Pg 3 0 R/K %d/ActualText<FEFF%s>>>"
                    % (
                        len(tags),
                        text.encode("utf-16-be").hex().encode(),
                    )
                )
            shows.append((x, show))
            x += width if base == "ltr" else 0
        draws += [show for _, show in (sorted(shows) if order == "left" else shows)]
    if tags:
        tags[1] = b"<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 10 0 R>>"
        tags[10] = b"<</Type/StructTreeRoot/K 11 0 R>>"
        kids = b" ".join(b"%d 0 R" % number for number in tags if number >= 20)
        tags[11] = b"<</Type/StructElem/S/Document/P 10 0 R/K[%s]>>" % kids
    return read(tmp_path, chars, draws, tags)


@pytest.mark.parametrize(
    "labels, font, words",
    [
        (
            "אבגד",
            "R",
            [
                "סגרו את הברז לפני פתיחת המכסה",
                "הוציאו את המסנן מהמכשיר",
                "שטפו את המסנן היטב במים",
                "החזירו את המסנן למקומו",
            ],
        ),
        (
            "١٢٣٤",
            "L",
            [
                "أغلق الصمام قبل فتح الغطاء",
                "قم بإزالة المرشح من الجهاز",
                "اغسل المرشح جيدًا بالماء",
                "أعد المرشح إلى مكانه",
            ],
        ),
        (
            "۱۲۳۴",
            "L",
            [
                "پیش از بازکردن درپوش شیر را ببندید",
                "صافی را از دستگاه خارج کنید",
                "صافی را با آب بشویید",
                "صافی را در جای خود قرار دهید",
            ],
        ),
    ],
    ids=["Hebrew letters", "Arabic digits", "Persian digits"],
)
def test_an_item_begins_at_the_right_margin(tmp_path, labels, font, words):
    # The Hebrew face stores visual order, the other two store logical order.
    items = [f"{label}. {word}" for label, word in zip(labels, words, strict=True)]
    assert draw(tmp_path, [[(font, item)] for item in items], step=12) == items


def letters(lines):
    return sorted({c for line in lines for _, text in line for c in text + text.translate(TURN)})


def read(tmp_path, chars, draws, more=()):
    font = b"<</Type/Font/Subtype/TrueType/BaseFont/%s/FirstChar 65/LastChar %d/Widths[" + b"600 " * len(
        chars
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 420 300]/Contents 4 0 R"
        b"/Resources<</Font<</R 5 0 R/L 6 0 R/S 7 0 R/B 9 0 R>>>>>>",
        4: stream(b"\n".join(draws)),
        8: face(chars),
    }
    for number, name in ((5, b"Rose"), (6, b"Lily"), (7, b"Sage"), (9, b"Rose-Bold")):
        objects[number] = font % (name, 64 + len(chars)) + b"]/ToUnicode 8 0 R>>"
    objects.update(more)
    text = doctwill.load(write(tmp_path / "page.pdf", objects)).content
    return [
        " ".join(line.split()) for line in unicodedata.normalize("NFKC", text).splitlines() if line.strip()
    ]


@pytest.mark.parametrize("told", [False, True], ids=["", "told"])
@pytest.mark.parametrize("order", ["read", "left"])
@pytest.mark.parametrize("seen", [False, True], ids=["written", "seen"])
@pytest.mark.parametrize(
    "line",
    [
        [("R", "תשובות"), ("S", ":")],
        [("R", "סעיף "), ("L", "12"), ("S", ".")],
        [("R", 'בג"ץ'), ("S", ":"), ("S", " "), ("L", "2109/20"), ("R", " פרטיות")],
        [("R", "תוכנת "), ("L", "Android Studio"), ("R", " הפעלה")],
        [("R", "חולשות ב"), ("S", "-"), ("L", "SSL")],
        [("R", "תקן "), ("L", "ISO 32000-1"), ("S", ".")],
        [("R", "סעיף "), ("L", "8"), ("S", "("), ("R", "ב"), ("S", ")"), ("R", " לא ישתמש")],
        [("R", "תקן "), ("S", "("), ("L", "ISO"), ("S", ")"), ("R", " חדש")],
        [("R", "סעיף "), ("L", "23"), ("R", " (הקובע עבירה) חדש")],
        [("R", "ﺔﺒﺴﻧ"[::-1]), ("R", " "), ("L", "50"), ("S", "%"), ("R", " "), ("R", "ﺔﻳﺎﻬﻧ"[::-1])],
    ],
    ids=lambda line: "".join(text for _, text in line),
)
def test_every_run_takes_its_place(tmp_path, line, seen, order, told):
    lines = [[("R", text)] for text in HEBREW]
    found = " ".join(draw(tmp_path, [*lines, line], order=order, seen=seen, told=told))
    want = unicodedata.normalize("NFKC", "".join(text for _, text in line))
    assert want in found


def test_the_order_of_painting_parts_a_name_from_its_year(tmp_path):
    lines = [[("R", text)] for text in HEBREW]
    name = [
        ("R", "לפי "),
        ("L", "Asadi"),
        ("R", " "),
        ("S", "("),
        ("L", "2011"),
        ("S", ")"),
        ("R", " ספר חדש"),
    ]
    phrase = [("R", "גרסת "), ("L", "2019 Android"), ("R", " חברה")]
    found = " ".join(draw(tmp_path, [*lines, name, phrase]))
    assert "לפי Asadi (2011) ספר חדש" in found and "גרסת 2019 Android חברה" in found


def test_an_address_is_read_from_the_left_however_it_is_painted(tmp_path):
    lines = [[("R", text)] for text in HEBREW]
    mail = [("R", "דואר "), ("L", "uni.example"), ("R", "-"), ("L", "ada@cs")]
    found = " ".join(draw(tmp_path, [*lines, mail]))
    assert "דואר [ada@cs-uni.example]" in found


def test_brackets_that_face_away_show_the_way_of_a_latin_phrase(tmp_path):
    line = [("R", "כתב "), ("L", "Sro"), ("S", " ("), ("L", "AppSec Labs"), ("S", ")")]
    found = draw(tmp_path, [*([("R", text)] for text in HEBREW), line], order="left")
    assert found[-1].endswith("כתב Sro (AppSec Labs)")


@pytest.mark.parametrize(
    "line",
    [
        [("L", "Name: "), ("R", "דוד כהן")],
        [("L", "It means "), ("R", "שלום"), ("L", ", hello.")],
        [("L", "See "), ("R", "ספר חדש"), ("L", " (2019) and more.")],
    ],
    ids=lambda line: "".join(text for _, text in line),
)
@pytest.mark.parametrize("order", ["read", "left"])
def test_a_latin_line_keeps_its_order(tmp_path, line, order):
    lines = [[("L", text)] for text in LATIN]
    found = " ".join(draw(tmp_path, [*lines, line, *lines], base="ltr", order=order))
    assert "".join(text for _, text in line) in found


def test_a_latin_line_of_a_hebrew_page_ends_with_its_stop(tmp_path):
    line = [("L", "Android Studio"), ("S", ".")]
    found = draw(tmp_path, [*([("R", text)] for text in HEBREW), line])
    assert "Android Studio." in " ".join(found)


def test_a_bracket_whose_partner_stands_on_the_line_above_is_not_turned(tmp_path):
    lines = [[("R", text)] for text in HEBREW]
    above, below = [("R", "ספר חדש (ילדים, שלום")], [("R", "שנת "), ("L", "2009"), ("R", "). חברה חדש")]
    for seen in (False, True):
        found = " ".join(draw(tmp_path, [*lines, above, below], seen=seen))
        assert "(ילדים, שלום" in found and "שנת 2009). חברה" in found


def test_a_sign_that_ends_a_line_is_given_once(tmp_path):
    line = [("R", "וזה פירוט השאלות החדשות של החברה"), ("S", ":")]
    found = draw(tmp_path, [*([("R", text)] for text in HEBREW), line])
    assert found[-1].endswith("של החברה:") and "".join(found).count(":") == 1


def test_the_words_of_a_cell_stand_in_the_order_of_their_line(tmp_path):
    rows = [
        [[("R", "שם החברה")], [("R", "מספר "), ("L", "ISO 9001"), ("R", " שנתי")]],
        [
            [("R", "דוח ("), ("L", "Android"), ("R", ") חדש")],
            [("R", "סעיף "), ("L", "12"), ("S", ":"), ("R", " בית")],
        ],
        [[("R", "ילדים בבית ספר")], [("R", "כתב "), ("L", "2109/20"), ("R", " פרטיות")]],
    ]
    chars = letters([cell for row in rows for cell in row])
    draws = [b"%d 160 m %d 280 l S" % (x, x) for x in (60, 220, 380)]
    draws += [b"60 %d m 380 %d l S" % (y, y) for y in (160, 200, 240, 280)]
    for row, cells in enumerate(rows):
        for right, cell in zip((372, 212), cells, strict=True):
            for font, text in cell:
                right -= 6 * len(text)
                code = (
                    bytes(chars.index(c) + 65 for c in (text if font == "L" else text[::-1])).hex().encode()
                )
                draws.append(
                    b"BT /%s 10 Tf %d %d Td <%s> Tj ET" % (font.encode(), right, 256 - 40 * row, code)
                )
    found = " ".join(read(tmp_path, chars, draws))
    for cell in (cell for row in rows for cell in row):
        assert f" {''.join(text for _, text in cell)} |" in found
