"""Indexing projections must never displace the parent packet or introduce sibling evidence."""

import inspect
import json
from pathlib import Path

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill._units import UNIT


def test_unchanged_single_vector_path_and_serializable_groups(tmp_path):
    f = tmp_path / "法務.md"
    f.write_text("# 零件\n\n## 成本\n\n交期 30 日\n\n## 採購\n\n依 [成本](#成本) 核准")
    # Small sections join into one passage while they fit. At 20 tokens these two cannot, so the reference
    # leads to another passage.
    (d,) = doctwill.ingest(f, chunk_size=20)
    assert list(inspect.signature(doctwill.ingest).parameters) == [
        "source",
        "chunk_size",
        "ocr",
        "video",
        "max_video_seconds",
        "max_video_calls",
        "workers",
        "max_batch_bytes",
        "include_macro_source",
        "extract_images",
        "readings",
        "math",
        "limits",
    ]
    for (text, p), record in zip(d.records(), d.layered_records(), strict=True):
        assert record["packet"] is p and p.layers == record["layers"]
        assert record["document_sha256"] == d.sha256 and record["chunk_id"] == p["id"]
        assert record["path"] == d.path
        assert record["layers"][0]["text"] == text
        assert json.loads(json.dumps(record)) == record
        assert "layers" not in p
    c = next(p for p in d.chunks if "核准" in p["text"])
    assert {"content", "scope", "relation"} <= {r["kind"] for r in c.layers}
    ref = next(r for r in c["context_nodes"] if r["signal"] == "xref")
    assert any(
        ref["id"] in v["source_ids"] and "成本" in v["text"] for v in c.layers if v["kind"] == "relation"
    )
    assert not any("30 日" in v["text"] for v in c.layers)


def test_no_padding_or_pseudo_context(tmp_path):
    f = tmp_path / "a.txt"
    f.write_text("hello")
    (d,) = doctwill.ingest(f)
    assert len(d.chunks) == 1 and [v["kind"] for v in d.chunks[0].layers] == ["content"]
    assert all(c.layers for c in doctwill.read_layout(f).chunks(30))
    assert all(c.layers for c in doctwill.read_agent(f).chunks())
    doc = doctwill.load(f)
    for chunk in [*doc.passages(), *doc.chunks()]:
        assert doctwill.embedding_layers(chunk)[0]["text"] == chunk["text"]
    f.write_text("")
    (d,) = doctwill.ingest(f)
    assert not list(d.layered_records())


def test_long_body_has_local_views_with_the_same_parent(tmp_path):
    f = tmp_path / "記錄.txt"
    f.write_text(("額定電壓 220V 第三段 <|endoftext|> Ω🌱 " * 90) + "最後一筆")
    (doc,) = doctwill.ingest(f)
    (record,) = doc.layered_records()
    assert record["layers"] == next(doctwill.ingest(f)).chunks[0].layers
    assert any(r["kind"] == "detail" and "最後一筆" in r["text"] for r in record["layers"])
    assert len({r["id"] for r in record["layers"]}) == len(record["layers"])
    assert all(count_tokens(r["text"]) <= UNIT for r in record["layers"] if r["kind"] == "detail")
    assert all(count_tokens(r["text"]) <= 256 for r in record["layers"] if r["kind"] in ("scope", "relation"))
    (smaller,) = doctwill.ingest(f, chunk_size=40)
    assert all(count_tokens(r["text"]) <= 40 for p in smaller.chunks for r in p.layers)


def test_header_follows_only_its_own_table(tmp_path):
    import re

    f = tmp_path / "sales.csv"
    f.write_text("SKU,Total\n" + "".join(f"North-{i},{i * 7}\n" for i in range(600)))
    (doc,) = doctwill.ingest(f)
    units = [v for c in doc.chunks for v in c.layers if v["kind"] == "detail"]
    assert len(units) > 2
    assert all(v["text"].count("SKU") == 1 and "Total" in v["text"] for v in units)
    # Each row stands in exactly one unit.
    for i in (0, 299, 599):
        assert len([v for v in units if re.search(rf"\bNorth-{i}\b", v["text"])]) == 1


def test_formula_context_filtered_before_projection(tmp_path):
    xw = pytest.importorskip("xlsxwriter")
    f = tmp_path / "pairs.xlsx"
    with xw.Workbook(f) as book:
        left = book.add_worksheet("Stock")
        right = book.add_worksheet("Prices")
        hidden = book.add_worksheet("History")
        hidden.hide()
        hidden.write("A1", "X-HIDDEN")
        left.write_row("A1", ["SKU", "Price"])
        right.write_row("A1", ["SKU", "Net"])
        for i, (key, num) in enumerate((("X-AA", 73), ("X-BB", 99)), 2):
            left.write(f"A{i}", key)
            left.write_formula(f"B{i}", f"=Prices!B{i}", None, num)
            right.write_row(f"A{i}", [key, num])
    (doc,) = doctwill.ingest(f)
    # The rows of a sheet share a passage. Each formula keeps its own, with its own input.
    (rows,) = [p for p in doc.chunks if p["kind"] == "row" and p["evidence"][0]["sheet"] == "Stock"]
    assert "X-AA" in rows["text"] and "X-BB" in rows["text"]
    (packet,) = [p for p in doc.chunks if p["kind"] == "formula" and p["evidence"][0]["cell"] == "B2"]
    text = "\n".join(v["text"] for v in packet.layers if v["kind"] == "relation")
    assert "Prices!B2" in text and "73" in text
    assert "99" not in text and "Prices!B3" not in text
    assert not any("X-HIDDEN" in str(p) for p in doc.chunks)


def test_matched_inputs_keep_unique_parent_and_real_reference_ids():
    root = Path(__file__).resolve().parents[3] / "benchmarks/rules/matched.zip"
    if not root.exists():
        pytest.skip("source checkout fixture")
    count = 0
    for doc in doctwill.ingest(root):
        count += 1
        ids = set()
        for record in doc.layered_records():
            p = record["packet"]
            assert record["chunk_id"] not in ids
            ids.add(record["chunk_id"])
            available = {v["id"] for k in ("evidence", "context_nodes") for v in p.get(k, [])}
            seen = set()
            for layer in record["layers"]:
                unique = " ".join(layer["text"].split())
                assert unique and unique not in seen
                seen.add(unique)
                assert set(layer["source_ids"]) <= available and layer["source_ids"]
    assert count == 150
