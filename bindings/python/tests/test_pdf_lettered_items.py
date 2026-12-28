"""An aligned sequence of lettered items needs Markdown bullets."""

import pytest
from test_pdf_nested_lists import text


@pytest.mark.parametrize("split", [True, False])
@pytest.mark.parametrize("ending", [")", "."])
def test_adjacent_lettered_items(tmp_path, split, ending):
    items = ["turn the wheel", "remove the cover", "set the brake"]
    rows = [(82, letter + ending, words) for letter, words in zip("abc", items, strict=True)]
    result = text(tmp_path, rows, split=split)
    assert result.splitlines() == [f"- {mark} {words}" for _, mark, words in rows]


def test_author_initials_stay_plain(tmp_path):
    rows = [(70, "A.", "Scott"), (70, "B.", "Martini"), (70, "C.", "Ramos")]
    assert "- " not in text(tmp_path, rows, split=False)
