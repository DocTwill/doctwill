"""Raised and lowered runs of a PDF keep their height as `<sup>` and `<sub>`.

"10" with a small 3 above the line is no 103, and 1,234 with the mark of a note
is no 1,2342. A run is marked where the page leaves no doubt: it is smaller than
the word it touches or raised by the file itself (`Ts`, ISO 32000-1, 9.3.7), and
stands off its line. Fractions, ordinals, small capitals, labels and letters
that the page also shows on the line stay as they are.
"""

import doctwill
import pytest
import test_raised_text as common
from test_pdf_characters import scan, to_unicode
from test_pdf_paint import canvas
from test_pdf_scripts import DESCRIPTOR, FONT, stream, w, write

BODY = 12


def paint(run, colour):
    """A run in a colour, and the text after it black."""
    return b"%s\n%s\n0 g" % (colour, run)


def runs(x, y, *parts, size=BODY):
    """One line from left to right. A part is a text, or (text, size, rise), or
    (text, size, rise, gap) with an empty space before it."""
    out = []
    for part in parts:
        text, own, rise, gap = (*part, 0) if len(part) == 3 else part
        x += gap
        out.append(b"BT /F1 %g Tf 1 0 0 1 %.3f %.3f Tm (%s) Tj ET" % (own, x, y + rise, text))
        x += w(text.replace(b"\\", b""), own)
    return b"\n".join(out)


def body(text):
    return (text, BODY, 0)


def up(text, size=7, rise=4, gap=0):
    return (text, size, rise, gap)


def down(text, size=7, rise=-2, gap=0):
    return (text, size, rise, gap)


LINK = b"<</Type/Annot/Subtype/Link/Rect[%g %g %g %g]/Border[0 0 0]/A<</S/URI/URI(%s)>>>>"


def load(tmp_path, *content, links=(), **options):
    """A page with these runs. Each link is (x0, y0, x1, y1, address)."""
    notes = {7 + k: LINK % link for k, link in enumerate(links)}
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R"
        b"/Resources<</Font<</F1 5 0 R>>>>/Annots[%s]>>" % b" ".join(b"%d 0 R" % n for n in notes),
        4: stream(b"\n".join(content)),
        5: FONT,
        6: DESCRIPTOR,
        **notes,
    }
    return doctwill.load(str(write(tmp_path / "raised.pdf", objects)), **options)


def read(tmp_path, *content, **options):
    return " ".join(load(tmp_path, *content, **options).content.split())


@pytest.mark.parametrize(
    ("line", "wanted"),
    [
        ([body(b"about 10"), up(b"3"), body(b" cells")], "about 10<sup>3</sup> cells"),
        ([body(b"a field of 25 m"), up(b"2"), body(b" of sand")], "25 m<sup>2</sup> of sand"),
        (
            [body(b"in many trials."), up(b"6,8-10,12,15,16,18,27,30,31"), body(b" They say")],
            "in many trials.<sup>6,8-10,12,15,16,18,27,30,31</sup> They say",
        ),
        ([body(b"at 1650 cm"), up(b"-1"), body(b" there")], "1650 cm<sup>-1</sup> there"),
        (
            [body(b"with CO"), down(b"2"), body(b" and H"), down(b"2"), body(b"O")],
            "with CO<sub>2</sub> and H<sub>2</sub>O",
        ),
        (
            [body(b"of biomolecules."), up(b"147"), body(b" Their form")],
            "biomolecules.<sup>147</sup> Their form",
        ),
        ([body(b"a sum of 1,234"), up(b"2"), body(b" dollars")], "1,234<sup>2</sup> dollars"),
        (
            [body(b"John Miller"), up(b"1,2,*"), body(b" and Ann Lee"), up(b"1")],
            "John Miller<sup>1,2,*</sup> and Ann Lee<sup>1</sup>",
        ),
        ([up(b"3"), body(b"Department of History, Example")], "<sup>3</sup> Department of History"),
        ([up(b"3"), body(b" Department of History, Example")], "<sup>3</sup> Department of History"),
        ([body(b"the loss V"), down(b"out"), body(b" is")], "the loss V<sub>out</sub> is"),
        (
            [body(b"the tRNA"), up(b"His"), body(b" and Kup"), down(b"DMR_40"), body(b" of")],
            "the tRNA<sup>His</sup> and Kup<sub>DMR_40</sub> of",
        ),
        # a word of its own keeps its blank
        ([body(b"Ann Smith"), up(b"Director", 8, 3), body(b" of")], "Ann Smith <sup>Director</sup> of"),
    ],
    ids=[
        "power",
        "unit",
        "references",
        "negative",
        "formula",
        "note",
        "amount",
        "authors",
        "before",
        "apart",
        "index",
        "words",
        "title",
    ],
)
def test_a_run_off_the_line_is_marked(tmp_path, line, wanted):
    text = read(tmp_path, runs(72, 700, *line))
    assert wanted in text, text


