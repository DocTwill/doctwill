"""Unpack one command-line release archive into a fresh folder and run its program on made-up files:
python -I scripts/check_cli.py ARCHIVE VERSION

Run on the runner of the archive's own system, so each program runs on a real machine of the kind it is for. Checks
that the licences, notices and PACKAGE.md are in the archive, that --version names VERSION, and that the program reads
what the README shows: text, CSV as JSON and as rows, JSON Lines as records, the README's workbook (as XML and for
agents) and drawing (examples/make_examples.py, standard library only), and a folder as a batch with two workers.
"""

from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NOTES = ("LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY-NOTICES.txt", "DOC2MARK-LICENSE.txt", "PACKAGE.md")


def unpack(archive: Path, into: Path) -> Path:
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as z:
            z.extractall(into)
    else:
        with tarfile.open(archive) as t:
            t.extractall(into, filter="data")
    (folder,) = [p for p in into.iterdir() if p.is_dir()]
    return folder


def main(archive: Path, version: str) -> int:
    work = Path(tempfile.mkdtemp(prefix="cli-check-"))
    folder = unpack(archive, work / "unpacked")
    names = sorted(p.name for p in folder.iterdir())
    print("archive:", archive.name, "->", folder.name, names)
    missing = [n for n in NOTES if not (folder / n).is_file() or not (folder / n).stat().st_size]
    assert not missing, f"missing in the archive: {missing}"
    program = folder / ("doctwill.exe" if (folder / "doctwill.exe").exists() else "doctwill")
    if os.name != "nt":
        program.chmod(program.stat().st_mode | stat.S_IXUSR)

    def run(*args: str, cwd: Path = work) -> str:
        proc = subprocess.run(
            [str(program), *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8", check=False
        )
        assert proc.returncode == 0, (args, proc.returncode, proc.stderr[-2000:])
        return proc.stdout

    shown = run("--version").strip()
    print("version:", shown)
    assert version in shown, f"{shown!r} does not name {version}"

    (work / "note.txt").write_text("Part A17 is checked every week.\n", encoding="utf-8")
    (work / "items.csv").write_text("Item,Count\nValve,18\nPump,20\n", encoding="utf-8")
    (work / "items.jsonl").write_text(
        '{"id": 5, "name": "Valve"}\n\n{"id": 2, "name": "Pump"}\n', encoding="utf-8"
    )
    subprocess.run([sys.executable, "-I", str(ROOT / "examples/make_examples.py")], cwd=work, check=True)
    subprocess.run(
        [sys.executable, "-I", str(ROOT / "examples/make_examples.py"), "inbox"], cwd=work, check=True
    )

    assert "Part A17" in run("note.txt", "--to", "text")
    doc = json.loads(run("items.csv", "--to", "json"))
    assert "Valve" in doc["content"] and doc["tables"], sorted(doc)
    assert "P-100" in run("plant.xlsm", "--to", "xml")
    drawing = run("pump-room.dxf")
    assert "V-101" in drawing or "GATE_VALVE" in drawing
    agent = json.loads(run("plant.xlsm", "-f", "agent"))
    assert agent["prose"] and all(p["id"] and p["text"] for p in agent["prose"]), agent["prose"][:2]
    rows = [json.loads(x) for x in run("items.csv", "-f", "rows").splitlines() if x.strip()]
    assert rows == [["Item", "Count"], ["Valve", "18"], ["Pump", "20"]], rows
    records = [json.loads(x) for x in run("items.jsonl", "-f", "records").splitlines() if x.strip()]
    assert [r["value"]["id"] for r in records] == [5, 2], records
    batch = [json.loads(x) for x in run("inbox", "-f", "batch", "--workers", "2").splitlines() if x.strip()]
    errors = [b for b in batch if "error" in b]
    assert batch and not errors, (len(batch), errors)
    print(
        f"checked: text, JSON, XML, a drawing, agent passages ({len(agent['prose'])}), rows, records, batch ({len(batch)} files)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(Path(sys.argv[1]), sys.argv[2]))
