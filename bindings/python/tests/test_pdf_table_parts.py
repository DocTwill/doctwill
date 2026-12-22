"""Generated PDFs: tables that a page break divides, and neighbours that only look like it."""

import random
import re

import doctwill
import pytest
from doctwill import _pdf_tables
from doctwill.layout import Block

W, H = 612, 792
XS = (60, 240, 330, 420)


class Page:
    """Draw with y counted from the top of the page."""

    def __init__(self, canvas):
        self.canvas = canvas

    def text(self, x, y, value, size=9, font="Helvetica"):
        self.canvas.setFont(font, size)
        self.canvas.drawString(x, H - y, value)

    def rows(self, y, rows, xs=XS, step=14, size=9, font="Helvetica"):
        for row in rows:
            for x, value in zip(xs, row, strict=False):
                if value:
                    self.text(x, y, value, size, font)
            y += step
        return y

    def rule(self, y, x0=60, x1=480):
        self.canvas.line(x0, H - y, x1, H - y)

    def box(self, x, y, width, height):
        """A box can reach over the edge of the page, where the page cuts it."""
        self.canvas.rect(x, H - y - height, width, height)


def make(path, *pages, size=(W, H)):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=size, invariant=1)
    for draw in pages:
        draw(Page(canvas))
        canvas.showPage()
    canvas.save()
    return path


def parts(path):
    return doctwill.load(path).metadata.get("table_parts", [])


def edges(path):
    graph = doctwill.read_layout(path)
    nodes = {b.id: b for b in graph.blocks}
    return [
        (edge, nodes[edge["target"]], nodes[edge["source"]])
        for edge in graph.relations
        if edge["type"] == "continues"
    ]


def link(path):
    """The only link of a document, on the second page, and the two blocks it joins."""
    (part,) = parts(path)
    assert (part["previous"], part["page"]) == (1, 2)
    assert len(set(part["evidence"])) >= 2
    ((edge, last, first),) = edges(path)
    assert (last.source["page"], first.source["page"]) == (1, 2)
    assert edge["signal"] == part["signal"]
    return part, last, first


def unlinked(path):
    assert parts(path) == []
    assert edges(path) == []


PROSE = [
    "The committee met four times during the year and reviewed the results of each",
    "programme with the regional teams. It noted steady progress in the north and",
    "asked for a further report on the delays that were seen in the coastal area.",
    "Members agreed that the new schedule gives the teams enough time to prepare.",
]


def prose(page, y, lines=PROSE, x=60, size=9):
    for n, line in enumerate(lines):
        page.text(x, y + 12 * n, line, size)
    return y + 12 * len(lines)


def site(n, tag="Site"):
    return (f"{tag} {n}", str(20 + 3 * n), str(411 + 7 * n), f"{n % 7}.{n % 9}")


# The author's words


def test_number_and_notice_join_parts_whose_columns_moved(tmp_path):
    header = ("Region", "Visits", "Tests", "Rate")

    def first(page):
        prose(page, 60)
        page.text(60, 560, "Table 4. Visits and tests by region")
        page.rule(566)
        page.rows(578, [header], font="Helvetica-Bold")
        page.rule(582)
        page.rows(594, [site(n) for n in range(10)])

    def second(page):
        page.text(60, 60, "Table 4 (continued)")
        page.rule(66)
        page.rows(78, [site(n) for n in range(10, 16)], xs=(60, 220, 300, 400))
        page.rule(152)
        prose(page, 190)

    path = make(tmp_path / "moved.pdf", first, second)
    part, _, _ = link(path)
    assert part["signal"] == "numbered_caption"
    assert part["caption"] == "Table 4. Visits and tests by region"
    assert part["header"] == "Region | Visits | Tests | Rate"
    assert part["inherited"] and part["header_page"] == 1
    assert "Site 9" in part["last_rows"] and "Site 10" in part["first_rows"]
    # The prose below the table belongs to neither box.
    assert part["box"][1] < 78 < part["box"][3] < 160
    chunks = doctwill.read_layout(path).chunks(400, graph_aided=True)
    (hit,) = [c for c in chunks if "Site 12" in c.text]
    titles = [ref["title"] for ref in hit.context_nodes if ref["signal"] == "continues"]
    assert titles == ["Table 4. Visits and tests by region · Region | Visits | Tests | Rate"]


