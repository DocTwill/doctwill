"""Empty worksheet templates can have a short label and value above the column groups."""

import doctwill
import pytest
from test_merged_sheets import book


@pytest.mark.parametrize("above", [[], [["Owner", "Logistics"]], [["Title"], ["Version", "Draft"]]])
@pytest.mark.parametrize("heads", [0, 4])
def test_grouped_names_after_short_fields(tmp_path, above, heads):
    top = len(above) + 1
    rows = above + [
        [None, "Arrival", None, "Departure", None],
        ["Route", "Time", "Pier", "Time", "Pier"],
    ]
    path = book(tmp_path / "template.xlsx", rows, [f"B{top}:C{top}", f"D{top}:E{top}"], heads=heads)
    (doc,) = doctwill.ingest(path)
    text = "\n".join(chunk["text"] for chunk in doc.chunks)
    assert "Route | Arrival Time | Arrival Pier | Departure Time | Departure Pier" in text, text
    for row in above:
        assert all(word in text for word in row)
