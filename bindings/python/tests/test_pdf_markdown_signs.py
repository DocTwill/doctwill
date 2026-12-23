"""The Markdown of a PDF shows what the page says: a sign of the page has a backslash where a reader of Markdown would
take it for a mark, and the marks of bold text and links stand where every reader takes them."""

import html
import re

import doctwill
import pytest
from reportlab.lib.utils import simpleSplit
from reportlab.pdfbase.pdfmetrics import stringWidth
from reportlab.pdfgen.canvas import Canvas
from test_pdf_grow import PROSE, right, values

FONTS = {
    "": ("Helvetica", 11),
    "b": ("Helvetica-Bold", 11),
    "i": ("Helvetica-Oblique", 11),
    "m": ("Courier", 11),
    "title": ("Helvetica-Bold", 18),
}
FILLER = (
    "The harbour office answers each letter within the same week, and the committee reads all of them at its next "
    "meeting. Nobody has to come in person, and no form is needed for that."
)


def make(path, *paragraphs):
    """A page of paragraphs. Each is a list of lines, and a line is a list of (words, look, address)."""
    canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
    y = 730
    for lines in paragraphs:
        for line in [[(lines, "", "")]] if isinstance(lines, str) else lines:
            x = 72
            for words, look, address in line:
                canvas.setFont(*FONTS[look])
                canvas.drawString(x, y, words)
                right = x + stringWidth(words, *FONTS[look])
                if address:
                    canvas.linkURL(address, (x, y - 2, right, y + 9), relative=0, thickness=0)
                x = right
            y -= 14
        y -= 14
    canvas.save()
    return path


def body():
    return [[(line, "", "")] for line in simpleSplit(FILLER, "Helvetica", 11, 460)]


def told(path):
    """The blocks of the page between the two paragraphs around them, and what the other ways out say."""
    content = doctwill.load(path).content
    blocks = content.split("\n\n")
    assert [blocks[0], blocks[-1]] == [FILLER, FILLER]
    text = doctwill.convert(path, to="text")
    page = html.unescape(re.sub(r"<[^>]*>", "", doctwill.convert(path, to="html")))
    [result] = doctwill.ingest(path)
    return blocks[1:-1], text, page, "\n".join(chunk["text"] for chunk in result.chunks)


SIGNS = {
    "Line 15 is (12)*(13)*(14) for each year.": r"Line 15 is (12)\*(13)\*(14) for each year.",
    "# 5 of 7 pieces were sent to the office.": r"\# 5 of 7 pieces were sent to the office.",
    "1986. A year that nobody has forgotten here.": r"1986\. A year that nobody has forgotten here.",
    "Write to <your clerk> and to <5 others> now.": r"Write to \<your clerk> and to <5 others> now.",
    "The code &amp; stands for the sign itself.": r"The code \&amp; stands for the sign itself.",
    "Open [the list](below) or the note [^1] here.": r"Open \[the list\](below) or the note \[^1\] here.",
    "Press `Enter` and then __stop__ at once.": r"Press \`Enter\` and then \_\_stop\_\_ at once.",
    # These need nothing.
    "R&D had p < 0.05 and a<b, and 5 * 3 = 15.": "R&D had p < 0.05 and a<b, and 5 * 3 = 15.",
    "The file snake_case_name is 4* or ~5 kg [1].": "The file snake_case_name is 4* or ~5 kg [1].",
}


@pytest.mark.parametrize("line", SIGNS)
def test_only_signs_that_would_be_marks_have_a_backslash(tmp_path, line):
    path = make(tmp_path / "a.pdf", body(), line, body())
    blocks, *others = told(path)
    assert blocks == [SIGNS[line]]
    for text in others:
        assert line in text


def test_a_title_keeps_its_signs(tmp_path):
    titles = ["Costs of the harbour*", "Lines (12)*(13)*(14) of the form", "C # and the harbour #"]
    parts = [part for title in titles for part in (body(), [[(title, "title", "")]])]
    path = make(tmp_path / "a.pdf", *parts, body())
    blocks, *others = told(path)
    assert [block for block in blocks if block != FILLER] == [
        "# Costs of the harbour*",
        r"# Lines (12)\*(13)\*(14) of the form",
        r"# C # and the harbour \#",
    ]
    for text in others:
        assert all(title in text for title in titles)


def test_bold_text_ends_where_every_reader_takes_its_mark(tmp_path):
    lines = [
        [("Total 4* ", "b", ""), ("for the whole year of the report.", "", "")],
        [
            ("(", "", ""),
            ("net", "b", ""),
            (")", "", ""),
            (" and ", "", ""),
            ("“gross”", "b", ""),
            ("ly paid.", "", ""),
        ],
    ]
    path = make(tmp_path / "a.pdf", body(), *([line] for line in lines), body())
    blocks, *_ = told(path)
    assert blocks == [
        r"**Total 4\*** for the whole year of the report.",
        "(**net**) and **“gross**”ly paid.",
    ]


NOTES = {
    "in the font of the text": ("", r"\* "),
    "a bold note": ("b", r"\* **"),
    "a slanted note": ("i", r"\* *"),
}


@pytest.mark.parametrize("look", NOTES)
def test_a_star_before_a_note_stays(tmp_path, look):
    """The star is written on its own. The line above it can end with a star too, and be bold or slanted."""
    font, begin = NOTES[look]
    note = "Submitted by the harbour office of the town"
    words = "The committee agreed to all of this"
    above = {(f"{words} in May.", ""): f"{words} in May.", (f"{words}*", ""): f"{words}*"}
    above |= {(f"{words}*", "b"): rf"**{words}\***", (f"{words}*", "i"): rf"*{words}\**"}
    for (line, mark), shown in above.items():
        for star in ("*", "**"):
            path = make(
                tmp_path / "a.pdf",
                body(),
                [[(line, mark, "")]],
                [[(star, "", ""), (" ", "", ""), (note, font, "")]],
                body(),
            )
            blocks, text, page, passages = told(path)
            # Two stars before a blank are no mark for any reader.
            wanted = begin if star == "*" else begin.replace("\\*", "**", 1)
            assert blocks == [shown, wanted + note + wanted[3:].strip()]
            for other in (text, page):
                assert f"{line}\n" in other and f"{star} {note}" in other
            assert passages.count(star + " ") == 1