def test_an_index_behind_a_letter_with_an_accent_of_its_own(tmp_path):
    """TeX draws the accent by itself over its letter. The index belongs to the letter, and what follows in the line
    is found again only if none before it is left out."""
    tilde = (b"\x98", BODY, 0, -w(b"z", BODY) + 1)
    rest = (body(b" = z"), down(b"0"), body(b"/w"), down(b"s"))
    text = read(tmp_path, runs(72, 700, body(b"defined as z"), tilde, down(b"0"), *rest))
    assert text.count("<sub>0</sub>") == 2 and text.endswith("= z<sub>0</sub>/w<sub>s</sub>"), text


@pytest.mark.parametrize(
    ("short", "wanted"),
    [
        ((body(b"H"), down(b"2"), body(b"O")), "H<sub>2</sub>O"),
        ((body(b"3"), up(b"1"), body(b"/"), down(b"2", 7, 0)), "3 1/2"),
    ],
    ids=["index", "fraction"],
)
def test_a_short_line_is_marked_alone_and_beside_other_words(tmp_path, short, wanted):
    """It is too short to be told by its letters. One that stands alone was found, and then none was looked for that
    stands beside others: 3 1/2 in one line and 31/2 in the next."""
    alone, beside = runs(72, 700, *short), runs(72, 640, *short)
    text = read(tmp_path, alone, beside, runs(112, 640, body(b"4 and 5 for the longer ones")))
    assert text == f"{wanted} {wanted} 4 and 5 for the longer ones"


def test_a_rise_that_the_file_sets_is_marked_at_any_size(tmp_path):
    for size in (7, 12):
        text = read(
            tmp_path,
            b"BT /F1 12 Tf 72 700 Td (about 10) Tj /F1 %d Tf 4 Ts (3) Tj "
            b"/F1 12 Tf 0 Ts ( cells were seen) Tj ET" % size,
        )
        assert "about 10<sup>3</sup> cells" in text, text


@pytest.mark.parametrize(
    ("line", "wanted"),
    [
        # The blank behind the word, as wide as justified lines have them, lies under the index.
        (
            [body(b"diluted \\(OD  "), down(b"600", gap=-w(b"  ", BODY)), body(b" = 0.01\\) with cells")],
            "diluted (OD<sub>600</sub> = 0.01) with cells",
        ),
        # The index has a little less than half the size of its word.
        (
            [body(b"the BOD"), down(b"5", 5.9), body(b", the COD and the pH")],
            "the BOD<sub>5</sub>, the COD and the pH",
        ),
    ],
)
def test_an_index_stands_at_its_word_and_not_behind_the_line(tmp_path, line, wanted):
    assert read(tmp_path, runs(60, 700, *line)) == wanted


def test_an_index_in_another_black_stands_at_its_letter(tmp_path):
    # Many files set their text in two blacks, 0 and #231F20.
    black = b"0.137 0.122 0.125 rg"
    index = 60 + w(b"with H", BODY)
    line = [
        runs(60, 700, body(b"with H")),
        paint(runs(index, 700, down(b"2", 5.8)), black),
        runs(index + w(b"2", 5.8), 700, body(b"O at last")),
    ]
    assert read(tmp_path, *line) == "with H<sub>2</sub>O at last"


@pytest.mark.parametrize("rise, suffix", [(5, b"u"), (-4, b"lab")])
@pytest.mark.parametrize("across", [False, True])
def test_a_sequence_of_indexed_variables_is_not_a_series_of_titles(tmp_path, rise, suffix, across):
    import re

    body = [
        runs(60, 744 - 13 * i, (b"The diagram gives the variables of the model.", 10, 0)) for i in range(5)
    ]
    labels = []
    for n, letter in enumerate("QZKR"):
        x, y = (60 + n * 112, 560) if across else (60, 590 - n * 42)
        labels.append(runs(x, y, (letter.encode(), 18, 0), (suffix, 12, rise)))
    doc = load(tmp_path, *body, *labels)
    assert sum(b["kind"] == "heading" for b in doc.blocks) <= 1
    plain = re.sub("</?su[bp]>", "", doc.content)
    assert " ".join(letter + suffix.decode() for letter in "QZKR") in " ".join(plain.split())


@pytest.mark.parametrize("lowered", [True, False])
def test_an_abbreviation_among_indexed_symbols(tmp_path, lowered):
    body = [
        runs(60, 744 - 13 * i, (b"The diagram gives the variables of the model.", 10, 0)) for i in range(5)
    ]
    sub = (12, -4) if lowered else (18, 0)
    labels = [
        runs(60, 590, (b"Q", 18, 0), (b"AB", *sub)),
        runs(60, 548, (b"K", 18, 0), (b"Z", *sub)),
        runs(60, 506, (b"RMS", 18, 0)),
    ]
    doc = load(tmp_path, *body, *labels)
    count = sum(b["kind"] == "heading" for b in doc.blocks)
    assert count == (1 if lowered else 3)
    plain = doc.content.replace("<sub>", "").replace("</sub>", "")
    assert "QAB KZ RMS" in " ".join(plain.replace("#", "").split())


