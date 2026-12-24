"""Whoever finds a search unit of a worksheet reads the stretch of the passage that it stands for. So a stretch is never
longer than a unit, whatever the table looks like, and a piece of a row says whose row it is and which columns it has.

The workbooks are built here, and no two look alike: other languages and sizes, with and without names, words, labels."""

import random
import time

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill.layers import UNIT

writer = pytest.importorskip("xlsxwriter")


def written(tmp_path, fill):
    f = tmp_path / "book.xlsx"
    with writer.Workbook(f) as book:
        fill(book)
    return f


def ingested(tmp_path, fill, **options):
    (doc,) = doctwill.ingest(written(tmp_path, fill), **options)
    return doc


def units(packet, size=4096):
    """The index text and the stretch of each unit of a passage, after what holds for all of them."""
    text, end, found = packet["text"], 0, []
    for unit in packet.units:
        start, stop = unit["span"]
        if found or start <= 1:
            assert start <= end + 1, (packet["id"], end, start)
        else:
            # Long names that the passage repeats from the first one of its table, and no row.
            assert text[:start].count("\n") == 2 and count_tokens(text[:start]) > min(UNIT, size) / 2
        assert start < stop
        end = stop
        assert count_tokens(unit["text"]) <= min(UNIT, size)
        assert count_tokens(text[start:stop]) <= 2 * UNIT, (packet["id"], start, stop)
        found.append((unit["text"], text[start:stop]))
    assert end == len(text)
    assert len({" ".join(index.split()) for index, _ in found}) == len(found)
    return found


def rows(doc):
    return [p for p in doc.chunks if p["kind"] == "row"]


def pairs(stretch):
    return dict(pair.split(": ", 1) for pair in stretch.strip(" |").split(" | "))


def test_a_row_wider_than_a_unit_is_cut_between_its_columns(tmp_path):
    names = [
        f"Pregunta {i} sobre {what}" for i in range(45) for what in ("camas ocupadas", "turnos de noche")
    ]

    def fill(book):
        sheet = book.add_worksheet("Encuesta")
        sheet.write("A1", "Encuesta anual de clínicas", book.add_format({"bold": True}))
        sheet.write_row("A3", ["Código", "Clínica", *names, "Observación"])
        for r in range(6):
            sheet.write_row(r + 3, 0, [f"C-{r}", f"Clínica del Valle {r}"])
            sheet.write_row(r + 3, 2, [r * 1000 + i + 0.5 for i in range(90)])
            sheet.write(r + 3, 92, f"Entregada por la enfermera {r}")

    doc = ingested(tmp_path, fill)
    answers = {}
    for packet in rows(doc):
        for index, stretch in units(packet):
            if "Pregunta" not in stretch or ": " not in stretch:
                continue
            # One piece of one row. It says whose, and the names are those of its own columns.
            (key,) = {line for line in index.split("\n") if line.startswith("C-")}
            found = pairs(stretch.split("\n")[-1])
            said = index.split("\n")[-1].split(" | ")
            own = [name for name in found if name.startswith("Pregunta")]
            assert index.startswith("Encuesta › Encuesta anual de clínicas")
            assert [name for name in said if name.startswith("Pregunta")] == own
            # Amounts stay in the passage.
            assert not any(found[name] in index for name in own)
            for name in own:
                assert (key, name) not in answers
                answers[key, name] = found[name]
    assert len(answers) == 6 * 90
    for r in range(6):
        assert answers[f"C-{r} | Clínica del Valle {r}", names[7]] in (
            f"{r * 1000 + 7.5}",
            f"{r * 1000 + 7.5:g}",
        )
    # The words of the last column are said with the row that they belong to.
    (last,) = [i for p in rows(doc) for i, _ in units(p) if "enfermera 4" in i]
    assert "C-4 | Clínica del Valle 4" in last and "Observación: Entregada" in last


def test_rows_that_fit_are_never_cut(tmp_path):
    def fill(book):
        sheet = book.add_worksheet("倉庫")
        sheet.write_row("A1", ["品名", "棚", "数量", "単価"])
        for r in range(400):
            sheet.write_row(r + 1, 0, [f"部品 {r}", f"棚 {r % 9}", r * 3, r * 1.25])

    doc = ingested(tmp_path, fill)
    lines = []
    for packet in rows(doc):
        for index, stretch in units(packet):
            own = [line for line in stretch.split("\n") if line.startswith("部品")]
            lines += own
            # Whole rows below the names of the columns, which each unit repeats once.
            assert index.startswith("倉庫") and index.count("品名 | 棚 | 数量 | 単価") == 1
            assert [line.split(" | ")[0] for line in own] == [
                line.split(" | ")[0] for line in index.split("\n") if line.startswith("部品")
            ]
    assert len(lines) == 400 and all(line.count(" | ") == 3 for line in lines)


