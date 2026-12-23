"""The answer, its scope and its limitations must travel in the same evidence packet."""

import json
import random

import doctwill
import pytest


def test_compact_byte_bound_preserves_escaped_values_and_packet_limits(monkeypatch):
    from doctwill import agent
    from doctwill._native import _fits_bytes, _TokenCounter, count_tokens

    def measure(text):
        return count_tokens(text)

    measure._byte_bound = True
    measure._counter = _TokenCounter()
    payload = {"k\n🚰": [0.01, -(2**63), None, {}, [], True, {"x": '\0\t"\\ö'}]}
    encoded = agent._encode(payload)
    n = count_tokens(encoded)
    assert not _fits_bytes(payload, len(encoded.encode()) - 1)
    assert not agent._fits(payload, n - 1, measure)
    assert agent._fits(payload, n, measure)
    assert not agent._fits(payload, len(encoded) - 1, len)
    for value in (float("nan"), float("inf"), 10**1000, object()):
        assert not _fits_bytes({"k": value}, 4096)
    with pytest.raises(ValueError, match="Out of range"):
        agent._fits({"number": float("nan")}, 4096, measure)
    cycle = []
    cycle.append(cycle)
    assert not _fits_bytes({"k": cycle}, 4096)

    def unnecessary(_):
        raise AssertionError("A small valid packet needs no serialization")

    monkeypatch.setattr(agent, "_encode", unnecessary)
    assert agent._fits(payload, 4096, measure)