@pytest.mark.parametrize(
    "caption",
    ["Table 5 (continued)", "Table 4. Staff by region"],
)
def test_other_number_or_title_is_no_continuation(tmp_path, caption):
    def first(page):
        page.text(60, 560, "Table 4. Visits and tests by region")
        page.rows(578, [site(n) for n in range(10)])

    def second(page):
        page.text(60, 60, caption)
        page.rows(78, [site(n, "Team") for n in range(6)], xs=(60, 200, 280, 380))

    unlinked(make(tmp_path / "other.pdf", first, second))


def test_notice_without_a_number_needs_the_same_columns(tmp_path):
    def first(page):
        page.rows(560, [site(n)[:2] for n in range(12)])

    def second(xs):
        def draw(page):
            page.text(60, 60, "(Continued)")
            page.rows(78, [site(n)[:2] for n in range(12, 18)], xs=xs)

        return draw

    part, _, _ = link(make(tmp_path / "same.pdf", first, second(XS)))
    assert part["signal"] == "continued_notice"
    assert part["caption"] is None
    unlinked(make(tmp_path / "different.pdf", first, second((90, 450))))


@pytest.mark.parametrize(
    "end,joined", [("nördlichen Bezirk (Fortsetzung)", True), ("südlichen Bezirk", False)]
)
def test_caption_of_two_lines_can_end_with_the_notice(tmp_path, end, joined):
    def first(page):
        page.text(60, 480, "Tabelle 5. Besuche je Ort und Monat im nördlichen Bezirk")
        page.rows(500, [("Ort", "Besuche", "Proben", "Anteil")], font="Helvetica-Bold")
        page.rows(516, [site(n, "Ort") for n in range(14)])

    def second(page):
        page.text(60, 60, "Tabelle 5. Besuche je Ort und Monat im")
        page.text(60, 71, end)
        page.rows(90, [site(n, "Ort") for n in range(14, 30)], xs=(60, 220, 300, 400))

    found = parts(make(tmp_path / "lines.pdf", first, second))
    assert [part["signal"] for part in found] == ["numbered_caption"] * joined


def test_title_beside_its_notice_is_no_new_table(tmp_path):
    def second(page):
        page.rows(60, [("Puits", "", "", "District du nord (suite)")])
        page.rows(76, [site(n, "Puits") for n in range(47, 70)])

    path = make(
        tmp_path / "cells.pdf", lambda page: page.rows(90, [site(n, "Puits") for n in range(47)]), second
    )
    part, _, _ = link(path)
    assert part["signal"] == "continued_notice"


@pytest.mark.parametrize("again", [False, True])
def test_a_table_goes_on_without_a_word_that_is_known(tmp_path, again):
    # Finnish: no list has "Taulukko" or "jatkuu". The rows alone have to show it.
    header = ("Paikka", "Käynnit", "Kokeet", "Osuus")

    def first(page):
        page.text(60, 480, "Taulukko 4. Käynnit ja kokeet alueittain")
        page.rows(500, [header], font="Helvetica-Bold")
        page.rows(516, [site(n, "Paikka") for n in range(16)])

    def second(page):
        if again:
            page.rows(62, [header], font="Helvetica-Bold")
        else:
            page.text(60, 60, "Taulukko 4 (jatkuu)")
        page.rows(78, [site(n, "Paikka") for n in range(16, 40)])

    part, _, _ = link(make(tmp_path / "taulukko.pdf", first, second))
    assert part["signal"] == ("repeated_header" if again else "aligned_columns")
    assert part["header"] == "Paikka | Käynnit | Kokeet | Osuus"


def test_numbered_notice_below_the_rows_is_no_caption(tmp_path):
    header = ("Well", "Depth", "Flow", "Rate")

    def page(caption, start, count, notice=True):
        def draw(page):
            page.text(60, 60, caption)
            page.rows(78, [header], font="Helvetica-Bold")
            y = page.rows(94, [site(n, "Well") for n in range(start, start + count)])
            if notice:
                page.text(390, y + 10, "Table 3 continued on next page", 8)

        return draw

    path = make(
        tmp_path / "notices.pdf",
        page("Table 3. Wells of the district", 0, 30),
        page("Table 3 (continued)", 30, 30),
        page("Table 3 (continued)", 60, 12, notice=False),
    )
    found = parts(path)
    assert [(part["previous"], part["page"], part["signal"]) for part in found] == [
        (1, 2, "numbered_caption"),
        (2, 3, "numbered_caption"),
    ]
    for part, last in zip(found, (29, 59), strict=True):
        assert part["caption"] == "Table 3. Wells of the district"
        assert part["header"] == "Well | Depth | Flow | Rate"
        assert f"Well {last} " in part["last_rows"] and f"Well {last + 1} " in part["first_rows"]
        assert part["previous_box"][1] < 94 and part["previous_box"][3] > 94 + 14 * 29


