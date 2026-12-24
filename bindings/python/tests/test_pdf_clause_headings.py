"""Headings of a PDF that are whole sentences: the clauses of a contract can have the tag of a heading."""

import doctwill
import pytest
from test_pdf_characters import write
from test_pdf_paint import rows
from test_pdf_words import stream

TERMS = [
    ["Additional Work means services requested by the Client that are not", "part of the Basic Services."],
    ["Agreement means this contract between the Client and the Consultant."],
    ["Basic Services means the services that are listed in Schedule A of", "this Agreement, and no others."],
    ["Client means the person named as such on the first page."],
    ["Place of the Work is the site that is described in the Contract Documents."],
    ["Work means the total construction required by the Contract Documents."],
]
BODY = [
    "In this Agreement the following words have the meaning that is given to",
    "them here, unless the context asks for another one.",
]


def contract(path, tag, clauses):
    """A page with a title, a text, a title with this tag, and the clauses with the same one."""
    runs = [("H1", 14, 72, ["GENERAL CONDITIONS"]), ("P", 10, 72, BODY), (tag, 10, 72, ["Definitions"])]
    return tagged(path, runs + [(tag, 10, 90, clause) for clause in clauses])


def tagged(path, runs, drawn=""):
    """A page with these texts, each with its tag, its size and its left side, and with something drawn below them.
    A text can have a shade of grey as well."""
    shown, y = [drawn], 740
    for i, (name, size, x, lines, *grey) in enumerate(runs):
        words = " ".join(f"1 0 0 1 {x} {y - 14 * n} Tm ({line}) Tj" for n, line in enumerate(lines))
        shown.append(f"/{name}<</MCID {i}>>BDC BT {(grey or [0])[0]} g /R {size} Tf {words} ET EMC")
        y -= 14 * len(lines) + 12
    kids = " ".join(f"{7 + i} 0 R" for i in range(len(runs)))
    objects = {
        1: "<</Type/Catalog/Pages 2 0 R/StructTreeRoot 6 0 R/MarkInfo<</Marked true>>>>",
        2: "<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/StructParents 0"
        "/Resources<</Font<</R 5 0 R>>>>>>",
        4: stream("\n".join(shown).encode()),
        5: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        6: f"<</Type/StructTreeRoot/K[{kids}]>>",
    }
    for i, (name, *_) in enumerate(runs):
        objects[7 + i] = f"<</Type/StructElem/S/{name}/P 6 0 R/Pg 3 0 R/K {i}>>"
    return write(path, {n: v if isinstance(v, bytes) else v.encode() for n, v in objects.items()})


def headings(path):
    return [line.lstrip("# ") for line in doctwill.load(path).content.split("\n") if line.startswith("#")]


def numbered(number):
    return [[number.format(n) + lines[0], *lines[1:]] for n, lines in enumerate(TERMS, 1)]


@pytest.mark.parametrize("tag", ["H2", "H3"])
@pytest.mark.parametrize("number", [".{} ", "1.{} ", "\\({}\\) ", ""])
def test_clauses_with_the_tag_of_a_heading_are_text(tmp_path, tag, number):
    path = contract(tmp_path / "contract.pdf", tag, numbered(number))
    assert headings(path) == ["GENERAL CONDITIONS", "Definitions"]
    content = doctwill.load(path).content
    assert "Client means the person named as such on the first page." in content
    assert "that are not part of the Basic Services." in content


def test_titles_with_the_tag_of_a_heading_stay(tmp_path):
    titles = [
        ["Additional Work"],
        ["Agreement"],
        ["Basic Services"],
        ["Client"],
        ["Place of the Work"],
        ["Work"],
    ]
    path = contract(tmp_path / "titles.pdf", "H2", titles)
    assert headings(path) == ["GENERAL CONDITIONS", "Definitions", *(title for [title] in titles)]


@pytest.mark.parametrize(
    "title",
    ["\\(1a\\)Fees and prices", "FEES AND PRICES -HARBOUR-", "2.3.Payment dates", "1.Rates", "E.2.1.Scope"],
)
def test_a_title_between_clauses_stays(tmp_path, title):
    clauses = numbered(".{} ")
    path = contract(tmp_path / "contract.pdf", "H2", [*clauses[:3], [title], *clauses[3:]])
    assert headings(path) == ["GENERAL CONDITIONS", "Definitions", title.replace("\\", "")]


def test_a_few_sentences_with_the_tag_of_a_heading_stay(tmp_path):
    path = contract(tmp_path / "questions.pdf", "H2", TERMS[:2])
    assert headings(path) == ["GENERAL CONDITIONS", "Definitions", *(" ".join(lines) for lines in TERMS[:2])]


def test_no_passage_has_a_clause_for_its_title(tmp_path):
    path = contract(tmp_path / "contract.pdf", "H2", numbered(".{} "))
    (doc,) = doctwill.ingest(path)
    first = "GENERAL CONDITIONS › Definitions"
    assert all("›" not in text or first in text for text, _ in doc.records())


def test_titles_with_the_tag_of_a_heading_stay_above_a_drawn_table(tmp_path):
    # Their letters hardly differ from the text, so only the tags name them. A text has such a tag, too.
    text = ["The work is done in the order that the Client", "and the Consultant have agreed on."]
    names = ["Definitions", "Place of the Work", "Payment"]
    titles = [("H2", 10.6, 72, names[:1]), ("H2", 10, 72, names[1:2], 0.4), ("H2", 10.6, 72, names[2:])]
    runs = [run for title in titles for run in [title, ("P", 10, 72, text)]]
    runs.append(("H2", 10, 72, ["All prices are in francs"]))
    table = [
        ["Part", "Weeks", "Price"],
        ["Survey", "2", "1,400"],
        ["Drawings", "5", "3,900"],
        ["Visits", "9", "2,250"],
    ]
    level = [f"72 {500 - 18 * n} m 372 {500 - 18 * n} l S" for n in range(5)]
    upright = [f"{x} 500 m {x} 428 l S" for x in range(72, 373, 100)]
    fields = [
        f"BT /R 10 Tf 1 0 0 1 {78 + 100 * k} {487 - 18 * n} Tm ({field}) Tj ET"
        for n, row in enumerate(table)
        for k, field in enumerate(row)
    ]
    path = tagged(tmp_path / "drawn.pdf", runs, "\n".join([*level, *upright, *fields]))
    assert headings(path) == names
    assert rows(doctwill.load(path).content) == table
