"""The notes on the cells of old workbooks, on files made here.

Excel shows a note when somebody points at its cell. So the text of a sheet leaves notes out and counts them, as it
does for later workbooks, and the passages hold those of the cells that show.
"""

import json
import struct

import doctwill
import pytest
from test_damaged_xls import before_excel_5, packed
from test_old_workbooks import STOCK, book, note, rows

NOTES = {(0, 1): "Without tax", (1, 1): "Since May\nin euros", (2, 0): "Only with a washer", (8, 7): "Beside"}


def hidden_row(row):
    return (0x0208, struct.pack("<8H", row, 0, 4, 255, 0, 0, 0x20, 15))


def hidden_column(column):
    return (0x007D, struct.pack("<6H", column, column, 0, 0, 1, 0))


def notes(said, author="", first=1):
    return [
        record
        for number, ((row, column), words) in enumerate(said.items(), first)
        for record in note(row, column, number, words, author)
    ]


def early(row, column, words):
    """A note before Excel 97: 2,048 bytes in a record, and what is left in more of them, which name no cell."""
    raw = words.encode("cp1252")
    parts = [raw[at : at + 2048] for at in range(0, len(raw), 2048)]
    places = [(row, column, len(raw)), *[(0xFFFF, 0, len(part)) for part in parts[1:]]]
    return [(0x001C, struct.pack("<3H", *place) + part) for place, part in zip(places, parts, strict=True)]


def ingest(tmp_path, data, name="lager.xls"):
    path = tmp_path / name
    path.write_bytes(data)
    (given,) = doctwill.ingest(path)
    return given


def told(given):
    return [chunk["text"] for chunk in given.chunks if chunk["kind"] == "note"]


def test_the_text_counts_the_notes_and_the_passages_hold_them(tmp_path):
    secret = {(4, 0): "secret row", (0, 5): "secret column"}
    lines = [hidden_row(4), hidden_column(5), *rows(STOCK), *notes(NOTES), *notes(secret, first=9)]
    data = book(
        ("Lager", 0, lines),
        ("Leer", 0, notes({(0, 0): "On an empty sheet", (3, 0): " \n"})),
        ("Geheim", 1, [*rows([["Part"]]), *notes({(0, 0): "secret sheet"})]),
    )
    doc = doctwill.load_bytes("lager.xls", data)
    assert doc.metadata["hidden_content"] == {"notes": 7, "sheets": 1} and doc.warnings == []
    assert not any(words in doc.content for words in [*NOTES.values(), "Beside", "empty", "secret"])
    given = ingest(tmp_path, data)
    assert (given.status, given.hidden_content) == ("ok", {"notes": 2, "sheets": 1})
    assert "secret" not in json.dumps([dict(chunk) for chunk in given.chunks])
    *_, first, second = given.chunks
    assert first["text"] == (
        "Lager › Notes\nPrice (B1): Without tax\n\nBolt · Price (B2): Since May\nin euros\n\n"
        "Nut (A3): Only with a washer\n\nH9: Beside"
    )
    assert second["text"] == "Leer › Notes\nA1: On an empty sheet"
    assert [(chunk["kind"], chunk["category"]) for chunk in (first, second)] == [("note", "prose")] * 2
    assert (first["context"], second["context"]) == (["Lager"], ["Leer"])
    cited = [(place["sheet"], place["cell"]) for place in first["evidence"]]
    assert cited == [("Lager", "B1"), ("Lager", "B2"), ("Lager", "A3"), ("Lager", "H9")]
    assert first["text"] in [text for text, _ in given.records()]


