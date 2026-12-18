"""Find, check and rebuild the local benchmark data. Never downloads, uploads, rewrites or deletes a source file.

  python benchmarks/local_data.py list
  python benchmarks/local_data.py verify [SET ...]
  python benchmarks/local_data.py view field OUT    the 2,736 replay inputs for run.py --field-data
  python benchmarks/local_data.py view public OUT   the 14 public workbooks for run.py --public
  python benchmarks/local_data.py seal SET          hash a new set once, then record its digest in local_data.json

Every worktree uses the dist folder of the primary checkout. Set DOCTWILL_DATA to keep the data elsewhere.
"""

import argparse
import hashlib
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
CATALOGUE = HERE / "local_data.json"


def root():
    if chosen := os.environ.get("DOCTWILL_DATA"):
        return Path(chosen).expanduser().resolve()
    found = subprocess.run(
        ["git", "-C", str(HERE), "rev-parse", "--path-format=absolute", "--git-common-dir"],
        capture_output=True,
        text=True,
        check=False,
    )
    if found.returncode:
        raise SystemExit("Set DOCTWILL_DATA when running outside a Git checkout")
    return Path(found.stdout.strip()).parent / "dist"


def catalogue():
    return json.loads(CATALOGUE.read_text(encoding="utf8"))["sets"]


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for part in iter(lambda: f.read(1 << 20), b""):
            h.update(part)
    return h.hexdigest()


def hashes(folder, jobs=4):
    """Content hash by relative path. A link could point anywhere, so a sealed set may not contain one."""
    paths = sorted(p for p in folder.rglob("*") if not p.is_dir() or p.is_symlink())
    if links := [p for p in paths if p.is_symlink()]:
        raise ValueError(f"Sealed data cannot contain links: {links[0]}")
    with ThreadPoolExecutor(jobs) as pool:
        return dict(
            zip((p.relative_to(folder).as_posix() for p in paths), pool.map(digest, paths), strict=True)
        )


def seal_path(base, name):
    return base / "sums" / f"{name}.sha256"


def read_seal(path):
    """Parse the format written by sha256sum, so the standard tools can check a set without this script."""
    entries = (line.split("  ", 1) for line in path.read_text(encoding="utf8").splitlines())
    return {name: value for value, name in entries}


def seal(base, name, entry, jobs=4):
    path = seal_path(base, name)
    if path.exists():
        raise SystemExit(f"{name} is already sealed. Put new results in a new set.")
    found = hashes(base / entry["path"], jobs)
    if not found or any("\n" in n for n in found):
        raise ValueError("Nothing to seal, or a file name spans lines")
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text("".join(f"{value}  {n}\n" for n, value in found.items()), encoding="utf8")
    size = sum((base / entry["path"] / n).stat().st_size for n in found)
    return {"files": len(found), "bytes": size, "seal": digest(path)}


def check(base, name, entry, jobs=4):
    """Return the differences from the seal. An empty list means every byte is as recorded."""
    folder, path = base / entry["path"], seal_path(base, name)
    if not folder.is_dir():
        return ["missing folder " + entry["path"]]
    if not path.is_file():
        return ["missing seal " + path.name]
    if digest(path) != entry["seal"]:
        return ["seal differs from local_data.json"]
    wanted, found = read_seal(path), hashes(folder, jobs)
    return [
        *(f"missing {n}" for n in sorted(wanted.keys() - found.keys())),
        *(f"unrecorded {n}" for n in sorted(found.keys() - wanted.keys())),
        *(f"changed {n}" for n in sorted(wanted.keys() & found.keys()) if wanted[n] != found[n]),
    ]


def lines(path):
    return [json.loads(line) for line in path.read_text(encoding="utf8").splitlines()]


def plan(base, name):
    """Pairs of stored file and view path, with the expected hash. The corpus stores each input once, by hash."""
    store = base / "benchmark-0.2.0.dev7/corpus/files"
    if name == "public":
        for r in lines(HERE / "rules/public.jsonl"):
            yield store / r["file"], r["file"], Path(r["file"]).stem
        return
    for group in ("civil", "government", "rich"):
        for r in lines(HERE / "complete/manifests" / f"{group}.jsonl"):
            yield store / r["file"], f"{group}/files/{r['file']}", r["sha256"]
    for r in lines(HERE / "complete/papers.jsonl"):
        if r["status"] == "ready":
            yield store / f"{r['sha256']}.pdf", f"papers/{r['id']}.pdf", r["sha256"]
    for label, value in read_seal(seal_path(base, "labels")).items():
        yield base / "labels" / label, f"papers/{label}", value


def clone(source, target):
    """Copy on write where the file system supports it, so a view adds no space and cannot alter its source."""
    flag = "-c" if sys.platform == "darwin" else "--reflink=auto"
    target.parent.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cp", flag, str(source), str(target)], check=True)


def view(base, name, out, jobs=8):
    if out.exists() and any(out.iterdir()):
        raise SystemExit(f"{out} is not empty")
    work = list(plan(base, name))

    def build(item):
        source, relative, wanted = item
        clone(source, out / relative)
        if digest(out / relative) != wanted:
            raise ValueError(f"Wrong content for {relative}")

    with ThreadPoolExecutor(jobs) as pool:
        list(pool.map(build, work))
    if name == "field":
        for group in ("civil", "government", "rich"):
            clone(HERE / "complete/manifests" / f"{group}.jsonl", out / group / "manifest.jsonl")
    return len(work)


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    command = cli.add_subparsers(dest="command", required=True)
    command.add_parser("list")
    p = command.add_parser("verify")
    p.add_argument("sets", nargs="*")
    p = command.add_parser("seal")
    p.add_argument("set")
    p = command.add_parser("view")
    p.add_argument("name", choices=("field", "public"))
    p.add_argument("out", type=Path)
    a = cli.parse_args()
    base, sets = root(), catalogue()
    if a.command == "list":
        print(base)
        for name, entry in sets.items():
            state = "present" if (base / entry["path"]).is_dir() else "absent"
            print(
                f"{name:14} {state:8} {entry['files']:7,} files {entry['bytes'] / 1e9:6.2f} GB  {entry['path']}"
            )
            print(f"{'':14} {entry['about']}")
            for part, about in entry.get("parts", {}).items():
                print(f"{'':16} {part:12} {about}")
    elif a.command == "verify":
        if unknown := set(a.sets) - set(sets):
            cli.error("Unknown set " + ", ".join(sorted(unknown)))
        failed = False
        for name in a.sets or sets:
            problems = check(base, name, sets[name])
            failed |= bool(problems)
            print(name, "ok" if not problems else f"{len(problems)} differences", *problems[:20], sep="\n  ")
        raise SystemExit(failed)
    elif a.command == "seal":
        if a.set not in sets:
            cli.error("Describe the set in local_data.json first")
        print(json.dumps(seal(base, a.set, sets[a.set]), indent=2))
    else:
        print(view(base, a.name, a.out), "files in", a.out)


if __name__ == "__main__":
    main()
