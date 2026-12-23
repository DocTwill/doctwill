"""The final run's shell scripts (benchmarks/final/*.sh) on made-up folders: the folders that common.sh chooses."""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent


def common(tmp_path, mode, script, **env):
    """Runs `script` in bash after `source common.sh MODE`, from a copy of common.sh outside any git repository: the
    commit then comes from the environment, as on a machine without .git."""
    final = tmp_path / "root/benchmarks/final"
    final.mkdir(parents=True)
    shutil.copy(HERE / "common.sh", final)
    given = {
        "PATH": os.environ["PATH"],
        "HOME": str(tmp_path),
        "GIT_CEILING_DIRECTORIES": str(tmp_path),
        "DOCTWILL_DATA": str(tmp_path / "data"),
        "RUNS": str(tmp_path / "runs"),
        "QA": str(tmp_path / "qa"),
        "WHEEL": str(tmp_path / "doctwill.whl"),
        "TOOLS_PYTHON": "python3",
        "DOCTWILL_COMMIT": "0" * 40,
        "DOCTWILL_MODIFIED": "false",
        **env,
    }
    return subprocess.run(
        ["bash", "-c", f'source "{final}/common.sh" {mode}\n{script}'],
        env=given,
        capture_output=True,
        text=True,
        check=False,
    )


def test_the_final_run_reads_the_unseen_set_from_the_corpus_folder_that_the_other_readers_read(tmp_path):
    """The other readers' texts of the unseen set and its page come from the corpus folder that rivals.py corpus made
    (UNSEEN_CORPUS); DocTwill's texts and ingest runs of the set, and its panel, take the same 200 files. The final run
    took DOCTWILL_DATA/unseen: a folder with other files in it and, on the machine of the run, without sources.jsonl."""
    corpus = tmp_path / "unseen-data/corpus"
    done = common(tmp_path, "final", 'echo "$UNSEEN"', UNSEEN_CORPUS=str(corpus))
    assert done.returncode == 0, done.stderr
    assert done.stdout.strip() == str(corpus)
    lacking = common(tmp_path / "lacking", "final", 'echo "$UNSEEN"')
    assert lacking.returncode != 0 and "UNSEEN_CORPUS" in lacking.stderr and not lacking.stdout


def test_only_docling_s_again_runs_may_be_missing_a_missing_first_reading_stops_the_step(tmp_path):
    """Docling's again-runs exist only where a reading was cut short. A missing first reading of the other readers
    (fresh-texts, unseen-texts, ...) left them without text for the fresh or the unseen files, and the panel and the
    page went on without them (panel.py's fresh_texts() and build.py's fresh_measures() pass over a reader that no run
    names)."""
    first, again = tmp_path / "fresh-texts", tmp_path / "fresh-docling-again"
    first.mkdir()
    took = common(
        tmp_path / "took",
        "dev",
        f'existing GOT "{first}" "{again}"; printf "%s\\n" "${{GOT[@]}}"',
        DEV_UNSEEN=str(tmp_path),
    )
    assert took.returncode == 0, took.stderr
    assert took.stdout.split() == [str(first)]
    assert "none of Docling's readings there was cut short" in took.stderr
    lost = common(
        tmp_path / "lost",
        "dev",
        f'existing GOT "{tmp_path / "unseen-texts"}" "{again}"; echo went on',
        DEV_UNSEEN=str(tmp_path),
    )
    assert lost.returncode != 0 and "went on" not in lost.stdout
    assert "unseen-texts" in lost.stderr


def test_search_and_panel_share_the_ordered_corpus_text_runs(tmp_path):
    folder = tmp_path / "text runs"
    names = ["tika", "xberg", "markitdown", "pymupdf4llm"]
    shards = [
        "docling-1-of-3",
        "docling-2-of-3",
        "docling-3-of-3",
        "docling-model-1-of-3",
        "docling-model-2-of-3",
        "docling-model-3-of-3",
        "docling-model-again",
    ]
    for name in names + shards:
        (folder / name).mkdir(parents=True)
    got = common(
        tmp_path,
        "dev",
        'corpus_rivals; printf "%s\\n" "${RIVAL_TEXT[@]}"',
        RIVALS=str(folder),
        DEV_UNSEEN=str(tmp_path),
    )
    assert got.returncode == 0, got.stderr
    assert got.stdout.splitlines() == [f"{n}={folder / n}" for n in names] + [
        f"docling={folder / n}" for n in shards
    ]
    assert "docling-again" in got.stderr


