"""Which paragraphs of a Word file are headings: what a style says, and what it cannot mean. The files are made here."""

import doctwill
import pytest
from test_office_text import paragraph, read, run, word
from test_word_binary import BODY, word_97

CLAUSE = (
    "The supplier delivers the pumps to the northern quay before the end of each month and tells the harbour master "
    "two days before the ship comes in, so that the crane is free and the road to the quay is not closed on the day "
    "of the delivery"
)
SENTENCE = "The board met in March and asked the harbour master to measure every pile of the northern quay in spring."
SHORT = "The quay was measured in spring, and two of its piles were found to be broken."


def styles(*levels):
    return "".join(
        f'<w:style w:type="paragraph" w:styleId="H{n}"><w:name w:val="heading {n}"/>'
        f'<w:pPr><w:outlineLvl w:val="{n - 1}"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>'
        for n in levels
    )


def lines(*rows):
    """The lines of a DOCX file of (text, level of its style or 0) rows, with the marks of headings."""
    body = "".join(paragraph(text, f'<w:pStyle w:val="H{level}"/>' if level else "") for text, level in rows)
    return read(word(body, styles=styles(1, 2, 3))).content.split("\n\n")


def old(tmp_path, *rows, names=("Normal", "heading 1", "heading 2")):
    """The same for a Word 97 file, where the number of a row picks one of its styles."""
    path = tmp_path / "quay.doc"
    marks = [(style, b"") for _, style in rows]
    sheet = [(at if name.startswith("heading") else 0, name) for at, name in enumerate(names)]
    path.write_bytes(
        word_97({BODY: [("".join(text + "\r" for text, _ in rows), b"")]}, styles=sheet, marks=marks)
    )
    return doctwill.load(path).content.split("\n\n")


def test_a_paragraph_as_long_as_text_is_no_heading():
    assert len(CLAUSE.split()) > 40
    # A question of a survey, the name of a law and a title in capitals can be long, and a clause has a number.
    question = (
        "How often in the last month did you use the road to the northern quay when the crane was not free?"
    )
    capitals = "RULES FOR THE USE OF THE ROAD TO THE NORTHERN QUAY WHILE THE CRANE IS NOT FREE, WITH ALL CHANGES UP TO MAY."
    numbered = (
        "2.3 Work of the board that met in March and asked the harbour master to measure the piles in spring."
    )
    assert all(16 < len(text.split()) <= 24 for text in (question, capitals, numbered, SENTENCE))
    rows = [
        ("Pumps", 1),
        (CLAUSE, 2),
        (question, 2),
        (SHORT, 0),
        (capitals, 2),
        (SENTENCE, 2),
        (numbered, 2),
        (SHORT, 0),
    ]
    assert lines(*rows, ("Piles", 2), ("Cranes", 2), ("Roads", 2)) == [
        "# Pumps",
        CLAUSE,
        f"## {question}",
        SHORT,
        f"## {capitals}",
        SENTENCE,
        f"## {numbered}",
        SHORT,
        "## Piles",
        "## Cranes",
        "## Roads",
    ]


def test_a_style_that_serves_for_text_says_little_about_shorter_sentences():
    short = "Two of the piles of the quay were broken."
    assert 8 < len(short.split()) <= 16
    ones = [("Survey", 1), (short, 1), ("Cranes", 1), ("Roads", 1), ("Costs", 1)]
    assert lines(*ones) == [f"# {text}" for text, _ in ones]
    assert lines(*ones[:2], (SENTENCE, 1), (CLAUSE, 1)) == ["# Survey", short, SENTENCE, CLAUSE]


def test_a_sentence_that_goes_on_is_text():
    two = "The board met in March. It asked the harbour master to measure every pile of the northern quay in spring"
    # The stop of a short word, as in "No.", ends no sentence.
    one = (
        "Order No. 7 of the board on the measuring of every pile of the northern quay in spring and in autumn"
    )
    rest = [("Piles", 2), ("Cranes", 2), ("Roads", 2)]
    assert lines(("Survey", 1), (two, 2), (one, 2), *rest)[1:3] == [two, f"## {one}"]


def test_words_without_spaces_count_too():
    clause = (
        "供應商應於每月月底前將幫浦運至北碼頭並於船舶到港前兩日通知港務長以便起重機空出且通往碼頭之道路於交貨當日不致封閉"
        * 2
    )
    rest = [("範圍", 2), ("期限", 2), ("付款", 2)]
    assert lines(("合約", 1), (clause, 2), *rest)[:3] == ["# 合約", clause, "## 範圍"]


