"""PDF rows in which the label, leaders and amounts share one text run."""

import doctwill
import pytest
from test_pdf_grow import dotted
from test_pdf_paint import canvas, rows


def leaders(path, *, count=3, varying=False, mixed="none", prose=False):
    p = canvas(path)
    p.setFont("Helvetica", 10)
    records = []
    for i, name in enumerate(["Initial fee", "Bookings", "Street permits", "Membership", "Supply Co."]):
        label = dotted(name, 320 if not varying else 320 - 15 * i)
        values = [f"${42 + i}.45", f"${23 + i}.20", f"${10 + i}.45"][:count]
        if prose:
            values[-1] = "pending"
        y = 710 - 16 * i
        if (mixed == "alternate" and i % 2 == 0) or (mixed == "one" and i != 3):
            p.drawString(72, y, label)
            for c, v in enumerate(values):
                p.drawString(323 + c * 33, y, v)
        else:
            p.drawString(72, y, " ".join([label, *values]))
        records.append([name, *values])
    p.save()
    return doctwill.load(path), records


@pytest.mark.parametrize("count", [2, 3])
@pytest.mark.parametrize("mixed", ["none", "alternate", "one"])
def test_leader_and_several_amounts_in_one_run(tmp_path, count, mixed):
    doc, expected = leaders(tmp_path / "account.pdf", count=count, mixed=mixed)
    assert rows(doc.content) == expected, doc.content
    (table,) = doc.tables
    assert table["rows"] == len(expected) and table["columns"] == count + 1


@pytest.mark.parametrize("opts", [{"count": 1}, {"prose": True}, {"varying": True}])
def test_leaders_need_measurements_in_columns(tmp_path, opts):
    doc, expected = leaders(tmp_path / "list.pdf", **opts)
    assert not rows(doc.content), doc.content
    assert all(c in doc.content for row in expected for c in row)


def test_amounts_of_different_widths_share_the_same_leading_edge(tmp_path):
    path = tmp_path / "costs.pdf"
    p = canvas(path)
    p.setFont("Helvetica", 10)
    prices = [
        ["First phase", "$3.40", "$18.30"],
        ["Construction", "$124.19", "$209.75"],
        ["Review", "$7.61", "$14.95"],
        ["Delivery", "$139.47", "$168.19"],
    ]
    for i, (name, a, b) in enumerate(prices):
        p.drawString(72, 704 - 16 * i, " ".join([dotted(name, 315), a, b]))
    p.save()
    assert rows(doctwill.load(path).content) == prices
