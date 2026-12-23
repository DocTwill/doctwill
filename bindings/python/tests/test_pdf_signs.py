"""Signs that a PDF draws in a font of their own."""

import time
from pathlib import Path

import doctwill
import pytest
from test_pdf_characters import stream, write

SIGNS = "±≥≤×−<=%$°◦☒☐•–—"
BEFORE = "The committee compared both groups once more"
AFTER = "All other results are listed in the appendix"


def document(path, lines, size=11, step=16, signs=SIGNS, moves=False):
    """One page. Signs come from the second font, all other text from the first.
    A space is a letter of the text, or only a move to the next word."""
    content = []
    for n, line in enumerate(lines):
        content.append(b"BT 72 %.1f Td" % (720 - n * step))
        runs = []
        for c in line:
            if runs and (c in signs) == (runs[-1][-1] in signs) and c not in signs:
                runs[-1] += c
            else:
                runs.append(c)
        for run in runs:
            sign = run in signs
            text = b"<%02X>" % (signs.index(run) + 1) if sign else b"(%s)" % run.encode()
            text = text.replace(b" ", b")-278(") if moves else text
            content.append(b"/%s %d Tf [%s] TJ" % (b"S" if sign else b"F", size, text))
        content.append(b"ET")
    return page(path, b"\n".join(content), signs)


def page(path, content, signs, tree=None):
    pairs = b"".join(b"<%02X> <%04X>\n" % (n, ord(c)) for n, c in enumerate(signs, 1))
    cmap = (
        b"begincmap\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n"
        b"%d beginbfchar\n%sendbfchar\nendcmap" % (len(signs), pairs)
    )
    widths = b" ".join([b"549"] * len(signs))
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F 5 0 R/S 6 0 R>>>>>>",
        4: stream(content),
        5: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: b"<</Type/Font/Subtype/Type1/BaseFont/ABCDEF+Signs/FirstChar 1/LastChar %d"
        b"/Widths[%s]/ToUnicode 7 0 R>>" % (len(signs), widths),
        7: stream(cmap),
    }
    if tree:
        objects[1] = b"<</Type/Catalog/Pages 2 0 R/StructTreeRoot 8 0 R/MarkInfo<</Marked true>>>>"
        objects.update(tree)
    return write(path, objects)


def read(path, *lines):
    return doctwill.load(document(path / "a.pdf", [BEFORE, *lines, AFTER])).content


@pytest.mark.parametrize("sign", SIGNS[: SIGNS.index("$")])
def test_a_sign_stays_between_its_words(tmp_path: Path, sign):
    text = read(tmp_path, f"The mean thickness was 8.45 {sign} 0.05 mm in the first group")
    assert f"was 8.45 {sign} 0.05 mm in" in text


def test_every_sign_of_a_line_has_its_place(tmp_path: Path):
    line = "Yes ☒ No ☐ if 40 ≤ age < 65 and 7.3 × 108 cells at −20 °C"
    assert line in read(tmp_path, line)


@pytest.mark.parametrize(
    "lines",
    [
        (
            "The second group included all patients with a distance",
            "≥ 40 mm between both lines at the first visit",
        ),
        (
            "The second group included all patients with a distance ≥",
            "40 mm between both lines at the first visit",
        ),
    ],
    ids=["start", "end"],
)
def test_a_sign_stays_at_the_edge_of_a_line(tmp_path: Path, lines):
    text = read(tmp_path, *lines)
    assert " ".join(lines) in " ".join(text.split())


def test_a_bullet_inside_a_line_is_no_list(tmp_path: Path):
    text = read(tmp_path, "The samples were heated to 40 ◦C for 30 minutes each")
    assert "heated to 40 ◦C for 30 minutes" in text


def test_a_bullet_before_a_line_remains_a_list(tmp_path: Path):
    items = ["first sample from the north", "second sample from the south"]
    text = " ".join(read(tmp_path, *(f"• {item}" for item in items)).split())
    assert [text.count(f"- {item}") for item in items] == [1, 1]
    assert "•" not in text


def test_a_sign_in_the_font_of_the_text_is_not_repeated(tmp_path: Path):
    text = read(tmp_path, "The rate rose by 12 + 3 points and by 5 % in the second year")
    assert "rose by 12 + 3 points and by 5 % in" in text
    assert text.count("+") == text.count("%") == 1