def test_a_passage_with_few_words_has_units_for_all_of_its_rows(tmp_path):
    # Its index text alone would fit into one unit, and its rows would not fit into one hit.
    def fill(book):
        sheet = book.add_worksheet("Messung")
        sheet.write_row("A1", ["Tag", *(f"Pegel {i}" for i in range(12))])
        for r in range(40):
            sheet.write_row(r + 1, 0, [f"T{r}", *(r * 100 + i + 0.25 for i in range(12))])

    (packet,) = rows(ingested(tmp_path, fill))
    found = units(packet)
    assert count_tokens(packet["index_text"]) < UNIT < count_tokens(packet["text"]) / 4
    assert len(found) > 3
    for index, stretch in found:
        days = [
            line.split(" | ")[0] for line in stretch.split("\n") if line.startswith("T") and "Tag" not in line
        ]
        assert days and all(day in index.split("\n") for day in days)


def test_rows_of_amounts_without_a_label_get_units_of_their_own(tmp_path):
    def fill(book):
        sheet = book.add_worksheet("Lots")
        sheet.write_row("A1", ["Mill", "Width", "Length", "Weight"])
        sheet.write_row("A2", ["Nordwerk", 1, 2, 3])
        for r in range(300):
            sheet.write_row(r + 2, 1, [1000.5 + r, 2000.5 + r, 3000.5 + r])

    doc = ingested(tmp_path, fill)
    seen = []
    for packet in rows(doc):
        for index, stretch in units(packet):
            seen += [line for line in stretch.split("\n") if ".5 |" in line]
            # The label that the rows stand under and the names of their columns.
            assert index.startswith("Lots") and "Nordwerk" in index
            assert "Mill | Width | Length | Weight" in index
    assert len(seen) == 300


def test_wide_rows_without_names_or_words_are_told_apart_by_their_cells(tmp_path):
    def fill(book):
        sheet = book.add_worksheet("Raster")
        for r in range(4):
            sheet.write_row(r, 0, [(r * 300 + i) * 7919 % 10_007 + 0.125 for i in range(300)])

    doc = ingested(tmp_path, fill)
    found = [unit for p in rows(doc) for unit in units(p)]
    assert len(found) >= 12
    assert sum(stretch.count(".") for _, stretch in found) >= 4 * 300 * 0.7
    places = [index.split("\n")[0] for index, _ in found]
    assert all(place.startswith("Raster") for place in places)
    assert sum("!" in place for place in places) >= 8, places


def test_each_unit_says_the_names_of_its_amounts_once(tmp_path):
    # Each row writes the names itself, and is no wider than a unit. The search leaves out the amounts,
    # but whoever asks for a shelf has to find each of its rows.
    def fill(book):
        sheet = book.add_worksheet("Magazyn")
        sheet.write_row("A1", ["Miasto", *(f"Półka {i}" for i in range(30))])
        for r in range(50):
            amounts = [r * 10 + i for i in range(30)]
            # The last shelf is empty in most cities.
            sheet.write_row(r + 1, 0, [f"Miasto {r}", *amounts[: 30 if r % 10 == 0 else 29]])

    doc = ingested(tmp_path, fill)
    found = [unit for p in rows(doc) for unit in units(p)]
    held = [(index, stretch) for index, stretch in found if "Półka 17: " in stretch]
    assert len(held) >= 10
    for index, stretch in held:
        # A word that all the names have is no news behind the first one.
        said = index.split("\n")[-1].split(" | ")
        assert said == ["Półka 0", *map(str, range(1, 30 if "Półka 29: " in stretch else 29))], index
    cities = [line for index, _ in found for line in index.split("\n") if line.startswith("Miasto ")]
    assert [c.split(" | ")[0] for c in cities if c[7:9].strip().isdigit()] == [
        f"Miasto {r}" for r in range(50)
    ]
    # The whole passage as one text for a search says them once as well.
    texts = [text for text, packet in doc.records() if packet["kind"] == "row"]
    names = [text.replace("\n", " | ").split(" | ") for text in texts]
    assert names and all(said.count("Półka 17") + said.count("17") == 1 for said in names)
    # The first passage has the names above its rows as the sheet has them.
    assert all(text.count("Półka") == 1 for text in texts[1:])