def test_what_a_heading_that_is_text_looks_like(tmp_path):
    # The style is bold, and its text is not marked for that. What a run says of itself stays.
    body = paragraph("Pumps", '<w:pStyle w:val="H1"/>')
    body += paragraph(run("Gross plant.", "<w:b/>") + run(" " + CLAUSE), '<w:pStyle w:val="H2"/>')
    path = tmp_path / "pumps.docx"
    path.write_bytes(word(body + paragraph(SHORT), styles=styles(1, 2)))
    assert doctwill.load(path).content.split("\n\n") == ["# Pumps", f"**Gross plant.** {CLAUSE}", SHORT]
    # The clause is no longer the title of what follows, so a passage says it once.
    (passage,) = doctwill.convert(path, to="chunks")
    assert passage["text"].count("two days before") == 1


def test_lines_in_capitals_name_the_text_below_them(tmp_path):
    """The shared reader takes each line in capitals and each first line for a heading. Rows of a typed table, names,
    contents and forms are none, and nothing tells them from headings but the text that follows. The first line in
    capitals names the document."""
    rows = [
        ("HARBOUR BOARD", 0),
        ("Minutes of 3 March", 0),
        ("SURVEY OF THE QUAY", 0),
        (SHORT, 0),
        ("PILE 7\tNORTH\tBROKEN", 0),
        ("PILE 8\tNORTH\tSOUND", 0),
        ("CRANE NO: 77-B", 0),
        (SHORT, 0),
        ("FEBRUARY 2006 12 14 16 18 20", 0),
        (SHORT, 0),
        ("THE ROAD\t12", 0),
        (SHORT, 0),
        ("A. N. OTHER", 0),
        ("Harbour master", 0),
    ]
    marks = {"HARBOUR BOARD": "# ", "SURVEY OF THE QUAY": "## "}
    assert old(tmp_path, *rows) == [marks.get(text, "") + text for text, _ in rows]


@pytest.mark.parametrize("below", [SHORT, "Ja.", "7", "NORTH"])
def test_the_first_line_is_a_title_only_above_text(tmp_path, below):
    assert old(tmp_path, ("Survey of the quay", 0), (below, 0)) == [
        "# " * (below == SHORT) + "Survey of the quay",
        below,
    ]


def test_what_a_word_97_file_calls_a_heading_stays_one(tmp_path):
    rows = [("REPORT", 1), ("PILE 7", 2), ("PILE 8", 2), ("NORTH", 0), ("7", 0), ("SURVEY", 1), (SHORT, 0)]
    marks = {0: "", 1: "# ", 2: "## "}
    assert old(tmp_path, *rows) == [marks[style] + text for text, style in rows]


def test_a_heading_that_its_style_hides_stays_out():
    quiet = (
        '<w:style w:type="paragraph" w:styleId="Quiet"><w:name w:val="heading 4"/><w:basedOn w:val="H2"/>'
        "<w:rPr><w:vanish/></w:rPr></w:style>"
        '<w:style w:type="character" w:styleId="Loud"><w:name w:val="Loud"/><w:rPr><w:vanish w:val="0"/></w:rPr></w:style>'
    )
    look = '<w:pStyle w:val="Quiet"/>'
    bare = "<w:r><w:t>LEAK</w:t></w:r><w:r><w:rPr/><w:t>LEAK</w:t></w:r>"
    shown = run("Piles ", '<w:vanish w:val="0"/>') + run("and pumps", '<w:rStyle w:val="Loud"/>')
    body = (
        paragraph("Quay", '<w:pStyle w:val="H1"/>')
        + paragraph(bare, look)
        + paragraph(run("LEAK", "<w:b/>") + shown, look)
    )
    note = (
        '<w:footnote w:id="1">'
        + paragraph(bare + run("A note."), look)
        + paragraph("More.")
        + "</w:footnote>"
    )
    body += paragraph(run(SHORT) + '<w:r><w:footnoteReference w:id="1"/></w:r>')
    doc = read(word(body, styles=styles(1, 2) + quiet, footnotes=note))
    assert "LEAK" not in doc.content and "A note" not in doc.content
    assert doc.content.startswith(f"# Quay\n\n## Piles and pumps\n\n{SHORT}")
    assert "More." in doc.content
    # Text that stands together counts once: two headings and one in the note.
    assert doc.metadata["hidden_content"]["text"] == 3