def test_reuse_takes_the_other_readers_parts_and_leaves_doctwill_s_to_be_made_again(tmp_path):
    """reuse.sh (18 December 2026): the other readers' parts of an earlier final run are copied into the new one, with
    the marks that make pages.sh pass over their steps; DocTwill's olmOCR-bench pages and the scores are not, and the
    times come through run.py adopt. The earlier run stays as it was."""
    old = tmp_path / "old"
    parts = [
        "new/outputs/tika/a.z",
        "new/outputs.done",
        "new/full/full-files.csv",
        "new/full.done",
        "new/facts/text/x.txt",
        "new/facts/text.done",
        "new/facts/tika-macros.log",
        "new/facts/presence.csv",
        "search-rivals/rivals-bank-1.csv",
        "new-unseen/outputs/x",
        "new-unseen/outputs.done",
        "new-unseen/full/full-files.csv",
        "new-unseen/full.done",
        "new/olmocr.done",
        "new/olmocr/split.json",
        "new/olmocr/xberg/arxiv_math/a.md",
        "new/olmocr/doctwill/arxiv_math/a.md",
        "new/olmocr/scores.csv",
        "new/olmocr/scores.json.done",
        "new/olmocr/converted.json.done",
        "new/olmocr-logs/xberg.csv",
        "new/olmocr-logs/doctwill.csv",
        "new/olmocr-logs/builds.json",
        "new/rescore/files.csv",
        "read/run.json",
        "speed/plan.json",
    ]
    for p in parts:
        (old / p).parent.mkdir(parents=True, exist_ok=True)
        (old / p).write_text(p)
    root = tmp_path / "root"
    final = root / "benchmarks/final"
    final.mkdir(parents=True)
    for name in ("common.sh", "reuse.sh"):
        shutil.copy(HERE / name, final)
    controller = root / "target/bench/envs/controller/bin/python"
    controller.parent.mkdir(parents=True)
    controller.write_text(  # run.py adopt OUT --from OLD ...: the plan that it writes, and its arguments
        '#!/bin/bash\nmkdir -p "$4"\necho "{\\"adopted\\": {\\"engines\\": [\\"tika\\"]}}" > "$4/plan.json"\n'
        'echo "$@" > "$4/args"\n'
    )
    controller.chmod(0o755)
    (root / ".venv/bin").mkdir(parents=True)
    (root / ".venv/bin/python").symlink_to(sys.executable)
    env = {
        "PATH": os.environ["PATH"],
        "HOME": str(tmp_path),
        "GIT_CEILING_DIRECTORIES": str(tmp_path),
        "DOCTWILL_DATA": str(tmp_path / "data"),
        "RUNS": str(tmp_path / "runs"),
        "QA": str(tmp_path / "qa"),
        "WHEEL": str(tmp_path / "doctwill.whl"),
        "TOOLS_PYTHON": "python3",
        "DOCTWILL_COMMIT": "0" * 40,
        "DOCTWILL_MODIFIED": "false",
        "UNSEEN_CORPUS": str(tmp_path / "unseen"),
        "REUSE_FROM": str(old),
    }

    def reuse():
        return subprocess.run(
            ["bash", str(final / "reuse.sh"), "final"], env=env, capture_output=True, text=True, check=False
        )

    done = reuse()
    assert done.returncode == 0, done.stderr + done.stdout
    out = tmp_path / "runs/final"
    assert all((old / p).read_text() == p for p in parts)  # the earlier run is not changed
    taken = [p for p in parts if (out / p).exists() and (out / p).read_text() == p]
    left = (
        "new/rescore",
        "read/",
        "speed/",
        "new/olmocr/doctwill",
        "new/olmocr-logs/doctwill",
        "new/facts/presence",
    )
    scores = ("new/olmocr/scores.csv", "new/olmocr/scores.json.done", "new/olmocr/converted.json.done")
    assert sorted(taken) == sorted(p for p in parts if not p.startswith(left) and p not in scores)
    args = (out / "speed/args").read_text().split()
    assert args[:5] == ["-I", "benchmarks/speed/run.py", "adopt", str(out / "speed"), "--from"]
    assert args[5] == str((old / "speed").resolve())
    assert args[6:11] == ["--engines", "tika", "xberg", "markitdown", "pymupdf4llm"]
    record = json.loads((out / "reused.json").read_text())
    assert record["from"] == str(old.resolve()) and record["times"] == {"engines": ["tika"]}
    (out / "read").mkdir()
    again = reuse()
    assert again.returncode != 0 and "holds a reading already" in again.stderr
    shutil.rmtree(out)
    # a new list of marks that are no words: the other readers' words and the search are counted again
    env["COUNT_AGAIN"] = "1"
    counted = reuse()
    del env["COUNT_AGAIN"]
    assert counted.returncode == 0, counted.stderr
    again = ("new/full", "new-unseen/full", "search-rivals")
    assert sorted(p for p in taken if not (out / p).exists()) == sorted(
        p for p in taken if p.startswith(again)
    )
    assert not set(again) & set(json.loads((out / "reused.json").read_text())["taken"])
    shutil.rmtree(out)
    shutil.rmtree(old / "search-rivals")  # an earlier run that did not search them: search.sh does it
    searched = reuse()
    assert searched.returncode == 0 and not (out / "search-rivals").exists(), searched.stderr
    shutil.rmtree(out)
    (old / "new/full.done").unlink()
    lacking = reuse()
    assert lacking.returncode != 0 and f"no {old.resolve()}/new/full.done" in lacking.stderr
    shutil.rmtree(out)
    dev = subprocess.run(
        ["bash", str(final / "reuse.sh"), "dev"],
        env={**env, "DEV_UNSEEN": str(tmp_path / "unseen")},
        capture_output=True,
        text=True,
        check=False,
    )
    assert dev.returncode == 0, dev.stderr
    assert "new/full.done: computed again" in dev.stderr
    assert (tmp_path / "runs/final-dev/new-unseen/full.done").exists()