def test_two_notes_with_a_star_and_two(tmp_path):
    notes = ["* No numbers for this year.", "** The numbers of the year before are shown for these."]
    path = make(tmp_path / "a.pdf", body(), *([[(note, "", "")]] for note in notes), body())
    blocks, text, page, passages = told(path)
    assert blocks == ["\\" + notes[0], notes[1]]
    for other in (text, page, passages):
        assert all(note in other for note in notes)


def test_the_pieces_of_a_link_are_one_link(tmp_path):
    one, other = "https://example.org/a_(1)", "https://example.org/b"
    lines = [
        [
            ("See ", "", ""),
            ("the report ", "", one),
            ("of 2024", "b", one),
            (" and ", "", ""),
            ("the list", "", other),
        ],
        [("This one", "", one), (" ", "", ""), ("and that", "", other), (" stand side by side.", "", "")],
    ]
    path = make(tmp_path / "a.pdf", body(), *([line] for line in lines), body())
    blocks, *_ = told(path)
    one = one.replace("(", "%28").replace(")", "%29")
    assert blocks == [
        f"See [the report **of 2024**]({one}) and [the list]({other})",
        f"[This one]({one}) [and that]({other}) stand side by side.",
    ]


def test_a_label_has_brackets_of_its_own(tmp_path):
    address = "https://example.org/rules"
    for words, label in {
        "Rules (see [4] and [5": r"Rules (see \[4\] and \[5",
        "Rules 4] and more": r"Rules 4\] and more",
        "Rules ![4": r"Rules !\[4",
    }.items():
        line = [("See ", "", ""), (words, "", address), (" of the harbour.", "", "")]
        blocks, text, page, passages = told(make(tmp_path / "a.pdf", body(), [line], body()))
        assert blocks == [f"See [{label}]({address}) of the harbour."]
        assert f"See {words} of the harbour." in page
        assert words in text and words in passages.replace("\\", "")


FILES = [
    ("Harbour dues", "1,204", "988"),
    (r"Files in C:\dues\in", "77", "81"),
    (r"Rent a\|b", "640", "—"),
    ("Ice | fish", "14,231", "10,524"),
]


@pytest.mark.parametrize("sign", ["#", r"\#"])
def test_a_number_sign_below_a_table_has_one_backslash(tmp_path, sign):
    """The reader of the table writes one of its own before the sign, and that one is no sign of the page."""
    path = tmp_path / "piers.pdf"
    canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont(*FONTS[""])
    canvas.drawString(72, 740, "The piers of the harbour")
    for i, row in enumerate(FILES):
        for x, words in zip((76, 226, 346), row):
            canvas.drawString(x, 700 - 18 * i, words)
    for i in range(len(FILES) + 1):
        canvas.line(72, 713 - 18 * i, 432, 713 - 18 * i)
    for x in (72, 222, 342, 432):
        canvas.line(x, 713, x, 713 - 18 * len(FILES))
    note = f"{sign} Total of the harbour office, without the northern pier"
    canvas.drawString(72, 610, note)
    canvas.save()
    assert note in doctwill.convert(path, to="text").split("\n")
    assert note in html.unescape(doctwill.convert(path, to="html"))
    assert doctwill.load(path).content.split("\n")[-1] == note.replace("\\", "\\\\").replace(
        "#", r"\#", sign == "#"
    )
    in_cells(path)


def in_cells(path):
    """The cells of a table have the signs of the page."""
    text = doctwill.convert(path, to="text")
    page = html.unescape(re.sub(r"<[^>]*>", "\n", doctwill.convert(path, to="html")))
    for row in FILES:
        assert "\t".join(row) in text
        assert row[0] in page.split("\n")
    content = doctwill.load(path).content
    for words in (r"| Files in C:\dues\in |", r"| Rent a\\\|b |", r"| Ice \| fish |"):
        assert words in content


@pytest.mark.parametrize("notes", [False, True])
def test_a_backslash_in_a_cell_is_one(tmp_path, notes):
    """Tables without lines are found in other ways, and each of them wrote its cells in its own way."""
    path = tmp_path / "account.pdf"
    canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 10)
    if notes:
        right(canvas, 430, 700, "2019")
        right(canvas, 500, 700, "2018")
    else:
        for i, line in enumerate(PROSE):
            canvas.drawString(72, 742 - 14 * i, line)
    top = values(canvas, 685, FILES)
    if notes:
        for i, line in enumerate(PROSE[:2]):
            canvas.drawString(72, top - 14 * i, f"({i + 1})")
            canvas.drawString(96, top - 14 * i, line)
    canvas.save()
    in_cells(path)


def test_code_has_no_marks(tmp_path):
    lines = [
        [("int *p = a*b;", "m", "")],
        [("see(", "m", ""), ("https://example.org/a", "m", "https://example.org/a"), (");", "m", "")],
    ]
    path = make(tmp_path / "a.pdf", body(), lines, body())
    blocks, *_ = told(path)
    assert blocks == ["```\nint *p = a*b;\nsee(https://example.org/a);\n```"]
    # In a browser a paragraph would lose its lines.
    page = doctwill.convert(path, to="html")
    assert "<pre><code>int *p = a*b;\nsee(https://example.org/a);</code></pre>" in page
