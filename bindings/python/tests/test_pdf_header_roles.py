"""A painted heading span by itself does not prove that the next line names the columns."""

import doctwill
import pytest
from test_pdf_paint import canvas


def grouped(path, heads, lines, *, extra=(), middle=()):
    width = len(lines[0])
    xs = [40 + 148 * j for j in range(width + 1)]
    page = canvas(path, (xs[-1] + 40, 540))
    top = 480
    for i in range(len(lines) + 2):
        page.line(xs[0], top - i * 22, xs[-1], top - i * 22)
    for j, x in enumerate(xs):
        skip = 2 if j in middle else int(j in heads or j in extra)
        page.line(x, top - 22 * skip, x, top - 22 * (len(lines) + 1))
    page.setFont("Helvetica-Bold", 9)
    for j, label in heads.items():
        page.drawString(xs[j - 1] + 4, top - 15, label)
    page.setFont("Helvetica", 9)
    for i, row in enumerate(lines, 1):
        for j, value in enumerate(row):
            if value:
                page.drawString(xs[j] + 4, top - 22 * i - 15, value)
    page.save()
    return path


@pytest.mark.parametrize(
    ("groups", "data"),
    [
        (
            {2: "Travel"},
            [
                ["A", "By rail?", "Often, rarely, never"],
                ["B", "By bike?", "Daily, sometimes, never"],
                ["C", "By car?", "Every day, once, never"],
            ],
        ),
        (
            {2: "Contacts", 4: "Schedule"},
            [
                ["A", "Code", "Menton", "Region", "Var"],
                ["B", "Name", "Rhône", "Location", "Lyon"],
                ["C", "Site", "Dijon", "Status", "Active"],
            ],
        ),
        (
            {2: "First term", 4: "Second term"},
            [
                ["Mon", "Gym", "35 min", "Art", "40 min"],
                ["Tue", "Music", "25 min", "Math", "35 min"],
                ["Wed", "Math", "30 min", "Gym", "30 min"],
            ],
        ),
        ({2: "Purchases"}, [["I", "X-72", "28 CHF"], ["II", "Y-32", "37 CHF"], ["Subtotal", "", "65 CHF"]]),
        (
            {2: "North", 4: "South"},
            [
                ["Site", "Cost", "Cap", "Transport", "14 EUR"],
                ["A", "23", "43", "Freight", "12 EUR"],
                ["B", "41", "53", "Fuel", "10 EUR"],
            ],
        ),
        (
            {2: "Readings"},
            [["Ref-01", "Depth", "Normal"], ["Ref-02", "Width", "Low"], ["Ref-03", "Spillway", "Normal"]],
        ),
    ],
    ids=["choices", "pairs", "durations", "ledger", "mixed-panels", "serials"],
)
def test_the_first_item_is_another_record(tmp_path, groups, data):
    path = grouped(tmp_path / "roles.pdf", groups, data)
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    assert table["rows"] == len(data) + 1
    assert "<td>" in doc.content.splitlines()[2]


@pytest.mark.parametrize(
    "first",
    [
        ["Delta", "n/a", "n/a", "none", "none"],
        ["Delta", "sur demande", "sur demande", "Est", "Ouest"],
        ["Delta", "Est", "Ouest", "sur demande", "sur demande"],
    ],
)
def test_identical_values_within_a_group_are_not_column_names(tmp_path, first):
    lines = [first, ["Port", "8", "13", "21", "34"], ["Pont", "5", "12", "17", "11"]]
    path = grouped(tmp_path / "missing.pdf", {2: "Surface", 4: "Volume"}, lines)
    doc = doctwill.load(path, include_table_cells=True)
    assert "<td>Delta</td>" in doc.content
    assert [c["text"] for c in doc.tables[0]["cells"] if c["row"] == 2] == first
    (item,) = doctwill.ingest(path)
    assert all(
        "sur demande R3" not in u["text"] and "n/a R3" not in u["text"] for p in item.chunks for u in p.units
    )


def test_sibling_names_can_repeat_under_a_different_parent(tmp_path):
    lines = [
        ["Site", "2024", "2025", "2024", "2025"],
        ["Port", "8", "13", "21", "34"],
        ["Pont", "5", "12", "17", "11"],
    ]
    path = grouped(tmp_path / "periods.pdf", {2: "Surface", 4: "Volume"}, lines)
    doc = doctwill.load(path)
    assert doc.content.count("<th>2024</th>") == 2
    (item,) = doctwill.ingest(path)
    assert any(
        "Surface / 2024" in u["text"] and "Volume / 2024" in u["text"] for p in item.chunks for u in p.units
    )


def test_a_measure_and_its_share_can_repeat_under_one_parent(tmp_path):
    lines = [
        ["Port", "Tonnage", "Part", "Valeur", "Part"],
        ["Caen", "30", "30%", "2", "20%"],
        ["Rouen", "70", "70%", "8", "80%"],
    ]
    path = grouped(tmp_path / "shares.pdf", {2: "Fret"}, lines, extra=(3, 4))
    doc = doctwill.load(path)
    assert doc.content.count("<th>Part</th>") == 2
    (item,) = doctwill.ingest(path)
    assert any(
        "Fret / Tonnage" in u["text"] and "Fret / Valeur" in u["text"] for p in item.chunks for u in p.units
    )


def test_a_third_tier_can_distinguish_identical_groups(tmp_path):
    lines = [
        ["", "Crédit", "", "Crédit", ""],
        ["Port", "Janvier", "Mars", "Juin", "Août"],
        ["Caen", "30", "31", "12", "28"],
        ["Rouen", "70", "21", "18", "81"],
    ]
    path = grouped(tmp_path / "months.pdf", {2: "Fret"}, lines, extra=(3,), middle=(2, 4))
    doc = doctwill.load(path)
    assert doc.tables[0]["header_rows"] == [1, 2, 3]
    assert doc.content.count('<th colspan="2">Crédit</th>') == 2
    (item,) = doctwill.ingest(path)
    assert any(
        "Fret / Crédit / Janvier" in u["text"] and "Fret / Crédit / Juin" in u["text"]
        for p in item.chunks
        for u in p.units
    )
