"""The files of a GitHub release.

    python -I scripts/release_files.py VERSION FOLDER               write FOLDER/SHA256SUMS
    python -I scripts/release_files.py VERSION FOLDER --check FILE  compare with the release's assets

FOLDER must hold exactly the five command-line archives and the benchmarks archive of VERSION, built by this run. The
first form writes FOLDER/SHA256SUMS (sha256sum's format, sorted by name) and prints it. The second reads FILE, lines of
"sha256:HEX NAME" for the assets of the release (GitHub's digests), and fails unless the release holds each of the
seven files with the same bytes; a file attached earlier with other bytes fails loudly, nothing is replaced. Compiles and
runs nothing: the release workflow calls it in the job that may write to the release."""

import hashlib
import sys
from pathlib import Path

version, folder = sys.argv[1], Path(sys.argv[2])
expected = sorted(
    [
        f"doctwill-{version}-{name}.tar.gz"
        for name in ("linux-arm64", "linux-x86_64", "macos-arm64", "macos-x86_64")
    ]
    + [f"doctwill-{version}-windows-x86_64.zip", f"doctwill-{version}-benchmarks.zip"]
)
found = sorted(p.name for p in folder.iterdir() if p.name != "SHA256SUMS")
if found != expected:
    sys.exit(f"the files of the release are not complete: expected {expected}, found {found}")


def sha(name):
    return hashlib.sha256((folder / name).read_bytes()).hexdigest()


if sys.argv[3:4] == ["--check"]:
    assets = {}
    for line in Path(sys.argv[4]).read_text(encoding="utf-8").splitlines():
        digest, _, name = line.partition(" ")
        assets[name] = digest.removeprefix("sha256:")
    bad = [
        f"{n}: {'missing' if n not in assets else 'other bytes on the release'}"
        for n in [*expected, "SHA256SUMS"]
        if assets.get(n) != sha(n)
    ]
    if bad:
        sys.exit("the release does not hold this run's files: " + "; ".join(bad))
    print(f"the release holds this run's {len(expected) + 1} files byte for byte")
else:
    lines = [f"{sha(n)}  {n}" for n in expected]
    (folder / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="utf-8")
    print("\n".join(lines))
