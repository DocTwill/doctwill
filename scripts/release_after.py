"""After both uploads, look from outside: python -I scripts/release_after.py VERSION DIST_FOLDER [--wait SECONDS]

- PyPI: the release VERSION holds exactly the files of DIST_FOLDER (this run's sdist and five wheels), byte for byte by
  SHA-256, none yanked. PyPI's per-version JSON can lag an upload by a minute, so it is asked again until it agrees or
  the wait runs out.
- crates.io: all eight crates at VERSION, which is the newest version of each, licence MIT OR Apache-2.0, repository
  https://github.com/DocTwill/doctwill, none yanked.
Exit 0 only when all holds. Nothing is changed and nothing is yanked by this script; a failure makes the run red.
"""

from __future__ import annotations

import hashlib
import json
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

CRATES = (
    "doctwill-core",
    "doctwill-layout",
    "doctwill-renderers",
    "doctwill-chunking",
    "doctwill-pdf",
    "doctwill-parsers",
    "doctwill",
    "doctwill-cli",
)
REPOSITORY = "https://github.com/DocTwill/doctwill"
LICENCE = "MIT OR Apache-2.0"
USER_AGENT = {"User-Agent": "DocTwill release (github.com/DocTwill/doctwill)"}


def get(url: str) -> dict | None:
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers=USER_AGENT), timeout=60) as r:
            return json.load(r)
    except urllib.error.HTTPError as exc:
        if exc.code == 404:
            return None
        raise


def pypi_problems(version: str, dist: Path, fetch=get) -> list[str]:
    ours = {
        p.name: hashlib.sha256(p.read_bytes()).hexdigest()
        for p in dist.iterdir()
        if p.name.endswith((".whl", ".tar.gz"))
    }
    data = fetch(f"https://pypi.org/pypi/doctwill/{version}/json")
    if data is None:
        return [f"PyPI has no release {version}"]
    theirs = {u["filename"]: u["digests"]["sha256"] for u in data["urls"]}
    problems = []
    if set(theirs) != set(ours):
        problems.append(
            f"PyPI files differ: only there {sorted(set(theirs) - set(ours))}, only here {sorted(set(ours) - set(theirs))}"
        )
    problems += [
        f"{n}: PyPI has SHA-256 {theirs[n]}, this run {ours[n]}"
        for n in sorted(set(theirs) & set(ours))
        if theirs[n] != ours[n]
    ]
    problems += [f"{u['filename']} is yanked" for u in data["urls"] if u.get("yanked")]
    if len(ours) != 6:
        problems.append(f"this run has {len(ours)} files, not 6")
    return problems


def crates_problems(version: str, fetch=get) -> list[str]:
    problems = []
    for name in CRATES:
        crate = fetch(f"https://crates.io/api/v1/crates/{name}")
        ver = fetch(f"https://crates.io/api/v1/crates/{name}/{version}")
        if crate is None or ver is None:
            problems.append(f"{name} {version} is not on crates.io")
            continue
        info, v = crate["crate"], ver["version"]
        newest = info.get("max_stable_version") or info.get("max_version")
        if newest != version:
            problems.append(f"{name}: the newest version is {newest}, not {version}")
        if v.get("license") != LICENCE:
            problems.append(f"{name}: licence {v.get('license')}")
        if (v.get("repository") or info.get("repository")) != REPOSITORY:
            problems.append(f"{name}: repository {v.get('repository') or info.get('repository')}")
        if v.get("yanked"):
            problems.append(f"{name} {version} is yanked")
    return problems


def main(argv: list[str]) -> int:
    version, dist = argv[0], Path(argv[1])
    wait = int(argv[3]) if len(argv) > 3 and argv[2] == "--wait" else 0
    deadline = time.time() + wait
    while True:
        problems = pypi_problems(version, dist) + crates_problems(version)
        if not problems or time.time() > deadline:
            break
        print(f"waiting for the registries: {problems[0]}", flush=True)
        time.sleep(20)
    for p in problems:
        print(f"NOT FINE: {p}")
    if not problems:
        print(f"PyPI holds this run's six files of {version}, and crates.io all eight crates at {version}")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
