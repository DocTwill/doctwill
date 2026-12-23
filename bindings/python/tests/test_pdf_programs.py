"""Text in typewriter letters in a PDF: a program in its fence, a typed letter as text."""

import re

import doctwill
import pytest
from reportlab.lib.utils import simpleSplit
from reportlab.pdfgen.canvas import Canvas
from test_pdf_paragraphs import LAST, MORE, WORDS

PROGRAM = (
    "def ground(corn, stones):",
    'flour = {"rye": 0, "wheat": 0}',
    "for name, amount in corn.items():",
    "flour[name] += amount * stones[0]",
    "return flour",
)
SPOKEN = '"Is the ice loud?" she asked. "It is," said the miller, "and near (listen)."'


def write(canvas, y, text, font="Courier", size=10):
    """Writes a paragraph, or the lines of a program. Returns the place of the next one."""
    lines = simpleSplit(text, font, size, 440) if isinstance(text, str) else text
    canvas.setFont(font, size)
    for line in lines:
        canvas.drawString(72, y, line)
        y -= 12
    return y - 14


def content(path, parts):
    """The Markdown of a page with some parts, each a text with its font."""
    canvas, y = Canvas(str(path / "a.pdf"), invariant=1), 760
    for text, font in parts:
        y = write(canvas, y, text, font)
    canvas.save()
    return doctwill.load(path / "a.pdf").content.strip().split("\n\n")


def fence(lines):
    return "\n".join(["```", *lines, "```"])


def test_a_letter_in_typewriter_letters_is_text(tmp_path):
    texts = [WORDS, SPOKEN, MORE, LAST]
    assert content(tmp_path, [(text, "Courier") for text in texts]) == texts


def test_a_program_keeps_its_fence(tmp_path):
    parts = [(WORDS, "Helvetica"), (PROGRAM, "Courier"), (MORE, "Helvetica")]
    assert content(tmp_path, parts) == [WORDS, fence(PROGRAM), MORE]


def test_a_program_in_a_typed_text_keeps_its_fence(tmp_path):
    texts = [WORDS, MORE, LAST, WORDS, LAST]
    parts = [(text, "Courier") for text in [*texts, PROGRAM, MORE]]
    assert content(tmp_path, parts) == [*texts, fence(PROGRAM), MORE]


@pytest.mark.parametrize(
    ("words", "command"),
    [("curl -v -u miller:wheel https://example.org/mill", True), ("The Miller", False)],
    ids=["a command", "a name"],
)
def test_a_few_words_in_typewriter_letters(tmp_path, words, command):
    parts = [(WORDS, "Helvetica"), ([words], "Courier"), (MORE, "Helvetica")]
    first, few, last = content(tmp_path, parts)
    assert (first, last) == (WORDS, MORE)
    assert few.startswith("```") == command
    assert words.split()[0] in few


INDENTED = [
    "def ground(corn, stones):",
    '    flour = {"rye": 0, "wheat": 0}',
    "    for name, amount in corn.items():",
    "        if amount > 0:",
    "            flour[name] += amount * stones[0]",
    "    return flour",
]


def by_strings(canvas, y, line, left):
    """The blanks before the line are letters of it."""
    canvas.drawString(left, y, line)


def by_places(canvas, y, line, left):
    """Nothing is painted for the blanks before the line."""
    words = line.lstrip()
    canvas.drawString(left + 6 * (len(line) - len(words)), y, words)


def by_words(canvas, y, line, left):
    """An editor paints words in colours of their own."""
    for word in re.finditer(r"\S+", line):
        canvas.setFillColorRGB(0.6 * (word[0] in ("def", "for", "in", "if", "return")), 0, 0)
        canvas.drawString(left + 6 * word.start(), y, word[0])
    canvas.setFillColorRGB(0, 0, 0)


@pytest.mark.parametrize("draw", [by_strings, by_places, by_words])
@pytest.mark.parametrize("left", [72, 108])
def test_a_program_keeps_its_indents(tmp_path, draw, left):
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = write(canvas, 760, WORDS, "Helvetica")
    canvas.setFont("Courier", 10)
    for i, line in enumerate(INDENTED):
        draw(canvas, y - 12 * i, line, left)
    write(canvas, y - 12 * len(INDENTED) - 14, MORE, "Helvetica")
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content.strip()
    assert text.split("\n\n") == [WORDS, fence(INDENTED), MORE]


