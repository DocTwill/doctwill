"""The clauses of a contract in a PDF file: each of them is a paragraph that begins with its number as it is
printed, whether the number stands in a column of its own or on the line of the text, and also where the clause
above it fills its last line. The number that a sentence names begins none."""

import re
from pathlib import Path

import doctwill
import pytest
from reportlab.pdfbase.pdfmetrics import stringWidth
from reportlab.pdfgen.canvas import Canvas

FONT, SIZE, STEP = "Helvetica", 10, 12
CLAUSES = [
    (
        "3.5",
        (
            "The tenant pays the rent in advance on the first working day of each month to the account that"
            " the landlord names in writing."
        ),
    ),
    ("3.6", "Rent that is paid late bears interest at four per cent above the base rate."),
    ("4", "Repairs"),
    (
        "4.1",
        (
            "The tenant keeps the inside of the house in good order and tells the landlord at once of any"
            " damage to the roof, the walls or the pipes."
        ),
    ),
    ("4.2", "The landlord repairs what the tenant has not damaged."),
    ("4.2.1", "Work that cannot wait is done within two days."),
    ("4.2.2", "All other work is done within one month of the letter in which the tenant asks for it."),
    (
        "4.3",
        (
            "Neither side may change the doors, the windows or the colour of the house without the consent"
            " of the other one."
        ),
    ),
]


def wrapped(words, room):
    lines = [""]
    for word in words.split():
        line = f"{lines[-1]} {word}".strip()
        if stringWidth(line, FONT, SIZE) > room:
            lines.append(word)
        else:
            lines[-1] = line
    return lines


def text(path: Path, lines):
    """The Markdown of a page with some lines, each of them words at places from the left."""
    canvas = Canvas(str(path / "a.pdf"), pagesize=(612, 792), invariant=1)
    canvas.setFont(FONT, SIZE)
    for n, line in enumerate(lines):
        for x, words in line:
            canvas.drawString(x, 720 - STEP * n, words)
    canvas.save()
    return doctwill.load(path / "a.pdf").content


def blocks(markdown):
    return [" ".join(block.split()) for block in markdown.split("\n\n")]


@pytest.mark.parametrize("stop, tab", [("", 30), (".", 30), ("", 54), ("", 72)])
@pytest.mark.parametrize("room", [200, 260, 420])
def test_the_numbers_of_clauses_are_no_column_of_a_table(tmp_path: Path, stop, tab, room):
    """Also where the numbers stand so far apart from the texts that the first view gives each a line."""
    lines = []
    for number, words in CLAUSES:
        first, *rest = wrapped(words, room)
        lines += [[(72, number + stop), (72 + tab, first)], *([(72 + tab, line)] for line in rest)]
    assert blocks(text(tmp_path, lines)) == [f"{number}{stop} {words}" for number, words in CLAUSES]


@pytest.mark.parametrize(
    "words, end", [("the seller", "."), ("the seller", ";"), ("The seller", "; and"), ("The seller", "")]
)
def test_a_clause_below_a_full_line_is_a_paragraph_of_its_own(tmp_path: Path, words, end):
    clauses = [
        f"7.{n} {words} hands over the keys, the papers of the house and its book{end}" for n in range(1, 6)
    ]
    assert blocks(text(tmp_path, [[(72, clause)] for clause in clauses])) == clauses


@pytest.mark.parametrize("named", ["7.2 and with the law of the land.", "8. The mayor is told of it."])
def test_the_number_of_a_clause_that_a_sentence_names_begins_none(tmp_path: Path, named):
    lines = [
        "7.1 The seller hands over the keys, the papers of the house and the book in",
        "the way that both sides have agreed on in the letter of this year and in clause",
        named,
    ]
    assert blocks(text(tmp_path, [[(72, line)] for line in lines])) == [" ".join(lines)]


def test_the_initials_of_names_are_no_clauses(tmp_path: Path):
    lines = [
        "J.L. Donovan, F.C. Hamdy, J.A. Lane, M. Mason, C. Metcalfe and E. Walsh,",
        "J.M. Blazeby, T.J. Peters and P. Holding",
    ]
    assert blocks(text(tmp_path, [[(72, line)] for line in lines])) == [" ".join(lines)]


def test_a_list_of_papers_with_numbers_of_two_parts_stays_a_table(tmp_path: Path):
    """No sentence stands behind its numbers, only names. A contract says something."""
    papers = [
        ("3.1", "Certificate of the company"),
        ("3.2", "Change of the certificate"),
        ("3.3", "Rules of the company"),
        ("4.1", "Plan for the shares"),
        ("4.2", "Form of the letter"),
    ]
    found = text(tmp_path, [[(72, number), (144, name)] for number, name in papers])
    assert [line for line in found.splitlines() if line.startswith(("| 3", "| 4"))] == [
        f"| {number} | {name} |" for number, name in papers
    ]


