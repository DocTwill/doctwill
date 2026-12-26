"""A separate table must not turn the text above it into more rows."""

import doctwill
import pytest
from test_pdf_order import column, fields, grid, key, page, t

WEST = [
    "Les oies quittent la plage au petit matin",
    "pour rejoindre la rivière où elles vont",
    "passer la journée avant de repartir vers",
    "le bois au coucher du soleil.",
]
EAST = [
    "Une barque traverse le port en silence",
    "et les enfants la suivent des yeux en",
    "attendant que le marin jette les filets",
    "dans la baie près de la digue.",
]
CATCH = [["Zone", "Filets", "Bouees"], ["Nord", "32", "18"], ["Sud", "27", "13"]]


def parallel(left, right, offset=0):
    return [
        (t(44, 100 + 13 * i, a), t(315, 100 + 13 * i + offset, b))
        for i, (a, b) in enumerate(zip(left, right, strict=True))
    ]


@pytest.mark.parametrize("offset", [0, 5])
def test_wrapped_columns_and_a_grid_have_one_order(tmp_path, offset):
    title = "Observations au bord de la mer et dans le port"
    heading = t(44, 70, title, 17, b"F2")
    table = grid(44, 182, [210, 136, 136], CATCH, 18)
    rows = parallel(WEST, EAST, offset)
    left, right = (b"".join(col) for col in zip(*rows, strict=True))
    across = b"".join(a + b for a, b in rows)
    alternate = b"".join(b + a for a, b in reversed(rows))
    # The grid may be painted between the columns. It lies below both.
    for i, content in enumerate(
        [left + right + table, across + table, right + table + left, table + alternate]
    ):
        path = page(tmp_path / f"columns-{i}.pdf", heading + content)
        doc = doctwill.load(path, include_table_cells=True)
        expected = [title, *WEST, *EAST, *(v for row in CATCH for v in row)]
        assert key(doc.content) == key(" ".join(expected)), doc.content
        assert fields(doc.content) == CATCH
        (actual,) = doc.tables
        assert (actual["rows"], actual["columns"]) == (3, 3)
        assert [c["text"] for c in actual["cells"]] == [v for row in CATCH for v in row]


WEST_2 = [
    "Un vieux gardien compte les nids chaque",
    "semaine et note ses chiffres au crayon.",
    "Son carnet montre que trois couples ont",
    "choisi la petite île derrière le môle.",
]
EAST_2 = [
    "La criée ouvre dès que le premier bateau",
    "accoste, même quand il pleut très fort.",
    "Les acheteurs discutent du prix des bars",
    "puis chargent leurs camions sans tarder.",
]


@pytest.mark.parametrize("line", range(8))
def test_a_word_painted_apart_leaves_the_columns_above_a_grid(tmp_path, line):
    """Its sentence is torn. The page was then read across both columns, each run a paragraph."""
    west, east = WEST + WEST_2, EAST + EAST_2
    first, word, *rest = west[line].split()
    # A line over both columns stands as close above the left one as the lines of a paragraph do.
    tops = [100 + 13 * i + 12 * (i // 4) for i in range(8)]
    wide = "Notes prises entre mai et la fin du mois de septembre par six observateurs, qui se relaient chaque matin sur la jetée"
    content = t(44, 87, wide)
    content += b"".join(t(44, top, first if i == line else west[i]) for i, top in enumerate(tops))
    content += t(150, tops[line], " ".join(rest))
    content += b"".join(t(315, top, text) for top, text in zip(tops, east, strict=True))
    content += grid(44, 260, [210, 136, 136], CATCH, 18) + t(90, tops[line], word, font=b"F2")
    doc = doctwill.load(page(tmp_path / f"apart-{line}.pdf", content))
    for i in range(0, 8, 4):
        assert key(" ".join(east[i : i + 4])) in key(doc.content), doc.content
    assert fields(doc.content) == CATCH


HARBOUR = ["Quai du Nord", "Mole des Anglais", "Porte du Large", "Bassin a flot"]


@pytest.mark.parametrize("figures", [False, True])
def test_two_columns_of_short_lines_leave_the_sentence_above_them_whole(tmp_path, figures):
    """The page with a grid was then read from the top, each line a paragraph. A table that is painted column by
    column is read by its rows."""
    beside = (
        ["1 204", "987", "2 310", "655"]
        if figures
        else ["Phare Ouest", "Cale seche", "Pont levant", "Capitainerie"]
    )
    content = b"".join(t(44, 100 + 13 * i, text) for i, text in enumerate(WEST[:2]))
    content += b"".join(t(44, 160 + 13 * i, text) for i, text in enumerate(HARBOUR))
    content += b"".join(t(240, 160 + 13 * i, text) for i, text in enumerate(beside))
    content += grid(44, 260, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / f"stacks-{figures}.pdf", content))
    lines = [line for line in doc.content.split("\n") if line and not line.startswith("|")]
    assert lines[0] == " ".join(WEST[:2])
    rows = [list(row) for row in zip(HARBOUR, beside, strict=True)] if figures else []
    assert lines[1:] == ([] if figures else [*HARBOUR, *beside])
    assert fields(doc.content) == rows + CATCH


FORM = [
    ("Name", "Jeanne Marec", "Date", "12 mars"),
    ("Port", "Saint-Malo", "Quai", "du Nord"),
    ("Navire", "La Belle Aude", "Cale", "deux"),
    ("Patron", "Yves Le Goff", "Feu", "vert"),
]


def test_a_form_that_paints_all_its_names_before_its_values_keeps_them_together(tmp_path):
    """As it is painted, the page beside a grid has a table of all names and one of all values below it."""
    names = [t(x, 100 + 15 * i, row[n], 9) for i, row in enumerate(FORM) for x, n in ((44, 0), (300, 2))]
    values = [t(x, 100 + 15 * i, row[n], 9) for i, row in enumerate(FORM) for x, n in ((110, 1), (360, 3))]
    content = b"".join(names + values) + grid(44, 260, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "form.pdf", content))
    text = " ".join(line for line in doc.content.split("\n") if line and not line.startswith("|"))
    assert [pair for row in FORM for pair in (row[:2], row[2:]) if " ".join(pair) not in text] == []
    assert fields(doc.content) == CATCH


