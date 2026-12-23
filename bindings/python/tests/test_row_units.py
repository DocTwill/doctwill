"""Different numeric rows need their own search text when tables would otherwise tie."""

import doctwill
import pytest
from doctwill._native import count_tokens


def _tables(tmp_path, both=True, more=0):
    from docx import Document

    doc = Document()
    for k in (1, 2, 3):
        t = doc.add_table(rows=1, cols=3)
        labels = ["廠區", "進料 (kg)", "退料 (kg)"]
        for cell, value in zip(t.rows[0].cells, labels, strict=True):
            cell.text = value
        for i, name in enumerate(["東門", "長江", "山區", *(f"第{n}站" for n in range(more))]):
            nums = [(100 + i) * (k if both else 1), 10 + i]
            for cell, value in zip(t.add_row().cells, [name, *map(str, nums)], strict=True):
                cell.text = value
        doc.add_paragraph()
    path = tmp_path / "monthly.docx"
    doc.save(path)
    return path


@pytest.mark.parametrize("more", [0, 18, 34])
def test_identical_table_words_do_not_hide_the_amount_that_tells_rows_apart(tmp_path, more):
    path = _tables(tmp_path, more=more)
    (doc,) = doctwill.ingest(path)
    tables = [p for p in doc.chunks if p["kind"] == "table"]
    assert len(tables) == 3
    assert len({p.layers[0]["text"] for p in tables}) == 1
    for k, packet in enumerate(tables, 1):
        units = packet.units
        assert len(packet._units) == 3 + more
        # The rows are searched one by one, but not where each would give a reader the whole table.
        assert len({u["excerpt"] for u in units}) == len(units)
        assert (count_tokens(packet["text"]) > doctwill.layers.UNIT) == (more > 18)
        assert len(units) == (3 + more if more > 18 else 1)
        assert [u["text"] for u in units] == [v["text"] for v in packet.layers if v["kind"] == "detail"]
        rows = [
            text
            for u in units
            for text in packet["text"][slice(*u["span"])].split("\n")
            if "站" in text or "1" in text
        ]
        assert len(rows) == 3 + more
        for u in units:
            a, b = u["span"]
            assert "進料" in u["text"] and "退料" in u["text"]
            for row in packet["text"][a:b].split("\n")[2 * (a == 0) :]:
                assert all(cell in u["text"] for cell in row.strip("| ").split(" | "))
            assert count_tokens(u["text"]) <= doctwill.layers.UNIT
            assert "進料" in u["excerpt"][: u["lead"] + len(packet["text"].splitlines()[0])]
            start, end = u["excerpt_span"]
            assert start <= a < b <= end
            assert u["excerpt"][u["lead"] :] == packet["text"][start:end]
            assert (
                set(u["source_ids"]) <= set(u["excerpt_source_ids"]) <= {x["id"] for x in packet["evidence"]}
            )
        assert "\n".join(packet["text"][slice(*u["span"])] for u in units) == packet["text"]
        assert str(100 * k) in units[0]["text"]
    chunks = doctwill.convert(path, to="chunks")
    assert [[e["text"] for e in c["embed"]] for c in chunks] == [
        [u["text"] for u in p.units] for p in doc.chunks
    ]


def test_equal_tables_keep_their_compact_index(tmp_path):
    (doc,) = doctwill.ingest(_tables(tmp_path, both=False))
    tables = [p for p in doc.chunks if p["kind"] == "table"]
    assert len(tables) == 3
    for p in tables:
        (unit,) = p.units
        assert "100" not in unit["text"] and "100" in unit["excerpt"]


