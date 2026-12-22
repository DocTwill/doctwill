"""Generated PDFs: the names of a table part on a page without a header of its own."""

import doctwill
import pytest
from doctwill import structure
from doctwill.layout import DocumentGraph

H = 792


def canvas(path):
    return pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, H), invariant=1)


def write(page, x, top, lines, font="Helvetica", size=10.0, step=12.0, middle=None):
    """Draw lines with their top `top` points below the top of the page, centered on `middle` if given."""
    for line in lines:
        left = middle - page.stringWidth(line, font, size) / 2 if middle else x
        page.setFont(font, size)
        page.drawString(left, H - top - size, line)
        top += step
    return top


def grid(
    page, rows, x, top, widths, header=1, spans=(), height=18.0, font="Helvetica", bold="Helvetica-Bold"
):
    """Draw a ruled table whose first `header` rows are bold; return where it ends."""
    from reportlab.lib import colors
    from reportlab.platypus import Table, TableStyle

    table = Table(rows, colWidths=widths, rowHeights=height)
    style = [("GRID", (0, 0), (-1, -1), 0.8, colors.black), ("FONT", (0, 0), (-1, -1), font, 9)]
    if header:
        style.append(("FONT", (0, 0), (-1, header - 1), bold, 9))
    style += [("SPAN", a, b) for a, b in spans]
    table.setStyle(TableStyle(style))
    _, h = table.wrap(500, 760)
    table.drawOn(page, x, H - top - h)
    return top + h


EVENT = ["Event type", "Patrons", "Officer ratio", "Tasking"]
REGION = ["Region", "Stations", "Staff ratio", "Open"]


def events(path, names=None):
    """A table that runs to the foot of page 1 and rows with as many columns at the top of page 2, under bold
    `names` if given: its own header again, or that of a new table. Page 2 sets its columns a little differently,
    as a page laid out on its own does."""
    page = canvas(path)
    write(page, 60, 40, ["Guide to police numbers"], "Helvetica-Bold", 11)
    rows = [EVENT] + [
        [f"Event {n}", f"Over {250 * (n + 1)}", f"1:{500 + 50 * n}", "Yes" if n % 2 else "No"]
        for n in range(34)
    ]
    grid(page, rows, 60, 70, [150, 100, 110, 90])
    page.showPage()
    later = [[f"Later event {n}", f"Over {100 * (n + 1)}", f"1:{900 + 10 * n}", "No"] for n in range(8)]
    grid(page, ([names] if names else []) + later, 60, 50, [156, 100, 104, 90], header=1 if names else 0)
    write(page, 60, 300, ["All events are subject to varying demographics and locations."])
    page.showPage()
    page.save()


def test_part_without_a_header_repeats_the_names_of_the_part_before(tmp_path):
    path = tmp_path / "events.pdf"
    events(path)
    doc = doctwill.load(path)
    (part,) = [p for p in doc.metadata["table_parts"] if p["page"] == 2]
    assert part["inherited"]
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Later event" in c["text"]]
    assert len(later) > 1
    for text in later:
        assert "| Event type | Patrons | Officer ratio | Tasking |" in text
    # The first row of the part is data: it stands once, in its place, and heads no passage.
    assert sum("Later event 0 " in t for t in later) == 1
    assert sum(t.count("Event type") for t in later) == len(later)


def test_part_that_prints_its_header_again_shows_it_once(tmp_path):
    path = tmp_path / "events.pdf"
    events(path, EVENT)
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Later event" in c["text"]]
    assert later and all(t.count("Event type") == 1 for t in later)
    assert sum("Later event 0 " in t for t in later) == 1


def test_part_that_prints_other_names_keeps_them(tmp_path):
    # A new table with as many columns can begin on the next page without a title; the reader may link it.
    path = tmp_path / "events.pdf"
    events(path, REGION)
    doc = doctwill.load(path)
    assert not [p for p in doc.metadata.get("table_parts", []) if p["page"] == 2 and p["inherited"]]
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Later event" in c["text"]]
    assert len(later) > 1
    for text in later:
        assert "| Region | Stations | Staff ratio | Open |" in text
        assert "Event type" not in text


GAUGE = [["Station", "Sensor", "Rainfall", "", "Runoff"], ["", "", "Spring mm", "Autumn mm", "Peak m3/s"]]
BASIN = [["Basin", "Gauge", "Snow", "", "Melt"], ["", "", "Winter cm", "Spring cm", "Peak m3/s"]]
HEAD_SPANS = [((0, 0), (0, 1)), ((1, 0), (1, 1)), ((2, 0), (3, 0))]


def gauges(path, names=None):
    """Merged header cells over a table whose rows of two lines run on to page 2, where bold `names` of two rows
    stand above them if given: the same header again, or that of a new table."""
    page = canvas(path)
    head = GAUGE
    spans = list(HEAD_SPANS)
    body = []
    for n in range(15):
        body += [[f"Ridge {n}", "North", f"{40 + n}.5", f"{60 + n}.1", f"{n}.25"]]
        body += [["", "South", f"{41 + n}.5", f"{61 + n}.1", f"{n}.75"]]
        spans.append(((0, 2 + 2 * n), (0, 3 + 2 * n)))
    grid(page, head + body, 60, 40, [110, 70, 80, 80, 80], header=2, spans=spans, height=22)
    page.showPage()
    body, spans = (list(names) if names else []), (list(HEAD_SPANS) if names else [])
    for n in range(4):
        at = len(body)
        body += [[f"Valley {n}", "East", f"{70 + n}.5", f"{90 + n}.1", f"{n}.35"]]
        body += [["", "West", f"{71 + n}.5", f"{91 + n}.1", f"{n}.95"]]
        spans.append(((0, at), (0, at + 1)))
    grid(page, body, 60, 50, [110, 70, 80, 80, 80], header=2 if names else 0, spans=spans, height=22)
    page.showPage()
    page.save()