def test_two_letter_headings_without_indices_stay_apart(tmp_path):
    body = [
        runs(60, 744 - 13 * i, (b"The diagram gives the variables of the model.", 10, 0)) for i in range(5)
    ]
    titles = [b"Go", b"Up", b"In", b"On"]
    labels = [runs(60, 590 - n * 42, (word, 18, 0)) for n, word in enumerate(titles)]
    doc = load(tmp_path, *body, *labels)
    assert [s.lstrip("# ") for s in doc.content.splitlines() if s.startswith("#")] == [
        s.decode() for s in titles
    ]


def test_a_word_beside_a_large_letter_stays_a_word(tmp_path):
    # Two lines of a heading in smaller capitals begin beside its first letter.
    lines = [
        runs(60, 600, (b"M", 72, 0), (b"ISCELLANEOUS", 50, 11), (b"S", 72, 0)),
        runs(60 + w(b"M", 72), 600, (b"NOTICES/HEARINGS", 36, -30)),
        runs(60, 540, body(b"Notice of abandoned property, received by the State Comptroller")),
    ]
    text = read(tmp_path, *lines)
    assert "NOTICES/HEARINGS" in text and "ISCELLANEOUS" in text, text
    assert "<su" not in text, text


@pytest.mark.parametrize(
    ("rise", "tab"),
    [
        (3.2, 22),  # a tab of two and a half em, as Word sets it
        (3.2, 11),  # the addresses of a paper
        (4.6, 14),  # so high that the number stood in a paragraph of its own
    ],
)
def test_the_number_of_a_note_stands_a_tab_before_it(tmp_path, rise, tab):
    notes = [
        (b"28", b"17 CFR 240.17Ad-22\\(e\\)\\(2\\)."),
        (b"29", b"See Notice of Filing, 86 Fed. Reg. at 12058-59."),
    ]
    lines = [
        runs(60, 120 - 14 * at, (number, 6, rise), (text, 9, 0, tab))
        for at, (number, text) in enumerate(notes)
    ]
    page = runs(60, 700, body(b"The rule says so and the notes below give the source."))
    text = read(tmp_path, page, *lines)
    assert "<sup>28</sup> 17 CFR 240.17Ad-22(e)(2)." in text, text
    assert "<sup>29</sup> See Notice of Filing, 86 Fed. Reg." in text, text


def test_a_raised_number_sign_begins_a_note(tmp_path):
    # At the start of a line it would begin a heading, so it stood behind a backslash, or was gone.
    page = runs(60, 700, body(b"The rule says so and the notes below give the source."))
    note = runs(60, 120, (b"#", 6, 3.2), (b"Compared to the untreated group.", 9, 0, 11))
    text = read(tmp_path, page, note)
    assert "the source. <sup>#</sup> Compared to the untreated group." in text, text


@pytest.mark.parametrize("tab", [0, 14])
def test_a_note_is_no_part_of_the_text_above_it(tmp_path, tab):
    # The page ends inside a sentence. A short note looked like the value of a label.
    words = [
        b"The council sat until the evening and heard the miller, who had written",
        b"to the keeper of the bridge twice, and once more in the winter, when",
    ]
    notes = [
        (b"49", b" Ibid, p. 155, note 6."),
        (b"50", b" Cf. Ibid, pp. 159-160 and 164, and the letters of the keeper."),
        (b"51", b" Ibid, p. 167."),
    ]
    lines = [runs(60, 240 - 14 * at, body(line)) for at, line in enumerate(words)]
    lines += [
        runs(60, 180 - 12 * at, (number, 6, 3.4), (note, 9, 0, tab))
        for at, (number, note) in enumerate(notes)
    ]
    found = [" ".join(part.split()) for part in load(tmp_path, *lines).content.split("\n\n")]
    assert found[0].endswith("in the winter, when"), found
    begins = [part.split()[0] for part in found[1:]]
    assert begins == [f"<sup>{at}</sup>" for at in (49, 50, 51)], found


@pytest.mark.parametrize("gap", [1.5, 5, 14])
def test_a_short_note_alone_begins_a_paragraph(tmp_path, gap):
    """Behind a wide space its number goes to the line of the text, but the rise still tells what it is."""
    lines = [
        (700, b"the council heard the miller in the winter"),
        (688, b"and once more the keeper of the bridge"),
        (500, b"This is another text that stands far below and has two lines"),
        (488, b"in the letters of all others and it ends here."),
    ]
    page = [runs(60, y, (line, 9, 0)) for y, line in lines]
    text = load(tmp_path, *page, runs(60, 664, (b"12", 6, 3.1), (b"Ibid p. 155", 9, 0, gap))).content
    assert "of the bridge\n\n<sup>12</sup> Ibid p. 155\n" in text, text


