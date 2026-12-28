import doctwill
import pytest
from test_pdf_strike_lines import sample


@pytest.mark.parametrize("style", ["line", "box"])
def test_an_underlined_phrase(tmp_path, style):
    path = sample(tmp_path, -1.6, style, "New clause")
    for target in ["markdown", "html", "xml"]:
        assert "<u>New clause</u>" in doctwill.convert(path, to=target)


@pytest.mark.parametrize("case", ["long", "white", "repeat", "grid", "link"])
def test_other_rules_are_not_underlines(tmp_path, case):
    assert "<u>" not in doctwill.load(sample(tmp_path, -1.6, case=case)).content
