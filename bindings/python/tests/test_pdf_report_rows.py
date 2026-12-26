"""Recurring baseline and spacing patterns in printouts, timetables and posters."""

import re
from collections import Counter

import doctwill
import pytest
from test_pdf_paint import canvas, lines, rows


def demo(path, kind, order, context=False, delta=0, *, marker=None):
    p = canvas(path)
    if context:
        lines(
            p,
            72,
            742,
            [
                "The conference committee published the following schedule for activities.",
                "Changes to these arrangements will be posted at the event.",
            ],
        )
    large = kind.startswith("poster")
    n = int(kind[6:]) if large else 10
    if kind.startswith("mono"):
        records = [
            [name, str(21 + 3 * i)]
            for i, name in enumerate(
                ["OLD FERRY", "NEW WHARF", "RED CLIFF", "TOP TRAIL", "MID LEVEL", "OAK GREEN"]
            )
        ]
        if kind == "mono1":
            p.setFont("Courier", 10)
            for i, row in enumerate(records):
                p.drawString(72, 650 - i * 15, "    ".join(row))
        else:
            runs = [(i, j) for i in range(len(records)) for j in range(3)]
            if order == "column":
                runs.sort(key=lambda a: a[1])
            for i, j in runs:
                p.setFont("Courier", 10)
                p.drawString([72, 96, 200][j], 650 - 15 * i, [*records[i][0].split(), records[i][1]][j])
    else:
        records = [
            [f"{day}, {i + 20}", f"{i + 11}:45", "to", f"{i + 13}:20 h"]
            for i, day in enumerate(["Monday", "Tuesday", "Wednesday", "Thursday", "Friday"])
        ]
        if large:
            records = [
                [name, f"{34 + i}", f"{516 - 12 * i}"]
                for i, name in enumerate(["North", "West", "East", "Centre", "South"])
            ]
        runs = [(i, j) for i in range(len(records)) for j in range(len(records[i]))]
        if order == "column":
            runs.sort(key=lambda a: a[1])
        for i, j in runs:
            p.setFont("Helvetica-Bold" if large and not j else "Helvetica", n if not j else 10)
            p.drawString(
                [72, 258, 359, 441][j], 650 - i * max(17, n * 1.6) + (delta if j else 0), records[i][j]
            )
    if marker is not None:
        p.setFont("Helvetica", 10)
        p.drawString(164, marker, "Margin 892")
    if context:
        lines(p, 72, 257, ["Please confirm the final figures before making any reservation."])
    p.save()
    return doctwill.load(path), records


@pytest.mark.parametrize(
    ("kind", "order", "context"),
    [
        ("mono1", "row", True),
        ("mono2", "row", True),
        ("mono2", "column", False),
        ("schedule", "row", False),
        ("schedule", "column", False),
        ("schedule", "column", True),
    ],
)
def test_printed_names_and_time_intervals_stay_in_their_own_rows(tmp_path, kind, order, context):
    doc, expected = demo(tmp_path / "periods.pdf", kind, order, context)
    assert rows(doc.content) == expected, doc.content


@pytest.mark.parametrize(("size", "delta"), [(16, 7), (24, 7), (24, 11), (32, 11)])
def test_a_display_label_aligned_with_the_middle_of_its_values_is_no_heading(tmp_path, size, delta):
    doc, expected = demo(tmp_path / "poster.pdf", f"poster{size}", "column", True, delta)
    assert rows(doc.content) == expected, doc.content
    assert all(doc.content.count(row[0]) == 1 for row in expected)


def test_two_ordinary_monospace_columns_keep_the_gap_between_them(tmp_path):
    path = tmp_path / "labels.pdf"
    p = canvas(path)
    p.setFont("Courier", 10)
    data = [
        [name, owner, str(42 + i)]
        for i, (name, owner) in enumerate(
            [("OLD", "SHORE"), ("NEW", "FIELD"), ("MID", "PARKS"), ("TOP", "WOODS")]
        )
    ]
    for i, row in enumerate(data):
        for x, word in zip((72, 110, 190), row, strict=True):
            p.drawString(x, 710 - 15 * i, word)
    p.save()
    assert rows(doctwill.load(path).content) == data


def test_day_and_month_abbreviations_are_still_separate_fields(tmp_path):
    path = tmp_path / "calendar.pdf"
    p = canvas(path)
    lines(
        p,
        72,
        742,
        ["The team provided this schedule in advance.", "Please confirm the dates before travelling."],
    )
    p.setFont("Courier", 10)
    days = ["MON", "TUE", "WED", "THU", "FRI"]
    months = ["MAR", "APR", "MAY", "JUN", "JUL"]
    data = [[day, month, str(i + 4)] for i, (day, month) in enumerate(zip(days, months, strict=True))]
    for i, row in enumerate(data):
        for x, value in zip([72, 96, 190], row, strict=True):
            p.drawString(x, 680 - i * 14, value)
    lines(p, 72, 426, ["Call the office to report any changes."])
    p.save()
    assert rows(doctwill.load(path).content) == data


@pytest.mark.parametrize(
    ("kind", "y"),
    [("schedule", 653), ("schedule", 579), ("poster24", 665), ("poster24", 492.4)],
)
@pytest.mark.parametrize("order", ["row", "column"])
def test_a_nearby_note_remains_visible_with_every_record(tmp_path, kind, y, order):
    # A small note between the first two columns has its own baseline.
    # Large labels on a poster make its top edge especially tall.
    doc, records = demo(
        tmp_path / "outside.pdf", kind, order, delta=7 if kind.startswith("poster") else 0, marker=y
    )
    printed = "Margin 892" + "".join(value for row in records for value in row)
    visible = re.sub(r"<[^>]+>", "", doc.content)
    assert Counter(c for c in visible if c.isalnum()) == Counter(c for c in printed if c.isalnum()), (
        doc.content
    )