@pytest.mark.parametrize("size", [9, 11, 12])
@pytest.mark.parametrize("gap", [1.5, 14])
def test_one_short_note_at_the_normal_line_spacing(tmp_path, size, gap):
    lines = [
        (232, b"The committee first heard the case in spring"),
        (218, b"and reconsidered the repairs in the winter"),
        (96, b"A different section of the page begins here."),
        (82, b"The committee will reconvene in the spring."),
    ]
    page = [runs(60, y, (line, size, 0)) for y, line in lines]
    note = runs(60, 204, (b"12", 6, 3.1), (b"Ibid, p. 155.", 9, 0, gap))
    text = load(tmp_path, *page, note).content
    assert "in the winter\n\n<sup>12</sup> Ibid, p. 155.\n\nA different section" in text


def test_the_star_of_a_note_is_no_sign_of_an_item(tmp_path):
    page = runs(60, 700, body(b"The rule says so and the notes below give the source."))
    notes = [b"\\(Miller, Ann. The river.\\)", b"\\(Keeper, Paul. The bridge.\\)"]
    lines = [runs(60, 160 - 14 * at, (b"*", 6, 3.2), (note, 9, 0, 4.5)) for at, note in enumerate(notes)]
    text = read(tmp_path, page, *lines).replace("\\*", "*")
    assert "<sup>*</sup> (Miller, Ann." in text and "<sup>*</sup> (Keeper, Paul." in text, text


@pytest.mark.parametrize("numbers", [[7, 8, 9, 10], [7, 31, 2, 64]])
def test_the_notes_of_a_scan_count_up(tmp_path, numbers):
    """The text layer over its picture has small numbers behind the words. Those of notes count up."""
    text = [
        b"The harbour was closed",
        b"The boats lay at the quay",
        b"The town had no bread",
        b"The captains met again",
    ]
    lines = [
        runs(72, 700 - 30 * n, body(words + b"."), up(b"%d" % number), body(b" So they say in the town."))
        for n, (words, number) in enumerate(zip(text, numbers))
    ]
    page = scan(612, 792) + b"q 3 Tr\n" + b"\n".join(lines) + b"\nQ"
    shown = read(tmp_path, page)
    marks = [f"<sup>{number}</sup> So they" in shown for number in numbers]
    assert marks == [numbers[0] + 1 == numbers[1]] * 4, shown


@pytest.mark.parametrize("mark", [4, 15])
@pytest.mark.parametrize("matching", [True, False])
def test_one_raised_number_in_a_scan_can_have_a_matching_note(tmp_path, mark, matching):
    lines = [
        runs(72, 700, body(b"As the previous measurements have shown"), up(str(mark).encode())),
        runs(72, 682, body(b"the new seal was stronger and more reliable.")),
        runs(72, 80, (b"%d Observations of the trial." % (mark if matching else 9), 9, 0)),
    ]
    layer = scan(612, 792) + b"q 3 Tr\n" + b"\n".join(lines) + b"\nQ"
    text = read(tmp_path, layer)
    assert (f"shown<sup>{mark}</sup>" in text) == matching
    assert text.count("Observations of the trial.") == 1


@pytest.mark.parametrize("ticks", [[], [40, 30, 20, 10], [40, 30, 10, 20]])
def test_a_scale_number_next_to_an_axis_is_not_a_footnote(tmp_path, ticks):
    page = [runs(72, 720, body(b"Sample distribution and mean estimates."))]
    if ticks:
        page.append(b"132 580 m 132 700 l S")
        for i, value in enumerate(ticks):
            page.append(runs(112, 663 - 24 * i, (b"%d" % value, 7, 0)))
    else:
        page.append(runs(112, 663, (b"40", 7, 0)))
    page.append(runs(132, 660, body(b"Spring samples")))
    text = read(tmp_path, *page)
    assert ("<sup>40</sup>" in text) != (ticks == [40, 30, 20, 10])
    assert text.count("40") == text.count("Spring samples") == 1


def ring(x, y, r):
    """A circle of four curves."""
    k = 0.5523 * r
    curves = [(x + r, y + k, x + k, y + r, x, y + r), (x - k, y + r, x - r, y + k, x - r, y)]
    curves += [(x - r, y - k, x - k, y - r, x, y - r), (x + k, y - r, x + r, y - k, x + r, y)]
    return b"0.5 w %g %g m %s s" % (x + r, y, b" ".join(b"%g %g %g %g %g %g c" % c for c in curves))


@pytest.mark.parametrize("drawn", [True, False])
def test_the_number_of_a_step_in_a_circle_is_no_note(tmp_path, drawn):
    step = runs(90, 650, up(b"3"), (b"Fill the bottle with warm water.", BODY, 0, 12))
    text = read(
        tmp_path,
        runs(72, 700, body(b"Take the bottle out of its box and open it.")),
        *([ring(92, 656.5, 7)] if drawn else []),
        step,
    )
    assert ("3 Fill the" if drawn else "<sup>3</sup> Fill the") in text, text