def test_lines_of_one_look_below_each_other_are_no_headings(tmp_path):
    """The dishes of a menu are set as large as the title above the text, but nothing stands below any of them."""
    dishes = ["Soupe de poissons", "Moules du jour", "Filet de bar au beurre", "Tarte aux pommes"]
    content = t(44, 80, "Le port en hiver", 12) + b"".join(
        t(44, 100 + 12 * i, line, 9) for i, line in enumerate(WEST)
    )
    content += b"".join(t(44, 230 + 26 * i, dish, 12) for i, dish in enumerate(dishes))
    content += grid(44, 400, [210, 136, 136], CATCH, 18)
    lines = doctwill.load(page(tmp_path / "menu.pdf", content)).content.split("\n")
    assert [line.lstrip("# ") for line in lines if line.startswith("#")] == ["Le port en hiver"]
    assert [line for line in lines if line in dishes] == dishes


def test_the_cells_of_a_row_that_a_page_cuts_are_no_titles(tmp_path):
    """The end of a table on the next page has no line around it, and larger type than the notes in it."""
    cells = ["Secteur Affaires", "Service commun", "Bureau central", "Proces verbal", "Risque moyen"]
    content = t(44, 60, "Mesures de prevention", 14)
    for i, cell in enumerate(cells):
        content += b"".join(t(44 + 76 * i, 100 + 11 * k, word, 8) for k, word in enumerate(cell.split()))
    note = "alteration ou usage impropre de documents"
    content += b"".join(t(440, 100 + 9 * i, f"{note} {i}", 5) for i in range(14))
    content += grid(44, 260, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "cut.pdf", content))
    titles = [line.lstrip("# ") for line in doc.content.split("\n") if line.startswith("#")]
    assert titles == ["Mesures de prevention"], doc.content
    assert key(" ".join(cells)) in key(doc.content), doc.content


def test_aligned_sentences_with_repeated_words_stay_in_rows(tmp_path):
    pairs = [
        ["Les oies quittent la plage au petit matin.", "Une barque traverse le port en silence."],
        ["Le vent les pousse vers les dunes.", "Le marin jette les filets dans la baie."],
        ["Les oiseaux se posent au bord du bois.", "Les enfants suivent le bateau des yeux."],
        ["Le groupe repart avant la nuit.", "La mer monte le long de la digue."],
    ]
    body = b"".join(a + b for a, b in parallel(*zip(*pairs, strict=True)))
    table = grid(44, 182, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "sentences.pdf", body + table))
    assert fields(doc.content) == pairs + CATCH


def test_short_paired_fields_stay_in_rows_above_a_grid(tmp_path):
    pairs = [["Destination", "Vessel"], ["Port Marie", "Merle"], ["Belle Vue", "Grive"]]
    body = b"".join(a + b for a, b in parallel(*zip(*pairs, strict=True)))
    table = grid(44, 182, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "unruled.pdf", body + table))
    assert fields(doc.content) == pairs + CATCH


