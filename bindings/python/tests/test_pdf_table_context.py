"""Avoid inventing columns from titles and speech."""

import doctwill
import pytest
from test_pdf_paint import canvas, rows


def conversations(path, labels, *, questions=False):
    page = canvas(path)
    page.setFont("Helvetica", 10)
    sayings = [
        "Where are the papers I left in this room yesterday?",
        "You had them when we set out this morning.",
        "I cannot remember seeing any papers on the walk.",
        "We should hurry back and look inside the house!",
        "Perhaps there is time for another search.",
    ]
    if questions:
        sayings = [
            "Which year marks the start of the expedition?",
            "What changed on the return journey?",
            "Who collected each specimen for the museum?",
            "How much equipment did the team leave behind?",
            "What was the length of the second trip?",
        ]
    for i, (label, quote) in enumerate(zip(labels, sayings, strict=True)):
        page.drawString(72, 718 - i * 18, label)
        page.drawString(180, 718 - i * 18, quote)
    page.save()
    return doctwill.load(path), sayings


@pytest.mark.parametrize("questions", [False, True])
def test_speakers_or_question_numbers_keep_their_sentences(tmp_path, questions):
    labels = ["1", "2", "3", "4", "5"] if questions else ["LYDIA", "PETER", "LYDIA", "PETER", "LYDIA"]
    doc, sayings = conversations(tmp_path / "play.pdf", labels, questions=questions)
    assert not rows(doc.content), doc.content
    assert not doc.tables
    for label, line in zip(labels, sayings, strict=True):
        assert f"{label} {line}" in doc.content, doc.content


def test_distinct_labels_and_definitions_stay_a_glossary(tmp_path):
    names = ["LICENSE", "SCALE", "DIRECTION", "ORIGIN", "SAMPLE"]
    doc, sayings = conversations(tmp_path / "wordlist.pdf", names)
    assert rows(doc.content) == [[label, line] for label, line in zip(names, sayings, strict=True)]


@pytest.mark.parametrize("left", [True, False])
def test_a_centered_title_before_years_is_no_column_name(tmp_path, left):
    path = tmp_path / "costs.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    title = "Budget and program costs"
    if left:
        page.drawString(72, 720, title)
    else:
        page.drawCentredString(286, 720, title)
    page.drawRightString(382, 720, "2023")
    page.drawRightString(500, 720, "2024")
    data = [
        [name, str(121 + i), str(139 + i)]
        for i, name in enumerate(["Payroll", "Rent", "Electricity", "Transport", "Training"])
    ]
    for i, (name, a, b) in enumerate(data):
        y = 705 - i * 15
        page.drawString(72, y, name)
        page.drawRightString(382, y, a)
        page.drawRightString(500, y, b)
    page.save()
    doc = doctwill.load(path)
    assert rows(doc.content) == [[title if left else "", "2023", "2024"], *data], doc.content
    assert doc.content.count(title) == 1
    if not left:
        assert doc.content.startswith(title)
        assert [table["columns"] for table in doc.tables] == [3]
