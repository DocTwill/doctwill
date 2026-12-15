"""Binary Word comparison against a separately rendered DOCX proxy. Never open macro-bearing streams."""

import argparse
import csv
import hashlib
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

import doctwill
import olefile

sys.path.insert(0, str(Path(__file__).resolve().parent))
from office import compare_tables, office_truth


def inspect(path, output, lo):
    with olefile.OleFileIO(path) as ole:
        if any(
            f.casefold() in {"vba", "macros", "_vba_project_cur"}
            for components in ole.listdir()
            for f in components
        ):
            return {"status": "skipped_vba"}
    dest = output / (path.stem + ".docx")
    command = [
        lo,
        "-env:UserInstallation=" + (output / "profile").as_uri(),
        "--headless",
        "--convert-to",
        "docx:Office Open XML Text",
        "--outdir",
        str(output),
        str(path),
    ]
    if sys.platform == "darwin" and shutil.which("sandbox-exec"):
        command = [
            "/usr/bin/sandbox-exec",
            "-p",
            '(version 1) (allow default) (deny network-outbound (remote ip "*:*"))',
            *command,
        ]
    subprocess.run(command, capture_output=True, timeout=65, check=True)
    if not dest.exists():
        return {"status": "no_reference"}
    result = {"status": "ok"}
    compare_tables(office_truth(dest), doctwill.load(path, include_table_cells=True), result)
    return result


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("out", type=Path)
    cli.add_argument("--fresh", type=Path)
    cli.add_argument("--previous", type=Path)
    cli.add_argument(
        "--soffice", default=shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"
    )
    a = cli.parse_args()
    results = []
    with tempfile.TemporaryDirectory() as tmp:
        for group, root in (("fresh", a.fresh), ("previous", a.previous)):
            if not root:
                continue
            manifest = (
                Path(__file__).with_name("manifests") / "government.jsonl"
                if group == "fresh"
                else root / "manifest.jsonl"
            )
            for r in map(json.loads, manifest.read_text().splitlines()):
                if r["ext"] != "doc":
                    continue
                f = root / "files" / r["file"]
                if hashlib.sha256(f.read_bytes()).hexdigest() != r["sha256"]:
                    raise ValueError(f.name)
                try:
                    result = inspect(f, Path(tmp), a.soffice)
                except Exception as exc:  # noqa: BLE001 - account for unavailable binary references
                    result = {"status": type(exc).__name__}
                results.append(dict(file=f.name, group=group, **result))
    with a.out.open("w", newline="") as f:
        writer = csv.DictWriter(
            f, fieldnames=list(dict.fromkeys(k for r in results for k in r)), lineterminator="\n"
        )
        writer.writeheader()
        writer.writerows(results)
    print(len(results), "binary Word inputs", sum(r["status"] == "ok" for r in results), "with references")