def test_the_passage_is_that_of_a_later_workbook(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    table = [
        ["Stock", None, "Price", "Count"],
        ["Bolt", "M4", 2.5, 4],
        ["Nut", "M4", 0.5, 30],
    ]
    said = {
        (0, 2): "Without tax",
        (1, 2): "Since May",
        (1, 3): "a\n\n  b ",
        (2, 1): "C:\\tmp\\x",
        (2, 3): "3",
        (6, 6): "?",
    }
    with writer.Workbook(tmp_path / "new.xlsx") as out:
        sheet = out.add_worksheet("Lager")
        for r, line in enumerate(table):
            sheet.write_row(r, 0, line)
        for (row, column), words in said.items():
            sheet.write_comment(row, column, words)
    (new,) = doctwill.ingest(tmp_path / "new.xlsx")
    old = ingest(tmp_path, book(("Lager", 0, [*rows(table), *notes(said)])))
    assert told(old) == told(new) != []


def test_the_author_stands_with_a_note_that_does_not_name_them(tmp_path):
    lines = [
        *rows(STOCK),
        *notes({(1, 1): "Mia:\nIn euros", (2, 1): "In euros", (7, 7): "Beside"}, "Mia"),
    ]
    given = ingest(tmp_path, book(("Lager", 0, lines)))
    assert told(given) == [
        "Lager › Notes\nBolt · Price (B2): Mia:\nIn euros\n\nNut · Price (B3, Mia): In euros\n\nH8 (Mia): Beside"
    ]


def test_a_note_before_excel_97_is_read_too(tmp_path):
    long = " ".join(f"word{n}" for n in range(500)) + " café"
    lines = [*rows(STOCK, page="cp1252"), *early(1, 1, long), *early(2, 0, "Only with a washer")]
    given = ingest(tmp_path, book(("Lager", 0, lines), early=True, page=1252))
    assert told(given) == [f"Lager › Notes\nBolt · Price (B2): {long}\n\nNut (A3): Only with a washer"]
    assert "hidden_content" in doctwill.load(tmp_path / "lager.xls").metadata
    sheet = before_excel_5(4)
    data = sheet[:-4] + packed(early(1, 1, "Since May")) + sheet[-4:]
    given = ingest(tmp_path, data)
    assert [text.split("\n", 1)[1] for text in told(given)] == ["Pump · Price (B2): Since May"]
    with doctwill.read_workbook(data, filename="old.xls") as found:
        assert found.sheets[0].comments == {"B2": "Since May"}


@pytest.mark.parametrize(
    ("count", "looks", "parts", "words"),
    [
        (9, 0, [b"\0Since May"], "Since May"),
        (9, 8, [b"\0Since May", bytes(8)], "Since May"),
        (
            9,
            16,
            [b"\0Since ", "\1May".encode("latin1")[:1] + "May".encode("utf-16-le"), bytes(9)],
            "Since May",
        ),
        (40, 16, [b"\0Since May"], "Since May"),
        (5, 16, [b"\0Since May", bytes(16)], "Since"),
        (2, 16, [b"\1" + bytes.fromhex("4d00 00d8"), bytes(16)], "M\ufffd"),
    ],
)
def test_the_letters_of_a_note_count_and_not_its_looks(tmp_path, count, looks, parts, words):
    first, body, _, _, last = note(1, 1, 1, "")
    body = (body[0], struct.pack("<HHHHHHHI", 0, 0, 0, 0, 0, count, looks, 0))
    lines = [
        *rows(STOCK),
        first,
        body,
        *[(0x003C, part) for part in parts],
        last,
        *notes({(2, 0): "Next"}, first=2),
    ]
    given = ingest(tmp_path, book(("Lager", 0, lines)))
    assert told(given) == [f"Lager › Notes\nBolt · Price (B2, Ann): {words}\n\nNut (A3): Next"]
    assert given.status == "ok"


def test_only_what_shows_names_a_note(tmp_path):
    silent = 2
    lines = [
        hidden_column(1),
        *rows([["Part", "secret", "Price", "Count"], ["Bolt", "secret", 2.5, 4], ["Nut", "secret", 0.5, 30]]),
        *[(0x0204, struct.pack("<HHHH", 4, 0, silent, 6) + b"\0secret"), *rows([[None, None, 7, 8]], 4)],
        *notes({(1, 2): "one", (1, 3): "two", (4, 0): "three", (4, 2): "four"}),
    ]
    given = ingest(tmp_path, book(("Lager", 0, lines)))
    (text,) = told(given)
    assert text.startswith("Lager › Notes\nBolt · Price (C2): one\n\nBolt · Count (D2): two\n\n")
    assert "secret" not in json.dumps([dict(chunk) for chunk in given.chunks])


def test_many_notes_take_more_than_one_passage(tmp_path):
    said = {(row, 3): f"Note {row} " + "word " * (900 if row == 7 else 12) + "end." for row in range(400)}
    given = ingest(tmp_path, book(("Lager", 0, [*rows([["Part", "Price"]]), *notes(said)])))
    texts = told(given)
    assert len(texts) > 2 and all(text.startswith("Lager › Notes\n") for text in texts)
    whole = " ".join(text.removeprefix("Lager › Notes\n") for text in texts)
    for row, words in ((row, words) for (row, _), words in said.items()):
        assert " ".join(f"D{row + 1}: {words}".split()) in " ".join(whole.split())
    cited = [
        place["cell"] for chunk in given.chunks if chunk["kind"] == "note" for place in chunk["evidence"]
    ]
    assert list(dict.fromkeys(cited)) == [f"D{row + 1}" for row in range(400)]


@pytest.mark.parametrize(("limit", "value"), [("max_blocks", 5), ("max_output_bytes", 130)])
def test_notes_beyond_a_limit_are_missed(limit, value):
    lines = [*rows(STOCK), *notes({(1, 1): "one", (1, 2): "word " * 40, (2, 1): "word " * 40})]
    data = book(("Lager", 0, lines))
    doc, found = doctwill.Loader(**{limit: value})._noted("lager.xls", data)
    assert doc.warnings == [f"Left out 2 notes of sheet Lager: {limit} ({value}) is reached."]
    assert doc.metadata["incomplete"] and [place for place, _ in found] == [("Lager", "B2")]


def test_every_way_to_the_passages_has_the_notes(tmp_path):
    data = book(("Lager", 0, [*rows(STOCK), *notes(NOTES)]))
    first = told(ingest(tmp_path, data))
    (tmp_path / "other.xls").write_bytes(data)
    given = [told(item) for item in doctwill.ingest([tmp_path / "lager.xls", tmp_path / "other.xls"])]
    assert given == [first] * 2
    chunks = doctwill.convert(tmp_path / "lager.xls", to="chunks")
    assert [chunk["text"] for chunk in chunks if chunk["packet"]["kind"] == "note"] == first
    graph = doctwill.read_layout(tmp_path / "lager.xls", include_notes=True)
    assert [b.source["cell"] for b in graph.blocks if b.kind == "note"] == ["B1", "B2", "A3", "H9"]
    assert not [b for b in doctwill.read_layout(tmp_path / "lager.xls").blocks if b.kind == "note"]