# The blocks of a page with three columns in the order of the paint: the left edge, the title with its base line, and
# the clauses with theirs. Some have a second line.
BLOCKS = {
    3: (
        42,
        397.5,
        "understanding",
        {
            420: "Wake or give what has to be known before",
            438: "Point out what matters most and what belongs together",
            450: "relationships",
            468: "Guide the way through all that is told",
            480: "manipulation",
            498: "Help to use it in other places too",
        },
    ),
    9: (
        540,
        397.5,
        "keeping calm",
        {
            418: "Wake hopes and thoughts that carry the work",
            428.2: "motivation",
            446: "Help with ways to deal with trouble",
            464: "Help to look at the own work and to think it over",
        },
    ),
    6: (
        291,
        397.5,
        "planning",
        {
            421.6: "Guide the choice of a good goal",
            439.6: "Help with a plan and with the way to it",
            457.6: "Help to keep what was found in order",
            475.6: "Help to see how far the work has come",
        },
    ),
    1: (
        42,
        126,
        "seeing and hearing",
        {
            148: "Offer ways of changing how the words are shown",
            166: "Offer other forms for what is spoken",
            184: "Offer other forms for what is drawn",
        },
    ),
    4: (
        291,
        127.4,
        "work with the hands",
        {
            151.3: "Vary the ways of answering and of finding a place",
            169.3: "Make tools and other helps easy to reach for all",
        },
    ),
    7: (
        540,
        127.4,
        "waking an interest",
        {
            151.3: "Let each person choose more by themselves",
            169.3: "Show what the task is good for and that it is real",
            187.3: "Keep away what frightens or disturbs",
        },
    ),
    2: (
        42,
        234,
        "words, signs and numbers",
        {
            267: "Make words and signs clear",
            285: "Make the build of sentences clear",
            303: "Help with the reading of texts and of numbers",
            315: "and symbols",
            333: "Help with the meaning in other languages",
            351: "Show it in more than one way",
            244.2: "expressions, and symbols",
        },
    ),
    5: (
        291,
        232,
        "speech and for writing",
        {
            256: "Use several ways for telling others",
            274: "Use several tools for building and for writing",
            292: "Build skill with steps of help that grow smaller",
            304: "practice and performance",
        },
    ),
    8: (
        540,
        232,
        "keeping up the work",
        {
            252.5: "Say again what the work is meant to reach",
            270.5: "Vary what is asked for and what is at hand",
            288.5: "Let people work together and help others",
            306.5: "Give answers that show what was learned",
        },
    ),
}


def test_clauses_in_three_columns_stay_in_their_columns(tmp_path):
    """The lines at the foot cross the gutter between two columns, whose rows stand nearly level with each other. The
    first view of the page goes from one to the other at each clause then."""
    path = tmp_path / "columns.pdf"
    canvas = Canvas(str(path), pagesize=(792, 612))

    def put(x, y, text, size=9, font="Helvetica"):
        canvas.setFont(font, size)
        canvas.drawString(x, 612 - y, text)

    names = [
        (68, 107, "I.", "Reading"),
        (311, 328, "II.", "Work and Speech"),
        (554, 601, "III.", "Taking Part"),
    ]

    def head(x, below, number, name):
        put(x, 84, f"{number} Provide Several Ways of", 13)
        put(below, 99, name, 13, "Helvetica-Bold")

    count = {}
    for block, (x, top, name, lines) in BLOCKS.items():
        if block == 1:
            put(101, 48, "Guidelines for a School That Is Open to All of Us", 24, "Helvetica-Bold")
            head(*names[0])
        put(x, top, f"{block}: Provide choices for {name}", font="Helvetica-Bold")
        count[block] = 0
        for y, words in lines.items():
            if words[0].isupper():
                count[block] += 1
                put(x, y, f"{block}.{count[block]} ")
                put(x + 15, y, words, font="Times-Roman")
            else:
                hangs = {"relationships": 16.5, "manipulation": 14}.get(words, 0)
                put(x + hangs, y, words, font="Helvetica-Bold" if y == 244.2 else "Times-Roman")
    head(*names[1])
    head(*names[2])
    for x, text in [(42, "who know much"), (303, "who plan their work well"), (560, "who like to go on")]:
        put(x, 541, f"Learners {text}", 12, "Helvetica-Bold")
    put(448, 577, "All rights are with the people of the harbour. www.example.org, www.example.net", 8.5)
    cite = "Cite this page as: Harbour (2026). Guidelines for a school that is open to all of us, second edition. Port: Author."
    put(311, 589, cite, 8.5)
    canvas.save()
    numbers = re.findall(r"\b\d\.\d\b", doctwill.load(path).content)
    assert len(numbers) == sum(count.values())
    for block, clauses in count.items():
        own = [f"{block}.{n}" for n in range(1, clauses + 1)]
        at = numbers.index(own[0])
        assert numbers[at : at + clauses] == own
