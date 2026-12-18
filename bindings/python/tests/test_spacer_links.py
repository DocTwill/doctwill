"""A visual spacer must not silently sever formulas or join independent data."""

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def book(path, expr, *, hidden=False, missing=(), label_at=None, anchor=False):
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet("Costs")
        s.write_row("A1", ["SKU", "Sales", "Units", None, "Price", "Balance"])
        if hidden:
            s.set_column("D:D", None, None, {"hidden": True})
        for n in range(2, 9):
            s.write_row(f"A{n}", [f"L-{n}", n * 2, n])
            if n == label_at:
                s.write(f"E{n}", "Other team")
            elif n not in missing:
                s.write_formula(f"E{n}", expr.format(n), None, 2)
            s.write(f"F{n}", 3000 + n)
        if anchor:
            s.set_row(5, None, None, {"hidden": True})
        wb.add_worksheet("Lookup").write("B2", 42)


def test_repeat_calculation_keeps_original_offsets_and_owner(tmp_path):
    f = tmp_path / "items.xlsx"
    book(f, '=IF(C{0}=0,"n/a",$B{0}/C{0})')
    d = doctwill.load(f, include_table_cells=True)
    assert d.tables[0]["range"] == "A1:F8"
    assert any("L-7" in line and "3007" in line for line in d.content.splitlines())
    (group,) = d.metadata["linked_row_spacers"]
    assert group["rows"] == [2, 3, 4, 5, 6, 7, 8]
    (doc,) = doctwill.ingest(f)
    # The rows share a passage, and each balance stands on one line with its own label.
    (packet,) = [p for p in doc.chunks if p["kind"] == "row" and "3007" in p["text"]]
    (line,) = [line for line in packet["text"].splitlines() if "3007" in line]
    assert "L-7" in line and "L-8" not in line
    cells = {c["cell"]: c for c in packet["data"]["cells"]}
    assert (cells["A7"]["value"], cells["F7"]["value"], cells["F7"]["field"]) == ("L-7", "3007", "Balance")


@pytest.mark.parametrize(
    ("formula", "options"),
    [
        ("=Lookup!B{0}", {}),
        ('=INDIRECT("B{0}")', {}),
        ("=$B$2", {}),
        ("=B{0}/C{0}", {"hidden": True}),
        ("=B{0}/C{0}", {"missing": (4, 5, 6, 7, 8)}),
        ("=B{0}/C{0}", {"label_at": 5}),
        ('=IF(1,"B{0}","")', {}),
    ],
)
def test_no_invented_link(tmp_path, formula, options):
    f = tmp_path / "neg.xlsx"
    book(f, formula, **options)
    d = doctwill.load(f)
    assert not d.metadata.get("linked_row_spacers")
    # Values without labels of their own stay in the rows of the labels at their left all the same
    apart = "label_at" in options
    assert [t["range"] for t in d.tables[:-1]] == (["A1:C8", "E1:F8"] if apart else ["A1:F8"])
    (doc,) = doctwill.ingest(f)
    assert not any(v["signal"] == "row_label" for p in doc.chunks for v in p.get("context_nodes", []))


def test_hidden_row_stays_out_of_a_linked_table(tmp_path):
    f = tmp_path / "hidden.xlsx"
    book(f, "=B{0}/C{0}", anchor=True)
    d = doctwill.load(f)
    # A hidden row with data lies inside its table, as in a filtered list
    assert [t["range"] for t in d.tables] == ["A1:F8", "B2:B2"]
    assert "L-6" not in d.content and "3006" not in d.content
    assert d.metadata["linked_row_spacers"][0]["rows"] == [2, 3, 4, 5, 7, 8]
    assert all(6 not in r["rows"] for r in d.metadata["linked_row_spacers"])


@pytest.mark.parametrize("same, filtered", [(True, False), (False, False), (True, True)])
def test_multiple_spacers_only_with_repeated_shared_pivot(tmp_path, same, filtered):
    path = tmp_path / "metrics.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet("Metrics")
        s.write_row("A1", ["Site", None, "Sent", "Processed", None, "Returned", None, "Pending"])
        for n in range(2, 8):
            s.write(f"A{n}", f"Site-{n}")
            for col, name in zip("CDFH", ["Sent", "Processed", "Returned", "Pending"], strict=True):
                anchor = "$F$1" if same or col in "CD" else "$G$1"
                suffix = ',"Region","West"' if filtered and col in "FH" else ""
                s.write_formula(
                    f"{col}{n}", f"""=GETPIVOTDATA("{name}",'Pivot View'!{anchor}{suffix})""", None, 1700 + n
                )
        wb.add_worksheet("Pivot View")
    doc = doctwill.load(path)
    ranges = [v["range"] for v in doc.tables if v["source"]["sheet"] == "Metrics"]
    if same and not filtered:
        assert ranges == ["A1:H7"]
        assert len(doc.metadata["linked_row_spacers"]) == 3
    else:
        assert "A1:H7" not in ranges


def test_distinct_text_label_restarts_adjacent_pivot_panel(tmp_path):
    path = tmp_path / "independent.xlsx"
    with writer.Workbook(path) as wb:
        s = wb.add_worksheet()
        s.write_row(0, 0, ["Plant", "Units", None, "Plant", "Units"])
        for n in range(2, 8):
            s.write("A" + str(n), "West")
            s.write("D" + str(n), "East")
            for col in "BE":
                s.write_formula(col + str(n), '=GETPIVOTDATA("Count",Pivot!$C$5)', None, n)
    doc = doctwill.load(path)
    assert [t["range"] for t in doc.tables] == ["A1:B7", "D1:E7"]
    assert "linked_row_spacers" not in doc.metadata
