"""An ActualText replacement belongs to the element that carries it."""

import doctwill
import pytest
from test_pdf_tags import document


@pytest.mark.parametrize("name", ["Oak", "A", "35", "Q7", "Frost"])
def test_identical_replacements_in_distinct_elements(tmp_path, name):
    text = b"<FEFF" + name.encode("utf-16-be").hex().encode() + b">"
    entries = [
        (0, b"/ActualText" + text + b"/K 0"),
        (0, b"/K 1"),
        (0, b"/ActualText" + text + b"/K 2"),
        (0, b"/ActualText" + text + b"/K 3"),
    ]
    source = document(tmp_path / "items.pdf", [[name, "middle", name, name]], entries)
    content = doctwill.load(source).content
    assert content.count(name) == 3
    assert content.count("middle") == 1


def test_one_replacement_across_several_content_items(tmp_path):
    entries = [(0, b"/ActualText(Winter)/K[0 1 2]")]
    source = document(tmp_path / "one.pdf", [["Wi", "mt", "er"]], entries)
    assert doctwill.load(source).content.strip() == "Winter"


STORY = [
    "He came to us at the end of the winter, when the snow",
    "was still lying on the hills and the road was closed,",
    "and he stayed until the first boats went out again in",
    "the week after the feast, as all of them had hoped.",
]


@pytest.mark.parametrize(
    "shown, named, text",
    [
        # Word gives a run the first words of its line.
        (STORY[2], "and he stayed", STORY[2]),
        # The letters of a shadow say the same again.
        ("sailed" * 2, "sailed", "sailed"),
        ("and he stayed until the first boats", "and she stayed until", "and she stayed until"),
    ],
    ids=["a part", "a shadow", "other words"],
)
def test_a_replacement_leaves_no_words_out(tmp_path, shown, named, text):
    span = b"<</Type/StructElem/S/Span/P 100 0 R/Pg 20 0 R/ActualText(%s)/K 2>>" % named.encode()
    lines = [*STORY[:2], shown, STORY[3], *(f"{line} Year {i}." for i in range(9) for line in STORY)]
    entries = [(0, b"/K[0 1%s 3]" % span), *((0, b"/K %d" % i) for i in range(4, len(lines)))]
    content = doctwill.load(document(tmp_path / "part.pdf", [lines], entries)).content
    assert content.split("\n\n")[0] == " ".join([*STORY[:2], text, STORY[3]])
