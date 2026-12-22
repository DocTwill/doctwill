"""The packets of a drawing read its native model object by object, and leave a long value out without writing it."""

import json
import random

import doctwill
from doctwill import agent


def _drawing(path, vertices):
    """A DXF with two LINEs, one closed LWPOLYLINE of `vertices` points and a solid HATCH of a square, which a
    packet cites by its native record."""
    fields = [(0, "SECTION"), (2, "HEADER"), (9, "$ACADVER"), (1, "AC1027"), (0, "ENDSEC")]
    fields += [(0, "SECTION"), (2, "ENTITIES")]
    for k in range(2):
        fields += [(0, "LINE"), (5, f"{0x40 + k:X}"), (8, "WALL"), (10, 0), (20, 10 * k), (30, 0)]
        fields += [(11, 100), (21, 10 * k), (31, 0)]
    fields += [(0, "LWPOLYLINE"), (5, "80"), (8, "SITE"), (90, vertices), (70, 1)]
    for k in range(vertices):
        fields += [(10, k), (20, (k * 7) % 13)]
    fields += [(0, "HATCH"), (5, "90"), (100, "AcDbEntity"), (8, "FILL"), (100, "AcDbHatch")]
    fields += [(10, 0), (20, 0), (30, 0), (210, 0), (220, 0), (230, 1), (2, "SOLID"), (70, 1), (71, 0)]
    fields += [(91, 1), (92, 2), (72, 0), (73, 1), (93, 4)]
    fields += [(10, 0), (20, 0), (10, 40), (20, 0), (10, 40), (20, 40), (10, 0), (20, 40)]
    fields += [(97, 0), (75, 0), (76, 1), (98, 0)]
    fields += [(0, "ENDSEC"), (0, "EOF")]
    path.write_text("".join(f"{code}\n{value}\n" for code, value in fields))
    return path


def test_the_document_gives_the_occurrences_and_each_native_object_as_doc_cad_does(tmp_path):
    doc = doctwill.load(_drawing(tmp_path / "plan.dxf", 400))
    whole = doc.cad
    entities = whole["native"]["entities"]
    assert doc._cad_occurrences() == whole["occurrences"]
    assert [doc._cad_entity(i) for i in range(len(entities))] == entities
    assert doc._cad_handles() == [next(iter(e.values()))["common"]["handle"] for e in entities]
    assert len(entities) == 4
    assert doc._cad_entity(len(entities)) is None

    text = tmp_path / "note.md"
    text.write_text("# Note\n\nNo drawing here.\n")
    other = doctwill.load(text)
    assert other._cad_occurrences() is None
    assert other._cad_handles() == []
    assert other._cad_entity(0) is None


def test_a_native_model_past_the_output_limit_is_left_out_with_a_notice(tmp_path):
    # Written as JSON, the model of a drawing can be many times the size of the file. It is output, so the
    # output limit bounds it as it bounds the text: past the limit doc.cad keeps no native model.
    path = _drawing(tmp_path / "site.dxf", 4000)
    whole = doctwill.load(path)
    size = len(json.dumps(whole.cad["native"], separators=(",", ":")))
    text = len(whole.content.encode())
    assert text < size // 4
    kept = doctwill.load(path, max_output_bytes=size + size // 10)
    assert kept.cad["native"] == whole.cad["native"]
    assert not any("native model" in w for w in kept.warnings)
    cut = doctwill.load(path, max_output_bytes=size // 2)
    assert cut.cad["native"] is None
    assert [w for w in cut.warnings if "native model" in w] == [
        f"doc.cad keeps no native model: written as JSON it passes max_output_bytes ({size // 2})"
    ]
    assert cut.content == whole.content
    assert cut.cad["occurrences"] == whole.cad["occurrences"]
    assert cut._cad_entity(0) is None


def test_a_packet_cites_the_native_record_of_its_object(tmp_path):
    path = _drawing(tmp_path / "plan.dxf", 400)
    native = {
        format(fields["common"]["handle"], "X"): (name, fields)
        for name, fields in (next(iter(e.items())) for e in doctwill.load(path).cad["native"]["entities"])
    }
    cited = 0
    for packet in doctwill.read_agent(path).chunks():
        drawing = packet.get("drawing")
        if not drawing or "definition" not in drawing:
            continue
        name, fields = native[drawing["occurrence"]["handle"]]
        assert drawing["definition"]["type"] == name
        for key, value in drawing["definition"]["local"].items():
            assert fields[key] == value
        cited += 1
    assert cited


def _value(rng, depth=0):
    kind = rng.randrange(9 if depth < 3 else 6)
    if kind == 0:
        return "".join(rng.choice('ab"\\\n\t\x01é漢 ') for _ in range(rng.randrange(40)))
    if kind == 1:
        return rng.randrange(-(10**12), 10**12)
    if kind == 2:
        return rng.uniform(-1e6, 1e6) * rng.choice((1, 1e-9, 1e12))
    if kind == 3:
        return rng.choice((True, False))
    if kind == 4:
        return None
    if kind == 5:
        return rng.randrange(10)
    if kind in (6, 7):
        return [_value(rng, depth + 1) for _ in range(rng.randrange(60))]
    return {
        rng.choice(("x", "layer", "\\name", str(rng.randrange(99)))): _value(rng, depth + 1)
        for _ in range(rng.randrange(12))
    }


def test_the_bound_says_longer_only_of_a_value_whose_json_is_longer():
    rng = random.Random(7)
    decided = 0
    for _ in range(3000):
        value = _value(rng)
        length = len(agent._encode(value))
        for limit in (0, 5, 64, 300, 1024):
            if agent._surely_longer(value, limit):
                assert length > limit
                decided += 1
    assert decided > 1000
    # Each character of a string and its two quotes count, so a string is decided exactly.
    assert not agent._surely_longer("x" * 1022, 1024)
    assert agent._surely_longer("x" * 1023, 1024)
    # A short value is never decided; it is measured.
    assert not agent._surely_longer({"layer": "WALL", "closed": True, "points": [[0.0, 1.0]]}, 1024)


def test_a_value_is_repeated_exactly_when_its_json_is_short_enough():
    rng = random.Random(11)
    values = [_value(rng) for _ in range(3000)]
    # Strings about as long as the limit, with and without characters that JSON escapes.
    for n in range(agent._REPEATED - 8, agent._REPEATED + 3):
        values += ["x" * n, "é" * n, "x" * (n - 1) + '"', "\t" + "x" * (n - 2), "x" * (n - 1) + "\x7f"]
    values += [10**1100, -(10**30), 1e300, [list(range(150))] * 3, {"k": "v" * 1000}]
    for value in values:
        assert agent._repeatable(value) == (len(agent._encode(value)) <= agent._REPEATED), repr(value)[:80]


def test_a_long_outline_is_left_out_without_being_written(monkeypatch):
    written = []

    def encode(value):
        text = encode.original(value)
        written.append(len(text))
        return text

    encode.original = agent._encode
    monkeypatch.setattr(agent, "_encode", encode)
    points = [[float(k), 0.5, 0.0] for k in range(100_000)]
    omitted = []
    kept = agent._short(
        {"layer": "SITE", "local": {"points": points, "flags": 1}, "vertices": points}, omitted
    )
    assert kept == {"layer": "SITE", "local": {"flags": 1}}
    assert omitted == ["local.points", "vertices"]
    assert all(length <= agent._REPEATED for length in written)