def test_names_too_long_for_a_unit_keep_the_words_that_tell_them_apart(tmp_path):
    streets = [
        f"{word}{end}"
        for word in ("Birch", "Cedar", "Linden", "Willow", "Maple")
        for end in ("ford", "ham", "ley", "wick", "ton", "gate")
    ]
    names = [f"Average number of people who waited for a bus at the corner of {street}" for street in streets]

    def fill(book):
        sheet = book.add_worksheet("Buses")
        sheet.write_row("A1", ["Hour", *names])
        for r in range(40):
            sheet.write_row(r + 1, 0, [f"Hour {r}", *(r * 10 + i for i in range(30))])

    doc = ingested(tmp_path, fill)
    held = [(index, stretch) for p in rows(doc) for index, stretch in units(p) if ": " in stretch]
    # All rows, however many of them a unit holds
    assert sum(stretch.count("Hour: Hour ") for _, stretch in held) == 40
    for index, stretch in held:
        for street in streets:
            assert (street in index) == (street in stretch), (street, index)


def test_a_long_text_in_a_row_goes_on_with_the_label_and_the_name(tmp_path):
    story = " ".join(
        f"Le {i} mai, la pompe numéro {i} a été ouverte, nettoyée et remontée." for i in range(1, 120)
    )

    def fill(book):
        sheet = book.add_worksheet("Journal")
        sheet.write_row("A1", ["Pompe", "Montant", "Poste", "Équipe", "Récit", "Visa"])
        sheet.write_row("A2", ["P-11", 120, 4, "Nuit", "Rien à dire.", "ok"])
        sheet.write_row("A3", ["P-12", 340, 5, "Jour", story, "vu par Claire"])
        sheet.write_row("A4", ["P-13", 560, 6, "Nuit", "Rien non plus.", "ok"])

    doc = ingested(tmp_path, fill)
    found = [unit for p in rows(doc) for unit in units(p)]
    parts = [(index, stretch) for index, stretch in found if "nettoyée" in stretch]
    assert len(parts) > 5
    for index, _ in parts:
        assert "P-12" in index and "Récit: " in index and "P-11" not in index and "P-13" not in index
    together = "".join(stretch for _, stretch in found)
    assert all(together.count(f"la pompe numéro {i} a été") == 1 for i in range(1, 120))
    # What stands behind the text is found by the same row.
    (last,) = [index for index, _ in found if "Claire" in index]
    assert "P-12" in last and "Visa: vu par Claire" in last


def test_long_names_are_units_of_their_own_once_and_short_beside_their_rows(tmp_path):
    names = [
        f"How satisfied were you with service number {i} of the town hall during the last year?"
        for i in range(14)
    ]

    def fill(book):
        sheet = book.add_worksheet("Answers")
        sheet.write_row("A1", ["Person", *names])
        for r in range(900):
            sheet.write_row(r + 1, 0, [f"Person {r}", *((r + i) % 10 for i in range(14))])

    found = [units(p) for p in rows(ingested(tmp_path, fill))]
    assert len(found) > 2
    everywhere = [stretch for one in found for _, stretch in one]
    indexes = [index for one in found for index, _ in one]
    for name in names[1:]:
        assert sum(name in index for index in indexes) == 1
    # The rows say them again without the words that all of them share
    rest = [index for index in indexes if "Person 1" in index]
    assert len(rest) > 5
    for index in rest:
        assert names[0] in index and all(f"… {i} " in index for i in range(1, 14)), index
    people = [
        line.split(" | ")[0]
        for stretch in everywhere
        for line in stretch.split("\n")
        if line.startswith("Person ")
    ]
    assert [p for p in people if p[7:].isdigit()] == [f"Person {r}" for r in range(900)]


