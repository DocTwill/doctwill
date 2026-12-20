"""Parallel records in columns whose outer boundaries are only horizontal."""

import doctwill
from test_pdf_paint import canvas, rows


def summary(path, *, shift=0, notes=False):
    page = canvas(path)
    xs = [61, 249, 370, 475]
    for y in [735, 713, 573]:
        page.line(50, y, 545, y)
    page.setFont("Times-Bold", 11)
    for i, word in enumerate(["Stad", "Aantal", "Maximum", "Afstand"]):
        page.drawString(xs[i], 720, word)
    page.setFont("Times-Roman", 11)
    for i, name in enumerate(["Delft", "Leiden", "Alkmaar", "Utrecht", "Haarlem"]):
        for x, word in zip(xs, [name, str(51 + i), str(210 + i), str(132 + i)]):
            page.drawString(x, 700 - 19 * i, word)
    page.setFont("Times-Bold", 11)
    page.drawString(xs[0], 602, "Som")
    page.drawString(xs[0], 584, "Gemiddelde")
    page.drawString(xs[1], 602, "265")
    page.drawString(xs[1], 584 + shift, "53" if not notes else "per jaar")
    page.drawString(xs[2], 602, "214")
    page.save()
    return path


def test_parallel_summaries_are_independent_records(tmp_path):
    path = summary(tmp_path / "figures.pdf")
    doc = doctwill.load(path, include_table_cells=True)
    assert rows(doc.content)[-2:] == [["Som", "265", "214", ""], ["Gemiddelde", "53", "", ""]]
    (table,) = doc.tables
    assert table["rows"] == 8
    assert table["cells"][-1]["column"] == 2
    (result,) = doctwill.ingest(path)
    assert any(
        "Aantal" in u["text"] and "Gemiddelde | 53" in u["excerpt"] for c in result.chunks for u in c.units
    )


def test_line_ends_in_the_same_box_need_the_same_baselines_and_values(tmp_path):
    for i, opts in enumerate([{"shift": 6}, {"notes": True}]):
        result = doctwill.load(summary(tmp_path / f"wrap{i}.pdf", **opts))
        assert rows(result.content)[-1][0] == "Som Gemiddelde"