def _written(folder):
    """Files whose packets meet all that a packet gets at its end: a title, places, the words of a drawing in lower
    case, a table with the text beside it, cells, links between blocks."""
    words = ['say "yes"', "a\\\\b", "naïve 🚰", "x\u0001y", "Ⱥ and İ", "see Table 2", "12.5 %"]
    parts = ["<html><head><title>Pumps of the north</title></head><body><h1>Pumps of the north</h1>"]
    for n in range(12):
        parts.append(f"<h2>Part {n} › {words[n % 7]}</h2>")
        parts += [f"<p>{' '.join(words[(n + k * j) % 7] for j in range(3 + 9 * k))}.</p>" for k in range(5)]
        rows = "".join(f"<tr><td>{words[r % 7]}</td><td>{r * n}</td></tr>" for r in range(2 + 6 * (n % 4)))
        parts.append(
            f"<table><tr><th colspan=2>Sizes {n}</th></tr><tr><th>Name</th><th>Size</th></tr>{rows}</table>"
        )
    (folder / "pumps.html").write_text("".join(parts), encoding="utf-8")
    fields = [(0, "SECTION"), (2, "ENTITIES")]
    for n in range(90):
        text = ["PUMP HOUSE", "ȺȺȺȺ GROẞ", "İZMİR 5", 'VALVE "A"', "SEE ROOM 12", "DN 50"][n % 6]
        place = [(10, n % 9 * 40), (20, n // 9 * 11), (30, 0), (40, 2.5)]
        fields += [(0, "TEXT"), (5, f"{n + 256:X}"), (8, f"LAYER {n % 4}"), *place, (1, f"{text} {n}")]
    fields += [(0, "ENDSEC"), (0, "EOF")]
    (folder / "plan.dxf").write_text(
        "".join(f"{code}\n{value}\n" for code, value in fields), encoding="utf-8"
    )
    return [folder / "pumps.html", folder / "plan.dxf"]


@pytest.mark.parametrize("size", [4, 24, 90, 200, 280, 330, 420, 4096])
def test_a_packet_measured_in_parts_is_the_same(size, monkeypatch, tmp_path):
    from doctwill import agent

    def packets():
        return [
            [dict(c) for c in item.chunks] for item in doctwill.ingest(_written(tmp_path), chunk_size=size)
        ]

    found = packets()
    assert all(found)
    monkeypatch.setattr(agent, "_left", lambda *_: None)
    assert packets() == found


def test_a_packet_with_room_is_measured_as_a_whole_only_once(monkeypatch, tmp_path):
    from doctwill import agent, ingestion

    whole, again = [], []

    def once(payload, limit, measure, left=agent._left):
        whole.append(payload)
        return left(payload, limit, measure)

    def twice(payload, limit, measure, fits=agent._fits):
        again.append(payload)
        return fits(payload, limit, measure)

    monkeypatch.setattr(agent, "_left", once)
    monkeypatch.setattr(agent, "_fits", twice)
    monkeypatch.setattr(ingestion, "_fits", twice)
    found = [item.chunks for item in doctwill.ingest(_written(tmp_path))]
    assert all(found) and len(whole) == sum(map(len, found))
    assert not again


def test_what_a_packet_leaves_of_its_budget_is_never_too_much():
    from doctwill import agent, ingestion
    from doctwill._native import _json_left

    pick = random.Random(1223)
    letters = ["a", "Ⱥ", '"', "\\", "\n", "\u0001", "🚰", "ß", " "]

    def text(most):
        return "".join(pick.choices(letters, k=pick.randrange(most)))

    def size(value):
        return len(agent._encode(value).encode())

    yes = no = 0
    for _ in range(3_000):
        body = text(60)
        blocks = [{"id": f"g{n}", "page": n, "box": [0.25, -1.5]} for n in range(pick.randrange(5))]
        packet = {"document": {"name": text(9)}, "text": body, "evidence": blocks}
        view, name, index = text(60), text(30), pick.choice([None, text(90)])
        budget = pick.randrange(100, 700)
        left = _json_left(packet, budget)
        assert left is None or size(packet) + left <= budget
        for more in ({"context_nodes": [], "index_text": view}, {"index_text": view}):
            packet |= more
            left = None if left is None else _json_left(more, left)
            assert left is None or size(packet) + left <= budget
        if left is None:
            continue
        roomy = ingestion._roomy(packet, left, name, index)
        packet["document"]["title"] = name
        packet["index_text"] = index or view
        for block in blocks:
            block["span"] = [len(body), len(body)]
        assert not roomy or size(packet) <= budget
        yes, no = yes + roomy, no + (not roomy)
    assert yes > 200 and no > 200


def test_native_schema_record_and_table():
    source = b'{"account":"000123","adjustment":-1.25}\n'
    rec = doctwill.load_bytes("input.jsonl", source).to_agent()
    assert rec["schema"] == "doctwill.agent.v1"
    assert rec["data"]["records"][0]["value"] == json.loads(source)
    assert rec["program"]["executed"] is False
    body = b"<h1>Plant</h1><table><tr><th>Side</th><th>Load</th></tr><tr><td>A</td><td>44</td></tr></table>"
    doc = doctwill.load_bytes("notes.html", body, include_table_cells=True)
    view = doc.to_agent()
    assert view["prose"][0]["kind"] == "heading"
    assert view["data"]["tables"][0]["id"] == "table:1"
    assert len(view["data"]["tables"][0]["cells"]) == 4
    assert len([e for e in view["relations"] if e["type"] == "row_of"]) == 2
    assert doc.cad is None


def test_packet_separates_calculated_and_measured(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    file = tmp_path / "汇总.xlsx"
    with writer.Workbook(file) as book:
        for name, v in [("North", 8), ("South", 19), ("Total", 27)]:
            sheet = book.add_worksheet(name)
            sheet.write_row("A1", ["SKU", "Demand", "Unit"])
            sheet.write_row("A2", ["0001", v, "箱"])
            sheet.write_row("A3", ["0002", 16, "箱"])
            if name == "Total":
                sheet.write_formula("B2", "=North!B2+South!B2", None, 27)
                sheet.write_formula("B3", "=INDIRECT(A4)", None, 42)
                sheet.insert_button("E1", {"macro": "Unknown", "caption": "Reconcile"})
    a = doctwill.read_agent(file, include_workflows=True)
    packets = list(a.chunks())
    known = next(c for c in packets if c["kind"] == "formula" and c["evidence"][0]["cell"] == "B2")
    assert not known["program"]["executed"]
    cell = known["program"]["formulas"][0]
    assert str(cell["cached"]) == "27"
    assert [(p["sheet"], p["range"], p["value"]) for p in cell["inputs"]] == [
        ("North", "B2", "8"),
        ("South", "B2", "19"),
    ]
    data = list(a.chunks(category="data"))
    assert all(c["kind"] == "row" for c in data)
    dynamic = next(c for c in data if c["data"]["sheet"] == "Total" and c["evidence"][0]["range"] == "A3:C3")
    assert dynamic["limitations"] and dynamic["program"]["partial"]
    assert dynamic["program"]["formulas"][0]["dynamic"]
    button = next(p for p in packets if p["kind"] == "control")
    assert button["limitations"] and button["program"]["nodes"][0]["unresolved"]
    view = a.to_dict()
    ids = {b["id"] for b in view["layout"]["nodes"]}
    assert all(e["source"] in ids and e["target"] in ids for e in view["layout"]["relations"])
    assert all(s["id"] in ids for p in packets for s in p["evidence"])


def test_split_inventory_rows_keep_dependencies(tmp_path):
    writer = pytest.importorskip("xlsxwriter")
    path = tmp_path / "production.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Runs")
        sheet.write_row(0, 0, ["Lot", *[f"Q{n}" for n in range(1, 13)]])
        sheet.write_row(1, 0, ["L-007", 10])
        for n in range(2, 13):
            sheet.write_formula(1, n, "=B2*2", None, 20)
    agent = doctwill.read_agent(path, sheet_mode="physical", include_workflows=True)
    packets = [p for p in agent.chunks(max_size=1700, category="data") if p["evidence"][0]["row"] == 2]
    assert len(packets) > 1
    cells = []
    for p in packets:
        assert "L-007" in p["text"]
        assert len(json.dumps(p, ensure_ascii=False, separators=(",", ":"))) <= 1700
        values = p["data"]["cells"]
        cells.extend(v["cell"] for v in values)
        assert {e["cell"] for e in p.get("program", {}).get("formulas", [])} == {
            v["cell"] for v in values if v.get("value_source") == "cached"
        }
    assert len(set(cells)) == len(cells) == 13


def test_drawing_coordinates_and_agent(tmp_path):
    p = tmp_path / "pipe.dxf"
    fields = [
        (0, "SECTION"),
        (2, "HEADER"),
        (9, "$ACADVER"),
        (1, "AC1027"),
        (9, "$INSUNITS"),
        (70, 4),
        (0, "ENDSEC"),
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LINE"),
        (5, "FD"),
        (8, "Route"),
        (10, 4),
        (20, 6),
        (30, 2),
        (11, 7),
        (21, 10),
        (31, 2),
        (0, "ENDSEC"),
        (0, "EOF"),
    ]
    p.write_text("".join(f"{code}\n{val}\n" for code, val in fields))
    a = doctwill.read_agent(p)
    cad = a.to_dict()["drawing"]
    loc = next(m for m in cad["occurrences"] if m["kind"] == "LINE")
    assert loc["world"] == {"start": [4, 6, 2], "end": [7, 10, 2], "length": 5}
    (packet,) = a.chunks(category="drawing")
    assert packet["drawing"]["units"] == "mm"
    assert packet["drawing"]["occurrence"]["handle"] == "FD"
    assert packet["evidence"][0]["layer"] == "Route"
    with pytest.raises(doctwill.UnsupportedFormatError):
        doctwill.load_bytes("legacy.dwg", b"AC1004" + bytes(1024))


def test_packets_of_a_long_outline_repeat_only_its_short_values(tmp_path):
    p = tmp_path / "outline.dxf"
    fields = [
        (0, "SECTION"),
        (2, "ENTITIES"),
        (0, "LWPOLYLINE"),
        (5, "A0"),
        (8, "Shore"),
        (90, 3000),
        (70, 1),
    ]
    for k in range(3000):
        fields += [(10, f"{k * 0.731:.4f}"), (20, f"{(k % 97) * 1.113:.4f}")]
    fields += [(0, "ENDSEC"), (0, "EOF")]
    p.write_text("".join(f"{code}\n{val}\n" for code, val in fields))
    (result,) = doctwill.ingest(p)
    packets = [c for c in result.chunks if c.get("drawing")]
    assert packets
    for packet in packets:
        # The points of the passage are in its text; the whole outline is in doc.cad.
        assert "incomplete evidence: increase max_size before answering" not in packet["limitations"]
        assert packet["drawing"]["occurrence"]["handle"] == "A0"
        assert "vertices" not in packet["drawing"]["occurrence"].get("world", {})
        assert "world.vertices" in packet["drawing"]["omitted"]["fields"]
    doc = doctwill.load(p)
    (outline,) = [o for o in doc.cad["occurrences"] if o["handle"] == "A0"]
    assert len(outline["world"]["vertices"]) == 3000
