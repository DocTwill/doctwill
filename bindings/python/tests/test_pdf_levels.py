"""The levels of headings in a PDF without tags: a heading stands one level below the one that it belongs to."""

import re

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas

COVER = [
    (30, "The harbour of the north"),
    (24, "Rules for those who work there"),
    (20, "What the council has decided"),
    (18, "With all changes of the year"),
]
TEXT = "The boats come in at night, and those who work there unload them before the market opens in the town."


def standard(path, cover):
    """A cover that is printed twice, as those of standards are, and three chapters with their sections."""
    canvas = Canvas(str(path), pagesize=(612, 792), invariant=1)
    for _ in range(2):
        y = 700
        for size, words in COVER[:cover]:
            canvas.setFont("Helvetica-Bold", size)
            canvas.drawString(72, y, words)
            canvas.setFont("Helvetica", 10)
            canvas.drawString(72, y - 40, TEXT)
            y -= 100
        canvas.showPage()
    wanted = []
    for chapter in range(1, 4):
        y = 720
        for section in range(3):
            titles = [(16, f"{chapter} Work at the quay {chapter}", 1)] * (section == 0)
            titles += [(14, f"{chapter}.{section + 1} The cranes of the quay", 2)]
            titles += [(12, f"{chapter}.{section + 1}.{n} The {n}. crane", 3) for n in (1, 2)]
            for size, words, step in titles:
                canvas.setFont("Helvetica-Bold", size)
                canvas.drawString(72, y, words)
                canvas.setFont("Helvetica", 10)
                canvas.drawString(72, y - 22, TEXT)
                canvas.drawString(72, y - 34, TEXT)
                wanted.append((step, words))
                y -= 66
        canvas.showPage()
    canvas.save()
    return wanted


@pytest.mark.parametrize("cover", [1, 2, 3, 4])
def test_the_lines_of_a_title_page_take_no_level_from_the_chapters(tmp_path, cover):
    """Each of them has a size of its own. With more steps than levels all chapters and their sections had
    level 6."""
    wanted = standard(tmp_path / "a.pdf", cover)
    text = doctwill.load(tmp_path / "a.pdf").content
    found = [(len(marks), words) for marks, words in re.findall(r"(?m)^(#+) (\d.*)$", text)]
    first = found[0][0]
    assert [(level - first + 1, words) for level, words in found] == wanted, text
    # The title of the file stays alone on its level.
    assert re.findall(r"(?m)^# (.*)$", text) == [COVER[0][1]] * 2
