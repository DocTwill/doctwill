"""The clauses of a contract in a PDF file: each of them is a paragraph that begins with its number as it is
printed, whether the number stands in a column of its own or on the line of the text, and also where the clause
above it fills its last line. The number that a sentence names begins none."""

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
