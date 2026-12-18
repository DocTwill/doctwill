"""The identity of a folder of results (benchmarks/identity.py): what it was made from, and the page's checks."""

import importlib.util
import json
import sys
from collections import defaultdict
from pathlib import Path

import pytest

BASE = Path(__file__).resolve().parents[1]


def load():
    if "bench_identity" not in sys.modules:
        spec = importlib.util.spec_from_file_location("bench_identity", BASE / "identity.py")
        module = importlib.util.module_from_spec(spec)
        sys.modules["bench_identity"] = module
        spec.loader.exec_module(module)
    return sys.modules["bench_identity"]


identity = load()
A, B, C = ("ab" * 32) + ".pdf", ("cd" * 32) + ".docx", ("ef" * 32) + ".pdf"  # A: development, C: held out


def outputs(folder, answers):
    for engine, found in answers.items():
        (folder / engine).mkdir(parents=True)
        (folder / engine / "worker-0.jsonl").write_text(
            "".join(json.dumps({"file": f, "status": s, "sha": h}) + "\n" for f, s, h in found)
        )
    return folder


def run_json(folder, commit="c1", native="n1", modified=False):
    folder.mkdir(parents=True, exist_ok=True)
    (folder / "run.json").write_text(
        json.dumps({"commit": commit, "native_sha256": native, "modified": modified})
    )
    return folder


def test_the_texts_of_the_other_readers_have_one_hash_that_changes_with_any_answer_and_leaves_doctwill_out(
    tmp_path,
):
    one = outputs(tmp_path / "one", {"tika": [(A, "ok", "x")], "doctwill": [(A, "ok", "d")]})
    two = outputs(tmp_path / "two", {"tika": [(A, "ok", "x")], "doctwill": [(A, "ok", "other")]})
    three = outputs(tmp_path / "three", {"tika": [(A, "ok", "y")]})
    assert identity.texts(one) == identity.texts(two) != identity.texts(three)


def test_the_build_of_a_run_is_its_commit_its_native_module_and_whether_its_tree_was_changed(tmp_path):
    assert identity.build(run_json(tmp_path / "r", modified="False")) == {
        "commit": "c1",
        "native": "n1",
        "modified": False,
    }
    (tmp_path / "s").mkdir()
    (tmp_path / "s/run.json").write_text(json.dumps({"commit": "c1"}))
    assert identity.build(tmp_path / "s")["modified"] is None  # unknown is not "unchanged"


def test_a_record_is_written_beside_the_rows_and_a_folder_without_one_is_refused(tmp_path):
    ref = tmp_path / "references.csv"
    ref.write_text("file\n")
    record = identity.write(
        tmp_path / "scores",
        "full.py",
        "all",
        [B, A],
        corpus="m1",
        texts="t1",
        references={"references.csv": ref},
        rows="full-files.csv",
    )
    assert record["files"] == identity.digest([A, B]) and record["files"]["count"] == 2
    assert identity.read(tmp_path / "scores", "full.py") == record
    assert record["references"]["references.csv"] == identity.sha256(ref)
    with pytest.raises(SystemExit, match="seen.py"):
        identity.read(tmp_path / "scores", "seen.py")
    with pytest.raises(SystemExit, match="does not say what it was made from"):
        identity.read(tmp_path / "nothing", "full.py")


def page(split="all", files=None):
    files = files or {A: "pdf", B: "docx", C: "pdf"}
    return identity.Page(split, files, "m1", "t1", {"commit": "c1", "native": "n1", "modified": False})


def scores(tmp_path, name, **change):
    values = {
        "scorer": "seen.py",
        "split": "all",
        "files": [A, B, C],
        "corpus": "m1",
        "texts": "t1",
        "doctwill": {"commit": "c1", "native": "n1", "modified": False},
        "references": {},
    }
    values.update(change)
    folder = tmp_path / name
    refs = values.pop("references")
    identity.write(folder, values.pop("scorer"), values.pop("split"), values.pop("files"), **values)
    for ref_name, text in refs.items():  # a reference of the given content
        path = tmp_path / f"{name}-{ref_name}"
        path.write_text(text)
        record = json.loads((folder / identity.FILE).read_text())
        record["references"][ref_name] = identity.sha256(path)
        (folder / identity.FILE).write_text(json.dumps(record))
    return folder


def test_the_page_takes_a_folder_only_with_its_texts_its_build_an_unchanged_tree_and_its_split(tmp_path):
    p = page()
    assert p.take(scores(tmp_path, "good"), "seen.py")["split"] == "all"
    for name, change, why in (
        ("texts", {"texts": "t2"}, "other texts"),
        ("build", {"doctwill": {"commit": "c2", "native": "n1", "modified": False}}, "another build"),
        ("native", {"doctwill": {"commit": "c1", "native": "n2", "modified": False}}, "another build"),
        ("tree", {"doctwill": {"commit": "c1", "native": "n1", "modified": True}}, "changed"),
        ("unknown", {"doctwill": {"commit": "c1", "native": "n1", "modified": None}}, "changed"),
        ("split", {"split": "dev", "files": [A, B]}, "the dev files"),
    ):
        with pytest.raises(SystemExit, match=why):
            page().take(scores(tmp_path, name, **change), "seen.py")
    held = page("held", {C: "pdf"})
    assert held.take(scores(tmp_path, "held", split="held", files=[C]), "seen.py")
    # another corpus is refused where the page must split the rows; results over files from elsewhere (the fresh
    # files, olmOCR-bench) are taken as they are, and name their own texts
    with pytest.raises(SystemExit, match="another corpus"):
        page().take(scores(tmp_path, "fresh", corpus="m2", texts="t9"), "seen.py")
    assert page().take(scores(tmp_path, "fresh", corpus="m2", texts="t9"), "seen.py", own=False)
    # the split is checked for them too
    with pytest.raises(SystemExit, match="the dev files"):
        held.take(scores(tmp_path, "dev-fresh", corpus="m2", split="dev", files=[A]), "seen.py", own=False)