def test_equal_words_with_different_signs_are_not_mixed_up(tmp_path: Path):
    words = "mg each day for all patients of the group"
    text = read(tmp_path, f"10 ± 20 {words}", f"10 – 20 {words}")
    assert text.count("±") <= 1
    assert text.count("–") <= 1
    assert "10 – 20" not in text[: text.index("10", text.index("10") + 1)]


@pytest.mark.parametrize("value", ["89 %", "89%", "$ 120", "€ 120", "£120"])
def test_a_value_in_a_sentence_leaves_the_paragraph_whole(tmp_path: Path, value):
    """The loss of its sign called for a reading of the page that has no paragraphs."""
    lines = [
        "The committee compared the results of all groups once more and",
        f"found that {value} of the first sum was spent in the second year",
        "of the study, as the members of the board had asked in spring.",
    ]
    path = document(tmp_path / "a.pdf", lines, signs="$€£%")
    assert " ".join(lines) in doctwill.load(path).content


def test_a_share_in_a_drawing_leaves_the_paragraphs_whole(tmp_path: Path):
    lines = [
        "The committee compared the results of all groups once more and",
        "found that most of the first sum was spent in the second year",
        "of the study, as the members of the board had asked in spring.",
    ]
    path = document(tmp_path / "a.pdf", [*lines, "", "", "17%", "", ""], signs="$€£%")
    text = doctwill.load(path).content
    assert " ".join(lines) in text and "17%" in text


@pytest.mark.parametrize("small", [b"", b"24"], ids=["alone", "above small print"])
@pytest.mark.parametrize("price", ["1€*", "5€", "$20", "£3"])
def test_a_price_that_stands_alone_keeps_its_sign(tmp_path: Path, price, small):
    """No word is on its line, and no other amount above or below it, as in an advertisement."""
    signs = "$€£*"
    large = [
        b"/S 30 Tf <%02X> Tj" % (signs.index(c) + 1) if c in signs else b"/F 30 Tf (%s) Tj" % c.encode()
        for c in price
    ]
    lines = [
        b"BT /F 11 Tf 72 720 Td (%s) Tj ET" % BEFORE.encode(),
        b"BT 72 640 Td %s ET" % b" ".join(large),
        b"BT /F 6 Tf 80 625 Td (%s) Tj ET" % small,
        b"BT /F 11 Tf 72 560 Td (%s) Tj ET" % AFTER.encode(),
    ]
    text = doctwill.load(page(tmp_path / "a.pdf", b"\n".join(lines), signs)).content
    assert price.strip("*") in text.replace("*", "").replace("\\", "")


@pytest.mark.parametrize("sign", ["$", "€"])
def test_the_amounts_of_a_table_stay_in_its_rows(tmp_path: Path, sign):
    names = ["Rent", "Heating", "Cleaning", "", "Sum"]
    amounts = ["1,200.00", "300.00", "95.00", "", "1,595.00"]
    lines = [f"{name:<{60 - len(name)}}{sign * bool(name)}{n}" for name, n in zip(names, amounts)]
    text = doctwill.load(document(tmp_path / "a.pdf", [BEFORE, "", *lines, "", AFTER], signs="$€")).content
    rows = [line for line in text.replace("|", " ").split("\n") if line.strip()]
    for name, amount in zip(names, amounts):
        assert any(name in row and amount in row for row in rows), text


BRACKETS = "{}()[]<>=*|—"


@pytest.mark.parametrize(
    "line",
    [
        "import (",
        "func main() {",
        "if limit > 0 { stop }",
        "struct { width int }",
        "} else {",
        "The word main { opens a block and the word last } closes it",
        "Stop as soon as count < limit or count > limit",
        "The sum a = b * c holds for all rows",
        "Either yes | no or left — right is the answer",
    ],
)
@pytest.mark.parametrize("moves", [False, True], ids=["spaces", "moves"])
def test_a_bracket_or_an_operator_beside_a_word_is_text(tmp_path: Path, line, moves):
    path = document(tmp_path / "a.pdf", [BEFORE, line, AFTER], signs=BRACKETS, moves=moves)
    assert line in " ".join(doctwill.load(path).content.replace("\\", "").split())


