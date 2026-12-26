"""Where a paragraph of a PDF begins and ends, told from the lines of its column."""

import re

import doctwill
import pytest
from reportlab.lib.utils import simpleSplit
from reportlab.pdfbase import pdfmetrics
from reportlab.pdfbase.cidfonts import UnicodeCIDFont
from reportlab.pdfgen.canvas import Canvas
from test_pdf_characters import array, codes, stream, to_unicode
from test_pdf_mapping import composite
from test_pdf_mapping import page as plain
from test_pdf_order import key, t
from test_pdf_order import page as prepare_page
from test_pdf_paint import TABLE, table
from test_pdf_tagged_runs import tagged_page

FONT, SIZE = "Times-Roman", 11
LEFT, RIGHT = 72, 432

WORDS = (
    "The mill by the river ground the corn of nine villages until the flood of that spring took "
    "the wheel and half of the lower floor. Nobody was hurt because the miller had heard the ice "
    "break in the night."
)
MORE = (
    "Two years later the brothers built a larger one on the other bank, with an iron shaft that "
    "came by ship from the coast. The old stones lie in the garden of the inn to this day and "
    "children sit on them in the summer."
)
LAST = (
    "Our house stands where the first bakery was, and the oven is still in the cellar. We light "
    "it once in the year for the feast of the village, and then the whole street smells of bread "
    "for two days."
)


def wrap(canvas, words, first=0.0, font=FONT, size=SIZE):
    """The lines of a paragraph as a typesetter breaks them, the first one set in."""
    lines, line = [], ""
    for word in words.split():
        longer = f"{line} {word}".strip()
        room = RIGHT - LEFT - (0 if lines else first)
        if line and canvas.stringWidth(longer, font, size) > room:
            lines.append(line)
            longer = word
        line = longer
    return [*lines, line]


def blocks(path):
    return [b.strip() for b in doctwill.load(path / "a.pdf").content.split("\n\n") if b.strip()]


def page(path, paragraphs, *, first=0.0, step=13.2, between=0.0, below=False):
    """Paragraphs on a page. `below` a table without lines the reader takes its other way through
    the page: in the order in which it was painted."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, SIZE)
    for words in paragraphs:
        for i, line in enumerate(wrap(canvas, words, first)):
            canvas.drawString(LEFT + (0 if i else first), y, line)
            y -= step
        y -= between
    canvas.save()
    return blocks(path)


@pytest.mark.parametrize("first", [8.0, 18.0, 36.0], ids=["narrow", "usual", "wide"])
def test_a_first_line_set_in_begins_a_paragraph(tmp_path, first):
    assert page(tmp_path, [WORDS, MORE, LAST], first=first) == [WORDS, MORE, LAST]


@pytest.mark.parametrize("count", [2, 4, 6])
def test_short_unpunctuated_verses_keep_their_line_ends(tmp_path, count):
    verses = [
        "The road winds onward",
        "The pale river sleeps",
        "The stars are still",
        "Clouds gather slowly",
        "Rain beats the windows",
        "Trees bend below",
    ][:count]
    runs = b"".join(t(72, 120 + i * 13, line, 11) for i, line in enumerate(verses))
    text = doctwill.load(prepare_page(tmp_path / "poem.pdf", runs)).content
    assert [line for line in text.splitlines() if line] == verses


def test_short_lines_in_one_sentence_still_join(tmp_path):
    lines = ["The road winds onward", "past the old station", "where trains once ran."]
    runs = b"".join(t(72, 120 + i * 13, line, 11) for i, line in enumerate(lines))
    assert doctwill.load(prepare_page(tmp_path / "prose.pdf", runs)).content == " ".join(lines)


@pytest.mark.parametrize("order", ["times", "rows"])
@pytest.mark.parametrize("topic_x", [123, 168, 219])
@pytest.mark.parametrize("step", [26, 38])
def test_each_time_of_an_agenda_keeps_the_complete_topic(tmp_path, order, topic_x, step):
    names = ["Welcoming remarks", "Progress review", "Lunch break", "Closing session"]
    times = ["09:00", "09:30", "12:00", "13:45"]
    left = [t(72, 160 + i * step, clock, 10) for i, clock in enumerate(times)]
    right = [
        t(topic_x, 160 + i * step, text, 10) + t(topic_x, 172 + i * step, f"With speaker {i + 1}", 10)
        for i, text in enumerate(names)
    ]
    rows = left + right if order == "times" else [a + b for a, b in zip(left, right, strict=True)]
    text = t(72, 95, "Annual workshop", 18) + b"".join(rows)
    doc = doctwill.load(prepare_page(tmp_path / "agenda.pdf", text))
    for i, (clock, topic) in enumerate(zip(times, names, strict=True)):
        expected = key(f"{clock} {topic} With speaker {i + 1}")
        assert key(doc.content).count(expected) == 1
        if doc.tables:
            assert any(expected in key(line) for line in doc.content.splitlines())
    assert all(table["rows"] == len(times) and table["columns"] == 2 for table in doc.tables)


def test_a_line_left_short_ends_a_paragraph(tmp_path):
    assert page(tmp_path, [WORDS, MORE, LAST]) == [WORDS, MORE, LAST]


@pytest.mark.parametrize("step", [18.0, 22.0, 30.0])
def test_wide_lines_are_one_paragraph(tmp_path, step):
    assert page(tmp_path, [WORDS, MORE, LAST], first=30.0, step=step) == [WORDS, MORE, LAST]


@pytest.mark.parametrize("between", [4.0, 13.2])
def test_a_small_space_parts_paragraphs(tmp_path, between):
    full = f"{WORDS} They found it in the reeds a mile below the bridge in May of that year."
    assert page(tmp_path, [full, MORE, LAST], between=between) == [full, MORE, LAST]


@pytest.mark.parametrize("first, step", [(18.0, 13.2), (0.0, 13.2), (30.0, 18.0), (30.0, 26.0)])
def test_paragraphs_below_a_table_without_lines(tmp_path, first, step):
    head, *text = page(tmp_path, [WORDS, MORE, LAST], first=first, step=step, below=True)
    assert head.count("\n") == len(TABLE)
    assert text == [WORDS, MORE, LAST]
    routes = doctwill.load(tmp_path / "a.pdf").metadata
    assert [1] in (routes.get("reflowed_pages"), routes.get("ordered_table_pages"))


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("note", ["[31]", "[7]"])
@pytest.mark.parametrize(
    "halves, low",
    [
        ((WORDS, MORE), 6),
        ((WORDS, MORE), 0),
        (WORDS.split(". ", 1), 6),
        (WORDS.split(". ", 1), 2),
        (WORDS.split(". ", 1), 0),
    ],
    ids=["lower", "in its place", "short, lower", "short, a little lower", "short, in its place"],
)
def test_a_raised_number_in_the_letters_of_the_text_tears_no_paragraph(tmp_path, halves, note, low, below):
    """The whole line can stand lower then. The next one is closer, and the others are as far as before."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, SIZE)
    for line in wrap(canvas, f" {note} ".join(halves)):
        words, sign, rest = line.partition(note)
        base = y - (low if sign else 0)
        x = LEFT + canvas.stringWidth(words, FONT, SIZE)
        canvas.drawString(LEFT, base, words)
        canvas.drawString(x, base + 6, sign)
        canvas.drawString(x + canvas.stringWidth(sign, FONT, SIZE), base, rest)
        y -= 13.2
    canvas.save()
    text = re.sub("</?sup>", "", "\n".join(blocks(tmp_path)[below:]))
    assert text.replace(" [", "[") == f"{note} ".join(halves)


@pytest.mark.parametrize("replaced", [False, True])
@pytest.mark.parametrize("stop", [False, True])
def test_a_year_stays_in_the_sentence_that_introduces_it(tmp_path, replaced, stop):
    first = "The bridge opened to the public." if stop else "The river froze in the year"
    last = (
        "1788 and 1789 were particularly cold winters in this valley."
        if stop
        else "1788 and again in the first days of the following year."
    )
    second = t(72, 134, last, 11)
    if replaced:
        actual = last.encode("utf-16-be").hex().encode()
        drawn = t(72, 134, "xxxx" + last[4:], 11)
        second = b"/Span <</ActualText <FEFF" + actual + b">>> BDC\n" + drawn + b"EMC\n"

    doc = doctwill.load(prepare_page(tmp_path / "years.pdf", t(72, 120, first, 11) + second))
    assert doc.content == first + ("\n\n" if stop else " ") + last


@pytest.mark.parametrize("left", [72, 160])
@pytest.mark.parametrize("size", [11, 14])
@pytest.mark.parametrize("closed", [True, False])
def test_a_calculation_can_stand_inside_a_sentence(tmp_path, left, size, closed):
    first = "The air temperature in the main hall was measured using"
    before = "a calibrated device. We used the conversion formula"
    equation = "C = 5 (F - 32) / 9"
    after = "to report the final results from our winter survey."
    if closed:
        before += "."
        after = "We reported the final results from the winter survey."
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 11)
    canvas.drawString(72, 750, first)
    canvas.drawString(72, 736, before)
    canvas.setFont(FONT, size)
    canvas.drawString(left, 717, equation)
    canvas.setFont(FONT, 11)
    canvas.drawString(72, 698, after)
    canvas.save()
    found = blocks(tmp_path)
    expected = f"{first} {before} {equation} {after}"
    if closed:
        assert len(found) > 1
        assert " ".join(found) == expected
    else:
        assert found == [expected]


