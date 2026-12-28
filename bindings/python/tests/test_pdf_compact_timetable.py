"""An increasing sequence of times can identify tightly spaced agenda rows."""

import doctwill
import pytest
from reportlab.pdfgen.canvas import Canvas


def read(tmp_path, lines):
    path = tmp_path / "agenda.pdf"
    canvas = Canvas(str(path), invariant=1)
    canvas.setFont("Times-Roman", 11)
    for i, line in enumerate(lines):
        canvas.drawString(72, 740 - 13 * i, line)
    canvas.save()
    return [s for s in doctwill.load(path).content.splitlines() if s]


@pytest.mark.parametrize("sep", [":", "."])
def test_a_compact_timetable(tmp_path, sep):
    lines = [
        f"8{sep}45 Welcome and introduction",
        f"9{sep}00 Local transit policy",
        f"9{sep}35 Coffee and biscuits",
        f"10{sep}15 Open discussion",
    ]
    assert read(tmp_path, lines) == lines


def test_clock_times_in_a_report_do_not_force_a_break(tmp_path):
    lines = ["We left before the hour of", "9:15 and reached our destination at", "9:45 in the morning."]
    result = read(tmp_path, lines)
    assert " ".join(result) == " ".join(lines)
    assert any("destination at 9:45" in line for line in result)