def test_distinct_amounts_are_not_lost_when_units_of_one_table_use_the_same_words():
    from doctwill.layers import ChunkPacket

    header = "| Site | Coût | Recettes |"
    rows = [f"| Quais | {500 + i}.25 | {200 + i}.50 |" for i in range(300)]
    text = "\n".join([header, "| --- | --- | --- |", *rows])
    packet = ChunkPacket({"kind": "table", "text": text, "evidence": [{"id": "t1"}]})
    found = packet.units
    assert len(found) > 2
    assert "\n".join(text[slice(*u["span"])] for u in found) == text
    for u in found:
        assert header in u["excerpt"] and u["excerpt_source_ids"] == ["t1"]
        assert count_tokens(u["text"]) <= doctwill.layers.UNIT
    assert any(".25" in u["text"] for u in found)
    assert ".25" not in packet.layers[0]["text"]


def test_a_table_without_a_header_does_not_merge_different_readings():
    from doctwill.layers import ChunkPacket

    rows = [f"| Ouest | {900 + i}.5 | {300 + i}.33 |" for i in range(300)]
    text = "\n".join(["Stations", *rows])
    packet = ChunkPacket({"kind": "table", "text": text, "context": ["Stations"], "evidence": [{"id": "t"}]})
    assert "\n".join(text[slice(*u["span"])] for u in packet.units) == text


def _statements(groups, copies, rows=18):
    from doctwill.layers import ChunkPacket

    return [
        ChunkPacket(
            {
                "kind": "table",
                "text": "\n".join(
                    [
                        f"| Region {group} | Imports | Exports |",
                        "| --- | --- | --- |",
                        *(f"| Site {i} | {100 * copy + i}.75 | {10 * i}.2 |" for i in range(rows)),
                    ]
                ),
                "evidence": [{"id": "g1"}],
            }
        )
        for group in range(groups)
        for copy in range(copies)
    ]


def test_the_row_allowance_is_shared_by_every_tied_table_of_one_document(monkeypatch):
    from doctwill import _row_units

    def unexpected(*args):
        raise AssertionError("The rejected document should build no row units")

    monkeypatch.setattr(_row_units, "_row_units", unexpected)
    for groups, copies in [(1, 40), (20, 2)]:
        packets = _statements(groups, copies)
        _row_units.separate_tables(packets)
        assert all(p._units is None and len(p.units) == 1 for p in packets)


def _texts(packets):
    """The search texts of these passages, each row of a table that is searched row by row for itself."""
    return [u[0] for p in packets if p._units for u in p._units] + [
        u["text"] for p in packets if not p._units for u in p.units
    ]


def test_the_original_document_index_can_pay_for_its_rows():
    from doctwill import _row_units
    from doctwill.layers import ChunkPacket

    packets = _statements(12, 2)
    # Distinct passages elsewhere in the document provide more room than a single passage.
    packets.extend(ChunkPacket({"kind": "text", "text": f"Annex {i} " + "details " * 300}) for i in range(50))
    before = sum(map(count_tokens, _texts(packets)))
    _row_units.separate_tables(packets)
    assert all(len(p._units) == 18 for p in packets if p["kind"] == "table")
    after = sum(map(count_tokens, _texts(packets)))
    assert 4096 < after - before <= before


def test_raw_column_boundaries_disambiguate_amounts_on_opposite_sides_of_an_empty_cell():
    from doctwill._native import _table_values
    from doctwill._units import UNIT, _distinguish

    head = "| Site | In | Out |"
    table = head + "\n| --- | --- | --- |\n"
    left = "| West | 5 |  |\n| East | 7 |  |"
    right = "| West |  | 5 |\n| East |  | 7 |"
    # Even the projection that retains amounts loses the empty column.
    assert _table_values(table + left) == _table_values(table + right)
    text = left + "\n" + right
    words = "Site  In  Out\nWest\nEast"
    pieces = [(words, 0, len(left), ["a"], head), (words, len(left) + 1, len(text), ["b"], head)]
    _distinguish(pieces, "whole", text, UNIT, count_tokens)
    assert pieces[0][0] == head + "\n" + left and pieces[1][0] == head + "\n" + right


