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
