"""Headings of a PDF that are whole sentences: the clauses of a contract can have the tag of a heading."""

import doctwill
import pytest
from test_pdf_characters import write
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
    runs += [(tag, 10, 90, clause) for clause in clauses]
    shown, y = [], 740
    for i, (name, size, x, lines) in enumerate(runs):
        words = " ".join(f"1 0 0 1 {x} {y - 14 * n} Tm ({line}) Tj" for n, line in enumerate(lines))
        shown.append(f"/{name}<</MCID {i}>>BDC BT /R {size} Tf {words} ET EMC")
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
    ["\\(1a\\)Fees and prices", "FEES AND PRICES -HARBOUR-"],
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