@pytest.mark.parametrize("line", ["— 3 —", "* 3 *", "— Page 3 —"])
def test_signs_around_a_number_alone_are_ornaments(tmp_path: Path, line):
    path = document(tmp_path / "a.pdf", [BEFORE, AFTER, line], signs=BRACKETS)
    text = doctwill.load(path).content
    assert "3" in text
    assert not set("—*") & set(text)


@pytest.mark.parametrize(
    "line",
    [
        "— to keep the records of the committee in good order",
        "The records of the committee are kept in good order —",
        "The records of the committee are kept in good order *",
        "This follows at once from the first equation, as x =",
    ],
)
def test_a_sign_at_one_end_of_a_line_is_text(tmp_path: Path, line):
    path = document(tmp_path / "a.pdf", [BEFORE, line, AFTER], signs=BRACKETS)
    text = " ".join(doctwill.load(path).content.replace("\\", "").split())
    assert line.removeprefix("— ") in text
    assert ("— to" in text or "- to" in text) == ("— to" in line)


@pytest.mark.parametrize("moves", [False, True], ids=["spaces", "moves"])
def test_a_bar_at_the_end_of_a_line_parts_two_names(tmp_path: Path, moves):
    """The second name begins the next line. Around a value the bars touch it."""
    lines = [BEFORE, "Elena Ross | Family care | University of Dover |", "Open on all days", AFTER]
    path = document(tmp_path / "a.pdf", lines, signs=BRACKETS, moves=moves)
    text = " ".join(doctwill.load(path).content.replace("\\", "").split())
    assert "Elena Ross | Family care | University of Dover | Open on all days" in text
    path = document(tmp_path / "b.pdf", [BEFORE, "For all x the value is |x|", AFTER], signs="|")
    assert "the value is |x|" in doctwill.load(path).content.replace("\\", "")


@pytest.mark.parametrize("line", ["| 3 |", "The left column ends here" + " " * 7 + "|"])
def test_a_bar_far_from_words_is_an_ornament(tmp_path: Path, line):
    path = document(tmp_path / "a.pdf", [BEFORE, line, AFTER], signs=BRACKETS)
    text = doctwill.load(path).content
    assert line.strip("| ") in text and "|" not in text


@pytest.mark.parametrize("dot", [".", "·"])
def test_three_dots_of_a_formula_are_no_leader(tmp_path: Path, dot):
    # TeX sets each dot of "x, . . . , y" 0.44 em behind the one before it, in the font of the signs.
    dots = b"[(;) -167 (:) -166 (:) -167 (:) -167 (;)]".translate(bytes.maketrans(b":;", b"\1\2"))
    line = (
        b"BT 72 700 Td /F 11 Tf (to compute the value f\\(x) Tj /S 11 Tf %s TJ /F 11 Tf (y\\) here) Tj ET"
        % dots
    )
    # A row of more dots leads to the number of a page.
    leader = b"BT 72 660 Td /F 11 Tf (Introduction) Tj /S 11 Tf [%s] TJ /F 11 Tf 300 0 Td (17) Tj ET"
    leader %= b" ".join([b"<01> -900"] * 9)
    text = doctwill.load(page(tmp_path / "dots.pdf", line + b"\n" + leader, dot + ",")).content
    assert f"{dot} {dot} {dot}" in text, text
    assert "".join(text.split()).startswith(f"tocomputethevaluef(x,{dot * 3},y)here"), text
    assert f"{dot} {dot} {dot} {dot}" not in text, text
    assert "Introduction" in text and "17" in text, text


def test_a_point_drawn_back_over_the_digit_before_it(tmp_path: Path):
    """In formulas the box of a digit can end behind the point, whose loss makes another number."""
    lines = [
        b"BT /F 11 Tf 72 720 Td (%s) Tj ET" % BEFORE.encode(),
        b"BT /F 11 Tf 72 704 Td [(The depth was =)-278(0)-278] TJ ET",
        # 14 letters, "=" and a digit of Helvetica are 7.561 em wide, with the first move 7.839.
        b"BT /S 11 Tf 158.6 704 Td <01> Tj ET",
        b"BT /F 11 Tf 161.7 704 Td (6 m in the second year) Tj ET",
        b"BT /F 11 Tf 72 688 Td (%s) Tj ET" % AFTER.encode(),
    ]
    path = page(tmp_path / "a.pdf", b"\n".join(lines), ".")
    assert "0.6 m in the second" in doctwill.load(path).content


