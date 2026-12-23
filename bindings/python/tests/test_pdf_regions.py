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
    lines = [" ".join(line.replace("|", " ").split()) for line in doc.content.splitlines()]
    want = [" ".join(week * 3), *(" ".join(row).replace("  ", " ") for row in rows)]
    assert [line for line in lines if line in want] == want, doc.content


def test_names_beside_an_empty_corner_leave_the_table_whole(tmp_path):
    """One closed rectangle among the rules is not the whole table."""
    rows = [["Boats", "32", "18"], ["Nets", "187", "95"], ["Buoys", "64", "71"], ["Ropes", "410", "388"]]
    content = grid(164, 100, [100, 100], [["Nord", "Sud"]], 18) + grid(44, 118, [120, 100, 100], rows, 18)
    doc = doctwill.load(page(tmp_path / "corner.pdf", content))
    assert [row for row in fields(doc.content) if row[0]] == rows
    assert doc.content.index("Sud") < doc.content.index("Boats")