def test_the_number_of_an_author_behind_an_icon_stays_at_the_name(tmp_path):
    """Journals draw the icon of a register between a name and the number of its address."""
    names = [body(b"Ann Lee"), up(b"1"), body(b", Tom Roe"), up(b"2", gap=12), body(b", Eva May")]
    abstract = body(b"The boats of the town lie in the harbour all winter, and all of them are old.")
    text = read(
        tmp_path,
        runs(72, 700, *names, up(b"1,3", gap=12), body(b" and John Poe"), up(b"3", gap=12)),
        runs(72, 660, up(b"1"), (b"Harbour Hospital, Leeds, UK", BODY, 0)),
        runs(72, 646, up(b"2"), (b"School of Boats, Hull, UK", BODY, 0)),
        runs(72, 632, up(b"3"), (b"Pilots of the Town, Hull, UK", BODY, 0)),
        *(runs(72, 600 - 14 * n, abstract) for n in range(4)),
    )
    names = "Ann Lee<sup>1</sup>, Tom Roe<sup>2</sup>, Eva May<sup>1,3</sup> and John Poe<sup>3</sup>"
    assert names in text, text


def test_the_address_behind_an_icon_goes_to_no_other_author(tmp_path):
    """The area of the link covers the icon and the number."""
    names = [body(b"Ann Lee"), up(b"1"), body(b", Tom Roe"), up(b"2"), body(b", Eva May")]
    right = 72 + sum(w(part[0], part[1]) for part in names)
    text = read(
        tmp_path,
        runs(72, 700, *names, up(b"2", gap=12), body(b" and John Poe"), up(b"2")),
        links=[(right + 1, 698, right + 16, 712, b"https://example.org/eva")],
    )
    wanted = "Eva May[<sup>2</sup>](https://example.org/eva) and John Poe<sup>2</sup>"
    assert "Tom Roe<sup>2</sup>, " + wanted in text, text


def test_the_number_of_a_note_can_stand_as_high_as_its_word(tmp_path):
    """Word processors raise it by six points or by a third of a line: "1970" with note 1 is no year 19701."""
    lines = [
        [body(b"Recommande que le Groupe d'experts continue de remplir")],
        [body(b"son mandat selon les fonctions de mars 1970"), up(b"1", 7.6, 7.6), body(b"; le")],
        [body(b"cours a eu lieu en juin 1982"), up(b"10", 7.6, 7.6), body(b", et le Groupe en prend note")],
    ]
    text = read(tmp_path, *(runs(72, 700 - 13.8 * n, *line) for n, line in enumerate(lines)))
    assert "de mars 1970<sup>1</sup>; le cours" in text, text
    assert "en juin 1982<sup>10</sup>, et le Groupe" in text, text


@pytest.mark.parametrize(
    ("words", "mark", "behind", "wanted"),
    [
        (
            "提取挥发性物质的方法有顶空法）",
            ["［11］"],
            "、顶空固相微萃取法和蒸馏萃取法。",
            "顶空法）<sup>［11］</sup>、顶空",
        ),
        # The number and the bracket behind it are two runs.
        ("〈生物学的同等性試験〉", ["1", "）"], "", "試験〉<sup>1）</sup>"),
    ],
    ids=["one run", "two runs"],
)
def test_the_number_of_a_note_stands_in_the_empty_half_of_a_bracket(tmp_path, words, mark, behind, wanted):
    """A bracket fills the left half of its square, and what follows it begins in the other half."""
    pdfmetrics = pytest.importorskip("reportlab.pdfbase.pdfmetrics")
    from reportlab.pdfbase.cidfonts import UnicodeCIDFont
    from reportlab.pdfgen import canvas as drawing

    font = "STSong-Light"
    pdfmetrics.registerFont(UnicodeCIDFont(font))
    page = drawing.Canvas(str(tmp_path / "half.pdf"))
    x = 72
    for text, size, rise, back in [
        (words, 10, 0, 0),
        *((part, 5, 5, 0 if at else 5) for at, part in enumerate(mark)),
        (behind, 10, 0, 2.5),
    ]:
        x -= back
        page.setFont(font, size)
        page.drawString(x, 700 + rise, text)
        x += pdfmetrics.stringWidth(text, font, size)
    page.setFont(font, 10)
    page.drawString(72, 684, "健康成人男子に絶食単回経口投与して血漿中の濃度を測定した。")
    page.save()
    text = doctwill.load(tmp_path / "half.pdf").content
    assert wanted in text, text


def test_a_small_number_beside_the_middle_of_its_line_is_no_note(tmp_path):
    # A list or the legend of a map, whose numbers stand in boxes.
    names = [b"Hawke Bay Today", b"Baker Tilly Staples Rodway", b"Bramwell Bate Lawyers"]
    lines = [
        runs(60, 700 - 20 * at, (b"%d" % (at + 5), 7, 1.4), (name, 11, 0, 24))
        for at, name in enumerate(names)
    ]
    text = read(tmp_path, *lines)
    assert "Baker Tilly Staples Rodway" in text and "<su" not in text, text


