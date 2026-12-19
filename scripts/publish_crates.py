"""Publish the DocTwill crates in dependency order, with safe resume after rate limits.

Uploads only, with --no-verify: this runs where the crates.io token is, so it compiles nothing and runs no build script
or procedural macro of any dependency. The crates were verified, by building them, in the release workflow's job
crates-verify (cargo publish --dry-run), which holds no secret and which this job needs."""

import json
import os
import re
import subprocess
import time
from urllib.error import HTTPError
from urllib.request import Request, urlopen

PACKAGES = (
    "doctwill-core",
    "doctwill-layout",
    "doctwill-renderers",
    "doctwill-chunking",
    "doctwill-pdf",
    "doctwill-parsers",
    "doctwill",
    "doctwill-cli",
)


def registered(package, version):
    request = Request(
        f"https://crates.io/api/v1/crates/{package}/{version}",
        headers={"User-Agent": "DocTwill release (github.com/DocTwill/doctwill)"},
    )
    try:
        with urlopen(request, timeout=30) as response:
            published = json.load(response)["version"]
    except HTTPError as exc:
        if exc.code == 404:
            return False
        raise
    if published.get("crate") != package or published["num"] != version or published["yanked"]:
        raise RuntimeError(f"Unexpected release state for {package}")
    if published.get("repository") != "https://github.com/DocTwill/doctwill":
        raise RuntimeError(f"Verify ownership of {package} before resuming")
    return True


def main():
    if not os.environ.get("CARGO_REGISTRY_TOKEN"):
        raise SystemExit("Configure CARGO_REGISTRY_TOKEN to publish")
    tag = os.environ["GITHUB_REF_NAME"]
    if not re.fullmatch(r"v\d+\.\d+\.\d+", tag) or os.environ.get("GITHUB_REF_TYPE") != "tag":
        raise SystemExit("A version tag is required")
    meta = json.loads(
        subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"])
    )
    packages = {p["name"]: p["version"] for p in meta["packages"] if p["publish"] != []}
    version = tag[1:]
    if packages != dict.fromkeys(PACKAGES, version):
        raise SystemExit("Tag and Cargo packages disagree")
    for package in PACKAGES:
        for attempt in range(5):
            if registered(package, version):
                print(f"Already published {package} {version}", flush=True)
                break
            print(f"Publishing {package} {version}", flush=True)
            proc = subprocess.run(
                ["cargo", "publish", "--locked", "--no-verify", "-p", package],
                stdout=subprocess.PIPE,
                check=False,
                stderr=subprocess.STDOUT,
                text=True,
            )
            print(proc.stdout[-3000:], flush=True)
            if proc.returncode == 0:
                break
            if "429" not in proc.stdout and "too many requests" not in proc.stdout.lower():
                raise SystemExit(proc.returncode)
            if attempt == 4:
                raise SystemExit("Registry throttled this release. Resume later.")
            time.sleep(630)


if __name__ == "__main__":
    main()