def title(tag):
    return f"Table 7. Number of returns by class and by {tag} for the taxable year"


def classes(page, names, scale):
    page.rule(70)
    page.rows(82, [("Class", *names)], font="Helvetica-Bold")
    page.rule(86)
    labels = ["Single", "Joint", "Head of household", "Fiduciary", "Corporate", "Nonresident", "Exempt"]
    page.rows(98, [(label, *(str(scale * n + k) for k in (3, 5, 8))) for n, label in enumerate(labels, 4)])


@pytest.mark.parametrize("tag", ["income", "county"])
def test_equal_number_without_a_notice_is_no_link(tmp_path, tag):
    def first(page):
        page.text(60, 60, title("income"))
        classes(page, ("Wages", "Interest", "Dividends"), 100)

    def second(page):
        page.text(60, 60, title(tag))
        classes(page, ("Rents", "Royalties", "Pensions"), 900)

    unlinked(make(tmp_path / "titles.pdf", first, second))


# One drawn frame that the page cuts


def cut(page, shift, rows, columns=((60, 150), (210, 120), (330, 150))):
    """Boxes of a web page printed to paper: drawn at full height on both pages."""
    for top, height, cells in rows:
        for (x, width), lines in zip(columns, cells, strict=True):
            page.box(x, top - shift, width, height)
            for n, line in enumerate(lines):
                y = top + 14 + 11 * n - shift
                if 20 < y < H - 20:
                    page.text(x + 6, y, line, 8)


def long_row(n):
    return [
        f"{word} of item {n}" for word in ("Name", "Second line", "Third line", "Fourth line", "Fifth line")
    ]


def test_frame_cut_by_the_page_edge_joins_both_halves(tmp_path):
    rows = [
        (690, 30, (["Study"], ["Design"], ["Finding"])),
        (720, 120, (["Adams 2019"], long_row(1) + long_row(2), long_row(3) + long_row(4))),
        (840, 60, (["Baker 2021"], long_row(5)[:4], long_row(6)[:4])),
    ]

    def page(shift):
        return lambda page: cut(page, shift, rows)

    part, _, _ = link(make(tmp_path / "cut.pdf", page(0), page(H)))
    assert part["signal"] == "split_frame"
    assert {"split_frame", "drawn_columns"} <= set(part["evidence"])


def test_background_panel_of_two_pages_is_no_table(tmp_path):
    def page(tag):
        def draw(page):
            page.box(40, -20, 530, H + 40)
            page.text(60, 60, f"{tag} report", 14)
            prose(page, 700)
            prose(page, 90)

        return draw

    unlinked(make(tmp_path / "panel.pdf", page("First"), page("Second")))


def test_double_border_around_two_tables_joins_nothing(tmp_path):
    def page(shift):
        def draw(page):
            for inset in (0, 4):
                page.box(52 + inset, 560 + inset - shift, 500 - 2 * inset, 440 - 2 * inset)
            if shift:
                page.text(60, 60, "Personal", 12)
                page.rows(
                    80,
                    [(f"Gruppe {n}", f"im Monat {n % 12 + 1}", f"{n} Stunden") for n in range(9)],
                    xs=(60, 190, 380),
                )
            else:
                page.rows(580, [site(n, "Ort") for n in range(13)])

        return draw

    unlinked(make(tmp_path / "double.pdf", page(0), page(H)))


# Repeated header


def statement(heading, names, rows, y=60):
    def draw(page):
        if heading:
            page.text(60, y, heading)
        page.rows(y + 18, [names], font="Helvetica-Bold")
        page.rows(y + 34, rows)

    return draw


