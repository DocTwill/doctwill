"""Apply the independent Office checks to already pinned inputs from prior runs."""

import argparse
import hashlib
import json
from pathlib import Path

from real import batch


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("datasets", type=Path)
    cli.add_argument("folder", type=Path)
    cli.add_argument("output", type=Path)
    a = cli.parse_args()
    (a.folder / "files").mkdir(parents=True, exist_ok=True)
    records = []
    old = a.datasets / "gov"
    for r in map(json.loads, (old / "manifest.jsonl").read_text().splitlines()):
        if r["ext"] in ("docx", "pptx", "xlsx", "xls", "doc"):
            records.append((old / "files" / r["file"], r["sha256"], r["collection"], "government"))
    for r in map(
        json.loads, (Path(__file__).resolve().parents[1] / "domain/sources.jsonl").read_text().splitlines()
    ):
        if Path(r["file"]).suffix in (".xlsx", ".xlsm"):
            records.append(
                (a.datasets / "domain" / r["set"] / r["file"], Path(r["file"]).stem, r["group"], "domain")
            )
    rows = []
    for source, sha, org, group in records:
        if hashlib.sha256(source.read_bytes()).hexdigest() != sha:
            raise ValueError("Unexpected source")
        dest = a.folder / "files" / source.name
        if not dest.exists():
            dest.symlink_to(source.resolve())
        rows.append(
            {"file": source.name, "ext": source.suffix[1:], "sha256": sha, "origin": org, "group": group}
        )
    manifest = a.folder / "manifest.jsonl"
    manifest.write_text("".join(json.dumps(r) + "\n" for r in rows))
    batch(a.folder, manifest, a.output, 4, Path("target/debug/doctwill-cad-oracle"))


if __name__ == "__main__":
    main()