@pytest.mark.parametrize("most", [10, 12], ids=["wide", "wider than usual"])
@pytest.mark.parametrize("wide", [range(2, 4), range(3, 6), range(2, 6)], ids=["two", "three", "four"])
def test_words_far_apart_in_some_lines_tear_no_paragraph(tmp_path, wide, most):
    """Below a table without lines such words look like the fields of another one."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    canvas.setFont(FONT, SIZE)
    text = f"{WORDS} {MORE} {WORDS}"
    words, at = text.split(), 0
    while words:
        # Lines of a narrow column, or of long words, hold few of them.
        line = wrap(canvas, " ".join(words))[0].split()
        line = line[: most if at in wide else None]
        words = words[len(line) :]
        room = RIGHT - LEFT - sum(canvas.stringWidth(w, FONT, SIZE) for w in line)
        space = room / max(1, len(line) - 1) if words else canvas.stringWidth(" ", FONT, SIZE)
        x = LEFT
        for word in line:
            canvas.drawString(x, y, word)
            x += canvas.stringWidth(word, FONT, SIZE) + space
        y -= 13.2
        at += 1
    canvas.save()
    assert blocks(tmp_path)[1:] == [text]


def test_a_quotation_has_a_step_of_its_own(tmp_path):
    """The lines around it stand twice as far apart, and are fewer."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y, quoted = 760, f"{MORE} {WORDS} {MORE}"
    texts = [
        (broken(WORDS, 360, SIZE), 0, 27),
        (broken(quoted, 280, SIZE), 36, 13.5),
        (broken(LAST, 360, SIZE), 0, 27),
    ]
    for lines, inset, step in texts:
        for line in lines:
            canvas.drawString(LEFT + inset, y, line)
            y -= step
        y -= 27 - step
    canvas.save()
    assert blocks(tmp_path) == [WORDS, quoted, LAST]


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("at", [1, 3])
def test_a_line_a_little_lower_than_usual_tears_no_paragraph(tmp_path, at, below):
    """The raised number of a note can push it down, and the next one is so much closer."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, 8)
    for i, line in enumerate(broken(f"{WORDS} {MORE}", 280, 8)):
        canvas.drawString(LEFT, y - 10 * i - (2.3 if i == at else 0), line)
    canvas.save()
    assert blocks(tmp_path)[below:] == [f"{WORDS} {MORE}"]


@pytest.mark.parametrize(
    "asked, first",
    [
        (["having read the letter of the council of the lower harbour, above all its second part,"], WORDS),
        (
            ["having read the letter of the council on the wheel,"],
            "The wheel was lost in the night of the flood.",
        ),
    ],
    ids=["full", "short"],
)
def test_paragraphs_of_one_line_have_no_wide_step(tmp_path, asked, first):
    """A line that is full, or ends near two others by chance, goes on in none that begins in small
    letters. The texts of the numbers hang behind them, in lines that stand closer."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    asked = [*asked, "notwithstanding what the brothers of the upper mill had asked it for,", "whereas:"]
    y, room = 760, max(canvas.stringWidth(line, FONT, SIZE) for line in asked)
    for line in asked:
        canvas.drawString(LEFT, y, line)
        y -= 18
    texts = [first, MORE, LAST]
    for i, words in enumerate(texts, 1):
        canvas.drawString(LEFT, y, f"({i})")
        for line in broken(words, room - 24, SIZE):
            canvas.drawString(LEFT + 24, y, line)
            y -= 11.5
        y -= 6.5
    canvas.save()
    assert blocks(tmp_path) == [*asked, *(f"({i}) {words}" for i, words in enumerate(texts, 1))]


def entries(path, signs, below):
    """Entries whose last lines are as full as the others."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, SIZE)
    texts = []
    for sign in signs:
        lines = wrap(canvas, f"{sign} {WORDS} {MORE}")[:3]
        texts.append(" ".join(lines))
        for line in lines:
            canvas.drawString(LEFT, y, line)
            y -= 13.2
    canvas.save()
    return texts


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("sign", ["[{}]", "({})"])
def test_a_number_that_counts_on_begins_an_entry(tmp_path, sign, below):
    texts = entries(tmp_path, [sign.format(n) for n in (11, 12, 13)], below)
    assert blocks(tmp_path)[below:] == texts


def test_a_number_that_does_not_count_on_stays_in_its_text(tmp_path):
    texts = entries(tmp_path, ["[11]", "[40]", "[12]"], False)
    assert blocks(tmp_path) == [" ".join(texts)]


def test_a_name_below_a_title_is_none_of_it(tmp_path):
    """The title is longer than any heading, and the names stand at both sides of the page."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 13)
    title = [f"THE WHEELS OF THE MILLS AT THE {river} RIVER AND" for river in ("NORTH", "LONG", "OLD", "DRY")]
    title += ["THE WAY THEY WENT IN THE YEARS OF THE STORM"]
    y = 760.0
    for line in title:
        canvas.drawCentredString(300, y, line)
        y -= 15.5
    canvas.setFont(FONT, 11)
    canvas.drawString(LEFT, y, "Anna Berg")
    canvas.drawString(430, y, "Olaf Lund")
    for i, line in enumerate(wrap(canvas, WORDS)):
        canvas.drawString(LEFT, y - 30 - 13.2 * i, line)
    canvas.save()
    found = [block.strip("#* ") for block in blocks(tmp_path)]
    assert found[0] == " ".join(title)
    assert WORDS in found


@pytest.mark.parametrize(
    "first, second, apart",
    [
        ("Figure 3. The wheel of the upper mill.", WORDS, True),
        ("Figure 3.", "The wheel of the upper mill and the pond behind it", False),
        ("Table 4.2", "The boats of the lower harbour and what each of them carried", False),
    ],
    ids=["sentence", "number", "number with a stop within"],
)
def test_a_caption_goes_on_behind_its_number_but_behind_no_sentence(tmp_path, first, second, apart):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y = 760.0
    for lines in (wrap(canvas, MORE), [first, *wrap(canvas, second)], wrap(canvas, LAST)):
        for line in lines:
            canvas.drawString(LEFT, y, line)
            y -= 13.2
        y -= 13.2
    canvas.save()
    caption = [first, second] if apart else [f"{first} {second}"]
    assert blocks(tmp_path) == [MORE, *caption, LAST]


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("runs", [1, 3])
def test_leaders_between_words_part_the_signs_of_a_list(tmp_path, runs, below):
    signs = [
        ("U", "the tension of the net at the place of the works in the year of the test"),
        ("Pr", "the power that the works have named for each of the wheels of the mill"),
        ("n", "the number of the turns of the wheel in an hour of a day without a storm"),
        ("Ld", "the length of the ditch from the pond of the mill to the wheel of the inn"),
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, SIZE)
    lines = []
    for sign, meaning in signs:
        parts = [f"{sign} ", "." * (14 - 2 * len(sign)), f" {meaning}"]
        lines.append("".join(parts))
        x = LEFT
        for part in ["".join(parts)] if runs == 1 else parts:
            canvas.drawString(x, y, part)
            x += canvas.stringWidth(part, FONT, SIZE)
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path)[below:] == lines


def test_blanks_to_fill_in_do_not_part_a_text(tmp_path):
    lines = [
        "The owner of the mill, born in .................. in the year of .............., lends the wheel to",
        "the owner of the inn, who lives in .................. and pays on the first day of each month",
        "of the year the sum of .................. in coins to the owner of the mill or to the family of",
        "the owner, as long as both of them live in the town of .................. or in one near to it.",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y = 760.0
    for line in lines:
        canvas.drawString(LEFT, y, line)
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path) == [" ".join(lines)]


def test_lines_that_get_longer_fill_no_column(tmp_path):
    """Each of them is the widest of the lines above it."""
    items = [
        "All belts",
        "The seat of the rider",
        "Rubber parts",
        "Both rails",
        "The plate for the feet",
        "Harm to the paint of any part of the mill",
        "Harm by a wrong use or a wrong assembly of the parts of the mill",
        "Any cost of the freight that comes with the return of a part to the shop",
        "Any loss of a part on its way",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y = 760.0
    for line in [*items, *wrap(canvas, WORDS)]:
        canvas.drawString(LEFT, y, line)
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path) == [*items, WORDS]