def test_header_printed_again_joins_rows_without_a_caption(tmp_path):
    names = ("Parcel", "Owner", "Acres", "Value")

    def first(page):
        page.text(60, 480, "Parcels of the northern district", 12)
        page.rows(510, [names], font="Helvetica-Bold")
        page.rows(526, [(f"P-{n}", f"Holder {n}", f"{n}.{n % 8}", str(900 + 31 * n)) for n in range(15)])

    def second(page):
        page.rows(60, [names], font="Helvetica-Bold")
        page.rows(76, [(f"P-{n}", f"Holder {n}", f"{n}.{n % 8}", str(900 + 31 * n)) for n in range(15, 30)])

    part, _, _ = link(make(tmp_path / "again.pdf", first, second))
    assert part["signal"] == "repeated_header"
    assert part["header"] == "Parcel | Owner | Acres | Value"
    assert part["header_page"] == 2 and not part["inherited"]


def test_blanks_inside_a_repeated_header_do_not_end_it(tmp_path):
    def page(start, blanks):
        def draw(page):
            page.text(60, 60, "Balance of the district")
            page.text(400, 60, "Unit: thousand")
            names = "Account" + blanks + "Item"
            if blanks:
                page.text(60, 76, names)
            else:
                page.text(60, 76, "Account")
                page.text(60 + page.canvas.stringWidth("Account" + " " * 30, "Helvetica", 9), 76, "Item")
            page.rows(76, [("", "", "2024", "2023")])
            page.rows(92, [site(n, "Balance") for n in range(start, start + 48)])

        return draw

    part, _, _ = link(make(tmp_path / "blanks.pdf", page(0, " " * 30), page(48, "")))
    assert part["signal"] == "repeated_header"
    assert "Account | Item | 2024 | 2023" in part["header"]


@pytest.mark.parametrize(
    "headings",
    [
        ("Northern district", "Southern district"),
        ("Year ended 30 June 2021", "Year ended 30 June 2020"),
        # Two tables without a title on the next page: either can be the next part.
        ("Northern district", None, None),
    ],
)
def test_equal_headers_of_different_tables_stay_apart(tmp_path, headings):
    names = ("Parcel", "Owner", "Acres", "Value")
    rows = [(f"P-{n}", f"Holder {n}", f"{n}.{n % 8}", str(900 + 31 * n)) for n in range(40)]

    def second(page):
        for n, heading in enumerate(headings[1:]):
            statement(heading, names, rows[16 + 8 * n :][:8], 60 + 190 * n)(page)

    first = statement(headings[0], names, rows[:16], 480)
    unlinked(make(tmp_path / "titles.pdf", first, second))


def test_running_header_above_text_columns_is_no_table_header(tmp_path):
    def page(n):
        def draw(page):
            page.rows(40, [("Annual review", "Volume 12", f"Page {n}")], xs=(60, 290, 500))
            left = [f"{n}{k} the survey of the coast went" for k in range(48)]
            right = [f"on until the end of the {n}{k} week" for k in range(48)]
            page.rows(70, zip(left, right, strict=True), xs=(60, 320))

        return draw

    unlinked(make(tmp_path / "running.pdf", page(1), page(2), page(3)))


def test_rows_that_grow_down_the_last_column_go_on(tmp_path):
    rows = [(f"Site {n}", str(20 + 3 * n % 17), str(411 + 7 * n % 29), str(3 + 2 * n)) for n in range(70)]

    def second(page):
        prose(page, page.rows(60, rows[47:]) + 30)

    part, _, _ = link(make(tmp_path / "sorted.pdf", lambda page: page.rows(90, rows[:47]), second))
    assert part["signal"] == "aligned_columns"


@pytest.mark.parametrize(
    "x,size,line,joined",
    [
        (60, 11, "Kosten je Ort", False),
        (130, 9, "Kosten je Ort und Monat", False),
        # The name of a group of rows.
        (60, 9, "Orte im Süden", True),
    ],
)
def test_line_above_the_rows_can_open_another_table(tmp_path, x, size, line, joined):
    def second(page):
        page.text(x, 60, line, size)
        prose(page, page.rows(76, [site(n, "Ort") for n in range(47, 70)]) + 30)

    path = make(
        tmp_path / "open.pdf", lambda page: page.rows(90, [site(n, "Ort") for n in range(47)]), second
    )
    assert len(parts(path)) == joined


