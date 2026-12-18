"""A search over the answer panel's text runs, using tiny local records and a deterministic encoder."""

import hashlib
import importlib.util
import json
import sys
import zlib
from pathlib import Path

import numpy as np
import pytest

path = Path(__file__).with_name("rag.py")
spec = importlib.util.spec_from_file_location("search_rag", path)
rag = importlib.util.module_from_spec(spec)
spec.loader.exec_module(rag)

ENGINES = ("tika", "xberg", "docling", "markitdown", "pymupdf4llm")


def run_text(run, engine, text, status="ok"):
    folder = run / "text"
    (folder / engine).mkdir(parents=True, exist_ok=True)
    (folder / f"{engine}.csv").write_text(f"file,status\n0a.pdf,{status}\n")
    if status == "ok":
        (folder / engine / "0a.pdf.txt").write_text(text)
    return f"{engine}={run}"


@pytest.fixture
def example(tmp_path, monkeypatch):
    import prepare

    class Model:
        def encode(self, texts, **kwargs):
            vectors = np.zeros((len(texts), 256), dtype=np.float32)
            vectors[:, 0] = 1
            return vectors

    def recorded(engine, variant, files):
        return rag.Library(
            f"{engine}:{variant}", files, ["prior"], [0], [0], Model().encode(["prior"]), False
        )

    monkeypatch.setattr(rag, "windows", recorded)
    monkeypatch.setattr(rag, "root", lambda: tmp_path)
    monkeypatch.setattr(prepare, "load_model", lambda path: Model())
    corpus = tmp_path / "benchmark-0.2.0.dev7/corpus"
    corpus.mkdir(parents=True)
    (corpus / "manifest.jsonl").write_text('{"file":"0a.pdf","format":"pdf"}\n')
    run = tmp_path / "score"
    ingest = run / "ingest"
    (ingest / "packets").mkdir(parents=True)
    (ingest / "run.json").write_text(
        json.dumps({"split": "dev", "formats": "", "files": "", "commit": "abc", "modified": False})
    )
    (ingest / "documents.csv").write_text("file,format,ms\n0a.pdf,pdf,1\n")
    packet = {"text": "violet", "index": "violet"}
    (ingest / "packets/0a.pdf.z").write_bytes(zlib.compress(json.dumps(packet).encode()))
    q = tmp_path / "dev.jsonl"
    q.write_text('{"id":"made","file":"0a.pdf","question":"color","answer":"violet"}\n')
    pairs = [run_text(tmp_path / e, e, "other") for e in ENGINES]
    pairs += [run_text(tmp_path / "second shard", "docling", "violet | **flower**")]
    out = run / "rag-layers=units"

    def score(args):
        monkeypatch.setattr(
            sys,
            "argv",
            ["rag.py", "score", str(run), "--layers", "units", "--no-bank", "--natural", str(q), *args],
        )
        rag.main()
        return {
            r["reader"]: r
            for r in rag.rows(out / "summary.csv")
            if r["scope"] == "global" and r["format"] == "all"
        }

    return pairs, score, out


def test_new_windows_use_the_panel_shards_and_project_only_the_index(example, monkeypatch):
    pairs, score, _ = example
    snapshots = {}
    encoded = []
    search, embed = rag.search, rag.embed

    def examine(library, *args):
        snapshots[library.name] = list(library.texts)
        return search(library, *args)

    def record(model, texts, cache):
        encoded.extend(texts)
        return embed(model, texts, cache)

    monkeypatch.setattr(rag, "search", examine)
    monkeypatch.setattr(rag, "embed", record)
    rows = score(["--rival-text", *pairs])
    assert set(rows) == {"native"} | {f"{e}:{v}" for e in ENGINES for v in ("plain", "cleaned")}
    assert snapshots["docling:plain"] == snapshots["docling:cleaned"] == ["violet | **flower**"]
    from projection import project

    assert "violet | **flower**" in encoded
    assert project("violet | **flower**") in encoded
    assert rows["docling:cleaned"]["given3"] == "1"
    assert rows["tika:plain"]["given3"] == "0"


