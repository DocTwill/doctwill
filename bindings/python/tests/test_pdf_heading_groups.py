"""A spanning group in a PDF gives its name to the individual columns beneath it."""

import doctwill
import pytest
from test_pdf_paint import canvas


def groups(path, *, aside=False, data=False, rows=14):
    page = canvas(path)
    xs = [48, 160, 260, 360, 460, 560]
    top = 740
    height = 20
    values = [
        ["Parcelle" if aside else "", "Octobre", "", "Mars", ""],
        ["", "Pluie", "Vent", "Pluie", "Vent"],
        *[[f"Rang {i}", str(15 + i), str(33 + i), str(12 + i), str(20 + i)] for i in range(rows)],
    ]
    if data:
        values[1] = ["Lot A", "10", "56", "20", "33"]
    y = top
    for i, row in enumerate(values):
        page.line(xs[int(aside and i == 1)], y, xs[-1], y)
        for j, word in enumerate(row):
            if word:
                page.drawString(xs[j] + 4, y - 14, word)
        y -= height
    page.line(xs[0], y, xs[-1], y)
    for i, x in enumerate(xs):
        page.line(x, top - height if i in (2, 4) else top, x, y)
    page.save()
    return path


@pytest.mark.parametrize("aside", [False, True])
def test_a_header_divides_into_its_children(tmp_path, aside):
    path = groups(tmp_path / "rain.pdf", aside=aside, rows=28)
    doc = doctwill.load(path, include_table_cells=True)
    (table,) = doc.tables
    assert table["header_rows"] == [1, 2]
    assert table["headers"][1:3] == ["Octobre / Pluie", "Octobre / Vent"]
    tag = "td" if aside else "th"
    assert doc.content.count(f"<{tag}>Pluie</{tag}>") == 2 and doc.content.count("Octobre") == 1
    (item,) = doctwill.ingest(path)
    units = [u for p in item.chunks for u in p.units if "Rang " in u["excerpt"]]
    assert len(units) >= 2
    for u in units:
        assert "Octobre / Pluie" in u["text"] and "Mars / Vent" in u["text"]


def test_a_value_below_a_group_is_not_a_name(tmp_path):
    doc = doctwill.load(groups(tmp_path / "single.pdf", data=True))
    assert "<td>Lot A</td>" in doc.content and "<th>Lot A</th>" not in doc.content


def test_large_groups_repeat_the_parent_only_when_the_line_breaks():
    from doctwill._merged import chunk_html
    from doctwill._native import count_tokens
    from doctwill._units import UNIT

    name = "Observed quantity for each district during the second calendar quarter after the revision"
    periods = [f"Period {i} revised annual mean and projected demand" for i in range(36)]
    table = [
        "<table>",
        f'<tr><th></th><th colspan="{len(periods)}">{name}</th></tr>',
        "<tr><th>District</th>" + "".join(f"<th>{v}</th>" for v in periods) + "</tr>",
        "<tr><td>Orne</td>" + "".join(f"<td>{n}</td>" for n in range(len(periods))) + "</tr>",
        "</table>",
    ]
    data = [
        line
        for part in chunk_html(table, "", 4096, count_tokens)
        for line in part.splitlines()
        if "R3C" in line
    ]
    assert len(data) > 1
    assert all(count_tokens(line) <= UNIT and line.count(name) == 1 for line in data)
    for n, child in enumerate(periods):
        assert sum(f"{child} R3C{n + 2}={n}" in line for line in data) == 1


def emphasized(path, offset, *, detached=False, ruled=False):
    page = canvas(path)
    page.setFont("Helvetica", 10)
    for middle, name in [(190, "Division"), (350, "Offices")]:
        page.drawCentredString(middle + offset, 720, name)
        if ruled:
            page.line(middle - 39, 716, middle + 28, 716)
    ends = [165, 205, 234, 325, 365, 394]
    if detached:
        ends[2] += 25
        ends[5] += 25
    headers = ["Type", "Cost", "Rate", "Code", "Time", "Tax"]
    for row, label in enumerate(["Area", "Orange", "Green", "Blue", "Yellow", "Purple", "Black"]):
        y = 704 - row * 15
        page.drawString(72, y, label)
        for i, x in enumerate(ends):
            value = headers[i] if row == 0 else str(row * 31 + i + 1)
            page.drawCentredString(x, y, value)
    page.save()
    return doctwill.load(path, include_table_cells=True)


@pytest.mark.parametrize("offset", [0, 3, 6])
def test_a_group_names_its_closer_last_child(tmp_path, offset):
    doc = emphasized(tmp_path / "heads.pdf", offset)
    (table,) = doc.tables
    assert table["headers"] == [
        "Area",
        "Division / Type",
        "Division / Cost",
        "Division / Rate",
        "Offices / Code",
        "Offices / Time",
        "Offices / Tax",
    ], doc.content
    assert doc.content.count('colspan="3"') == 2
    (item,) = doctwill.ingest(tmp_path / "heads.pdf")
    assert any(
        "Division / Rate" in unit["text"] and "Offices / Tax" in unit["text"]
        for chunk in item.chunks
        for unit in chunk.units
    )


@pytest.mark.parametrize("detached,ruled", [(True, False), (False, True)])
def test_a_separate_or_excluded_column_keeps_its_own_heading(tmp_path, detached, ruled):
    doc = emphasized(tmp_path / "heads.pdf", 0, detached=detached, ruled=ruled)
    (table,) = doc.tables
    assert table["headers"][3::3] == ["Rate", "Tax"], doc.content
    assert doc.content.count('colspan="2"') == 2