@pytest.mark.parametrize("names", [None, ("Ort", "Besuche", "Proben", "Anteil")])
@pytest.mark.parametrize("beside", [None, ("Norden", "Osten", "Süden", "Westen")])
def test_running_heads_of_left_and_right_pages_are_no_rows(tmp_path, names, beside):
    def page(n):
        def draw(page):
            page.text(60, 40, ["Wasserversorgung im Bezirk", "Bericht über die Brunnen"][n % 2])
            if beside:
                page.text(330, 40, beside[n])
            if names:
                page.rows(70, [names], font="Helvetica-Bold")
            page.rows(86, [site(k, "Ort") for k in range(48 * n, 48 * n + 46)])

        return draw

    found = parts(make(tmp_path / "heads.pdf", *map(page, range(4))))
    assert [(part["previous"], part["page"]) for part in found] == [(1, 2), (2, 3), (3, 4)]
    assert {part["signal"] for part in found} == {"repeated_header" if names else "aligned_columns"}
    assert not any("Brunnen" in part["first_rows"] or "Wasser" in part["first_rows"] for part in found)


# Two tables on one page


def grid(page, y, rows, xs=(60, 180, 260, 340, 420), step=16, bold=1):
    """A table whose borders are all drawn as lines."""
    for n, row in enumerate(rows):
        font = "Helvetica-Bold" if n < bold else "Helvetica"
        page.rows(y + step * n + 11, [row], xs=[x + 4 for x in xs], font=font)
    bottom = y + step * len(rows)
    for n in range(len(rows) + 1):
        page.rule(y + step * n, xs[0], xs[-1])
    for x in xs:
        page.canvas.line(x, H - y, x, H - bottom)
    return bottom


def test_part_begins_below_the_title_of_the_second_table(tmp_path):
    def first(page):
        bottom = grid(page, 420, [("Indicator", "Ozone", "Lead", "Traffic"), *(site(n) for n in range(6))])
        page.text(60, bottom + 14, "Effects on water")
        rows = [site(n, "Well") for n in range(8)]
        grid(page, bottom + 20, [("Indicator", "Cleanup", "Threats", "Waste"), *rows])

    def second(page):
        grid(page, 50, [site(n, "Well") for n in range(8, 20)], bold=0)

    path = make(tmp_path / "titles.pdf", first, second)
    (part,) = parts(path)
    # The columns of the first table have the same borders and other names.
    assert part["header"] == "Indicator | Cleanup | Threats | Waste"
    assert part["header_page"] == 1 and part["inherited"]
    assert part["previous_box"][1] > 420 + 16 * 7
    ((edge, _, _),) = edges(path)
    assert edge["header"] == "| Indicator | Cleanup | Threats | Waste |"
    assert edge["header_page"] == 1 and edge["inherited"]


def test_larger_line_below_the_rows_begins_another_table(tmp_path):
    def second(page):
        y = page.rows(60, [site(n, "Puits") for n in range(47, 53)]) + 8
        page.text(60, y, "Personnel", 11)
        page.rows(
            y + 16,
            [(f"Équipe {n}", f"du mois {n % 12 + 1}", f"{n} heures") for n in range(20)],
            xs=(60, 190, 380),
        )

    first = make(
        tmp_path / "staff.pdf", lambda page: page.rows(90, [site(n, "Puits") for n in range(47)]), second
    )
    part, _, _ = link(first)
    assert part["signal"] == "aligned_columns"
    assert part["box"][3] < 60 + 6 * 14


def test_heading_on_a_coloured_panel_is_no_row_of_the_grid(tmp_path):
    def second(page):
        page.box(40, 40, 520, 420)
        page.text(64, 60, "Personal", 9)
        grid(page, 70, [site(n, "Ort") for n in range(20)], bold=0)

    def first(page):
        grid(page, 420, [site(n, "Ort") for n in range(20)], bold=0)

    unlinked(make(tmp_path / "panel.pdf", first, second))


def test_link_between_ruled_grids_tells_caption_and_rows_keep_their_numbers(tmp_path):
    names = ("Well", "Depth", "Flow", "Rate")

    def first(page):
        page.text(60, 560, "Table 8. Wells of the district")
        grid(page, 570, [names, *(site(n, "Well") for n in range(8))])

    def second(page):
        grid(page, 50, [names, *(site(n, "Well") for n in range(8, 20))])

    path = make(tmp_path / "wells.pdf", first, second)
    ((edge, last, part),) = edges(path)
    assert edge["signal"] == "ruled_columns" and len(set(edge["evidence"])) >= 2
    assert edge["caption"] == "Table 8. Wells of the district"
    # The second page prints the header again.
    assert edge["header_page"] == 2 and "inherited" not in edge
    assert (last.kind, part.kind) == ("table", "table")
    # A link moves no row. Each page counts its own rows, with its header as the first.
    tables = doctwill.load(path, include_table_cells=True).tables
    assert [(t["source"]["page"], t["rows"]) for t in tables] == [(1, 9), (2, 13)]
    for table, wells in zip(tables, (range(8), range(8, 20)), strict=True):
        labels = [(c["row"], c["text"]) for c in table["cells"] if c["column"] == 1]
        assert labels == [(1, "Well"), *((n + 2, f"Well {well}") for n, well in enumerate(wells))]