def test_short_sentences_in_a_parallel_vocabulary_keep_their_pairs(tmp_path):
    pairs = [
        ["Come in.", "Entrez ici."],
        ["Turn right.", "Tournez à droite."],
        ["Take care.", "Faites attention."],
        ["Come back.", "Revenez ici."],
    ]
    body = b"".join(a + b for a, b in parallel(*zip(*pairs, strict=True)))
    table = grid(44, 182, [210, 136, 136], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "paired.pdf", body + table))
    assert fields(doc.content) == pairs + CATCH


@pytest.mark.parametrize("with_grid", [False, True])
def test_a_short_note_beside_the_last_lines_stays_after_the_opening(tmp_path, with_grid):
    count, at, room = (24, 17, 152) if with_grid else (50, 39, 112)
    body = column(4, lines=count, room=270)
    note = column(21, lines=5 if with_grid else 10, room=room)
    lines = [t(254, 85 + i * 12, line) for i, line in enumerate(body)]
    aside = [t(55, 85 + at * 12 + i * 10, line, 7.5) for i, line in enumerate(note)]
    if with_grid:
        ops = lines + aside + [grid(48, 615, [200, 144, 142], CATCH, 18)]
        expected = body + note + [value for row in CATCH for value in row]
    else:
        ops = lines[:at] + aside + lines[at:]
        expected = body[:at] + note + body[at:]
    doc = doctwill.load(page(tmp_path / "aside.pdf", b"".join(ops)))
    assert key(doc.content) == key(" ".join(expected))
    if with_grid:
        assert fields(doc.content) == CATCH


def test_unequal_columns_that_share_most_of_the_band_still_read_left_first(tmp_path):
    body = column(4, lines=24, room=270)
    left = column(21, lines=19, room=152)
    content = b"".join(t(254, 85 + i * 12, line) for i, line in enumerate(body))
    content += b"".join(t(55, 85 + i * 12, line) for i, line in enumerate(left))
    content += grid(48, 615, [200, 144, 142], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "unequal.pdf", content))
    assert key(doc.content) == key(" ".join(left + body + [v for row in CATCH for v in row]))
    assert fields(doc.content) == CATCH


def test_a_short_side_heading_at_the_top_does_not_force_a_column_cut(tmp_path):
    body = column(4, lines=24, room=270)
    note = column(21, lines=5, room=152)
    content = b"".join(t(254, 85 + i * 12, line) for i, line in enumerate(body))
    content += b"".join(t(55, 85 + i * 12, line) for i, line in enumerate(note))
    content += grid(48, 615, [200, 144, 142], CATCH, 18)
    doc = doctwill.load(page(tmp_path / "aside-top.pdf", content))
    assert key(doc.content) == key(" ".join(body + note + [v for row in CATCH for v in row]))
    assert fields(doc.content) == CATCH


@pytest.mark.parametrize("above", [True, False])
@pytest.mark.parametrize("offset", [0, 0.01, 1, -1])
def test_aligned_translations_are_still_paired_when_the_sentences_are_long(tmp_path, above, offset):
    pairs = [
        ["This ferry always stops at Porto first.", "Este barco siempre para primero en Porto."],
        ["Passengers must have a ticket to board.", "Se necesita un billete para subir a bordo."],
        ["Keep your ticket until the last stop.", "Guarde su billete hasta la última parada."],
        ["We return to the port at seven tonight.", "Regresamos al puerto a las siete esta noche."],
    ]
    at = 210 if above else 85
    content = b"".join(
        t(44, at + i * 13, a) + t(315, at + i * 13 + offset, b) for i, (a, b) in enumerate(pairs)
    )
    table = grid(44, 75 if above else 200, [210, 136, 136], CATCH, 18)
    data = table + content if above else content + table
    doc = doctwill.load(page(tmp_path / "phrases.pdf", data))
    assert fields(doc.content) == (CATCH + pairs if above else pairs + CATCH), doc.content