def test_an_index_and_the_exponent_behind_it_are_two_runs(tmp_path):
    # ReportLab changes only the rise between them.
    text = read(
        tmp_path,
        b"BT /F1 12 Tf 72 700 Td (the ion SO) Tj -2 Ts /F1 8 Tf (4) Tj 4 Ts (2-) Tj "
        b"0 Ts /F1 12 Tf ( was found) Tj ET",
    )
    assert "SO<sub>4</sub><sup>2-</sup> was" in text, text


@pytest.mark.parametrize(
    "part, wanted",
    [
        (0, "[Anna One](https://example.org/a)<sup>1</sup>, Berta Two<sup>2</sup> and more"),
        (1, "Anna One[<sup>1</sup>](https://example.org/a), Berta Two<sup>2</sup> and more"),
        (2, "Anna One<sup>1</sup>[, Berta Two](https://example.org/a)<sup>2</sup> and more"),
    ],
)
def test_a_run_beside_or_in_a_link(tmp_path, part, wanted):
    """The address of a link stands between a name and its number in the text, and not
    on the page."""
    line = [body(b"Anna One"), up(b"1"), body(b", Berta Two"), up(b"2"), body(b" and more")]
    start = [72 + sum(w(text, size) for text, size, *_ in line[:n]) for n in (part, part + 1)]
    link = (start[0] + 0.5, 717, start[1] - 0.5, 731, b"https://example.org/a")
    text = read(tmp_path, runs(72, 720, *line), links=[link])
    assert wanted in text, text


def test_a_mark_in_a_cell(tmp_path):
    rules = b"".join(
        b"%d %d m %d %d l S\n" % at
        for at in [(72, y, 372, y) for y in (600, 630, 660, 690)] + [(x, 600, x, 690) for x in (72, 222, 372)]
    )
    doc = load(
        tmp_path,
        rules,
        runs(80, 670, body(b"Area")),
        runs(230, 670, body(b"Size in m"), up(b"2")),
        runs(80, 640, body(b"North")),
        runs(230, 640, body(b"12.3"), up(b"a")),
        runs(80, 610, body(b"South")),
        runs(230, 610, body(b"45.6")),
    )
    text = doc.content
    assert "Size in m<sup>2</sup>" in text and "12.3<sup>a</sup>" in text, text
    for block in doc.blocks:
        own = text.encode()[block["start"] : block["end"]].decode()
        assert own.count("<su") == own.count("</su") and own == own.strip(), text


def ruled(tmp_path, rows, edges=(72, 262, 432), **options):
    """A table with lines around its cells: `^3^` stands raised and `~2~` lowered. A text that is
    alone in its row has all columns."""
    top, height = 700, 24
    ys = [top - height * n for n in range(len(rows) + 1)]
    lines = [(edges[0], y, edges[-1], y) for y in ys]
    for y, row in zip(ys, rows, strict=False):
        inner = edges if len(row) > 1 else (edges[0], edges[-1])
        lines += [(x, y - height, x, y) for x in inner]
    rules = b"".join(b"%d %d m %d %d l S\n" % line for line in lines)
    kinds = {"sup": up, "sub": down, None: body}
    cells = [
        runs(x + 6, y - 16, *(kinds[kind](part.encode()) for part, kind in common.pieces(text)))
        for y, row in zip(ys, rows, strict=False)
        for x, text in zip(edges, row, strict=False)
    ]
    return load(tmp_path, rules, *cells, **options)


def test_a_table_gives_what_it_gives_in_every_other_format(tmp_path):
    doc = ruled(tmp_path, common.ROWS, include_table_cells=True)
    assert common.MARKDOWN in doc.content, doc.content
    [table] = doc.tables
    assert table["headers"] == common.VALUES[0]
    assert [cell["text"] for cell in table["cells"]] == [text for row in common.VALUES for text in row]


def test_the_stars_of_two_cells_are_no_emphasis(tmp_path):
    rows = [
        ["Factors of the model"],
        ["Age", "1.04 [1.02-1.06]^*^", "-0.32^**^", "0.51^**^"],
        ["Height", "2.68 [1.41-5.09]^*^", "-0.17^**^", "0.48"],
        ["Mass", "1.75 [1.01-3.04]", "0.21", "0.06"],
    ]
    content = ruled(tmp_path, rows, (72, 162, 292, 362, 432)).content
    assert (
        "<td>1.04 [1.02-1.06]<sup>*</sup></td><td>-0.32<sup>**</sup></td><td>0.51<sup>**</sup></td>"
        in content
    ), content
    assert "<td>-0.17<sup>**</sup></td><td>0.48</td>" in content, content


def test_passages_and_search_text_of_a_table(tmp_path):
    ruled(tmp_path, common.ROWS)
    [result] = doctwill.ingest(str(tmp_path / "raised.pdf"))
    text = "\n".join(packet["text"] for packet in result.chunks)
    assert common.MARKDOWN in text, text
    search = "\n".join(unit["text"] for packet in result.chunks for unit in packet.units)
    assert "<" not in search and "Area, m2" in search and "CO2 in air  10^3" in search, search


