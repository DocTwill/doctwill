"""Explicit opt-in fetch for the new, immutable field set. No fallback replacements."""

import argparse
import hashlib
import json
import os
import subprocess
import sys
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urlsplit
from urllib.request import Request, urlopen
from zipfile import ZipFile

HERE = Path(__file__).resolve().parent


def files(path):
    return list(map(json.loads, path.read_text(encoding="utf8").splitlines()))


def verify(path, sha):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for buf in iter(lambda: f.read(1 << 20), b""):
            h.update(buf)
    if h.hexdigest() != sha:
        raise ValueError("Content mismatch " + path.name)


def get(path, link, sha, limit):
    if path.exists():
        verify(path, sha)
        return
    parsed = urlsplit(link)
    if parsed.scheme != "https" or parsed.username or parsed.password:
        raise ValueError("Expected HTTPS")
    part = path.with_suffix(path.suffix + ".part")
    for attempt in range(3):
        try:
            with (
                urlopen(
                    Request(link, headers={"User-Agent": "DocTwill-Benchmark/0.2"}), timeout=55
                ) as stream,
                part.open("wb") as out,
            ):
                for buf in iter(lambda: stream.read(65536), b""):
                    if out.tell() + len(buf) > limit:
                        raise ValueError("Size changed " + path.name)
                    out.write(buf)
            verify(part, sha)
            os.replace(part, path)
            return
        except OSError:
            if attempt == 2:
                raise
            time.sleep(1 + attempt)


def fetch(group, folder, jobs):
    if group == "papers":
        subprocess.run(
            [sys.executable, str(HERE / "pubtables.py"), str(folder), "--jobs", str(jobs)], check=True
        )
        return
    entries = files(HERE / "manifests" / (group + ".jsonl"))
    output = folder / "files"
    output.mkdir(parents=True, exist_ok=True)

    def member(entry):
        dest = output / entry["file"]
        if dest.name != entry["sha256"] + "." + entry["ext"] or dest.parent != output:
            raise ValueError("Invalid output name")
        return dest

    if group == "civil":
        parent = folder / "source0.zip"
        get(parent, entries[0]["url"], entries[0]["archive"], 450 << 20)
        with ZipFile(parent) as z:
            for item in entries:
                dst = member(item)
                if (
                    item["archive"] != entries[0]["archive"]
                    or z.getinfo(item["member"]).file_size != item["bytes"]
                ):
                    raise ValueError("Changed archive")
                if not dst.exists():
                    data = z.read(item["member"])
                    if hashlib.sha256(data).hexdigest() != item["sha256"]:
                        raise ValueError("Changed member")
                    dst.write_bytes(data)
                verify(dst, item["sha256"])
    else:

        def source(entry):
            get(member(entry), entry["url"], entry["sha256"], entry["bytes"])

        with ThreadPoolExecutor(jobs) as pool:
            list(pool.map(source, entries))
    print("Verified", group, len(entries))


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("folder", type=Path)
    cli.add_argument(
        "--groups",
        nargs="+",
        choices=["government", "rich", "civil", "papers"],
        default=["government", "rich", "civil", "papers"],
    )
    cli.add_argument("--jobs", type=int, default=4)
    args = cli.parse_args()
    for cohort in args.groups:
        fetch(cohort, args.folder / cohort, args.jobs)
