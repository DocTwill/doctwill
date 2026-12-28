import doctwill
import docx
import pytest


def report(tmp_path, labels):
    book = docx.Document()
    book.add_paragraph(
        "The following report summarizes an investigation that took place over the entire year."
    )
    for i, label in enumerate(labels):
        book.add_paragraph(label)
        book.add_paragraph(
            f"We collected over {i + 7} samples of river water from the same location and measured their acidity."
        )
    path = tmp_path / "paper.docx"
    book.save(path)
    return doctwill.load(path)


@pytest.mark.parametrize(
    "labels",
    [
        ["Introduction", "Methods", "Results", "Discussion"],
        ["Einleitung", "Methoden", "Ergebnisse", "Diskussion"],
    ],
)
def test_recurring_sections_of_a_paper(tmp_path, labels):
    doc = report(tmp_path, labels)
    assert [line for line in doc.content.splitlines() if line.startswith("# ")] == ["# " + s for s in labels]


@pytest.mark.parametrize(
    "labels",
    [
        ["Results"],
        ["Methods", "Methods", "Methods"],
        ["Anna", "Introduction", "Lead"],
        ["Results", "Discussion", "Methods"],
    ],
)
def test_a_single_word_or_an_unordered_form_is_not_a_paper(tmp_path, labels):
    assert "# " not in report(tmp_path, labels).content