@pytest.mark.parametrize("above", [None, WORDS], ids=["alone", "below a text"])
@pytest.mark.parametrize("size", [SIZE, 14])
@pytest.mark.parametrize("sign", ["-", "\u2013", "\u00b7"])
def test_items_with_one_sign_and_lines_of_one_length(tmp_path, sign, size, above):
    """All of their lines are full. They are no titles either where their letters are larger."""
    items = [
        "Corn for the mill comes with the boats of the port",
        "Oats for the inn come with the wagons of the town",
        "Rye for the ships comes from the other river bank",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    printed = [f"{sign} {item}" for item in items]
    for em, lines in ((SIZE, wrap(canvas, above or "")), (size, printed)):
        canvas.setFont(FONT, em)
        for line in lines:
            canvas.drawString(LEFT, y, line)
            y -= 1.2 * em
        y -= em
    canvas.save()
    _, *found = blocks(tmp_path)
    items = [f"- {item}" for item in items]
    assert "\n".join(found).split("\n") == [above, *items][above is None :]


@pytest.mark.parametrize("sign", ["b)", "(b)"])
def test_a_letter_in_brackets_behind_a_sentence_begins_an_item(tmp_path, sign):
    lines = [
        "(5) that the clerk of the harbour shall send the letters of the mills to",
        "the council of the county before the end of the winter.",
        f"{sign} The council reads them in the first week of March and answers the",
        "owners of the mills by the end of that month.",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    canvas.setFont(FONT, SIZE)
    for i, words in enumerate(lines):
        canvas.drawString(LEFT if i % 2 else LEFT + 18, y - 13.2 * i, words)
    canvas.save()
    assert doctwill.load(tmp_path / "a.pdf").metadata.get("reflowed_pages") == [1]
    assert blocks(tmp_path)[1:] == [" ".join(lines[:2]), " ".join(lines[2:])]


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("step", [18.0, 26.0])
@pytest.mark.parametrize("signs", [("I.", "II.", "III."), ("(a)", "(b)", "(c)"), ("M1:", "M2:", "M3:")])
def test_the_lines_of_an_item_hang_behind_its_sign(tmp_path, signs, step, below):
    """None of them goes on at the left edge of the line above, so no other line shows the usual step."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 740.0
    items = []
    for sign, words in zip(signs, (WORDS, MORE, LAST), strict=True):
        first, second, *_ = wrap(canvas, words)
        items.append((sign, first, " ".join(second.split()[:5])))
        canvas.setFont(FONT, SIZE)
        canvas.drawString(LEFT, y, sign)
        for line in items[-1][1:]:
            canvas.drawString(LEFT + 24, y, line)
            y -= step
        y -= 3
    canvas.save()
    lines = [line for block in blocks(tmp_path)[below:] for line in block.split("\n")]
    assert lines == [" ".join(item) for item in items]


@pytest.mark.parametrize("hang", [0, 18])
def test_an_item_with_a_small_letter_goes_on_with_no_full_line(tmp_path, hang):
    """The lines of the items are full and end without a stop, as they do in laws."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y, items = 740.0, []
    for sign, words in zip(("(i)", "(ii)", "(iii)"), (WORDS, MORE, LAST), strict=True):
        lines = simpleSplit(words.lower().replace(".", ","), FONT, SIZE, RIGHT - LEFT - 18)[:2]
        items.append(" ".join([sign, *lines]))
        canvas.setFont(FONT, SIZE)
        canvas.drawString(LEFT, y, sign)
        for i, line in enumerate(lines):
            x = LEFT + (18 if i == 0 else hang)
            text = canvas.beginText(x, y)
            text.setFont(FONT, SIZE)
            text.setWordSpace((RIGHT - x - canvas.stringWidth(line, FONT, SIZE)) / line.count(" "))
            text.textOut(line)
            canvas.drawText(text)
            y -= 13.2
        y -= 4
    canvas.save()
    assert [line for block in blocks(tmp_path) for line in block.split("\n")] == items


def test_the_words_behind_a_wide_blank_stay_in_their_line(tmp_path):
    """TeX stretches the blank behind a sentence more than the others. A view of the page that takes
    what follows for a column of its own is no sign that the page is read in a wrong order."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y, size, right, texts = 740.0, 9, 302, [WORDS, MORE] * 3
    for words in texts:
        lines = simpleSplit(words, FONT, size, right - LEFT - 22)
        for i, line in enumerate(lines):
            wide = i % 3 == 1 and i + 1 < len(lines)
            cut = line.rfind(" ", 0, 2 * len(line) // 3) if wide else len(line)
            text = canvas.beginText(LEFT, y)
            text.setFont(FONT, size)
            if not wide and i + 1 < len(lines):
                text.setWordSpace((right - LEFT - canvas.stringWidth(line, FONT, size)) / line.count(" "))
            text.textOut(line[:cut])
            canvas.drawText(text)
            canvas.setFont(FONT, size)
            canvas.drawRightString(right, y, line[cut + 1 :])
            y -= 11.5
        y -= 6
    canvas.save()
    assert blocks(tmp_path) == texts


@pytest.mark.parametrize("drawn", [False, True], ids=["table without lines", "table with lines"])
def test_the_o_of_a_typewriter_is_the_sign_of_an_item(tmp_path, drawn):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    if drawn:
        canvas.grid([66, 194, 324, 454, 545], [771 - 16 * n for n in range(len(TABLE) + 1)])
    items = [
        ["The council reads the letters in the first week of March and answers", "the owners of the mills"],
        ["The clerk of the harbour sends the letters to the port"],
        ["The mills at the river pay for the bread of the villages"],
    ]
    for lines in items:
        canvas.setFont("Courier", SIZE)
        canvas.drawString(90, y, "o")
        canvas.setFont(FONT, SIZE)
        for line in lines:
            canvas.drawString(108, y, line)
            y -= 13.2
    canvas.save()
    document = doctwill.load(tmp_path / "a.pdf")
    assert document.metadata.get("reflowed_pages") == [1]
    found = [line for line in document.content.split("\n") if line.startswith("- ")]
    assert found == ["- " + " ".join(lines) for lines in items]


def typed(path, lines, step=13.2):
    """A page whose writer ended each line by hand; a line in bold letters begins with *."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    for i, line in enumerate(lines):
        canvas.setFont("Times-Bold" if line.startswith("*") else FONT, SIZE)
        canvas.drawString(LEFT, 760 - i * step, line.lstrip("*"))
    canvas.save()
    return blocks(path)


@pytest.mark.parametrize("step", [13.2, 16.5])
def test_short_lines_without_a_text_around_them_stay_apart(tmp_path, step):
    lines = [
        "Open from May",
        "Closed on Mondays",
        "Ring twice",
        "Phone 0123 4567",
        "The Old Mill, 4 Weir Lane, Upper Combe",
    ]
    assert typed(tmp_path, lines, step) == lines


@pytest.mark.parametrize("below", [False, True], ids=["alone", "table"])
def test_a_note_in_small_letters_on_the_lines_of_the_text(tmp_path, below):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    words = (
        "Source: archive of the town, the letters that the miller wrote to his brother in the years after the flood of "
        "that spring, Box 12, sheets 4 to 19"
    )
    note = wrap(canvas, words, size=7.5)
    assert len(note) == 2
    for lines, size in ((wrap(canvas, WORDS), SIZE), (note, 7.5), (wrap(canvas, MORE), SIZE)):
        canvas.setFont(FONT, size)
        for line in lines:
            canvas.drawString(LEFT, y, line)
            y -= 13.2
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path)[-3:] == [WORDS, words, MORE]


def test_a_title_as_wide_as_itself_fills_no_line(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    for font, line in (("Times-Bold", "THE BOATS OF THE HARBOUR"), (FONT, "by the keeper of the light")):
        canvas.setFont(font, SIZE)
        canvas.drawString(LEFT, y, line)
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path)[-2:] == ["# THE BOATS OF THE HARBOUR", "by the keeper of the light"]


def test_small_letters_behind_a_line_left_half_empty(tmp_path):
    entries = [
        "barge, a flat boat without a keel that brought the corn down the river to the door of the mill",
        "beam, the long piece of oak across the two walls on which the upper floor of the mill rests",
        "bran, the husk of the corn that is left in the sieve and that the inn bought for its horses",
        "brook, the small water behind the garden that never froze and that turned the second wheel",
    ]
    assert page(tmp_path, entries) == entries


@pytest.mark.parametrize("step", [18.0, 28.0])
def test_items_in_small_letters_that_stand_far_apart_are_no_text(tmp_path, step):
    items = [
        "having regard to the letter of the baker,",
        "after the elders had been asked for their opinion,",
        "after a second visit to the wheel,",
        "in the presence of the priest,",
        "having regard to the report of the miller in the upper village and of the smith,",
    ]
    assert typed(tmp_path, items, step) == items


def test_a_title_in_bold_letters_that_fills_its_line(tmp_path):
    canvas = Canvas(str(tmp_path / "b.pdf"))
    title = "The wheel and the floor that the flood took from nine villages in spring"
    text = [*wrap(canvas, WORDS), *wrap(canvas, MORE)]
    edge = max(canvas.stringWidth(line, FONT, SIZE) for line in text)
    room = edge - canvas.stringWidth(title, "Times-Bold", SIZE)
    assert 0 < room - canvas.stringWidth("The", FONT, SIZE) < SIZE
    assert typed(tmp_path, [f"*{title}", *text]) == [f"# {title}", WORDS, MORE]


@pytest.mark.parametrize(
    "kind, below",
    [(("Times-Bold", SIZE), True), ((FONT, 14), True), ((FONT, 14), False)],
    ids=["bold below a table", "large below a table", "large"],
)
def test_only_its_letters_show_where_a_full_title_ends(tmp_path, kind, below):
    title = "How the council of the lower harbour paid for the boats that nobody needed"
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(*kind)
    canvas.drawString(LEFT, y, title)
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(broken(WORDS, canvas.stringWidth(title, *kind), SIZE)):
        canvas.drawString(LEFT, y - 15 - 13.2 * i, line)
    canvas.save()
    head, text = blocks(tmp_path)[-2:]
    assert (head.lstrip("# "), text) == (title, WORDS)


PEOPLE = (
    "The report names Anna Miller of the lower harbour, Peter Weaver of the inn at the old bridge, "
    "Martha Smith of the school in Church Street, John Carter of the upper mill and Ellen Fisher of "
    "Market Lane, who kept the book of the flood for the county and sent the letters of the council "
    "to Captain Morris and to Doctor Reed in Spring Town. They met on Mondays in the hall above the "
    "market, and nobody was paid for it before the new bridge stood in its place."
)


def test_a_word_beside_one_line_makes_no_column_wider(tmp_path):
    """Long words leave the lines of the column short."""
    text = (
        "Representatives of neighbouring municipalities acknowledged considerable improvements "
        "throughout the reconstruction programme, although unexpected circumstances repeatedly "
        "interrupted preparatory investigations. Nevertheless, experienced administrators "
        "coordinated transportation arrangements and documentation requirements satisfactorily."
    )
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30
    canvas.setFont(FONT, SIZE)
    lines = broken(text, 150, SIZE)
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, y - 13.2 * i, line)
        if i == 6:
            canvas.drawString(480, y - 13.2 * i, "May")
    canvas.save()
    assert any(block.startswith(" ".join(lines[:6])) for block in blocks(tmp_path))


@pytest.mark.parametrize("below", [False, True], ids=["alone", "table"])
def test_the_letters_of_a_scan_change_within_a_sentence(tmp_path, below):
    """The program that reads the picture measures the size of each line, and draws it as wide as it is
    on the paper."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    lines = broken(PEOPLE, 228, SIZE)
    assert sum(line[0].isupper() for line in lines[1:]) == 4
    for i, line in enumerate(lines):
        size = SIZE * (1, 0.88, 1, 1, 0.88, 1, 1, 0.88, 1, 1)[i]
        text = canvas.beginText(LEFT, y - 15 * i)
        text.setFont(FONT, size)
        text.setHorizScale(100 * SIZE / size)
        text.textOut(line)
        canvas.drawText(text)
    canvas.save()
    assert blocks(tmp_path)[-1] == PEOPLE


@pytest.mark.parametrize("below", [False, True], ids=["alone", "table"])
def test_bold_words_over_several_lines_stay_in_their_paragraph(tmp_path, below):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    count = 0
    for i, line in enumerate(broken(MORE, 180, SIZE)):
        x = LEFT
        for word in line.split():
            font = "Times-Bold" if 5 <= count < 25 else FONT
            canvas.setFont(font, SIZE)
            canvas.drawString(x, y - 13.2 * i, word)
            x += canvas.stringWidth(f"{word} ", font, SIZE)
            count += 1
    canvas.save()
    text = blocks(tmp_path)[-1]
    assert text.replace("**", "") == MORE and text.count("**") == 2


@pytest.mark.parametrize("words", [WORDS, f"{MORE} {LAST}"])
def test_a_text_in_large_bold_letters_is_no_row_of_titles(tmp_path, words):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = 760.0
    for font, size, text in [
        (FONT, 10, LAST),
        ("Times-Bold", SIZE, words),
        (FONT, 10, MORE),
        (FONT, 10, LAST),
    ]:
        canvas.setFont(font, size)
        for line in wrap(canvas, text, font=font, size=size):
            canvas.drawString(LEFT, y, line)
            y -= 13.2
        y -= 13.2
    canvas.save()
    assert blocks(tmp_path) == [LAST, f"**{words}**", MORE, LAST]


@pytest.mark.parametrize("gap", [15, 24])
@pytest.mark.parametrize("second", ["miller his bed", "The Miller Who Lost His Bed"])
def test_a_title_of_two_lines_stays_one(tmp_path, second, gap):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    title = ["How the Mill of Nine Villages Lost Its Wheel to the River and the", second]
    canvas.setFont("Times-Bold", 13)
    for i, line in enumerate(title):
        canvas.drawString(LEFT, 760 - gap * i, line)
    canvas.setFont(FONT, 10)
    lines = [line for text in (WORDS, MORE) for line in wrap(canvas, text, size=10)]
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, 715 - 13.2 * i, line)
    canvas.save()
    assert blocks(tmp_path) == [f"# {' '.join(title)}", WORDS, MORE]


def titled(path, lines, *, size=14, font=FONT, step=1.2, middle=0.0):
    """The blocks of some lines in larger letters above a text, set in unless they are blank."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    y = 760.0
    sizes = size if isinstance(size, list) else [size] * len(lines)
    for em, line in zip(sizes, lines, strict=True):
        canvas.setFont(font, em)
        canvas.drawString(LEFT + middle * bool(line.strip()), y, line)
        y -= step * em
    canvas.setFont(FONT, 10)
    text = [line for words in (WORDS, MORE) for line in wrap(canvas, words, size=10)]
    for i, line in enumerate(text):
        canvas.drawString(LEFT, y - 14 - 13.2 * i, line)
    canvas.save()
    first, *rest = blocks(path)
    assert rest[-2:] == [WORDS, MORE]
    return [first, *rest[:-2]]


