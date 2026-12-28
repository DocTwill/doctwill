import pytest
from test_pdf_forms import circle, drawn, said_of, word


@pytest.mark.parametrize(
    "question,labels,expected",
    [
        ("Is access required?", ("Yes", "No"), True),
        ("Select a date:", ("Soon", "Later"), True),
        ("Route map", ("East", "West"), False),
    ],
)
def test_empty_radio_pairs_require_a_prompt(tmp_path, question, labels, expected):
    drawing = word(72, 720, question)
    for x, name in zip([72, 154], labels):
        drawing += circle(x, 699) + word(x + 16, 700, name)
    text = said_of(drawn(tmp_path / "form.pdf", drawing))
    assert text.count("☐") == 2 * expected
    assert "☒" not in text
