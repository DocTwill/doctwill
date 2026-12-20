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