def columns(path, left, right, *, size=10, other=None, down=0, others=()):
    """The blocks of a page with two columns, each of them given by its lines. The right one can begin
    further down, and others can stand at places and in sizes of their own."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    texts = (60, 740, left, size), (320, 740 - down, right, other or size)
    for x, y, lines, em in (*texts, *others):
        canvas.setFont(FONT, em)
        for i, line in enumerate(lines):
            canvas.drawString(x, y - 1.2 * size * i, line)
    canvas.save()
    return blocks(path)


def broken(words, room=230, size=10):
    canvas = Canvas("unused.pdf")
    lines, line = [], ""
    for word in words.split():
        longer = f"{line} {word}".strip()
        if line and canvas.stringWidth(longer, FONT, size) > room:
            lines.append(line)
            longer = word
        line = longer
    return [*lines, line]


@pytest.mark.parametrize("at", [2, 3, 4])
def test_a_paragraph_goes_on_at_the_head_of_the_next_column(tmp_path, at):
    first, second = broken(WORDS), broken(MORE)
    assert columns(tmp_path, [*first, *second[:at]], [*second[at:], *broken(LAST)]) == [WORDS, MORE, LAST]


THIRD = (
    "The council met in the hall above the market for three evenings and heard every owner of a "
    "boat. It wrote down what each of them had lost, from nets to oars, and sent the list to the "
    "county before the harvest."
)
FOURTH = (
    "In the winter the school had its lessons in the church, as its own stove had been carried "
    "away. The older ones brought wood from the hills, and the priest let them sit near the altar."
)
FIFTH = (
    "The bridge was built again in stone. Its two arches stand higher than the old one did, so "
    "that a vessel with a mast passes below them even when the water is high in April."
)
HEAD, FOOT = "Mills of the Lower River", "Journal of the County 12, 1904"
NOTE = "Received in May from the archive of the town, where the clerk shows the letters on Mondays."
CAPTION = (
    "Figure 3. The two mills and the inn between them, drawn by the clerk of the harbour from the "
    "tower of the church in the summer before the flood. The boats belong to the brothers."
)


@pytest.mark.parametrize(
    "others",
    [["head"], ["number", "head"], ["foot"], ["note"], ["caption"], ["note", "caption"]],
    ids=" ".join,
)
def test_what_stands_between_the_halves_of_a_paragraph(tmp_path, others):
    """It leaves the paragraph whole, and nothing is lost."""
    left = [*broken(WORDS), *broken(LAST), *broken(MORE)[:3]]
    right = [*broken(MORE)[3:], *broken(THIRD), *broken(FOURTH), *broken(FIFTH)]
    caption = broken(CAPTION)
    places = {
        "head": (420, 770, [HEAD], 10),
        "number": (60, 770, ["212"], 9),
        "foot": (60, 80, [FOOT], 10),
        "note": (60, 726 - 12 * len(left), broken(NOTE, size=8), 8),
        "caption": (320, 740, caption, 10),
    }
    down = 12 * len(caption) + 14 if "caption" in others else 0
    found = columns(tmp_path, left, right, down=down, others=[places[name] for name in others])
    text = {"head": HEAD, "number": "212", "foot": FOOT, "note": NOTE, "caption": CAPTION}
    whole = [WORDS, LAST, MORE, THIRD, FOURTH, FIFTH]
    assert [part for part in found if part in whole] == whole
    outside = " ".join(part for part in found if part not in whole)
    assert sorted(outside.split()) == sorted(" ".join(text[name] for name in others).split())


@pytest.mark.parametrize("gap", [16, 30, 48])
def test_two_lists_below_titles_of_their_own_are_two(tmp_path, gap):
    """Their entries begin in small letters and end without a stop."""
    entries = ["a plan for the winter road", "a new bridge over the river", "a small harbour in the north"]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for x, title in ((60, "What the town needs"), (240, "What the river gives")):
        canvas.setFont("Times-Bold", 12)
        canvas.drawString(x, 660, title)
        canvas.setFont(FONT, 10)
        for i, entry in enumerate(entries):
            canvas.drawString(x, 660 - gap - 20 * i, entry)
    canvas.save()
    found = [block.strip("#* ") for block in blocks(tmp_path)]
    second = found.index("What the river gives")
    assert found[0] == "What the town needs"
    assert " ".join(found[1:second]) == " ".join(found[second + 1 :]) == " ".join(entries)


@pytest.mark.parametrize("first", [True, False])
def test_two_heads_of_a_page_are_no_titles_of_two_lists(tmp_path, first):
    """Another title stands between them and the text, which goes on in the next column."""
    left, right = [*broken(WORDS), *broken(MORE)[:3]], [*broken(MORE)[3:], *broken(THIRD)]
    heads = [(60, 790, "The river and the town"), (320, 790, "The winter of the flood")]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    texts = [(60, 764, ["What to read"], 12), (60, 740, left, 10), (320, 764, right, 10)]
    heads = [(x, y, [head], 12) for x, y, head in heads]
    for x, y, lines, size in [*heads, *texts] if first else [*texts, *heads]:
        canvas.setFont(FONT, size)
        for i, line in enumerate(lines):
            canvas.drawString(x, y - 12 * i, line)
    canvas.save()
    found = [block.strip("#* ") for block in blocks(tmp_path)]
    assert [text for text in found if text in (WORDS, MORE, THIRD)] == [WORDS, MORE, THIRD]


def test_a_running_head_is_no_half_of_a_sentence(tmp_path):
    """The line before it ends in a small word, behind which a name can follow."""
    for room in range(230, 170, -1):
        lines = broken(MORE, room)
        ends = [
            i for i in range(2, len(lines) - 2) if lines[i].endswith(" the") and lines[i + 1][0].islower()
        ]
        if ends:
            break
    at = ends[0] + 1
    left, right = [*broken(WORDS, room), *lines[:at]], [*lines[at:], *broken(THIRD, room)]
    found = columns(tmp_path, left, right, others=[(420, 790, [HEAD], 10)])
    assert sorted(found, key=HEAD.__eq__) == [WORDS, MORE, THIRD, HEAD]


def test_a_title_over_both_columns_parts_two_texts(tmp_path):
    """Each column was painted at once, with its part of the text above the title and of the one below."""
    left, right = [*broken(WORDS), *broken(MORE)[:3]], [*broken(MORE)[3:], *broken(LAST)[:3]]
    title, down = "The council and the new school of the river", 12 * len(right) + 60
    lower = [*broken(THIRD), *broken(FOURTH)[:3]], [*broken(FOURTH)[3:], *broken(FIFTH)]
    others = [(60, 740 - down + 24, [title], 18), (60, 740 - down, lower[0], 10)]
    others += [(320, 740, right, 10), (320, 740 - down, lower[1], 10)]
    found = columns(tmp_path, left, [], others=others)
    assert " ".join(found) == " ".join([WORDS, MORE, *broken(LAST)[:3], title, THIRD, FOURTH, FIFTH])


def test_another_text_between_the_halves_stays_there(tmp_path):
    left = [*broken(WORDS), *broken(MORE)[:3], "", *broken(LAST)]
    right = [*broken(MORE)[3:], *broken(THIRD), *broken(FOURTH)]
    halves = " ".join(broken(MORE)[:3]), " ".join(broken(MORE)[3:])
    assert columns(tmp_path, left, right) == [WORDS, halves[0], LAST, halves[1], THIRD, FOURTH]


def behind(texts):
    """Two orders of a page whose first column has a text at its foot that was painted last: it comes
    last, or each column is read down to its foot, as in a newspaper."""
    halves = " ".join(broken(MORE)[:3]), " ".join(broken(MORE)[3:])
    return [[WORDS, MORE, *texts, LAST], [WORDS, halves[0], LAST, halves[1], *texts]]


def test_a_text_painted_behind_the_columns(tmp_path):
    left = [*broken(WORDS), *broken(MORE)[:3]]
    right = [*broken(MORE)[3:], *broken(THIRD), *broken(FOURTH)]
    other = (60, 726 - 12 * len(left), broken(LAST), 10)
    assert columns(tmp_path, left, right, others=[other]) in behind([THIRD, FOURTH])


@pytest.mark.parametrize("apart", [0, 3], ids=["touching", "apart"])
def test_a_large_first_letter_makes_no_title_of_its_line(tmp_path, apart):
    left = [*broken(WORDS), *broken(MORE)[:3]]
    right = [*broken(MORE)[3:], *broken(THIRD), ""]
    first, *rest = broken(FOURTH[1:], 210)
    y = 740 - 12 * len(right)
    large = [(320, y, [FOURTH[0]], 30), (330 + apart, y, [first], 10), (320, y - 12, rest, 10)]
    other = (60, 726 - 12 * len(left), broken(LAST), 10)
    assert columns(tmp_path, left, right, others=[*large, other]) in behind([THIRD, FOURTH])


@pytest.mark.parametrize("closer", [0, 0.01, 2], ids=["at its edge", "rounded", "closer"])
def test_a_large_first_letter_begins_its_first_line(tmp_path, closer):
    """It stands on the second line. The text beside it begins where it ends, or a little before."""
    width = Canvas("unused.pdf").stringWidth(FOURTH[0], FONT, 28)
    first = broken(FOURTH[1:], 230 - width)[:2]
    rest = broken(FOURTH[1:].removeprefix(" ".join(first)).strip())
    x = 60 + width - closer
    lines = [(60, 688, [FOURTH[0]], 28), (x, 700, first, 10), (60, 676, rest, 10)]
    assert columns(tmp_path, [], broken(THIRD), others=lines) == [FOURTH, THIRD]


BRACKET = (
    "The brothers paid for the wheel with the wood of the old one, for the iron shaft with the "
    "letters of the county (Mondays are the days on which the clerk shows them) and for the "
    "stones with their work in the quarry above the town."
)


def test_a_bracket_opens_no_paragraph_at_the_head_of_a_column(tmp_path):
    lines = broken(BRACKET)
    (at,) = [i for i, line in enumerate(lines) if line.startswith("(")]
    left, right = lines[:at], [*lines[at:], *broken(THIRD), *broken(FOURTH)]
    assert columns(tmp_path, [*broken(WORDS), *left], right) == [WORDS, BRACKET, THIRD, FOURTH]


DECIMAL = (
    "In that night the river stood at the mark of 3.9 metres, and one day later it rose to 4.2 "
    "metres before the ice broke at the bridge. Nobody had seen it as high as that in a March."
)
NAMES = (
    "The iron for the shaft was made in the works of the Hansen brothers on the coast, who gave "
    "it to the mill for less than half of the usual price because their mother was born there."
)


@pytest.mark.parametrize(
    "text, end", [(DECIMAL, "4.2"), (NAMES, "works of the")], ids=["number", "small word"]
)
def test_a_sentence_is_open_at_the_foot_of_a_column(tmp_path, text, end):
    """The stop within a number ends no sentence, and a small word ends none before a name."""
    for room in range(230, 170, -1):
        lines = broken(text, room)
        ends = [i for i, line in enumerate(lines) if line.endswith(end)]
        if ends:
            break
    left, right = lines[: ends[0] + 1], lines[ends[0] + 1 :]
    found = columns(tmp_path, [*broken(WORDS, room), *left], [*right, *broken(THIRD, room)])
    assert found == [WORDS, text, THIRD]


def test_a_column_that_stands_further_away_does_not_go_on(tmp_path):
    """Between the two is room for a column, such as one with a picture."""
    left = [*broken(WORDS, 150), *broken(MORE, 150)[:4]]
    right = [*broken(THIRD, 150)[2:], *broken(FOURTH, 150)]
    found = columns(tmp_path, left, [], others=[(400, 740, right, 10)])
    ends = " ".join(broken(MORE, 150)[:4]), " ".join(broken(THIRD, 150)[2:])
    assert found == [WORDS, *ends, FOURTH]


FRENCH = (
    "la rivière a pris la roue et la moitié de la salle du bas, mais le meunier avait entendu la "
    "glace dans la nuit et il était parti avec ses enfants chez les voisins de la colline."
)


@pytest.mark.parametrize("bold", [1, 2], ids=["a label", "words of the text"])
def test_a_bold_line_at_the_head_of_a_column_can_be_a_label(tmp_path, bold):
    """It begins in small letters behind a line that is full. In a text such words go on in the next
    line, or end in theirs."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    left = broken(f"{WORDS} {MORE}")[:-1]
    head = (
        ["also for the upper mill:"]
        if bold == 1
        else ["of the two brothers who had all come", "from the harbour,"]
    )
    for x, lines in ((60, left), (320, [*head, *broken(LAST)])):
        for i, line in enumerate(lines):
            canvas.setFont("Times-Bold" if line in head else FONT, 10)
            canvas.drawString(x, 740 - 12 * i, line)
    canvas.save()
    text = "\n\n".join(blocks(tmp_path)).replace("*", "")
    assert (f"{left[-1]} {head[0]}" in text) == (bold == 2)