@pytest.mark.parametrize(
    "line",
    [
        # an ordinal
        [body(b"on the 7"), up(b"th"), body(b" of May in 1")],
        # fractions, with a slash and without
        [body(b"add 2 "), up(b"1"), body(b"/"), down(b"2", rise=-1), body(b" cups of milk")],
        [
            body(b"add 2"),
            up(b"1", rise=4, gap=1.5),
            down(b"2", rise=-4, gap=-w(b"1", 7)),
            body(b" cups of milk"),
        ],
        # small capitals stand on the line
        [body(b"by J"), up(b"OHN", 9, 0), body(b" and S"), up(b"MITH", 9, 0)],
        # a label beside a word, not at it
        [body(b"Total sum"), up(b"net", 7, 4, 6), body(b" of the year")],
        # a line of small print behind a large word
        [body(b"Total"), up(b"all sums in thousands of dollars", 7, 4)],
    ],
    ids=["ordinal", "fraction", "stacked", "capitals", "label", "line"],
)
def test_other_small_runs_stay_plain(tmp_path, line):
    text = read(tmp_path, runs(72, 700, *line))
    assert "<su" not in text, text


@pytest.mark.parametrize("size", [BODY, 7])
def test_a_fraction_is_parted_from_the_whole_number_before_it(tmp_path, size):
    """33⅓ % is no 331/3 %."""

    def number(whole, high, low):
        return [body(whole), up(high), (b"/", size, 0), (low, 7, 0)]

    text = read(
        tmp_path,
        runs(72, 700, *number(b"It may not exceed 33", b"1", b"3"), body(b"% of the sum")),
        runs(72, 660, *number(b"A pipe of 2", b"7", b"16"), body(b" inches, or 7/16 of them")),
    )
    assert "exceed 33 1/3% of the sum" in text and "of 2 7/16 inches, or 7/16 of" in text, text


@pytest.mark.parametrize(
    "line",
    [
        # The lower number and the text behind it are one run in height and size.
        [body(b"Posters of 19"), up(b"1/"), (b"2", 10, 0), body(b"x39 inches")],
        [body(b"Posters of 19"), up(b"1"), body(b"/"), (b"2", 10, 0), body(b"x39 inches")],
        # The slash stands between the heights of its numbers.
        [body(b"Posters of 19"), up(b"1", rise=5), (b"/", 11, 2), down(b"2", rise=0), body(b"x39 inches")],
    ],
    ids=["one run", "two runs", "slash"],
)
def test_a_fraction_before_other_text_and_around_a_raised_slash(tmp_path, line):
    text = read(tmp_path, runs(72, 700, *line))
    assert text == "Posters of 19 1/2x39 inches"


def test_a_font_can_have_digits_of_its_own_for_fractions(tmp_path):
    """They stand on the line in the size of the text, and only their width tells 1 7/8 from 17/8. Or one glyph is
    all of the fraction."""
    own = {97 + i: (sign, 340) for i, sign in enumerate("0123456789")}
    own |= {107: ("/", 160), 108: ("1/8", 760)}
    signs = {code: (chr(code), 500) for code in range(32, 91)} | own
    letters = [(code, sign.encode("utf-16-be").hex().encode()) for code, (sign, _) in signs.items()]
    rows = b"".join(b"<%02X><%s>" % letter for letter in letters)
    widths = b" ".join(b"%d" % signs.get(code, ("", 0))[1] for code in range(32, 109))
    small = bytes.maketrans(b"0123456789/", b"abcdefghijk")
    line = b"BALLS OF 1" + b"7/8".translate(small) + b" AND 12" + b"15/16".translate(small)
    line += b" INCHES, 8l LONG, l THICK, 17/8 OF 60"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        4: stream(b"BT /F1 10 Tf 72 700 Td (" + line + b") Tj ET"),
        5: b"<</Type/Font/Subtype/TrueType/BaseFont/Olive/FirstChar 32/LastChar 108/Widths[" + widths + b"]"
        b"/Encoding<</Differences[108/oneeighth]>>/FontDescriptor 6 0 R/ToUnicode 7 0 R>>",
        6: DESCRIPTOR,
        7: stream(to_unicode(b"%d beginbfchar" % len(signs) + rows + b"endbfchar")),
    }
    text = doctwill.load(str(write(tmp_path / "own.pdf", objects))).content.strip()
    assert text == "BALLS OF 1 7/8 AND 12 15/16 INCHES, 8 1/8 LONG, 1/8 THICK, 17/8 OF 60"


def test_a_fraction_behind_a_whole_number_in_a_cell(tmp_path):
    rows = [["Size", "Name"], ["19^1^/~2~", "small"], ["23", "large"]]
    doc = ruled(tmp_path, rows, include_table_cells=True)
    assert "| 19 1/2 | small |" in doc.content, doc.content
    assert "19 1/2" in [cell["text"] for cell in doc.tables[0]["cells"]]