@pytest.mark.parametrize("draw", [by_strings, by_places, by_words])
def test_the_words_of_a_program_can_stand_in_columns(tmp_path, draw):
    lines = ["wheel = stones[0]    # the upper one", "corn  = {}           # by its name"]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = write(canvas, 760, WORDS, "Helvetica")
    canvas.setFont("Courier", 10)
    for i, line in enumerate(lines):
        draw(canvas, y - 12 * i, line, 72)
    canvas.save()
    assert doctwill.load(tmp_path / "a.pdf").content.strip().split("\n\n") == [WORDS, fence(lines)]


def test_a_listing_without_signs_beside_a_program(tmp_path):
    """A manual has its commands in the letters of its programs, and its text in others."""
    listing = ("mill start", "mill status", "name: lower mill", "wheels: two")
    parts = [
        (WORDS, "Helvetica"),
        (PROGRAM, "Courier"),
        (MORE, "Helvetica"),
        (listing, "Courier"),
        (LAST, "Helvetica"),
    ]
    assert content(tmp_path, parts) == [WORDS, fence(PROGRAM), MORE, fence(listing), LAST]


@pytest.mark.parametrize("programs", [True, False])
def test_a_listing_without_signs_on_another_page_than_the_programs(tmp_path, programs):
    """The programs of a manual tell which letters its listings have. Without them they are text."""
    listing = ["mill start", "mill status", "name: lower mill", "wheels: two"]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for lines in (INDENTED * 2 if programs else (), listing):
        y = write(canvas, 760, WORDS, "Helvetica")
        y = write(canvas, y, lines, "Courier")
        write(canvas, y, MORE, "Helvetica")
        canvas.showPage()
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content
    assert (fence(listing) in text) == programs


def test_a_name_in_the_letters_of_programs_stays_on_its_line(tmp_path):
    """A manual explains its commands line by line, or within a sentence."""
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    y = write(canvas, 760, WORDS, "Helvetica")
    y = write(canvas, y, INDENTED * 2, "Courier")
    canvas.showPage()
    y = write(canvas, 760, WORDS, "Helvetica")
    told = {"mill  start": "starts the wheel.", "mill  stop": "stops it again."}
    for i, (command, does) in enumerate(told.items()):
        canvas.setFont("Courier", 10)
        canvas.drawString(72, y - 20 * i, command)
        canvas.setFont("Helvetica", 10)
        canvas.drawString(72 + canvas.stringWidth(command, "Courier", 10) + 6, y - 20 * i, does)
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content.strip().split("\n\n")
    lines = [f"{command} {does}".replace("  ", " ") for command, does in told.items()]
    assert text[-2:] == lines


def test_a_row_of_numbers_takes_no_value_from_the_line_below_it(tmp_path):
    """The numbers that win in a lottery stand between the names of the prizes."""
    numbers = "02690 41309 54044 57270 60352 65193 70201 70962 84665 89075"
    canvas, y, wanted = Canvas(str(tmp_path / "a.pdf"), invariant=1), 700, []
    for prize in ("2nd prize 9000", "3rd prize 500", "4th prize 250"):
        for text, font, step in ((prize, "Helvetica", 14), (numbers, "Courier", 22)):
            canvas.setFont(font, 10)
            canvas.drawString(72, y, text)
            wanted.append(text)
            y -= step
    canvas.save()
    text = doctwill.load(tmp_path / "a.pdf").content
    assert text.strip().split("\n\n") == wanted


def test_rows_in_typewriter_letters_are_a_table(tmp_path):
    """The rows are painted one after the other below bold heads. No head takes a value."""
    places = (40, 100, 145, 200, 250, 370, 510)
    heads = ("Invoice", "Check", "Voucher", "Vendor", "Name", "Description", "Amount")
    rows = [
        [
            str(3604 + 7 * i),
            "0",
            str(224266 - i),
            "20065",
            "The Lower Mill",
            f"{1395 + 31 * i} River Road",
            f"${84 + i}.00",
        ]
        for i in range(14)
    ]
    canvas = Canvas(str(tmp_path / "a.pdf"), invariant=1)
    for i, row in enumerate([heads, *rows]):
        canvas.setFont("Courier" if i else "Helvetica-Bold", 8 if i else 9)
        for x, text in zip(places, row, strict=True):
            canvas.drawString(x, 720 - 18 * i, text)
    canvas.save()
    lines = doctwill.load(tmp_path / "a.pdf").content.splitlines()
    for row in rows:
        assert "| " + " | ".join(row) + " |" in lines