def test_a_text_in_another_language_does_not_go_on(tmp_path):
    left = [*broken(WORDS), *broken(MORE)[:3]]
    found = columns(tmp_path, left, broken(FRENCH))
    assert found == [WORDS, " ".join(broken(MORE)[:3]), FRENCH]


MEMBERS = (
    "Members: Peter Weaver, Martha Smith, John Carter, Ellen Fisher, Thomas Morris, Edward Reed, "
    "Anna Miller, Robert Baker, Helen Turner, George Cooper, Susan Fletcher, Walter Mason."
)
GUESTS = (
    "Guests: Henry Potter, Clara Hunter, Arthur Gardener, Emily Sawyer, Frank Tanner, Rose Barber, "
    "Oliver Chandler, Grace Thatcher, Samuel Wheeler, Alice Dyer, Hugh Brewer, Edith Glover."
)


def test_two_short_halves_share_few_small_words(tmp_path):
    text = (
        "Samples were ground in a mill for six minutes with ice and salt, as the old manual says, and "
        "put on a filter by hand. The clear liquid was collected, then stored below zero. Its protein "
        "content was measured with a kit from our new dealer, so membranes were set up with milk to "
        "cut the noise at night, then washed out."
    )
    lines = broken(text)
    found = columns(tmp_path, [*broken(MEMBERS), *lines[:2]], [*lines[2:], *broken(GUESTS)])
    assert found == [MEMBERS, text, GUESTS]


def justified(canvas, y, lines, left=60, right=500):
    """Draws lines of one width word by word. Returns the place of the next one."""
    canvas.setFont(FONT, 10)
    for line in lines:
        words, x = line.split(), left
        room = right - left - sum(canvas.stringWidth(word, FONT, 10) for word in words)
        for word in words:
            canvas.drawString(x, y, word)
            x += canvas.stringWidth(word, FONT, 10) + room / (len(words) - 1)
        y -= 12
    return y


@pytest.mark.parametrize(
    "last",
    ["neighbours asked", "neighbours of the hill", "nobody asked the Miller for it"],
    ids=["two words", "four words", "six words"],
)
def test_the_words_of_a_justified_line_stay_together(tmp_path, last):
    """A line that ends with a break by hand is justified, too, however few words it has."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    texts, y = [[*broken(text, 440)[:-1], last] for text in (WORDS, MORE)], 740
    for lines in texts:
        y = justified(canvas, y, lines)
    *lines, end = broken(LAST, 440)
    canvas.drawString(60, justified(canvas, y, lines), end)
    canvas.save()
    assert " ".join(blocks(tmp_path)) == " ".join([*(line for text in texts for line in text), LAST])


@pytest.mark.parametrize(
    "lines",
    [
        [
            "Electric cooling",
            "fans afterwards",
            "depend on the tem-",
            "perature, how-",
            "ever slowly it rises",
        ],
        ["opens afterwards from", 'inside with the "OFF" position', "key.", "Driver Door : every other one"]
        + ["opens afterwards from", "outside."],
        [
            "Every slippery road needs a low",
            "speed, wherever snow",
            "lies.",
            "ABS (or ESC-",
            "units) stop a little later.",
        ],
    ],
    ids=["two words", "three words", "end of a sentence"],
)
def test_a_narrow_justified_column_is_no_table(tmp_path, lines):
    """Some of its lines have two or three words, far from each other, and others fill it by themselves. The last line of
    a paragraph is short."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 10)
    full = max(canvas.stringWidth(line, FONT, 10) for line in lines)
    for i, line in enumerate(lines):
        room = 0 if line.endswith(".") else full - canvas.stringWidth(line, FONT, 10)
        canvas.drawString(60, 740 - 12 * i, line, wordSpace=room / max(line.count(" "), 1))
    canvas.save()
    text = " ".join(blocks(tmp_path))
    assert "|" not in text and "<t" not in text, text
    assert text.replace("-", "").split() == " ".join(lines).replace("- ", "").replace("-", "").split(), text


def test_the_first_line_below_a_title_can_be_justified(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 14)
    canvas.drawString(60, 760, "The Brothers")
    first = "Nobody asked the miller"
    *lines, end = broken(WORDS, 440)
    canvas.drawString(60, justified(canvas, 740, [first, *lines]), end)
    canvas.save()
    assert blocks(tmp_path)[1:] == [f"{first} {WORDS}"]


def test_the_number_of_a_day_begins_no_item(tmp_path):
    """It has a stop in many languages, and a line can begin with it."""
    text = (
        "Die beiden kauften das Haus am Fluss am 14. Mai des Jahres nach der Flut und bauten dort im "
        "Sommer ein Rad aus Eisen, das erst im Herbst fertig war."
    )
    rooms = [room for room in range(230, 170, -1) if any(l.startswith("14.") for l in broken(text, room))]
    lines = [*broken(WORDS, rooms[0]), *broken(text, rooms[0]), *broken(LAST, rooms[0])]
    assert columns(tmp_path, lines, []) == [WORDS, text, LAST]


def test_the_numbers_of_a_list_below_an_open_line_begin_items(tmp_path):
    text = "The council of the lower harbour met in the hall above the market and asked the county for"
    items = [f"{i}. {words}" for i, words in enumerate(("a new wheel", "nine boats", "a bridge"), 1)]
    canvas = Canvas("unused.pdf")
    room = next(r for r in range(230, 170, -1) if canvas.stringWidth(broken(text, r)[-1], FONT, 10) > r - 5)
    found = columns(tmp_path, [*broken(WORDS, room), *broken(text, room), *items], [])
    assert "\n".join(found).split("\n") == [WORDS, text, *items]


def test_a_blank_at_the_head_of_a_column_parts_nothing(tmp_path):
    left, right = [*broken(WORDS), *broken(MORE)[:3]], [*broken(MORE)[3:], *broken(THIRD)]
    found = columns(tmp_path, left, right, others=[(320, 754, [" "], 10)])
    assert found == [WORDS, MORE, THIRD]


@pytest.mark.parametrize("kind", [(14, FONT), (11, "Times-Bold")], ids=["large", "bold"])
@pytest.mark.parametrize(
    "title",
    [
        ["The council of the lower harbour asks the county for", "New Boats and Mills"],
        ["New boats and mills are what the council of the lower", "harbour asks the county for this year"],
        ["Notes on the Harbour", "and the mills that the flood of last spring took from the nine villages"],
        ["4.2 How the council of the lower harbour paid for", "the boats that nobody needed"],
        [
            "The council of the lower harbour,",
            "the county and the owners of the",
            "mills that the flood took",
        ],
    ],
    ids=["small word at the end", "small letters", "short line first", "number", "three lines"],
)
def test_a_title_of_several_lines_is_one_heading(tmp_path, title, kind):
    size, font = kind
    assert titled(tmp_path, title, size=size, font=font) == [f"# {' '.join(title)}"]


def test_a_number_sign_that_the_page_has_makes_no_title(tmp_path):
    line = "# of boats in the harbour of the county: 4"
    assert titled(tmp_path, [line], size=10) == [f"\\{line}"]
    (item,) = doctwill.ingest(tmp_path / "a.pdf")
    assert any(line in text and f"\\{line}" not in text for text, _ in item.records())


