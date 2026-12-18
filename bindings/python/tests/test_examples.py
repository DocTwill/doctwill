"""The two example files of the README give the passages that the README quotes from them."""

import importlib.util
from pathlib import Path

import doctwill
import pytest

SCRIPT = Path(__file__).resolve().parents[3] / "examples" / "make_examples.py"
spec = importlib.util.spec_from_file_location("make_examples", SCRIPT)
make_examples = importlib.util.module_from_spec(spec)
spec.loader.exec_module(make_examples)

WORKBOOK = """\
Stock!A4:F7 › Spare parts, pump station 3
Part | Description | Shelf | On hand | Minimum | To order
P-100 | Shaft seal 40 mm | A2 | 12 | 20 | 8
…

Stock › Spare parts, pump station 3 › Formulas
To order (F4:F7: P-100, P-200, P-300, P-400) = largest of 0 and (Minimum (column E) − On hand (column D))
F4: =MAX(0,E4-D4) → 8, from E4 = 20, D4 = 12
F7: =MAX(0,E7-D7) → 4

Macro Purchasing.CreateOrder (lines 1–9) · sub
Starts when you click the button “Create order” at H3 on sheet Stock
• for each iteration, reads column F of sheet Stock, in a row found at run time (line 5)
• if the condition holds during the loop, calls AddLine (line 5)
…
• writes to Order!B2 (line 7)
• shows a message “The order is ready. Check it before you send it.” (line 8)
"""
DRAWING = """\
Layout Model block placements: GATE_VALVE: 3.
…
Block GATE_VALVE
TAG = V-101
SIZE = DN80
…
Table drawn with lines: 4 rows, 3 columns.
| VALVE | SIZE | SERVES |
| --- | --- | --- |
| V-101 | DN80 | PUMP 1 SUCTION |
…
"""


@pytest.mark.parametrize(
    ("name", "write", "quote"),
    [
        ("plant.xlsm", make_examples.workbook, WORKBOOK),
        ("pump-room.dxf", make_examples.drawing, DRAWING),
    ],
)
def test_the_quoted_lines_stand_in_the_passages_in_this_order(tmp_path, name, write, quote):
    write(tmp_path / name)
    chunks = doctwill.convert(tmp_path / name, to="chunks")
    lines = [line for chunk in chunks for line in chunk["text"].splitlines()]
    place = 0
    for line in quote.splitlines():
        if line and line != "…":
            assert line in lines[place:], f"{line!r} is missing after line {place} of {lines}"
            place = lines.index(line, place) + 1