@pytest.mark.parametrize("line", ["Santiago – Chile", "Annual report – Second year"])
def test_a_dash_between_two_words_of_a_title(tmp_path: Path, line):
    path = document(tmp_path / "a.pdf", [line, "", BEFORE, AFTER])
    assert line in doctwill.load(path).content


def test_a_dash_in_the_row_of_a_menu_opens_no_item(tmp_path: Path):
    """The dash stands for the price of the small plate."""
    rows = [
        (720, 72, "The kitchen is open from noon until ten in the evening, and"),
        (706, 72, "the bread on every table is baked in the house"),
        (660, 72, "Strawberries"),
        (660, 370, "-"),
        (660, 400, "6"),
        (614, 72, "All dishes can also be ordered without gluten, please ask"),
        (600, 72, "the waiter for the list of the things that are in them"),
    ]
    content = [b"BT /F 11 Tf %d %d Td (%s) Tj ET" % (x, y, w.encode()) for y, x, w in rows]
    text = doctwill.load(page(tmp_path / "a.pdf", b"\n".join(content), ".")).content
    assert "Strawberries - 6" in " ".join(text.split())
    assert "\n- 6" not in text


@pytest.mark.parametrize("step", [14, 26], ids=["single", "double"])
def test_a_soft_hyphen_of_its_own_joins_the_word(tmp_path: Path, step):
    """At the end of a line, also of a double-spaced one."""
    lines = [
        "The committee compared the results of both labora\xad",
        "tories once more, and laboratories that came later",
    ]
    path = document(tmp_path / "a.pdf", [BEFORE, *lines, AFTER], step=step, signs="\xad")
    text = " ".join(doctwill.load(path).content.split())
    assert "both laboratories once more" in text


def test_a_soft_hyphen_that_its_tag_tells(tmp_path: Path):
    """Each one has an element of its own."""
    lines = [
        "The committee compared the results of both labora",
        "tories once more, and other houses that came la",
    ]
    parts, kids = [], []
    for i, line in enumerate([*lines, "ter in the year"]):
        parts.append(
            b"BT /F 11 Tf 72 %d Td /P<</MCID %d>>BDC (%s) Tj EMC" % (700 - 13 * i, 2 * i, line.encode())
        )
        parts.append(
            b"/Span<</MCID %d>>BDC /S 11 Tf <01> Tj EMC ET" % (2 * i + 1) if i < len(lines) else b"ET"
        )
        kids += [b"%d" % (2 * i), b"%d 0 R" % (10 + i)]
    tree = {
        8: b"<</Type/StructTreeRoot/K 9 0 R>>",
        9: b"<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K[%s]>>" % b" ".join(kids[:-1]),
        **{
            10 + i: b"<</Type/StructElem/S/Span/P 9 0 R/Pg 3 0 R/K %d/ActualText<FEFF00AD>>>" % (2 * i + 1)
            for i in range(len(lines))
        },
    }
    path = page(tmp_path / "a.pdf", b"\n".join(parts), "\xad", tree)
    text = " ".join(doctwill.load(path).content.split())
    assert "both laboratories once more, and other houses that came later in" in text


def swapped(path, lines):
    """A paragraph whose tags give its third line before the second."""
    content = b"\n".join(
        b"/P<</MCID %d>>BDC BT /F 11 Tf 72 %d Td (%s) Tj%s ET EMC"
        % (
            n,
            700 - 12 * n,
            line.rstrip("\xad").encode(),
            b" /S 11 Tf <01> Tj" * line.endswith("\xad"),
        )
        for n, line in enumerate(lines)
    )
    tree = {
        8: b"<</Type/StructTreeRoot/K 9 0 R>>",
        9: b"<</Type/StructElem/S/P/P 8 0 R/Pg 3 0 R/K[0 2 1 3]>>",
    }
    return page(path, content, "\xad", tree)