def test_blank_lines_below_a_bold_title_are_no_heading(tmp_path):
    title = ["Notes on the Harbour", "and the mills of the lower river"]
    lines = [*title, "", " ", " "]
    assert titled(tmp_path, lines, font="Times-Bold", middle=90) == [f"# {' '.join(title)}"]


def test_a_long_title_is_a_heading_where_its_letters_are_much_larger(tmp_path):
    title = [
        "Effects of the flood of last spring on the wheels and floors of nine",
        "mills along the lower river and on the price of bread in the villages",
        "that have their corn ground there",
    ]
    words = " ".join(title)
    assert titled(tmp_path, title, size=12) == [words]
    assert titled(tmp_path, title, size=14.5) == [f"# {words}"]


@pytest.mark.parametrize("end", [".", '."', ":"])
def test_a_sentence_in_large_letters_is_no_heading(tmp_path, end):
    first = "The council of the lower harbour asks the county for"
    lines = [first, f"the boats and the mills of last year{end}"]
    assert titled(tmp_path, lines) == [" ".join(lines)]


def test_lines_in_large_letters_that_stand_apart_are_no_title_together(tmp_path):
    lines = ["The council of the lower harbour asks the county for", "New Boats and Mills"]
    assert titled(tmp_path, lines, step=2) == [lines[0], f"# {lines[1]}"]


def slide(path, lines, sign="", text=3):
    """The blocks of a page with a title and paragraphs in large letters. Other pages have a text."""
    canvas = Canvas(str(path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica-Bold", 28)
    canvas.drawString(LEFT, 720, "Uses of the Money")
    y = 660
    for paragraph in lines:
        canvas.setFont("Helvetica", 19)
        canvas.drawString(LEFT, y, sign)
        for line in paragraph:
            canvas.drawString(LEFT + 27 * bool(sign), y, line)
            y -= 23
        y -= 12
    for _ in range(text):
        canvas.showPage()
        canvas.setFont(FONT, SIZE)
        for i, line in enumerate(wrap(canvas, f"{WORDS} {MORE} {LAST}")):
            canvas.drawString(LEFT, 760 - 13.2 * i, line)
    canvas.save()
    doc = doctwill.load(path / "a.pdf")
    raw = doc.content.encode()
    own = [b for b in doc.blocks if b["source"]["page"] == 1]
    return "\n\n".join(raw[b["start"] : b["end"]].decode().strip() for b in own)


SLIDE = [
    [
        "The council can use the money of the county for a",
        "bridge, a school and the mills that the flood took",
    ],
    ["The owners of the mills ask for a wheel of iron and", "for the floors of the lower halls"],
    ["A walk with the clerk of the harbour shows the", "villages what the river took from them"],
]


@pytest.mark.parametrize("sign", ["", "•", "–", "*"])
def test_the_text_of_a_slide_is_no_heading(tmp_path, sign):
    title, *rest = slide(tmp_path, SLIDE, sign).replace("\n\n", "\n").split("\n")
    assert title == "# Uses of the Money"
    assert [line.lstrip("-–* ") for line in rest] == [" ".join(lines) for lines in SLIDE]
    assert "#" not in "".join(rest)


@pytest.mark.parametrize("font, size", [("Times-Bold", 13), (FONT, 19)], ids=["bold", "large"])
def test_a_line_in_the_letters_of_its_page_is_no_heading(tmp_path, font, size):
    """The text of a newspaper can be bold, and that of a programme large."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica-Bold", 28)
    canvas.drawString(LEFT, 740, "Songs of the Evening")
    lines = [
        "The Wheel and the River",
        "Bread for Nine Villages",
        "A Walk with the Clerk of the Harbour",
        "What the Flood Took",
        "The Oven in the Cellar",
        "Old Stones of the Mill",
        "Ice Breaks in the Night",
        "The Inn on the Other Bank",
        "A Shaft of Iron from the Coast",
        "The Feast of the Village",
    ]
    canvas.setFont(font, size)
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, 690 - 45 * i, line)
    canvas.save()
    title, *rest = blocks(tmp_path)
    assert title == "# Songs of the Evening"
    assert [line.strip("*") for line in rest] == lines


def test_bold_words_go_on_over_the_end_of_a_line(tmp_path):
    """The second line and the fourth one were titles or paragraphs of their own."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    lines = [
        ["All of them had read ", "The Mill by the River and the Ice"],
        ["That Broke in the Night of the Flood", ", as it ends in the"],
        ["spring with the wheel and the lower floor. In ", "The Larger"],
        ["One on the Other Bank", " the brothers come home by ship from"],
        ["the coast, and the stones lie in the garden."],
    ]
    for i, line in enumerate(lines):
        x = LEFT
        for k, text in enumerate(line):
            font = "Times-BoldItalic" if (k + i) % 2 and i < 4 else "Times-Italic"
            canvas.setFont(font, 16)
            canvas.drawString(x, 700 - 19 * i, text)
            x += canvas.stringWidth(text, font, 16)
    canvas.showPage()
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(wrap(canvas, f"{WORDS} {MORE} {LAST}")):
        canvas.drawString(LEFT, 760 - 13.2 * i, line)
    canvas.save()
    first, *_ = blocks(tmp_path)
    assert first.replace("*", "") == " ".join("".join(line) for line in lines)


def test_the_text_right_below_very_large_letters_has_lines_of_its_own(tmp_path):
    """Its first line stood closer to the title than a raised sign can to its word."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 52)
    canvas.drawString(LEFT, 700, "THE FERRY")
    text = wrap(canvas, f"{WORDS} {MORE} {LAST}", size=8)
    for i, line in enumerate(text):
        x = LEFT
        *head, a, b = line.split()
        for words, font in [(f"{' '.join(head)} ", FONT), (f"{a} {b}", "Times-Bold")][:: (-1) ** i]:
            canvas.setFont(font, 8)
            canvas.drawString(x, 682 - 9.6 * i, words)
            x += canvas.stringWidth(words, font, 8)
    canvas.save()
    title, *rest = blocks(tmp_path)
    assert title.startswith("#") and title.endswith(" THE FERRY")
    assert not any(line.startswith("#") for line in rest)


@pytest.mark.parametrize("below", [False, True], ids=["read", "painted"])
def test_a_line_behind_a_comma_is_no_title(tmp_path, below):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 760) - 30 if below else 760.0
    canvas.setFont(FONT, SIZE)
    for line in wrap(canvas, f"{WORDS} {MORE}"):
        canvas.drawString(LEFT, y, line)
        y -= 13.2
    thanks = ["We thank all who sent us stones and iron,", "Harbour Office and Ferry Owners"]
    for i, line in enumerate(thanks):
        canvas.setFont(*[(FONT, SIZE), ("Times-Bold", 11.7)][i])
        canvas.drawString(LEFT, y - 20 - 13.2 * i, line)
    canvas.save()
    seen = [line for line in blocks(tmp_path) if any(words in line for words in thanks)]
    assert " ".join(seen).replace("*", "") == " ".join(thanks)


@pytest.mark.parametrize(
    "font, title",
    [("Courier", "Results of the Year"), (FONT, "RESULTS OF THE YEAR")],
    ids=["font", "capitals"],
)
def test_a_title_as_large_as_the_text_of_its_page_is_a_heading(tmp_path, font, title):
    """Its font or its capitals set it apart from the text of the page."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica-Bold", 28)
    canvas.drawString(LEFT, 740, "Songs of the Evening")
    canvas.setFont(FONT, 19)
    for i, line in enumerate(wrap(canvas, WORDS + " " + MORE, 0)):
        canvas.drawString(LEFT, 690 - 23 * i, line)
    canvas.setFont(font, 19)
    canvas.drawString(LEFT, 300, title)
    canvas.save()
    first, *rest = blocks(tmp_path)
    assert first == "# Songs of the Evening"
    assert [line for line in rest if line.startswith("#")] == [f"## {title}"]


def test_a_title_of_a_page_with_little_text_is_a_heading(tmp_path):
    lines = [["What the Flood of Last Spring", "Took from the Nine Villages"]]
    assert f"## {' '.join(lines[0])}" in slide(tmp_path, lines).split("\n\n")


def test_the_end_of_the_one_paragraph_of_a_page_is_no_heading(tmp_path):
    """A note in small letters behind it parts the last line from the paragraph."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica-Bold", 28)
    canvas.drawString(LEFT, 760, "Songs of the Evening")
    text, last, note = f"“{WORDS} {MORE}", "days.”", "(Harbour Book)"
    lines = [*wrap(canvas, text, font="Helvetica", size=19), last]
    canvas.setFont("Helvetica", 19)
    for i, line in enumerate(lines):
        canvas.drawString(LEFT, 710 - 23 * i, line)
    behind = canvas.stringWidth(f"{last} ", "Helvetica", 19)
    canvas.setFont("Helvetica", 11)
    canvas.drawString(LEFT + behind, 733 - 23 * len(lines), note)
    canvas.save()
    title, *rest = blocks(tmp_path)
    assert title == "# Songs of the Evening"
    assert " ".join(rest) == f"{text} {last} {note}"


def test_the_lines_below_a_larger_title_are_titles_all_or_none(tmp_path):
    """The longer one was a title and the other one text, as it had most of these letters itself."""
    lines = [["Mills and Boats of the Lower Harbour"], ["Council of the County"]]
    assert slide(tmp_path, lines).split("\n\n") == ["# Uses of the Money", *(line for (line,) in lines)]


COVER = [
    "United Councils of the Coast and the Islands",
    "Ministry of Bridges",
    "District of the Lower Harbour",
    "Office for the Roads of the Northern Villages",
    "Board of the Owners of Mills and Ferries",
    "Harbour Authority",
    "Tender Document",
    "Repair of the Bridge over the Old River",
    "Contract No: UCC/MOB/2017/31",
]


@pytest.mark.parametrize(
    "lines, titles",
    [(COVER[:5], True), ([line.upper() for line in COVER], True), (COVER, False)],
    ids=["few letters", "capitals", "many letters"],
)
def test_the_lines_of_a_page_with_nothing_larger_are_titles_all_or_none(tmp_path, lines, titles):
    """The shorter lines of a cover were text and the longer ones titles."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Times-Bold", 15)
    for i, line in enumerate(lines):
        canvas.drawCentredString(300, 740 - 60 * i, line)
    canvas.save()
    seen = blocks(tmp_path)
    assert [line.strip("#* ") for line in seen] == lines
    assert {line.startswith("#") for line in seen} == {titles}