def test_a_raised_sign_is_no_ornament(tmp_path):
    """The mark of a note at the end of its line, before its note, and behind a number that bears it."""
    text = read(
        tmp_path,
        runs(72, 700, body(b"Open from 8 to 19"), up(b"*")),
        runs(72, 640, body(b"John Miller"), up(b"1"), up(b","), up(b"*")),
        runs(72, 580, body(b"The members of the board, all of them")),
        runs(72, 520, body(b"The table is made of Corian"), up(b"\xae")),
        runs(72, 120, up(b"*", 6, 3), (b"Corresponding author. Tel.: 251", 9, 0, 3)),
        runs(72, 100, up(b"#", 6, 3), (b"Both of them did the same work", 9, 0, 0)),
    )
    assert "8 to 19<sup>*</sup>" in text and "John Miller<sup>1,*</sup>" in text, text
    assert "<sup>*</sup> Corresponding author" in text and "<sup>#</sup>Both of them" in text, text
    # The sign of a trade mark is raised by custom.
    assert "made of Corian\xae" in text, text


@pytest.mark.parametrize("size, rise, star", [(11, 8, "<sup>*</sup>"), (20, 0, "*")])
def test_a_heading_keeps_the_star_of_its_note_and_no_other(tmp_path, size, rise, star):
    path = tmp_path / "heading.pdf"
    page = canvas(path)
    text = page.beginText(72, 700)
    # Two looks in one line: the second run begins with a blank.
    for font, points, off, part in [
        ("Helvetica-BoldOblique", 20, 0, "The Summer Book"),
        ("Helvetica-Bold", 20, 0, " by Ann Lee"),
        ("Helvetica-Bold", size, rise, "*"),
    ]:
        text.setFont(font, points)
        text.setRise(off)
        text.textOut(part)
    text.setRise(0)
    page.drawText(text)
    page.setFont("Helvetica", 11)
    for n in range(6):
        page.drawString(
            72, 660 - 14 * n, f"The members of the board, all {n + 7} of them, met in the harbour."
        )
    page.save()
    content = doctwill.load(path).content
    assert content.startswith(f"# The Summer Book by Ann Lee{star}\n"), content


@pytest.mark.parametrize("mark", ["", "*", "\u2020"])
def test_the_end_of_a_sentence_in_large_type_is_no_heading(tmp_path, mark):
    """The mark of a note can stand behind its full stop."""
    path = tmp_path / "piece.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 20)
    page.drawString(72, 700, f"members of the community.{mark}")
    page.setFont("Helvetica", 11)
    for n in range(6):
        page.drawString(
            72, 640 - 14 * n, f"The members of the board, all {n + 7} of them, met in the harbour."
        )
    page.save()
    content = doctwill.load(path).content
    assert content.startswith(f"members of the community.{mark}\n"), content


@pytest.mark.parametrize(
    ("price", "words"),
    [
        ([(b"$", 16, 9), (b"49", 27, 0), (b".99", 16, 9)], "$49"),
        ([(b"94,-", 30, 0), (b" $", 12, 0)], "94,- $"),
    ],
)
def test_a_price_keeps_its_small_sign_of_money(tmp_path, price, words):
    """On a poster the sign is much smaller than the number, and no word stands beside them."""
    text = read(
        tmp_path,
        runs(72, 700, body(b"Brushes for the carpet")),
        runs(72, 660, *price),
        runs(72, 620, body(b"In stores of the town from the first of May")),
    )
    assert words in text.replace("*", ""), text


@pytest.mark.parametrize("whole", [b"43.", b"27,", b"110."])
@pytest.mark.parametrize("point", [False, True], ids=["point-on-line", "raised-point"])
def test_two_raised_digits_in_an_isolated_decimal_amount(tmp_path, whole, point):
    digits = whole[-1:] + b"95" if point else b"95"
    text = read(
        tmp_path,
        runs(72, 700, body(b"Replacement pads")),
        runs(72, 660, (whole[:-1] if point else whole, 24, 0), (digits, 16, 8)),
        runs(72, 620, body(b"Sold in sets of four.")),
    )
    assert whole.decode() + "95" in text


def test_two_raised_digits_after_a_number_in_a_sentence_still_mark_a_note(tmp_path):
    text = read(tmp_path, runs(72, 660, body(b"The observed count was 43."), up(b"95")))
    assert "43.<sup>95</sup>" in text


def test_letters_that_the_page_also_shows_on_the_line_stay_plain(tmp_path):
    raised = [body(b"we saw 10"), up(b"3"), body(b" cells")]
    text = read(tmp_path, runs(72, 700, *raised), runs(72, 660, body(b"we saw 103 cells")))
    assert "<su" not in text, text
    # What stands beside them tells them apart.
    text = read(tmp_path, runs(72, 700, *raised), runs(72, 660, body(b"they took 103 mice")))
    assert "we saw 10<sup>3</sup> cells" in text and "took 103 mice" in text, text


def test_stars_of_emphasis_are_no_marks(tmp_path):
    text = read(tmp_path, runs(72, 700, body(b"a value of 0.45"), up(b"***"), body(b" here")))
    assert "0.45<sup>***</sup> here" in text, text