def test_running_line_is_no_part_of_a_repeated_header(tmp_path):
    names = ("Field", "Format", "Length", "Sample")
    rows = [(f"F_{n}", "Text", str(n % 7 + 2), f"value {n}") for n in range(90)]

    def page(*tables):
        def draw(page):
            page.text(60, 40, "Inventory of the northern forests")
            page.text(300, 40, "Original map of the third survey")
            y = 80
            for title, start, count in tables:
                if title:
                    page.text(60, y + 12, title)
                    y += 18
                y = grid(page, y, [names, *rows[start : start + count]]) + 14

        return draw

    path = make(
        tmp_path / "forests.pdf",
        page(("Table STANDS", 0, 38)),
        page((None, 38, 14), ("Table SOURCES", 52, 20)),
        page((None, 72, 12)),
    )
    found = parts(path)
    assert [(p["page"], p["header"]) for p in found] == [
        (n, "Field | Format | Length | Sample") for n in (2, 3)
    ]
    assert all(p["header_page"] == p["page"] and not p["inherited"] for p in found)


@pytest.mark.parametrize("number", ["", "Table 5. "])
def test_first_row_without_names_is_no_header(tmp_path, number):
    rows = [("AVE", "Avenue"), ("BVD", "Boulevard"), ("CCT", "Circuit"), ("CH", "Chase"), ("CL", "Close")]
    rows += [("CR", "Crescent"), ("CT", "Court"), ("DVE", "Drive"), ("ESP", "Esplanade"), ("HWY", "Highway")]

    def first(page):
        page.text(60, 640, number + "Abbreviations of addresses")
        grid(page, 650, rows[:5], xs=(60, 180, 420), bold=0)

    def second(page):
        if number:
            page.text(60, 42, "Table 5 (continued)")
        grid(page, 50, rows[5:], xs=(60, 180, 420), bold=0)

    part, _, _ = link(make(tmp_path / "names.pdf", first, second))
    assert part["header"] is None and part["header_page"] is None and part["inherited"] is None
    assert "AVE | Avenue" in part["last_rows"]


# Columns alone


@pytest.mark.parametrize("case", ["title", "references", "columns"])
def test_equal_column_starts_of_other_text_are_no_table(tmp_path, case):
    def lines(start, count=20):
        if case == "references":
            return [
                (f"{n}.", f"Author{n} A, Writer{n} B. A study of the region in the year {1990 + n % 30}.")
                for n in range(start, start + count)
            ]
        if case == "columns":
            return [
                (
                    f"the {n} lines on the left of three",
                    f"more lines {n} of the middle one",
                    f"and last the {n} lines on the right",
                )
                for n in range(start, start + count)
            ]
        return [site(n) for n in range(start, start + count)]

    xs = {"references": (60, 84), "columns": (60, 240, 420)}.get(case, XS)

    def first(page):
        page.rows(490, lines(1), xs=xs)

    def second(page):
        y = 60
        if case == "title":
            page.text(60, y, "Freight by route", 9, "Helvetica-Bold")
            y += 18
        page.rows(y, lines(21), xs=xs)

    unlinked(make(tmp_path / "lists.pdf", first, second))


def test_page_number_below_the_last_row_is_no_row(tmp_path):
    def first(page):
        page.text(60, page.rows(90, [site(n, "Ort") for n in range(44)]) + 12, "12")

    path = make(
        tmp_path / "twelve.pdf", first, lambda page: page.rows(60, [site(n, "Ort") for n in range(44, 70)])
    )
    part, _, _ = link(path)
    assert part["last_rows"].endswith(" | ".join(site(43, "Ort")))


