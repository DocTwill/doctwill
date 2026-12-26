"""Preserve distinct records below a form label."""

from itertools import pairwise

import doctwill
import pytest
from test_pdf_paint import canvas


def list_values(path, values, *, layout="names", pitch=12):
    p = canvas(path)
    p.setFont("Helvetica", 10)
    labels = [(72, 713, "Meeting:"), (72, 680, "Participants:"), (72, 565, "Apologies:"), (72, 520, "Chair:")]
    data = (
        [(194, 713, "Annual regional meeting")]
        + [(194, 680 - i * pitch, s) for i, s in enumerate(values)]
        + [(194, 565, "Robin Field"), (194, 520, "Danielle Bay")]
    )
    records = (
        labels + data
        if layout == "names"
        else data + labels
        if layout == "values"
        else sorted(labels + data, key=lambda r: (-r[1], r[0]))
    )
    for x, y, text in records:
        p.drawString(x, y, text)
    p.save()
    return doctwill.load(path).content


@pytest.mark.parametrize("layout", ["names", "values", "row"])
@pytest.mark.parametrize(
    "entries",
    [
        ["Lydia Ann Peters-Montgomery", "Gail Blue", "Peter Harrison", "Leo Green"],
        ["32 Longmeadow Road", "7 Pine Avenue", "18 Marsh Street"],
        [
            "Claire White, coordinator of summer maintenance (online)",
            "Ada Brown, editor",
            "Leo Frost, purchasing",
            "Dana May, manager",
        ],
        [
            "32 Longmeadow Road, North Shore Industrial District",
            "7 Pine Avenue, Cedar",
            "18 Marsh Street, East",
        ],
    ],
)
def test_parallel_records_keep_their_breaks(tmp_path, layout, entries):
    text = list_values(tmp_path / "roster.pdf", entries, layout=layout)
    for a, b in pairwise(entries):
        assert text.count(a) == 1 and text.count(b) == 1, text
        assert "\n" in text[text.index(a) + len(a) : text.index(b)], text
    assert text.index("Participants") < text.index(entries[0]) < text.index("Apologies")


def test_continuous_prose_still_wraps_under_a_label(tmp_path):
    phrases = [
        "The committee expects annual expenses to be lower",
        "than projected because the supplier reduced rates.",
        "Future purchases will use the negotiated rates.",
    ]
    text = list_values(tmp_path / "summary.pdf", phrases)
    assert phrases[0] + " " + phrases[1] in text, text


@pytest.mark.parametrize("before", [False, True])
@pytest.mark.parametrize("offset", [0, 6])
def test_one_date_beside_a_two_line_label_belongs_to_that_label(tmp_path, before, offset):
    from test_pdf_paint import rows

    path = tmp_path / "date.pdf"
    page = canvas(path)
    page.setFont("Helvetica", 10)
    labels = [
        (72, 705, "Location:"),
        (72, 677, "Authorization"),
        (72, 665, "date:"),
        (72, 625, "Approval:"),
        (72, 590, "Notes:"),
    ]
    values = [
        (210, 705, "Western center"),
        (210, 677 - offset, "04/03/2025"),
        (210, 625, "Accepted"),
        (210, 590, "Public record"),
    ]
    for x, y, word in labels + values if before else values + labels:
        page.drawString(x, y, word)
    page.save()
    doc = doctwill.load(path)
    assert rows(doc.content) == [
        ["Location:", "Western center"],
        ["Authorization date:", "04/03/2025"],
        ["Approval:", "Accepted"],
        ["Notes:", "Public record"],
    ]
