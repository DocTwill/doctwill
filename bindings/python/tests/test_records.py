"""A JSON record reads like a record: where it stands, then its keys with their values."""

import gc
import json
import uuid

import doctwill
from doctwill._native import count_tokens
from doctwill.layers import UNIT


def test_small_records_of_one_array_share_a_passage_named_by_their_paths(tmp_path):
    f = tmp_path / "clinics.json"
    data = [{"name": f"Clinic {i}", "city": "Hsinchu", "phone": f"03-55{i:04d}"} for i in range(40)]
    f.write_text(json.dumps(data, ensure_ascii=False))
    (doc,) = doctwill.ingest(f, chunk_size=384)
    packets = doc.chunks
    assert 1 < len(packets) < 20
    # Each record stands whole in one passage, in order, and the passage holds the parsed records.
    assert [e["element"] for p in packets for e in p["evidence"]] == list(range(1, 41))
    assert [r for p in packets for r in p["data"]] == data
    content = json.dumps(data, indent=2, ensure_ascii=False)
    for p in packets:
        for line in p["text"].split("\n"):
            assert "  " + line in content or line in content
    index, _ = next(iter(doc.records()))
    assert index.startswith("$[0]\nname: Clinic 0\ncity: Hsinchu\nphone: 03-550000\n$[1]\nname: Clinic 1")
    assert not set('"{}') & set(index)
    assert all(count_tokens(text) <= 384 for text, _ in doc.records())
    # At the default size a passage of records is still one search unit, text and index text, and small
    # records join as they do at 384 tokens.
    (whole,) = doctwill.ingest(f)
    assert 1 < len(whole.chunks) <= len(packets)
    assert all(count_tokens(p["text"]) <= UNIT for p in whole.chunks)
    assert [r for p in whole.chunks for r in p["data"]] == data
    # convert() gives the same passages; its content layer is the index text of records(), and so is the
    # one search unit of each of these passages, which it embeds by default.
    chunks = doctwill.convert(f, to="chunks")
    assert [c["text"] for c in chunks] == [p["text"] for p in whole.chunks]
    indexes = [index for index, _ in whole.records()]
    assert [[e["text"] for e in c["embed"]] for c in chunks] == [[index] for index in indexes]
    content = doctwill.convert(f, to="chunks", layers=["content"])
    assert [c["embed"] for c in content] == [[{"layer": "content", "text": index}] for index in indexes]


def test_a_large_document_is_cut_between_elements_and_each_piece_names_its_path(tmp_path):
    f = tmp_path / "dataset.json"
    fields = [
        {"id": f"field_{i}", "label": {"en": f"Label {i}", "fr": f"Libellé {i}"}, "notes": "word " * 30}
        for i in range(30)
    ]
    data = {"title": "Register", "resources": [{"name": "main", "fields": fields}]}
    f.write_text(json.dumps(data, ensure_ascii=False))
    (doc,) = doctwill.ingest(f, chunk_size=256)
    texts = [p["text"] for p in doc.chunks]
    # In order the pieces give back the document, and every piece holds whole lines.
    assert "\n".join(texts) == "```json\n" + json.dumps(data, indent=2, ensure_ascii=False) + "\n```"
    assert len(texts) > 5
    views = [index for index, _ in doc.records()]
    assert all(count_tokens(v) <= 256 for v in views)
    seventh = next(v for v in views if "id: field_7\n" in v)
    # A key that holds keys stands once, and its keys follow it, indented.
    assert (
        "$.resources[0].fields[7]\nid: field_7\nlabel:\n  en: Label 7\n  fr: Libellé 7\nnotes: word"
        in seventh
    )
    assert '"' not in seventh
    # A piece never starts inside an element of the array: it starts with the line of a key or a bracket.
    for text in texts[1:]:
        assert text.lstrip().startswith(('"', "{", "}", "]", "```"))