def test_short_forms_in_a_script_without_capitals_make_no_cover(tmp_path):
    """The lines of a text in Persian were headings, as the only letters with a case were capitals."""
    lines = [f"第{i}表に示すように、予測値のRMSEは{i}回目の測定値よりも小さい" for i in range(1, 9)]
    pdfmetrics.registerFont(UnicodeCIDFont("HeiseiMin-W3"))
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("HeiseiMin-W3", 15)
    for i, line in enumerate(lines):
        canvas.drawString(72, 740 - 60 * i, line)
    canvas.save()
    assert blocks(tmp_path) == lines


@pytest.mark.parametrize(
    "lines, head",
    [
        (["ISLANDS OF THE NORTH, COAST OF", "THE EAST AND BAY OF THE WEST."], True),
        (["Rules for All Members of the Old", "Harbour and Its Mills e.V."], True),
        (["The Council of the Harbour Met on", "the Bridge and Went Home."], False),
    ],
    ids=["capitals", "short form", "sentence"],
)
def test_a_stop_ends_no_title_in_capitals_and_no_short_form(tmp_path, lines, head):
    (title,) = titled(tmp_path, lines, size=16, font="Helvetica-Bold")
    assert title.strip("#* ") == " ".join(lines)
    assert title.startswith("#") == head


@pytest.mark.parametrize("words, head", [("ou", False), ("me e", False), ("Ou", True), ("mill", True)])
def test_syllables_are_no_headings(tmp_path, words, head):
    (title,) = titled(tmp_path, [words], size=16, font="Helvetica-Bold")
    assert title.strip("#* ") == words
    assert title.startswith("#") == head


