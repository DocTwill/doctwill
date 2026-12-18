import importlib.util
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("claims_seen_bank", HERE / "seen_bank.py")
bank = importlib.util.module_from_spec(spec)
sys.modules["claims_seen_bank"] = bank
spec.loader.exec_module(bank)


def test_the_facts_of_a_question_whose_answer_is_only_stored_leave_every_window_of_the_table_rows():
    question = (
        "row_column",
        "Which value aligns with “Elm” in A5 and falls below “Price” in C1?",
        "2351.086",
        "| 'Sheet1'!C5",
    )
    keys = bank.table_row_keys([question, ("cell_value", "Not a row question", "1", "| 'Sheet1'!B2")])
    assert keys == {("elm", "price", "2351.086")}
    facets = {
        "header_row_value": [[["elm", "price", "2351.086"], "x"], [["oak", "price", "7"], "y"]],
        "header_row_1024": [[["elm", "price", "2351.086"], "x"]],
        "row_pair": [[["elm", "2351.086"], "x"]],
    }
    assert bank.without(facets, keys) == {
        "header_row_value": [[["oak", "price", "7"], "y"]],
        "header_row_1024": [],
        "row_pair": [[["elm", "2351.086"], "x"]],
    }


@pytest.mark.parametrize("foreign", [False, True], ids=["alone", "after another module named probes"])
def test_the_table_rows_with_and_without_come_from_the_same_texts_and_a_file_counted_otherwise_by_the_ledger_is_said(
    tmp_path, monkeypatch, foreign
):
    import csv
    import gzip
    import hashlib
    import json
    import sqlite3
    import types
    import zlib

    if foreign:  # as in a full run, where benchmarks/complete's tests load their own probes.py first
        other = types.ModuleType("probes")
        other.norm = lambda text: "".join(str(text).split())  # that one takes out every space
        monkeypatch.setitem(sys.modules, "probes", other)
    for name in ("chunking.rag.facets.evidence", "chunking.rag.facets.probes", "facets_evidence"):
        monkeypatch.delitem(sys.modules, name, raising=False)

    seen = bank.load("claims_seen", HERE / "seen.py")
    sys.path.insert(0, str(HERE.parent))
    import identity

    data = tmp_path / "benchmark-0.2.0.dev7"
    name = "0" + "a" * 63 + ".xlsx"
    (data / "corpus").mkdir(parents=True)
    (data / "corpus/manifest.jsonl").write_text(json.dumps({"file": name, "format": "xlsx"}) + "\n")
    (data / "bank").mkdir()
    sqlite3.connect(data / "bank/qa.sqlite").execute(
        "CREATE TABLE qa (id, file, kind, question, answer, locator)"
    ).connection.commit()
    text = (
        b"| Place | Cost |\n| --- | --- |\n| Elm | 409 |\n"  # the row with its header, as the new text has it
    )
    for engine in seen.READERS:
        (data / "output" / engine).mkdir(parents=True)
        status = "not_applicable" if engine == "pymupdf4llm" else "ok"
        (data / "output" / engine / "worker-0.jsonl").write_text(
            json.dumps({"file": name, "status": status, "sha": hashlib.sha256(text).hexdigest()}) + "\n"
        )
        (data / "output" / engine / (name + ".z")).write_bytes(zlib.compress(text))
    (tmp_path / "rag-0.2.0.dev8").mkdir()
    facts = tmp_path / "rag-0.2.0.dev8/facets-bank.jsonl.gz"
    with gzip.open(facts, "wt") as f:
        f.write(
            json.dumps({"file": name, "facets": {"header_row_value": [[["elm", "cost", "409"], "x"]]}}) + "\n"
        )
    run = tmp_path / "run"
    (run / "text").mkdir(parents=True)
    (run / "text" / (name + ".z")).write_bytes(zlib.compress(text))
    (run / "documents.csv").write_text(
        f"file,status,output_sha256\n{name},ok,{hashlib.sha256(text).hexdigest()}\n"
    )
    (run / "scores.jsonl").write_text(json.dumps({"file": name, "facets": {"header_row_value": 1}}) + "\n")
    folder = tmp_path / "facets"
    folder.mkdir()
    with gzip.open(folder / "files.csv.gz", "wt", newline="") as f:
        w = csv.writer(f)
        w.writerow(["engine", "file", "facet", "state", "facts", "matched"])
        for engine in seen.READERS:
            if engine != "pymupdf4llm":
                matched = "0" if engine == "docling" else "1"  # a count of other texts than the folder's
                w.writerow([engine, name, "header_row_value", "observable", "1", matched])
    identity.write(
        folder,
        "facets/run.py",
        "dev",
        [name],
        texts=identity.texts(data / "output"),
        references={"bank": facts},
    )
    monkeypatch.setenv("DOCTWILL_DATA", str(tmp_path))
    a = types.SimpleNamespace(doctwill=run, facets=folder)
    rows = bank.table_rows(a, seen, data, [])
    readers = rows["xlsx"]["readers"]
    assert readers["docling"] == {"expected": 1, "matched": 1, "expected_without": 1, "matched_without": 1}
    assert readers["doctwill"]["matched"] == 1 and "pymupdf4llm" not in readers
    assert rows["files_whose_count_differs"] == {
        "docling": 1,
        "doctwill": 0,
        "markitdown": 0,
        "tika": 0,
        "xberg": 0,
    }


def test_a_workbook_that_is_no_zip_has_no_part_where_an_answer_could_stand(tmp_path):
    """An office name on another kind of file (LibreOffice still reads it, so it has a reference): the development
    trial of the final scripts found raw_parts() stopping on it."""
    path = tmp_path / "x.xlsx"
    path.write_bytes(b"<html><body>Total 12</body></html>")
    assert bank.raw_parts(path, "xlsx") == {}


def test_the_study_reads_the_references_of_the_development_files_only(tmp_path):
    """The final pages give the references of the development files and of the held-out files together (SEEN_REFS).
    This study is of the development files, as its record and its block on the page say, with the panel questions of
    dev.jsonl; it took every file of the references given, held-out ones too."""
    import json

    seen = bank.load("claims_seen", HERE / "seen.py")
    named = {}
    for split, name in (("dev", "0" + "a" * 63 + ".xlsx"), ("held", "f" + "b" * 63 + ".xlsx")):
        folder = tmp_path / split
        folder.mkdir()
        (folder / "refs.json").write_text(
            json.dumps({"rule": "seen.py", "split": split, "formats": ["xlsx"]})
        )
        (folder / "references.csv").write_text(f"file,format,status\n{name},xlsx,ok\n")
        named[split] = folder, name
    folder, name = named["dev"]
    assert bank.development_files(seen, [named["dev"][0], named["held"][0]]) == {
        name: ("xlsx", folder / "refs" / (name + ".json.z"))
    }
    with pytest.raises(SystemExit, match="no references of the development files"):
        bank.development_files(seen, [named["held"][0]])
