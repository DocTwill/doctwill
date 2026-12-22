"""The 211 files of Microsoft's Office Comprehension Benchmark that our run used, from where we had them.

  python benchmarks/independent/office_files.py MAKERS SOURCES OUT

MAKERS is a checkout of github.com/microsoft/OfficeComprehensionBench: its own function downloads, from the addresses
that its data set names in SOURCES (`ocb_source_urls.parquet`). The makers publish no checksums, so office_files.csv
gives ours. Where an address no longer answered, it also gives the time stamp of the copy that we took from the Internet
Archive. No file itself is published here.

A file with another checksum is removed and named, because our numbers do not hold for it. Files that are there already
are only checked, so a second start goes on where the first one ended.
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import importlib.util
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

LIST = Path(__file__).resolve().with_suffix(".csv")
PAUSE = 15  # seconds before each request to the Internet Archive, which closes the door on quicker ones


def digest(path):
    with path.open("rb") as fp:
        return hashlib.file_digest(fp, "sha256").hexdigest()


def fetch(row, url, download, out):
    """Why this file cannot be used, or nothing if it is there with our checksum."""
    path = out / row["file"]
    if not path.exists():
        if row["archived"]:
            time.sleep(PAUSE)
            url = f"https://web.archive.org/web/{row['archived']}id_/{url}"
        got, error = download(url, path)
        if not got:
            path.unlink(missing_ok=True)
            return error
    if digest(path) != row["sha256"]:
        path.unlink()
        return "not the file of our run: another checksum"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("makers", type=Path)
    p.add_argument("sources", type=Path)
    p.add_argument("out", type=Path)
    a = p.parse_args()
    spec = importlib.util.spec_from_file_location("ocb_files", a.makers / "download_and_convert_files.py")
    theirs = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(theirs)
    urls = {e["filename"]: e["url"] for e in theirs.load_manifest(str(a.sources))}
    with LIST.open(newline="", encoding="utf-8") as fp:
        rows = list(csv.DictReader(fp))
    a.out.mkdir(parents=True, exist_ok=True)

    def one(row):
        return row["file"], fetch(row, urls[row["file"]], theirs.download_file, a.out)

    with ThreadPoolExecutor(8) as pool:
        found = list(pool.map(one, [r for r in rows if not r["archived"]]))
    found += [one(r) for r in rows if r["archived"]]
    for name, error in found:
        if error:
            print(f"{name}: {error}")
    missing = sum(bool(error) for _, error in found)
    print(f"{len(rows) - missing} of {len(rows)} files as in our run")
    raise SystemExit(missing > 0)


if __name__ == "__main__":
    main()