def test_footnotes_between_the_halves_do_not_hide_the_rows(tmp_path):
    def first(page):
        page.rows(440, [site(n) for n in range(16)])
        page.rule(690, 60, 200)
        page.text(60, 702, "1 the count of tests leaves out the second week", 7)
        page.text(60, 711, "and the visits of the mobile unit.", 7)

    def second(page):
        page.rows(60, [site(n) for n in range(16, 34)])

    part, _, _ = link(make(tmp_path / "notes.pdf", first, second))
    assert part["signal"] == "aligned_columns"
    assert "mobile unit" not in part["last_rows"] and "Site 15" in part["last_rows"]


# Several pages and sideways pages


def test_header_and_caption_reach_every_later_part(tmp_path):
    names = ("Region", "Visits", "Tests", "Rate")

    def first(page):
        page.text(60, 480, "Table 1. Visits and tests by region")
        page.rows(498, [names], font="Helvetica-Bold")
        page.rows(514, [site(n) for n in range(17)])

    def later(start, count):
        def draw(page):
            page.text(60, 50, "Table 1 (cont.)")
            page.rows(68, [site(n) for n in range(start, start + count)])

        return draw

    found = parts(make(tmp_path / "three.pdf", first, later(17, 48), later(65, 10)))
    assert [(p["previous"], p["page"]) for p in found] == [(1, 2), (2, 3)]
    for part in found:
        assert part["caption"] == "Table 1. Visits and tests by region"
        assert part["header"] == "Region | Visits | Tests | Rate"
        assert part["header_page"] == 1 and part["inherited"]


def test_table_set_sideways_on_an_upright_page(tmp_path):
    def sideways(caption, start):
        def draw(page):
            page.canvas.translate(W, 0)
            page.canvas.rotate(90)
            page.canvas.setFont("Helvetica", 9)
            page.canvas.drawString(70, 540, caption)
            for n in range(start, start + 12):
                for x, value in zip((70, 250, 380, 520), site(n), strict=True):
                    page.canvas.drawString(x, 520 - 14 * (n - start), value)

        return draw

    (part,) = parts(
        make(
            tmp_path / "sideways.pdf",
            sideways("Table 3. Visits by site", 0),
            sideways("Table 3. (Continued)", 12),
        )
    )
    assert part["signal"] == "numbered_caption"
    assert "Site 11" in part["last_rows"] and "Site 12" in part["first_rows"]
    # The box is given in the page as it is shown.
    x0, y0, x1, y1 = part["box"]
    assert 0 <= x0 < x1 <= W and 0 <= y0 < y1 <= H
    assert y1 - y0 > x1 - x0


# Tagged tables


def tagged(path, tables, parent=None, nodes=0):
    """Two pages of words in two columns, whose cells are tagged. `tables` names the table of each page.

    The parent tree has one node, or so many that hold nothing for these pages before it.
    """
    rows = 8
    objects = {1: "<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 9 0 R>>"}
    objects[2] = "<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>"
    objects[5] = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>"
    words = ["Retailer", "Agency", "Supplier", "District", "Operator", "Member", "Holder", "Council"]
    number = 20
    nums = []
    for page in range(2):
        objects[3 + page] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 {W} {H}]/Contents {6 + page} 0 R"
            f"/Resources<</Font<</F 5 0 R>>>>/StructParents {page}>>"
        )
        content = []
        kids = []
        top = 250 if page == 0 else 740
        for row in range(rows):
            y = top - 26 * row
            cells = [
                (60, f"{words[row]} {page}{row}"),
                (200, f"means a body that keeps {words[-row - 1]} lists"),
            ]
            for n, (x, text) in enumerate(cells):
                content.append(f"/TD<</MCID {2 * row + n}>>BDC BT /F 9 Tf {x} {y} Td ({text}) Tj ET EMC")
            line, number = number, number + 1
            for _ in cells:
                objects[number] = f"<</Type/StructElem/S/TD/P {line} 0 R/Pg {3 + page} 0 R/K {len(kids)}>>"
                kids.append(f"{number} 0 R")
                number += 1
            objects[line] = (
                f"<</Type/StructElem/S/TR/P {parent or tables[page]} 0 R/K[{' '.join(kids[-2:])}]>>"
            )
        data = "\n".join(content)
        objects[6 + page] = f"<</Length {len(data)}>>stream\n{data}\nendstream"
        nums.append(f"{page}[{' '.join(kids)}]")
    for table in set(tables):
        objects[table] = "<</Type/StructElem/S/Table/P 9 0 R/K[]>>"
    objects[9] = "<</Type/StructTreeRoot/K[10 0 R]/ParentTree 12 0 R>>"
    objects[12] = f"<</Limits[0 1]/Nums[{' '.join(nums)}]>>"
    if nodes:
        objects[13] = objects[12]
        for n in range(1000, 1000 + nodes):
            objects[n] = f"<</Limits[{n} {n}]/Nums[{n} null]>>"
        # One of the nodes leads back to itself.
        objects[12] = f"<</Kids[{' '.join(f'{n} 0 R' for n in range(1000, 1000 + nodes))} 12 0 R 13 0 R]>>"
    body = b"%PDF-1.7\n"
    offsets = {}
    for key in sorted(objects):
        offsets[key] = len(body)
        body += f"{key} 0 obj\n{objects[key]}\nendobj\n".encode()
    start = len(body)
    size = max(objects) + 1
    body += f"xref\n0 {size}\n0000000000 65535 f \n".encode()
    for key in range(1, size):
        body += f"{offsets.get(key, 0):010d} 00000 {'n' if key in offsets else 'f'} \n".encode()
    body += f"trailer<</Size {size}/Root 1 0 R>>\nstartxref\n{start}\n%%EOF\n".encode()
    path.write_bytes(body)
    return path


