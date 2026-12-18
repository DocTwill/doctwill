"""furniture.py on made-up files: DocTwill's PDF text measures with and without the running lines it keeps apart."""

import csv
import hashlib
import json
import os
import subprocess
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def packed(folder, name, text):
    raw = text.encode()
    folder.mkdir(parents=True, exist_ok=True)
    (folder / (name + ".z")).write_bytes(zlib.compress(raw))
    return hashlib.sha256(raw).hexdigest()


def test_the_running_lines_count_as_found_only_in_the_second_way(tmp_path):
    data = tmp_path / "data/benchmark-0.2.0.dev7"
    (data / "corpus").mkdir(parents=True)
    names = {"0a.pdf": "pdf", "0b.pdf": "pdf", "0c.docx": "docx", "9d.pdf": "pdf"}
    (data / "corpus/manifest.jsonl").write_text(
        "".join(json.dumps({"file": n, "format": f}) + "\n" for n, f in names.items())
    )
    body = "The quarterly report shows growth in every region of the company"
    head = "Annual Review 2025 Page 7"
    refs = {
        "0a.pdf": packed(data / "refs", "0a.pdf", f"{head}\n{body}"),
        "0b.pdf": packed(data / "refs", "0b.pdf", body),
        "0c.docx": packed(data / "refs", "0c.docx", body),
    }
    with (data / "refs/references.csv").open("w", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["file", "reference", "expected", "hash"])
        for n in names:
            writer.writerow([n, "ok" if n in refs else "none", 1, refs.get(n, "")])
    run = tmp_path / "run"
    shas = {n: packed(run / "text", n, body) for n in names}
    (run / "furniture").mkdir()
    furniture = [{"page": 1, "place": "header", "text": head}]
    (run / "furniture/0a.pdf.json.z").write_bytes(zlib.compress(json.dumps(furniture).encode()))
    with (run / "documents.csv").open("w", newline="") as f:
        writer = csv.writer(f)
        writer.writerow(["file", "format", "status", "output_sha256"])
        for n, fmt in names.items():
            writer.writerow([n, fmt, "ok", shas[n]])
    out = tmp_path / "out"
    done = subprocess.run(
        [sys.executable, "-I", str(HERE / "furniture.py"), str(out), "--doctwill", str(run), "--jobs", "1"],
        env={**os.environ, "DOCTWILL_DATA": str(tmp_path / "data")},
        capture_output=True,
        text=True,
        check=False,
    )
    assert done.returncode == 0, done.stderr
    result = json.loads((out / "summary.json").read_text())
    assert (result["pdfs"], result["with_reference"], result["with_lines"], result["lines"]) == (2, 2, 1, 1)
    for rule in ("recorded", "every"):
        alone, joined = result["means"][rule]["text"], result["means"][rule]["text_and_lines"]
        assert alone["files"] == joined["files"] == 2
        assert alone["recall"] < joined["recall"] == 1.0  # the running lines are found only with them
        assert alone["precision"] == joined["precision"] == 1.0
        assert alone["numbers"][1] == joined["numbers"][1]
    rows = list(csv.DictReader((out / "files.csv").open()))
    assert {r["file"] for r in rows} == {"0a.pdf", "0b.pdf"}  # the dev split, PDF files with a reference
    assert {r["lines"] for r in rows if r["file"] == "0a.pdf"} == {"1"}