def test_a_divided_word_does_not_go_on_two_lines_below(tmp_path: Path):
    lines = [
        "The auditor confirms the closing bal\xad",
        "ance of the year and the annual re\xad",
        "port must cover nine months of",
        "spending before the plan is approved",
    ]
    text = doctwill.load(swapped(tmp_path / "a.pdf", lines)).content
    assert "balport" not in text and "respending" not in text


def test_a_word_does_not_go_on_with_a_capital(tmp_path: Path):
    lines = ["Every branch reports its figures and the inter\xad", "And so the board decides in spring"]
    text = doctwill.load(document(tmp_path / "a.pdf", lines, signs="\xad")).content
    assert "interAnd" not in text


def test_a_speck_of_a_scan_is_no_sign_of_the_line_beside_it(tmp_path: Path):
    """A reader of scans takes a speck at the edge for a dash of many times the size of the words."""
    lines = [
        b"BT /F 11 Tf 72 720 Td (Set the voltage on the board of the regulator for cor-) Tj ET",
        b"BT /F 90 Tf 350 712 Td (-) Tj ET",
        b"BT /F 11 Tf 72 706 Td (rect work of the whole set, and stop it before the next) Tj ET",
        b"BT /F 11 Tf 72 692 Td (step, for correct work needs a set that is at rest again) Tj ET",
    ]
    text = doctwill.load(page(tmp_path / "a.pdf", b"\n".join(lines), ".")).content
    assert "regulator for correct work of the whole set" in " ".join(text.split())


def test_a_mark_that_nobody_sees_is_no_sign(tmp_path: Path):
    line = "The committee kept the of\u200cfice of the first year"
    path = document(tmp_path / "a.pdf", [BEFORE, line, AFTER], signs="\u200c")
    text = doctwill.load(path).content
    assert "\u200c" not in text
    assert "of the first year" in text


def test_a_full_stop_of_a_word_that_is_read_from_the_right(tmp_path: Path):
    """The page paints the last letter first, so the full stop stands at the left end."""
    word = "\u05de\u05d9\u05dc\u05d4"
    signs = "." + word[::-1]
    lines = [
        b"BT /F 11 Tf 72 720 Td (%s) Tj ET" % BEFORE.encode(),
        b"BT /S 11 Tf 300 704 Td <01> Tj ET",
        b"BT /S 11 Tf 306.04 704 Td <02030405> Tj ET",
        b"BT /F 11 Tf 72 688 Td (%s) Tj ET" % AFTER.encode(),
    ]
    text = doctwill.load(page(tmp_path / "a.pdf", b"\n".join(lines), signs)).content
    assert word in text
    assert text.count(".") <= 1


def test_signs_of_money_below_a_ruled_table_stay(tmp_path: Path):
    """The accounting format of a spreadsheet: many blanks between the sign, in a run of its own, and the amount."""
    lines = [b"60 %d m 520 %d l S" % (y, y) for y in range(640, 720, 20)]
    lines += [b"%d 640 m %d 700 l S" % (x, x) for x in (60, 220, 380, 520)]
    shown = [
        (x, 686 - 20 * n, text)
        for n, row in enumerate(
            [["Name", "Value", "Notes"], ["Hours", "11,111", "all"], ["Buses", "14", "two"]]
        )
        for x, text in zip((66, 226, 386), row, strict=True)
    ]
    for y, name in ((600, "Subtotal of the service"), (591, "Total of all costs")):
        shown += [(222 + 62 * n, y, f"{646 + n},328.00") for n in range(3)]
        shown += [(210 + 62 * n, y, "$" + " " * 11) for n in range(3)] + [(76, y, name)]
    content = lines + [b"BT /F 7 Tf %d %d Td (%s) Tj ET" % (x, y, text.encode()) for x, y, text in shown]
    out = doctwill.load(page(tmp_path / "costs.pdf", b"\n".join(content), SIGNS)).content
    assert out.count("$") == 6, out


def test_a_page_full_of_signs_does_not_stop_the_reader(tmp_path: Path):
    lines = [" ".join(f"{n * 40 + i} ±" for i in range(40)) for n in range(250)]
    start = time.monotonic()
    path = document(tmp_path / "a.pdf", lines, size=2, step=2.8)
    text = doctwill.load(path).content
    assert time.monotonic() - start < 20
    assert all(str(n) in text for n in range(10_000))