@pytest.mark.parametrize("size", [64, 300, 384, 1000, 4096])
def test_the_bounds_hold_for_tables_of_any_shape(tmp_path, size):
    draw = random.Random(size)
    words = [
        "ventil",
        "pumpe",
        "κύριος",
        "部品",
        "naïve",
        "façade",
        "lot",
        "seal",
        "vanne",
        "tuyau",
        "Größe",
        "Schritt",
    ]

    def value():
        kind = draw.random()
        if kind < 0.5:
            return draw.choice([draw.randrange(10**6), draw.random() * 1000, draw.randrange(2000, 2030)])
        if kind < 0.6:
            return " ".join(draw.choices(words, k=draw.choice([1, 3, 12, 200, 900])))
        return " ".join(draw.choices(words, k=draw.randrange(1, 4))) if kind < 0.8 else None

    def fill(book):
        for n in range(8):
            sheet = book.add_worksheet(f"S{n}" if n else "A name of thirty characters, so")
            columns = draw.choice([1, 2, 5, 23, 26, 70, 200])
            if n % 3:
                sheet.write_row(
                    0, 0, [" ".join(draw.choices(words, k=draw.choice([1, 2, 9]))) for _ in range(columns)]
                )
            for r in range(1, draw.choice([3, 9, 40])):
                for c in range(columns):
                    sheet.write(r, c, value())

    doc = ingested(tmp_path, fill, chunk_size=size)
    for packet in rows(doc):
        units(packet, size)


def test_the_widest_rows_take_no_longer_than_their_text(tmp_path):
    def spent(columns):
        def fill(book):
            sheet = book.add_worksheet("Wide")
            sheet.write_row(0, 0, [f"Column {i}" for i in range(columns)])
            for r in range(1, 5):
                sheet.write_row(r, 0, [f"Row {r}", *range(columns - 1)])

        path = written(tmp_path, fill)
        seconds = []
        for _ in range(3):
            start = time.process_time()
            (doc,) = doctwill.ingest(path)
            seconds.append(time.process_time() - start)
        return min(seconds), doc

    small, _ = spent(4_096)
    large, doc = spent(16_384)
    # Four times the columns take about four times as long, and not sixteen times.
    assert large < 10 * small
    found = [unit for p in rows(doc) for unit in units(p)]
    assert sum("Row 3" in index for index, _ in found) > 200


def test_a_short_passage_stays_one_vector(tmp_path):
    def fill(book):
        sheet = book.add_worksheet("Kasse")
        sheet.write_row("A1", ["Tag", "Bar", "Karte"])
        for r in range(20):
            sheet.write_row(r + 1, 0, [f"T{r}", r * 100 + 0.25, r + 0.5])

    (packet,) = rows(ingested(tmp_path, fill))
    (unit,) = packet.units
    assert unit["kind"] == "content" and unit["span"] == [0, len(packet["text"])]


def test_the_top_of_a_passage_is_in_its_first_unit(tmp_path):
    # Some of these rows nearly fill what a unit stands for, so that a title has no room beside them.
    def fill(book):
        for n in range(90, 130, 2):
            sheet = book.add_worksheet(f"Siatka {n}")
            sheet.write("A1", "Pomiary grubości ścianki rurociągu", book.add_format({"bold": True}))
            for r in range(12):
                sheet.write_row(r + 2, 0, [(r * 130 + i) * 7919 % 100_003 + 0.125 for i in range(n)])

    doc = ingested(tmp_path, fill)
    for packet in rows(doc):
        (first, stretch), *others = units(packet)
        assert stretch.startswith("Siatka") and "Pomiary grubości" in stretch.split("\n")[0]
        assert all("Pomiary grubości" in index for index, _ in [(first, stretch), *others])


@pytest.mark.parametrize("width", [45, 90])
def test_wide_macro_workbook_units_name_the_columns_of_the_row_labels(tmp_path, width):
    """The label columns identify both whole rows and a slice in the middle of a row."""
    import io

    from test_macro_passages import project

    path = tmp_path / "readings.xlsm"
    with writer.Workbook(path) as book:
        book.add_vba_project(io.BytesIO(project("Sub Store()\r\nEnd Sub")), is_stream=True)
        sheet = book.add_worksheet("Stock")
        names = ["Depot code", "Storage place", *(f"Sensor position {i}" for i in range(width))]
        sheet.write_row("A1", names)
        for i in range(1, 15):
            sheet.write_row(i, 0, [f"K-{i}", f"Park {i}", *(i * 100 + j for j in range(width))])

    (doc,) = doctwill.ingest(path)
    found = [index for packet in rows(doc) for index, _ in units(packet) if "Park " in index]
    assert len(found) > 2
    assert all("Depot code" in index and "Storage place" in index for index in found)
    assert any("Park 14" in index and "Sensor position" in index for index in found)
    assert all("1439" not in index for index in found)  # The amounts stay in the passage.