def test_new_windows_require_all_five_readers_and_valid_assignments(example, tmp_path):
    pairs, score, _ = example
    with pytest.raises(SystemExit, match="xberg"):
        score(["--rival-text", *pairs[:1], *pairs[2:]])
    with pytest.raises(SystemExit, match="ARM=FOLDER"):
        score(["--rival-text", *pairs, "doctwill=older"])
    with pytest.raises(SystemExit, match="tika.csv"):
        score(["--rival-text", "tika=missing", *pairs[1:]])
    (tmp_path / "xberg/text/xberg.csv").write_text("file,status\n")
    with pytest.raises(SystemExit, match="xberg has no status"):
        score(["--rival-text", *pairs])


def test_a_completed_zero_file_retry_has_no_status_table(example, tmp_path):
    pairs, score, _ = example
    retry = tmp_path / "retry"
    (retry / "text").mkdir(parents=True)
    record = retry / "text/run.json"
    record.write_text('{"files": 0, "engines": ["docling"]}')
    args = ["--rival-text", *pairs, f"docling={retry}"]
    assert score(args)["docling:plain"]["given3"] == "1"
    record.write_text('{"files": 1, "engines": ["docling"]}')
    with pytest.raises(SystemExit, match="docling.csv"):
        score(args)


def test_only_the_last_reading_counts_and_only_this_splits_windows_are_opened(example, tmp_path):
    pairs, score, _ = example
    shard = tmp_path / "second shard"
    run_text(shard, "docling", "", "error")
    with (shard / "text/docling.csv").open("a") as f:
        f.write("f9.pdf,ok\n")  # no such file on disk
    rows = score(["--rival-text", *pairs])
    assert rows["docling:plain"]["doc5"] == rows["docling:cleaned"]["doc5"] == "0"
    rows = score(["--rival-text", *reversed(pairs)])
    assert rows["docling:plain"]["doc5"] == "1"


def test_panel_cut_and_markup_policy_apply_before_projection(example, tmp_path, monkeypatch):
    pairs, score, _ = example
    body = "alpha <td>violet</td> | " + "word " * 300
    for engine in ("tika", "xberg"):
        run_text(tmp_path / engine, engine, body)
    snapshots = {}
    search = rag.search

    def examine(library, *args):
        snapshots[library.name] = list(library.texts)
        return search(library, *args)

    monkeypatch.setattr(rag, "search", examine)
    score(["--rival-text", *pairs])
    import prepare

    for engine in ("tika", "xberg"):
        expected = list(prepare.chunks(body, engine != "tika"))
        assert len(expected) == 2
        assert snapshots[engine + ":plain"] == snapshots[engine + ":cleaned"] == expected
    assert "<td>" in snapshots["tika:plain"][0] and "<td>" not in snapshots["xberg:plain"][0]


def test_recorded_and_reread_text_caches_never_mix_even_at_the_same_path(example, tmp_path):
    pairs, score, out = example
    old = score([])
    recorded = (out / "summary.csv").read_bytes()
    assert old["docling:plain"]["given3"] == "0"
    args = ["--rival-text", *pairs]
    assert score(args)["docling:plain"]["given3"] == "1"
    assert score(args)["docling:plain"]["given3"] == "1"
    run_text(tmp_path / "second shard", "docling", "orange")
    assert score(args)["docling:plain"]["given3"] == "0"
    assert len(list((out.parent / "rag").glob("rivals-natural-*.csv"))) == 3
    assert score([]) == old
    assert (out / "summary.csv").read_bytes() == recorded
    assert not (out / "identity.json").exists()


def test_search_names_the_inputs_in_summary_log_and_identity_even_on_a_cache_hit(example, capsys):
    pairs, score, out = example
    args = ["--rival-text", *pairs]
    score(args)
    capsys.readouterr()
    rows = score(args)
    log = capsys.readouterr().out
    record = json.loads((out / "identity.json").read_text())
    assert record["scorer"] == "rag.py" and record["rows"] == "summary.csv"
    assert record["split"] == "dev" and record["files"]["count"] == 1
    assert record["doctwill"]["commit"] == "abc"
    assert record["references"]["rag.py"] == hashlib.sha256(path.read_bytes()).hexdigest()
    assert len(record["texts"]) == 64 and record["texts"] in log
    assert set(record["checks"]["rival_text"]) == set(ENGINES)
    assert "second shard" in record["checks"]["rival_text"]["docling"][1]
    assert rows["native"]["source"] == "ingest"
    assert rows["docling:plain"]["source"] == "run.py text"
    assert rows["docling:plain"]["texts_sha256"] == record["checks"]["texts_sha256"]["docling"]