def test_json_lines_join_and_each_line_stays_whole(tmp_path):
    f = tmp_path / "events.jsonl"
    rows = [{"id": i, "event": f"valve {i} opened"} for i in range(30)]
    f.write_text("".join(json.dumps(r) + "\n" for r in rows))
    (doc,) = doctwill.ingest(f, chunk_size=256)
    assert 1 < len(doc.chunks) < 30
    assert [e["first"] for p in doc.chunks for e in p["evidence"]] == list(range(1, 31))
    index, packet = next(iter(doc.records()))
    assert index.startswith("id: 0\nevent: valve 0 opened\nid: 1\n")
    assert packet["data"][:2] == rows[:2]
    assert packet["text"].split("\n")[:2] == [json.dumps(r) for r in rows[:2]]


def test_convert_places_records_that_are_not_objects(tmp_path):
    # A line of JSON Lines can be any JSON value; a passage of one such record or of several still has its place.
    for name, text in (("points.jsonl", '[1, 2]\n[3, 4]\n5\n"six"\n'), ("pair.jsonl", "[7, 8]\n")):
        f = tmp_path / name
        f.write_text(text)
        chunks = doctwill.convert(f, to="chunks")
        (doc,) = doctwill.ingest(f)
        assert [c["text"] for c in chunks] == [p["text"] for p in doc.chunks] != []
        assert all(c["source"]["lines"] and c["cite"].startswith(f"{name}, line") for c in chunks)


def test_records_in_another_language_and_a_line_that_is_not_json(tmp_path):
    f = tmp_path / "lager.jsonl"
    rows = [{"Artikel": f"Pumpe {i}", "Lager": {"Ort": "Köln", "Regal": f"R{i}"}} for i in range(12)]
    lines = [json.dumps(r, ensure_ascii=False) for r in rows]
    lines.insert(6, '{"Artikel": "Ventil", "Lager": ')
    f.write_text("\n".join(lines) + "\n", encoding="utf-8")
    (doc,) = doctwill.ingest(f, chunk_size=256)
    views = [index for index, _ in doc.records()]
    assert views[0].startswith("Artikel: Pumpe 0\nLager:\n  Ort: Köln\n  Regal: R0\nArtikel: Pumpe 1\n")
    # The malformed line remains literal, separate from both stretches of whole records.
    runs = [[e["first"] for e in p["evidence"]] for p in doc.chunks]
    assert [n for run in runs for n in run] == list(range(1, 14))
    damaged = doc.chunks[runs.index([7])]
    assert "Ventil" in damaged["text"] and "data" not in damaged
    assert all("partial document" in p["limitations"] for p in doc.chunks)
    assert all(run == list(range(run[0], run[0] + len(run))) for run in runs)
    assert any(run[-1] == 6 for run in runs) and any(run[0] == 8 for run in runs)


def test_json_in_a_document_keeps_its_syntax(tmp_path):
    # Only a JSON file holds records. JSON quoted in a document, here a Markdown code block, is text of that
    # document and is indexed as written.
    f = tmp_path / "setup.md"
    f.write_text('Set the pump:\n\n```json\n{"name": "pump", "city": "Köln"}\n```\n', encoding="utf-8")
    (doc,) = doctwill.ingest(f)
    index = "\n".join(index for index, _ in doc.records())
    assert '{"name": "pump", "city": "Köln"}' in index and "name: pump" not in index


def test_no_line_of_a_document_stays_in_memory_after_its_read(tmp_path):
    # The tokens of each line are counted once per document and kept with it, never for the process.
    mark = f"okapi-{uuid.uuid4().hex}"
    f = tmp_path / "people.jsonl"
    f.write_text("".join(json.dumps({"id": i, "note": f"{mark} {i}"}) + "\n" for i in range(40)))
    (doc,) = doctwill.ingest(f, chunk_size=384)
    assert any(mark in p["text"] for p in doc.chunks)
    del doc
    gc.collect()
    # What any object refers to, a cache's keys included: no text of the document but this test's own mark.
    held = {
        type(o).__name__
        for o in gc.get_objects()
        for r in gc.get_referents(o)
        if isinstance(r, str) and mark in r and r is not mark
    }
    assert held == set()