def test_the_titles_of_a_cover_are_headings(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    titles = [
        ["Order of the County 2020/666", "for the Works at the River"],
        ["Repair of the Bridges and the Mills", "in the Nine Villages of the Lower Valley"],
        ["Rules for All Who Bring Stone, Wood", "or Iron to the Harbour (HM-79)"],
        ["Second Part of the Letter to the Smiths", "and Carpenters of the Town"],
    ]
    canvas.setFont("Helvetica-Bold", 16)
    for i, lines in enumerate(titles):
        for k, line in enumerate(lines):
            canvas.drawCentredString(306, 640 - 70 * i - 19 * k, line)
    for _ in range(2):
        canvas.showPage()
        canvas.setFont(FONT, SIZE)
        for i, line in enumerate(wrap(canvas, f"{WORDS} {MORE} {LAST}")):
            canvas.drawString(LEFT, 760 - 13.2 * i, line)
    canvas.save()
    assert [line.lstrip("# ") for line in blocks(tmp_path)[:4]] == [" ".join(lines) for lines in titles]
    assert all(line.startswith("#") for line in blocks(tmp_path)[:4])


@pytest.mark.parametrize("sign, kept", [("f095", True), ("2022", False)], ids=["telephone", "dot"])
def test_a_picture_before_a_title_is_no_sign_of_an_item(tmp_path, sign, kept):
    font = composite(extra=b"/ToUnicode 7 0 R")
    picture = {7: stream(to_unicode(b"1 beginbfchar\n<0041> <%s>\nendbfchar" % sign.encode(), width=2))}
    shown = b"/Ink 16 Tf <0041> Tj 24 0 Td /Plain 16 Tf (Ways to Reach the Harbour) Tj /Plain 9 Tf -24 -30 Td"
    shown += b"".join(
        b" (%s) Tj 0 -11 Td" % line
        for line in [b"The office of the harbour is open on every day of the week,"] * 3
    )
    plain(tmp_path / "a.pdf", font, shown, picture)
    assert ("# Ways to Reach the Harbour" in "\n\n".join(blocks(tmp_path))) == kept


@pytest.mark.parametrize("cut", [False, True], ids=["whole", "torn"])
def test_a_title_is_a_heading_with_all_of_its_lines_or_with_none(tmp_path, cut):
    # The first letter of a line can be painted alone.
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for y, line in ((760, "New Arrivals of the Year"), (743, "in the stores of the harbour:")):
        x = LEFT
        for part in (line[:1], line[1:]) if cut else (line,):
            canvas.setFont("Times-Italic", 14)
            canvas.drawString(x, y, part)
            x += canvas.stringWidth(part, "Times-Italic", 14)
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(wrap(canvas, WORDS)):
        canvas.drawString(LEFT, 710 - 13.2 * i, line)
    canvas.save()
    *title, text = blocks(tmp_path)
    assert text == WORDS
    assert not any(line.startswith("#") for line in title)


def test_a_tab_before_a_text_does_not_draw_it_into_the_title(tmp_path):
    font = composite(extra=b"/ToUnicode 7 0 R")
    tab = {7: stream(to_unicode(b"1 beginbfchar\n<0041> <0009>\nendbfchar", width=2))}
    text = [
        "The miller sold the wheel of the old house to the smith and",
        "bought a horse for the long way to the town at the harbour,",
        "where the clerk of the council waited with the money of the",
        "county.",
    ]
    shown = (
        b"/Plain 20 Tf (Notes of the) Tj 0 -24 Td (Harbour Mills) Tj 0 -30 Td /Ink 9 Tf <0041> Tj /Plain 9 Tf"
    )
    shown += b"".join(b" (%s) Tj 0 -11 Td" % line.encode() for line in text)
    plain(tmp_path / "a.pdf", font, shown, tab)
    assert blocks(tmp_path) == ["# Notes of the Harbour Mills", " ".join(text)]


def test_a_blank_before_a_title_does_not_tear_it(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for y, parts in ((760, [" ", "NOTES OF THE HARBOUR COUNCIL "]), (745, ["      ", "AND ITS MILLS"])):
        x = LEFT
        for part in parts:
            canvas.setFont("Times-Bold", 12.5)
            canvas.drawString(x, y, part)
            x += canvas.stringWidth(part, "Times-Bold", 12.5)
    canvas.setFont(FONT, SIZE)
    for i, line in enumerate(wrap(canvas, WORDS)):
        canvas.drawString(LEFT, 710 - 13.2 * i, line)
    canvas.save()
    assert blocks(tmp_path) == ["# NOTES OF THE HARBOUR COUNCIL AND ITS MILLS", WORDS]


def test_a_title_below_a_larger_one_stands_by_itself(tmp_path):
    lines = ["6 The Council of the", "Harbour", "Boats"]
    found = titled(tmp_path, lines, size=[26, 26, 19])
    assert all(title.startswith("#") for title in found)
    assert [title.lstrip("# ") for title in found] == ["6 The Council of the Harbour", "Boats"]


def test_a_word_cut_at_the_end_of_a_short_line_goes_on(tmp_path):
    first, *rest = wrap(Canvas(str(tmp_path / "b.pdf")), WORDS)
    lines = [first, "and the lower part of the ware-", "house. " + rest[1].capitalize(), *rest[2:]]
    text = " ".join(lines).replace("ware- house", "warehouse")
    assert typed(tmp_path, lines) == [text]


def test_one_tag_around_the_page_does_not_join_its_entries(tmp_path):
    entries = [
        [
            "2029 The hall gets cells for the sun on its southern roof",
            "and the first two cars run on their current by June (99)",
        ],
        [
            "2034 The last of the old boilers in the upper hall comes",
            "down and the smith gets the iron of its doors for free",
        ],
    ]
    data, top = b"/P <</MCID 0>> BDC ", 80
    for lines in entries:
        for line in lines:
            data += t(45, top, line, 10)
            top += 12
        top += 12
    text = doctwill.load(tagged_page(tmp_path / "a.pdf", data + b"EMC", [0])).content
    assert text.strip().split("\n\n") == [" ".join(lines) for lines in entries]


def signs(path, lines, step=27, inset=0):
    """Lines in a script without blanks and small letters, whose letters are all 14 wide. The ones
    below the first can be set in."""
    used = "".join(sorted(set("".join(lines))))
    moves = [inset, *[0] * len(lines)]
    shown = b" ".join(
        b"%s Tj %g %g Td" % (codes(x, used, width=2), move, -step) for x, move in zip(lines, moves)
    )
    letters = stream(to_unicode(array(b" ", signs=used, width=2), width=2))
    font = composite(extra=b"/ToUnicode 7 0 R").replace(b"/DW 600", b"/DW 1000")
    plain(path / "a.pdf", font, shown, {7: letters})
    return blocks(path)


def test_wide_lines_without_small_letters_are_one_paragraph(tmp_path):
    lines = [
        "川のそばの水車は九つの村の麦をひいて",
        "いたがその年の春の大水が車輪と一階の",
        "半分を持っていった。粉屋は夜のうちに",
        "氷の割れる音を聞いていたのでけが人は",
        "いなかった。",
    ]
    assert [text.replace(" ", "") for text in signs(tmp_path, lines)] == ["".join(lines)]


def test_a_list_of_names_without_small_letters_is_no_text(tmp_path):
    names = [
        "春野工務店",
        "株式会社東町不動産",
        "北川住宅",
        "みどり台ハウジング",
        "南町土地建物株式会社",
        "大橋家具製作所",
        "石井建設",
        "西原不動産販売株式会社",
        "森の家",
        "白浜住宅流通センター",
    ]
    assert signs(tmp_path, names) == names


def test_short_paragraphs_without_small_letters_under_their_titles(tmp_path):
    lines = [
        "水車の話",
        "その年の春の大水が車輪と一階の半分を",
        "持っていった。",
        "粉屋の話",
        "粉屋は夜のうちに氷の割れる音を聞いて",
        "いた。",
        "二人の弟",
        "二年の後に弟たちは向こう岸に水車小屋",
        "を建てた。",
    ]
    want = [lines[0], lines[1] + lines[2], lines[3], lines[4] + lines[5], lines[6], lines[7] + lines[8]]
    assert [text.replace(" ", "") for text in signs(tmp_path, lines)] == want


def entry(title, number):
    """An entry of a table of contents, whose leaders fill its line."""
    width = Canvas("").stringWidth
    room = RIGHT - LEFT - width(f"{title}  {number}", FONT, SIZE)
    return f"{title} {'.' * int(room / width('.', FONT, SIZE))} {number}"


def brief(line):
    """An entry as it is read, with a tab for its leaders."""
    return re.sub(r" \.{5,} ", "\t", line)


@pytest.mark.parametrize("numbers", [(3, 7, 12, 15), ("iii", "vii", "xii", "xv")])
def test_an_entry_of_a_table_of_contents_ends_with_its_number(tmp_path, numbers):
    titles = ["The mill by the river", "The flood", "The second wheel", "The oven in the cellar"]
    lines = [entry(title, number) for title, number in zip(titles, numbers)]
    assert typed(tmp_path, lines) == [brief(line) for line in lines]


@pytest.mark.parametrize("step", [12.0, 14.0])
def test_a_long_title_in_a_table_of_contents_stays_one(tmp_path, step):
    long = ["The Nine Villages and", "Their Mill by the River", entry("Before the Flood", 15)]
    entries = [[entry("The Second Wheel", 7)], long, [entry("The Oven in the Cellar", 21)]]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    y = 760.0
    for lines in entries:
        for line in lines:
            canvas.drawString(LEFT, y, line)
            y -= step
        y -= 6
    canvas.save()
    assert blocks(tmp_path) == [brief(" ".join(lines)) for lines in entries]


def test_the_last_line_of_an_entry_in_capitals_stays_in_it(tmp_path):
    first, last = "HOW THE BROTHERS PAID FOR THE SHAFT AND THE WHEEL OF", entry("THE MILL", 9)
    lines = [entry("THE FLOOD", 7), first, last, entry("THE OVEN IN THE CELLAR", 21)]
    whole = [lines[0], f"{first} {last}", lines[-1]]
    assert typed(tmp_path, lines) == [brief(line) for line in whole]


def test_a_line_between_two_entries_with_numbers(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    lines = [
        *(entry("FRANK MILLER", "555 0142"), "Box 12, Oldenbruck 10023"),
        *(entry("GEORGE FISHER", "555 0171"), "Mill Street 4, Oldenbruck 10027"),
        entry("BERTHA SMITH", "555 0119"),
    ]
    for i, line in enumerate(lines):
        canvas.drawString(LEFT + 90 * (i % 2), 760 - 14 * i, line)
    canvas.save()
    assert blocks(tmp_path) == lines


def test_an_ellipsis_is_no_row_of_points(tmp_path):
    lines = [
        "The miller sold the wheel to his brothers and went south with the river. ... 1902",
        "Oldenbruck had a new mill, and the wheel turned for forty years without a rest.",
    ]
    assert typed(tmp_path, lines) == [" ".join(lines)]


def test_lines_of_an_item_behind_a_painted_blank(tmp_path):
    items = [
        ["• 4 YEARS OR 40,000 MILES", " FROM DOOR TO DOOR", " WITHOUT THE TYRES"],
        ["• 8 YEARS OR 90,000 MILES", " FOR THE ENGINE AND ALL OF ITS PARTS,", " HELP ON THE ROAD"],
        ["• FIRST VISIT TO THE GARAGE"],
    ]
    text = typed(tmp_path, [line for lines in items for line in lines])
    assert text == ["\n".join("".join(lines).replace("• ", "- ") for lines in items)]


@pytest.mark.parametrize("dot", "・･ㆍ")
def test_a_middle_dot_begins_an_item(tmp_path, dot):
    lines = ["● 水車小屋の新しい部屋", f"{dot}北の川の水車（二階）", f"{dot}南の川の水車（一階）"]
    text = signs(tmp_path, lines, step=20, inset=28)
    assert text == [lines[0].replace("● ", "- "), *lines[1:]]


def test_a_number_in_a_ring_begins_an_item_behind_a_sentence(tmp_path):
    lines = [
        "①水車は三人の兄弟が建てた小屋で、二階",
        "には石が三つ、一階には麦の部屋がある。",
        "②港の人は冬の前に粉を買い、船で運ぶ。",
        "③春の大水は、車輪の半分と一階を、海ま",
        "で持っていった。",
    ]
    text = [block.replace(" ", "") for block in signs(tmp_path, lines)]
    assert text == ["".join(lines[:2]), lines[2], "".join(lines[3:])]


def test_numbered_titles_in_chinese_are_no_text(tmp_path):
    lines = [
        "第一部分水车概况",
        "一、水车的主要部件设置",
        "二、磨坊粮食基本情况",
        "三、河边九个村庄的名单",
        "第二部分磨坊收支表",
        "一、磨坊每年收支总表",
        "十二、磨坊工人工资情况",
    ]
    assert signs(tmp_path, lines) == lines


def test_words_of_korean_stand_apart(tmp_path):
    lines = [
        "그 해 봄의 큰물이 물레방아와 아래층의",
        "절반을 가져갔고 방앗간 주인은 한밤중에",
        "얼음이 깨지는 소리를 들었으므로 아무도",
        "다치지 않았다.",
        "두 해 뒤에 형제들은 건너편 기슭에 큰",
        "것을 지었다.",
    ]
    assert signs(tmp_path, lines) == [" ".join(lines[:4]), " ".join(lines[4:])]


@pytest.mark.parametrize("comma, count", [("،", 1), ("", 6)], ids=["text", "verses"])
def test_only_a_text_that_is_read_from_the_right_goes_on_in_full_lines(tmp_path, comma, count):
    verses = [
        "رود آمد به شهر",
        "آسیا را شکست",
        "کس ندید آب را",
        "مرغ خواند سحر",
        "نان ما ز سنگ بود",
        "باد بر آب گذشت",
    ]
    verses[2] = verses[2].replace("را", "را" + comma)
    # The writer of a poem draws the letters out until all verses are equally wide.
    width = 2 + max(map(len, verses))
    verses = [line[0] + line[1:].replace(" ", "ـ" * (width - len(line)) + " ", 1) for line in verses]
    got = signs(tmp_path, verses)
    assert len(got) == count
    assert " ".join(got).split() == " ".join(verses).split()


def test_an_entry_whose_number_stands_apart(tmp_path):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, SIZE)
    titles = ["The Mill by the River", "The Flood", "The Second Wheel", "The Oven in the Cellar"]
    entries = [f"{title} {'.' * 60} {page}" for title, page in zip(titles, (3, 7, 12, 15))]
    for i, text in enumerate(entries):
        canvas.drawString(LEFT, 760 - 16 * i, str(i + 1))
        canvas.drawString(LEFT + 30, 760 - 16 * i, text)
    canvas.save()
    assert blocks(tmp_path) == [brief(f"{i} {text}") for i, text in enumerate(entries, 1)]


@pytest.mark.parametrize("below", [False, True], ids=["alone", "below a table"])
@pytest.mark.parametrize("font", ["Courier", FONT])
def test_a_typist_sets_two_blanks_behind_a_sentence(tmp_path, font, below):
    """A line can end soon behind such a blank, with the first words of the next sentence."""
    lines = [
        "The ice broke at the upper mill in the night. The miller",
        "went down to the gate with a lamp and found it open. No",
        "one had closed it since the flood of the last spring. He",
        "called his neighbours and asked them for all their ropes",
        "and hooks, which they had kept dry in the old barn. Then",
        "they pulled the largest piece out of the wheel by hand.",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = table(canvas, 740) - 30 if below else 740
    canvas.setFont(font, 10)
    for line in lines:
        x = LEFT
        for word in line.split():
            canvas.drawString(x, y, word)
            x += canvas.stringWidth(word) + (15 if word.endswith(".") else 7.5)
        y -= 13
    canvas.save()
    assert blocks(tmp_path)[-1] == brief(" ".join(lines))


@pytest.mark.parametrize(
    ("numbers", "entries"),
    [((38, 40, 42, 44, 54), True), ((5, 5, 9, 12, 13), True), ((1, 2, 3, 4, 5), False)],
    ids=["pages", "two on a page", "numbers of lines"],
)
def test_the_number_of_a_page_begins_an_entry_of_contents(tmp_path, numbers, entries):
    """The longest line fills its column. The numbers of the lines of a text grow by one each."""
    titles = [
        "The mill",
        "The flood of the last spring and its cost",
        "The wheel and its stones",
        "What the river gives",
        "Names",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 13)
    for i, (number, title) in enumerate(zip(numbers, titles, strict=True)):
        canvas.drawString(72, 700 - 16 * i, str(number))
        canvas.drawString(108, 700 - 16 * i, title)
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content.strip()
    found = [part for part in text.split("\n\n") if part[0].isdigit()]
    assert (len(found) == len(titles)) == entries, text


def test_a_sentence_can_end_with_a_number_in_brackets(tmp_path):
    """The number of another place that a line begins with does not make a list of the two."""
    lines = [
        "The miller wrote down what the wheel needs in a wet year, as we saw in",
        "(2) above. In a dry year it needs less. The brook then turns it with half",
        "of its water, which is why the brothers changed its stones, as shown in",
        "(3).",
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 10)
    for i, line in enumerate(lines):
        canvas.drawString(72, 700 - 12 * i, line)
    canvas.save()
    assert doctwill.load(tmp_path / "a.pdf").content.strip() == " ".join(lines)


@pytest.mark.parametrize(
    "items",
    [
        [
            "(7) broker or dealer in securities",
            "(8) banking or thrift institution",
            "(9) trust company",
            "(10) accountant or accounting firm",
            "(11) lawyer or law firm",
        ],
        ["(1) Less than $5,000", "(2) $5,000 - $10,000", "(3) $11,000 - $20,000", "(4) $21,000"],
    ],
    ids=["words", "amounts"],
)
def test_items_with_their_numbers_in_brackets_are_apart(tmp_path, items):
    """None is the value of the one above it, also if no word stands behind its number."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 10)
    for i, item in enumerate(items):
        canvas.drawString(72, 700 - 12 * i, item)
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content
    assert [line for line in text.split("\n") if line] == items


def test_the_numbers_beside_the_lines_of_a_law_are_no_pages(tmp_path):
    """The scan has lost some of them, so they do not grow by one each."""
    lines = broken(f"{WORDS} {MORE}", 380)
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont(FONT, 10)
    for i, line in enumerate(lines):
        if i not in (2, 4):
            canvas.drawString(72, 700 - 14 * i, str(14 + i))
        canvas.drawString(100, 700 - 14 * i, line)
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content.strip()
    assert "\n\n" not in text, text


@pytest.mark.parametrize("line", ["26 April 2021", "3760 Mill Street, Suite 100", "$750.00"])
def test_a_title_takes_no_line_with_a_number_below_it(tmp_path, line):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    canvas.setFont("Helvetica-Bold", 16)
    canvas.drawString(72, 740, "The mill and its wheels")
    canvas.setFont("Helvetica", 10)
    canvas.drawString(72, 718, line)
    for i, text in enumerate(simpleSplit(WORDS, "Helvetica", 10, 440)):
        canvas.drawString(72, 690 - 12 * i, text)
    canvas.save()
    title, below, words = doctwill.load(tmp_path / "a.pdf").content.strip().split("\n\n")
    assert title.lstrip("# ") == "The mill and its wheels"
    assert (below, words) == (line, WORDS)