def test_tags_name_one_table_on_both_pages(tmp_path):
    part, _, _ = link(tagged(tmp_path / "one.pdf", (10, 10)))
    assert part["signal"] == "tagged_table"
    assert {"tagged_table", "text_columns"} <= set(part["evidence"])


def test_tags_name_two_tables_or_run_in_a_circle(tmp_path):
    unlinked(tagged(tmp_path / "two.pdf", (10, 11)))
    # Each row names itself or another row as its parent and never a table.
    unlinked(tagged(tmp_path / "circle.pdf", (10, 10), parent=20))


def test_tags_of_a_long_document_have_many_nodes(tmp_path):
    part, _, _ = link(tagged(tmp_path / "few.pdf", (10, 10), nodes=3))
    assert part["signal"] == "tagged_table"
    part, _, _ = link(tagged(tmp_path / "many.pdf", (10, 10), nodes=30_000))
    assert part["signal"] == "tagged_table"


# Limits


def test_crowded_pages_give_no_evidence(tmp_path):
    def crowded(page):
        text = page.canvas.beginText()
        text.setFont("Helvetica", 2)
        for n in range(13_000):
            text.setTextOrigin(20 + 5.5 * (n % 100), H - 30 - 5.5 * (n // 100))
            text.textOut(str(n % 10))
        page.canvas.drawText(text)
        for n in range(21_000):
            page.canvas.rect(20 + n % 500, 20 + n // 50, 9, 9)

    path = make(tmp_path / "crowded.pdf", crowded, crowded)
    assert parts(path) == []


def test_a_block_is_cleaned_only_where_the_number_of_a_table_can_open_it(monkeypatch):
    pieces = [
        "table",
        "Table ",
        "TAB. ",
        "\u8868",
        "supplementary ",
        "SUPPLEMENTARY\n",
        "12 ",
        "\u0663",
        "3",
        "3.1b ",
    ]
    pieces += [
        "*",
        "**",
        "_",
        "#",
        "|",
        " ",
        "\t",
        "\xa0",
        "\u3000",
        "\x1f",
        "(continued)",
        "shows",
        "The ",
        "x",
        "-",
    ]
    pieces += ["<table><tr><td>", "<TABLE>", "</td><td>", "\u017fupplementary "]
    rng = random.Random(5)
    texts = ["".join(rng.choices(pieces, k=rng.randint(0, 9))) for _ in range(20_000)]
    rows = [Block(str(n), "text", text, {}) for n, text in enumerate(texts)]
    found = list(_pdf_tables._markers(rows))
    with monkeypatch.context() as every:
        every.setattr(_pdf_tables, "_OPENS", re.compile(""))
        assert found == list(_pdf_tables._markers(rows)) and len(found) > 500
    cleaned = []
    monkeypatch.setattr(_pdf_tables, "_text", lambda block: cleaned.append(block.text) or "")
    names = ["Harbours of the north", "**Table 2** Ships", "| 14 | Table 3 |", "Taking part", "*Fig. 2*"]
    assert not list(_pdf_tables._markers([Block("b1", "text", name, {}) for name in names]))
    assert cleaned == names[1:3]