def test_side_by_side_headed_cards_below_a_grid_stay_column_major(tmp_path):
    """Two side-by-side cards below a ruled table, each with a larger heading
    followed by a 2-line wrapped body paragraph (CSS flexbox/grid card layout),
    must read column-major (all of left card, then all of right card) regardless
    of whether they were painted column-by-column or row-by-row across the gutter."""
    table = grid(44, 75, [210, 136, 136], CATCH, 18)
    l1 = t(55, 220, "LeftCardHeading", 13.0, b"F2")
    l2 = t(55, 248, "Left card measurements and pressure", 11.0)
    l3 = t(55, 261, "reading 44 bar.", 11.0)
    r1 = t(320, 220, "RightCardHeading", 13.0, b"F2")
    r2 = t(320, 248, "Right card measurements and", 11.0)
    r3 = t(320, 261, "temperature reading 68 C.", 11.0)
    footnote = t(44, 310, "FootnoteRef: audited on 2026-12-01.", 9.5)
    footer = t(24, 768, "file:///tmp/report.html", 8.5) + t(560, 768, "1/1", 8.5)
    for i, cards in enumerate([l1 + l2 + l3 + r1 + r2 + r3, l1 + r1 + l2 + r2 + l3 + r3]):
        doc = doctwill.load(page(tmp_path / f"cards-{i}.pdf", table + cards + footnote + footer))
        out = doc.content
        assert out.index("LeftCardHeading") < out.index("reading 44 bar.") < out.index("RightCardHeading"), (
            out
        )
        assert (
            out.index("RightCardHeading") < out.index("temperature reading 68 C.") < out.index("FootnoteRef")
        ), out
        assert fields(out) == CATCH, out


@pytest.mark.parametrize("longer", [1, 3])
def test_two_tables_that_hang_on_one_frame(tmp_path, longer):
    """Their rules meet, but the outline of all of them is no rectangle, as one table is longer."""
    left = [["Boats", "32"], ["Nets", "187"], ["Buoys", "64"], ["Ropes", "410"], ["Crates", "95"]]
    right = [["Storms", "7"], ["Calm days", "118"], ["Rain", "143"], ["Fog", "21"], ["Ice", "0"]]
    left += [["Lamps", "12"], ["Anchors", "38"], ["Oars", "76"]][:longer]
    title, note = "State of the harbour in March", "By count"
    content = b"".join(
        [
            grid(44, 100, [420], [[title]], 36),
            grid(44, 136, [120, 80], left, 18),
            grid(264, 136, [120, 80], right, 18),
            t(270, 136 + 18 * len(right) + 12, note),
        ]
    )
    doc = doctwill.load(page(tmp_path / "harbour.pdf", content), include_table_cells=True)
    cells = [[c["text"] for c in table["cells"]] for table in doc.tables]
    assert cells == [[v for row in rows for v in row] for rows in (left, right)], doc.content
    assert key(doc.content).startswith(key(title)) and key(doc.content).endswith(key(note))


def test_the_weekdays_of_a_calendar_stay_one_row_above_its_days(tmp_path):
    """The name of each month with its weekdays is a closed rectangle upon the days of all of them."""
    names, week = ["April", "May", "June"], ["Mo", "Tu", "We", "Th", "Fr"]
    months = [[[str(7 * row + day + first) for day in range(5)] for row in range(4)] for first in (1, 2, 3)]
    rows = [[*a, "", *b, "", *c] for a, b, c in zip(*months, strict=True)]
    content = grid(44, 136, [*[30] * 5, 12, *[30] * 5, 12, *[30] * 5], rows, 18)
    for n, name in enumerate(names):
        content += grid(44 + 162 * n, 100, [150], [[name]], 18) + grid(
            44 + 162 * n, 118, [30] * 5, [week], 18
        )
    doc = doctwill.load(page(tmp_path / "calendar.pdf", content))
    # The months span several weekdays. Read the rendered rows as
    # cells so the HTML spans participate in the same order check.
    from test_pdf_paint import rows as fields_of

    expected = [names, week * 3, *[[c for c in row if c] for row in rows]]
    assert fields_of(doc.content) == expected, doc.content
    (calendar,) = doc.tables
    assert calendar["header_rows"] == [1, 2]
    assert calendar["headers"] == [f"{month} / {day}" for month in names for day in week]
    assert [(span["column"], span["colspan"]) for span in calendar["merges"]] == [(1, 5), (6, 5), (11, 5)]


def test_names_beside_an_empty_corner_leave_the_table_whole(tmp_path):
    """One closed rectangle among the rules is not the whole table."""
    rows = [["Boats", "32", "18"], ["Nets", "187", "95"], ["Buoys", "64", "71"], ["Ropes", "410", "388"]]
    content = grid(164, 100, [100, 100], [["Nord", "Sud"]], 18) + grid(44, 118, [120, 100, 100], rows, 18)
    doc = doctwill.load(page(tmp_path / "corner.pdf", content))
    assert [row for row in fields(doc.content) if row[0]] == rows
    assert doc.content.index("Sud") < doc.content.index("Boats")