def test_the_extra_allowance_counts_only_growth_and_includes_its_endpoint(monkeypatch):
    from doctwill import _row_units

    sample = _statements(1, 2)
    before = sum(map(count_tokens, _texts(sample)))
    _row_units.separate_tables(sample)
    extra = sum(map(count_tokens, _texts(sample))) - before
    assert before < extra < _row_units.DEFAULT_SIZE
    for allowance, expected in [(extra - 1, 1), (extra, 18)]:
        monkeypatch.setattr(_row_units, "DEFAULT_SIZE", allowance)
        packets = _statements(1, 2)
        _row_units.separate_tables(packets)
        assert [len(p._units or p.units) for p in packets] == [expected, expected]


def test_tables_beside_text_are_told_apart_by_their_amounts_where_their_units_read_the_same(tmp_path):
    def month(name, k):
        told = " ".join(
            f"In {name} the northern works took in {n} loads by rail and by road."
            for n in ("few", "many", "no", "some")
        )
        rows = "".join(
            f"<tr><td>{site}</td><td>{100 * k + i}</td></tr>"
            for i, site in enumerate(("Aldby", "Brack", "Corley"))
        )
        return (
            f"<p>{told}</p><table><tr><th>Site</th><th>Load (t)</th></tr>{rows}</table><p>Source: scales.</p>"
        )

    path = tmp_path / "loads.html"
    path.write_text(
        "<h1>Loads</h1>" + "".join(month(name, k) for k, name in enumerate(("May", "June", "July"), 1))
    )
    (doc,) = doctwill.ingest(path)
    texts = [u["text"] for p in doc.chunks for u in p.units]
    assert len(texts) == len(set(texts))
    for k, packet in enumerate(doc.chunks, 1):
        assert packet["kind"] == "table"
        above, *rows = packet._units
        assert above[0].startswith("Loads\nIn ") and "Site" not in above[0]
        assert [u[0] for u in rows] == [
            f"Loads\nSite  Load (t)\nAldby  {100 * k}",
            f"Loads\nSite  Load (t)\nBrack  {100 * k + 1}",
            f"Loads\nSite  Load (t)\nCorley  {100 * k + 2}\nSource: scales.",
        ]
        # They cover the passage, and each cites its own blocks.
        assert "\n".join(packet["text"][slice(*u[1:3])] for u in packet._units) == packet["text"]
        ids = [e["id"] for e in packet["evidence"]]
        assert [u[3] for u in packet._units] == [ids[:1], ids[1:2], ids[1:2], ids[1:]]
        # Each would give a reader the whole passage, so that they are one unit, which keeps the amounts and says what
        # leads them once.
        (unit,) = packet.units
        assert unit["excerpt"] == packet["text"] and unit["source_ids"] == ids
        assert unit["text"] == above[0] + (
            f"\nSite  Load (t)\nAldby  {100 * k}\nBrack  {100 * k + 1}\nCorley  {100 * k + 2}\nSource: scales."
        )


def test_the_few_words_beside_equal_tables_stay_with_their_first_and_last_row(tmp_path):
    table = "<table><tr><th>Site</th><th>Load (t)</th></tr><tr><td>Aldby</td><td>{}</td></tr><tr><td>Brack</td><td>7</td></tr></table>"
    path = tmp_path / "loads.html"
    path.write_text(
        "".join(f"<p>Loads of the month</p>{table.format(n)}<p>Source: scales.</p>" for n in (31, 32))
    )
    (doc,) = doctwill.ingest(path)
    assert len(doc.chunks) == 2
    for n, packet in zip((31, 32), doc.chunks, strict=True):
        above, table_id, below = (e["id"] for e in packet["evidence"])
        assert [(text, ids) for text, _, _, ids, _ in packet._units] == [
            (f"Loads of the month\nSite  Load (t)\nAldby  {n}", [above, table_id]),
            ("Loads of the month\nSite  Load (t)\nBrack  7\nSource: scales.", [table_id, below]),
        ]
        assert "\n".join(packet["text"][slice(*u[1:3])] for u in packet._units) == packet["text"]
        (unit,) = packet.units
        assert unit["text"] == f"Loads of the month\nSite  Load (t)\nAldby  {n}\nBrack  7\nSource: scales."