def test_two_folders_of_one_page_must_name_the_same_reference_and_the_same_versions(tmp_path):
    p = page()
    p.take(scores(tmp_path, "one", references={"rule": "a"}, versions={"tika": "3.3.1"}), "seen.py")
    with pytest.raises(SystemExit, match="another rule"):
        p.take(scores(tmp_path, "two", references={"rule": "b"}), "seen.py")
    with pytest.raises(SystemExit, match="another version of tika"):
        p.take(scores(tmp_path, "three", versions={"tika": "3.2.0"}), "seen.py")


def test_the_page_splits_the_rows_itself_and_refuses_a_reader_without_a_row_for_a_file_it_can_take(tmp_path):
    folder = scores(tmp_path, "rows")
    rows = [{"engine": e, "file": f} for e in ("doctwill", "tika") for f in (A, B, C)] + [
        {"engine": "pymupdf4llm", "file": f} for f in (A, C)
    ]
    p = page("held", {C: "pdf"})
    record = p.take(folder, "seen.py")
    assert {(r["engine"], r["file"]) for r in p.rows(folder, record, rows)} == {
        ("doctwill", C),
        ("tika", C),
        ("pymupdf4llm", C),
    }
    with pytest.raises(SystemExit, match="tika has no row for 1 file"):
        p.rows(folder, record, [r for r in rows if (r["engine"], r["file"]) != ("tika", C)])
    with pytest.raises(SystemExit, match="not over the files"):
        p.rows(folder, record, [r for r in rows if r["file"] != B])
    # a reader that has no row at all is refused like one that lacks a file; a ledger lacks no file of the split
    with pytest.raises(SystemExit, match="xberg has no row for 1 file"):
        p.rows(folder, record, rows, readers=("tika", "xberg"))
    assert p.rows(folder, record, rows, readers=("pymupdf4llm",), whole=True)
    wider = page("dev", {A: "pdf", "0f.docx": "docx"})  # a file of the split that the folder has no row for
    with pytest.raises(SystemExit, match="has no row for 1 of the 2 dev files"):
        wider.rows(folder, wider.take(folder, "seen.py"), rows, whole=True)
    # rows of another corpus are not split: all of them, said as such
    other = page()
    fresh = other.take(scores(tmp_path, "fresh", corpus="m2"), "seen.py", own=False)
    assert len(other.rows(tmp_path / "fresh", fresh, rows)) == len(rows)
    assert not other.splits(fresh)


def test_one_name_of_a_reference_names_one_file_in_every_scorer():
    """A page refuses two records that give one reference name two hashes ("names another bank"): so a name must
    stand for one file in every scorer. Before, `bank` was the facet bank in facets/run.py and a question bank in
    seen_bank.py and cad/score.py, so no page could take all three."""
    import ast

    files = defaultdict(set)  # reference name -> the file names that the scorers give it
    bench = Path(__file__).resolve().parents[1]
    for path in bench.rglob("*.py"):
        if path.name.startswith("test_") or "results" in path.parts:
            continue
        for node in ast.walk(ast.parse(path.read_text(encoding="utf-8"))):
            if (
                isinstance(node, ast.keyword)
                and node.arg == "references"
                and isinstance(node.value, ast.Dict)
            ):
                for key, value in zip(node.value.keys, node.value.values, strict=True):
                    if not isinstance(key, ast.Constant):
                        continue
                    for leaf in ast.walk(value):
                        if (
                            isinstance(leaf, ast.Constant)
                            and isinstance(leaf.value, str)
                            and "." in leaf.value
                        ):
                            files[key.value].add(leaf.value.rsplit("/", 1)[-1])
    assert files["bank"] == {"facets-bank.jsonl.gz"}
    assert {name: found for name, found in files.items() if len(found) > 1} == {}


def test_a_build_is_named_by_its_native_module_and_rows_of_doctwill_name_their_build(tmp_path):
    record = json.loads((scores(tmp_path, "s") / identity.FILE).read_text())
    assert page().take(scores(tmp_path, "s"), "seen.py") == record
    for name, native in (("commit-only", ""), ("again", "n2")):  # a wheel built again from the same commit
        folder = scores(tmp_path, name, doctwill={"commit": "c1", "native": native, "modified": False})
        with pytest.raises(SystemExit, match="native module"):
            page().take(folder, "seen.py")
    rows = [{"engine": e, "file": f} for e in ("doctwill", "tika") for f in (A, B, C)]
    unnamed = scores(tmp_path, "unnamed", doctwill=None)
    mine = page()
    record = mine.take(unnamed, "seen.py")
    with pytest.raises(SystemExit, match="holds rows of DocTwill and names no build"):
        mine.rows(unnamed, record, rows)
    others = [
        r for r in rows if r["engine"] != "doctwill"
    ]  # a ledger of the other readers, the panel without text
    assert len(mine.rows(unnamed, record, others)) == 3