GAUGE_NAMES = "| Station | Sensor | Rainfall / Spring mm | Rainfall / Autumn mm | Runoff / Peak m3/s |"


def test_merged_part_without_a_header_names_its_cells_from_the_part_before(tmp_path):
    path = tmp_path / "gauges.pdf"
    gauges(path)
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Valley" in c["text"]]
    assert later
    for text in later:
        assert GAUGE_NAMES in text
    # The first row of the part is data and names no column: it stands once.
    assert sum(text.count("| Valley 0 | East | 70.5 |") for text in later) == 1


def test_merged_part_that_prints_its_header_again_keeps_it(tmp_path):
    path = tmp_path / "gauges.pdf"
    gauges(path, GAUGE)
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Valley" in c["text"]]
    assert later and all(t.count(GAUGE_NAMES) == 1 for t in later)


def test_merged_part_that_prints_other_names_keeps_them(tmp_path):
    path = tmp_path / "gauges.pdf"
    gauges(path, BASIN)
    (packet,) = doctwill.ingest(path, chunk_size=120)
    later = [c["text"] for c in packet.chunks if "Valley" in c["text"]]
    assert later
    for text in later:
        assert "| Basin | Gauge | Snow / Winter cm | Snow / Spring cm | Melt / Peak m3/s |" in text
        assert "Rainfall" not in text


def parts(earlier, later, inherited=True):
    graph = DocumentGraph("made.pdf", "d")
    first = graph.add("table", earlier, {"type": "page", "page": 1})
    second = graph.add("table", later, {"type": "page", "page": 2})
    graph.link(second, "continues", first, signal="aligned_columns", inherited=inherited)
    return graph, second


@pytest.mark.parametrize(
    "later, inherited, expected",
    [
        ("| 4 | d |\n| --- | --- |\n| 5 | e |", True, "| Code | Name |"),
        # The reader found the header on this page: nothing to take over.
        ("| 4 | d |\n| --- | --- |\n| 5 | e |", False, None),
        # Not as many columns as the names.
        ("| 4 | d | x |\n| --- | --- | --- |\n| 5 | e | y |", True, None),
        # The part prints the same names again.
        ("| Code | Name |\n| --- | --- |\n| 5 | e |", True, None),
    ],
)
def test_names_are_taken_over_only_where_the_part_has_none(later, inherited, expected):
    graph, second = parts("| Code | Name |\n| --- | --- |\n| 1 | a |", later, inherited)
    found = structure.inherited_names(graph, {b.id: b for b in graph.blocks})
    assert found.get(second) == expected


HEAD = '<table>\n<tr><th rowspan="2">Site</th><th colspan="2">Depth</th></tr>\n<tr><td>Min</td><td>Max</td></tr>\n'


@pytest.mark.parametrize(
    "first, expected",
    [
        (
            '<tr><th rowspan="2">Pier</th><th>1.5</th><th>2.5</th></tr>\n<tr><td>1.0</td><td>3.0</td></tr>',
            True,
        ),
        ("<tr><th>Pier</th><th>1.5</th></tr>\n<tr><td>Dock</td><td>1.0</td></tr>", False),
        (
            '<tr><th rowspan="2">Site</th><th colspan="2">Depth</th></tr>\n<tr><td>Min</td><td>Max</td></tr>',
            False,
        ),
    ],
)
def test_merged_names_are_taken_over_only_where_the_part_has_none(first, expected):
    earlier = HEAD + "<tr><td>Quay</td><td>0.5</td><td>4.0</td></tr>\n</table>"
    graph, second = parts(earlier, "<table>\n" + first + "\n</table>")
    found = structure.inherited_names(graph, {b.id: b for b in graph.blocks})
    assert (found.get(second) == {1: ["Site"], 2: ["Depth", "Min"], 3: ["Depth", "Max"]}) is expected
    assert expected or second not in found


def test_a_merged_table_over_many_pages_reads_its_header_once(monkeypatch):
    from doctwill import _merged

    real, calls = _merged.header, []
    monkeypatch.setattr(_merged, "header", lambda lines: calls.append(1) or real(lines))
    graph = DocumentGraph("made.pdf", "d")
    head = HEAD + "<tr><td>Quay</td><td>0.5</td><td>4.0</td></tr>\n</table>"
    earlier = graph.add("table", head, {"type": "page", "page": 1})
    later = []
    for page in range(2, 302):
        rows = f'<tr><th rowspan="2">Pier {page}</th><th>1.5</th><th>2.5</th></tr>\n<tr><td>1.0</td><td>3.0</td></tr>'
        part = graph.add("table", "<table>\n" + rows + "\n</table>", {"type": "page", "page": page})
        graph.link(part, "continues", earlier, signal="aligned_columns", inherited=True)
        earlier = part
        later.append(part)
    found = structure.inherited_names(graph, {b.id: b for b in graph.blocks})
    assert all(found.get(part) == {1: ["Site"], 2: ["Depth", "Min"], 3: ["Depth", "Max"]} for part in later)
    assert len(calls) == 1
