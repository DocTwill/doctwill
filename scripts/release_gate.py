"""The gate of a release run: decide whether this run may publish, and stop it before any build when it must not.

Called by .github/workflows/release.yml. Prints `name=value` lines for $GITHUB_OUTPUT on stdout and a report on stderr
(and into $GITHUB_STEP_SUMMARY when set). Exit 0 when the run may go on, 1 when the gate stops it.

    python -I scripts/release_gate.py            the gate of this run, from the environment of GitHub Actions
    python -I scripts/release_gate.py --state V  where version V stands on PyPI and crates.io (read only)

When does a run publish? A published GitHub release that is not a pre-release, or a manual run with dry_run false
that stands on a tag. Everything else is a dry run: the same tests and builds, nothing uploaded.

The gate stops a run that would publish, before any build, when:
- the tag is not vX.Y.Z, or the commit of the run is not the commit of that tag;
- the commit is not on main;
- a Cargo package (the Python package's crate included) has another version than the tag;
- CHANGELOG.md has no heading "## X.Y.Z (D Month YYYY)" with a valid date;
- the version is already on PyPI or on crates.io, unless this is a re-run of the same run (run attempt above 1), in
  which case files and crates that are already up are skipped by the uploads, never replaced.
A dry run reports the same findings as "would stop", and stops only on a wrong version or a missing changelog heading.
"""

from __future__ import annotations

import datetime
import json
import os
import re
import subprocess
import sys
import urllib.error
import urllib.request
from dataclasses import dataclass, field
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
PYPI_PROJECT = "doctwill"
USER_AGENT = {"User-Agent": "DocTwill release (github.com/DocTwill/doctwill)"}
TAG = re.compile(r"v(\d+\.\d+\.\d+)")


@dataclass
class Run:
    """What the environment of GitHub Actions says about this run."""

    event: str
    ref_type: str
    ref_name: str
    sha: str
    dry_run_input: str = ""
    prerelease: str = ""
    release_tag: str = ""
    attempt: int = 1

    @classmethod
    def from_env(cls, env=os.environ) -> Run:
        return cls(
            event=env.get("GITHUB_EVENT_NAME", ""),
            ref_type=env.get("GITHUB_REF_TYPE", ""),
            ref_name=env.get("GITHUB_REF_NAME", ""),
            sha=env.get("GITHUB_SHA", ""),
            dry_run_input=env.get("DRY_RUN", ""),
            prerelease=env.get("RELEASE_PRERELEASE", ""),
            release_tag=env.get("RELEASE_TAG", ""),
            attempt=int(env.get("GITHUB_RUN_ATTEMPT", "1") or 1),
        )


@dataclass
class Verdict:
    publish: bool
    tag: str
    version: str
    stops: list[str] = field(default_factory=list)
    notes: list[str] = field(default_factory=list)

    @property
    def ok(self) -> bool:
        return not self.stops


def mode(run: Run) -> tuple[bool, str, list[str], list[str]]:
    """(publish, tag, stops, notes) from the event alone."""
    stops, notes = [], []
    if run.event == "release":
        tag = run.release_tag or run.ref_name
        if run.ref_type != "tag" or run.ref_name != tag:
            stops.append(
                f"the release names tag {tag!r} but the run stands on {run.ref_type} {run.ref_name!r}"
            )
        if run.prerelease == "true":
            notes.append(
                "the release is a pre-release: nothing is published; tests and builds run as a dry run"
            )
            return False, tag, stops, notes
        return True, tag, stops, notes
    if run.event == "workflow_dispatch":
        if run.dry_run_input == "false":
            if run.ref_type != "tag":
                stops.append(
                    f"a manual run publishes only from a tag v*, not from {run.ref_type} {run.ref_name!r}"
                )
                return False, "", stops, notes
            return True, run.ref_name, stops, notes
        notes.append(
            "manual dry run: tests, builds, cargo publish --dry-run and the package checker; nothing is uploaded"
        )
        return False, run.ref_name if run.ref_type == "tag" else "", stops, notes
    stops.append(f"unexpected event {run.event!r}")
    return False, "", stops, notes


def cargo_versions(root: Path) -> dict[str, str]:
    """Every package of the workspace with its version, the unpublished Python crate included."""
    out = subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--no-deps"], cwd=root, text=True
    )
    return {p["name"]: p["version"] for p in json.loads(out)["packages"]}


def changelog_date(text: str, version: str) -> datetime.date | None:
    """The date of the heading "## VERSION (D Month YYYY)", or None when there is no such heading."""
    m = re.search(rf"^## {re.escape(version)} \((\d{{1,2}} [A-Z][a-z]+ \d{{4}})\)[ \t]*$", text, re.MULTILINE)
    if not m:
        return None
    try:
        return datetime.datetime.strptime(m.group(1), "%d %B %Y").date()
    except ValueError:
        return None


def on_main(root: Path, sha: str, main_ref: str = "origin/main") -> bool:
    return (
        subprocess.run(
            ["git", "merge-base", "--is-ancestor", sha, main_ref], cwd=root, check=False
        ).returncode
        == 0
    )


def tag_commit(root: Path, tag: str) -> str | None:
    proc = subprocess.run(
        ["git", "rev-parse", "--verify", "--quiet", f"refs/tags/{tag}^{{commit}}"],
        cwd=root,
        capture_output=True,
        text=True,
        check=False,
    )
    return proc.stdout.strip() or None


def _get(url: str) -> dict | None:
    """JSON of url, or None on 404. Any other failure raises: the gate never guesses that a version is absent."""
    try:
        with urllib.request.urlopen(urllib.request.Request(url, headers=USER_AGENT), timeout=30) as r:
            return json.load(r)
    except urllib.error.HTTPError as exc:
        if exc.code == 404:
            return None
        raise


def published(version: str, get=_get) -> dict[str, list[str]]:
    """Where `version` already stands: {"pypi": [file names], "crates": [crate names]}."""
    pypi = get(f"https://pypi.org/pypi/{PYPI_PROJECT}/{version}/json")
    crates = [c for c in CRATES if get(f"https://crates.io/api/v1/crates/{c}/{version}") is not None]
    return {
        "pypi": sorted(u["filename"] for u in (pypi or {}).get("urls", [])) if pypi else [],
        "crates": crates,
    }


def gate(
    run: Run, root: Path, versions=cargo_versions, state=published, main_ref: str = "origin/main"
) -> Verdict:
    publish, tag, stops, notes = mode(run)
    version = ""
    if tag:
        m = TAG.fullmatch(tag)
        if m:
            version = m.group(1)
        else:
            stops.append(f"the tag {tag!r} is not vX.Y.Z")
    if version or not publish:
        found = versions(root)
        if not version:  # a dry run on a branch checks the version that the tree declares
            declared = sorted(set(found.values()))
            version = declared[0] if len(declared) == 1 else ""
            notes.append(f"no tag: checking the version that the tree declares, {version or declared}")
        wrong = {n: v for n, v in found.items() if v != version}
        if wrong:
            stops.append(
                f"packages whose version is not {version}: "
                + ", ".join(f"{n} {v}" for n, v in sorted(wrong.items()))
            )
        missing = [c for c in CRATES if c not in found]
        if missing:
            stops.append(f"crates missing from the workspace: {', '.join(missing)}")
        text = (root / "CHANGELOG.md").read_text(encoding="utf-8")
        date = changelog_date(text, version)
        if date is None:
            stops.append(f"CHANGELOG.md has no heading '## {version} (D Month YYYY)' with a valid date")
        else:
            notes.append(f"CHANGELOG.md: {version} of {date:%d %B %Y}")
    would = []  # findings that stop a publishing run and are only reported in a dry run
    if tag and TAG.fullmatch(tag):
        commit = tag_commit(root, tag)
        if commit is None:
            would.append(f"the tag {tag} does not exist in this checkout")
        elif commit != run.sha:
            would.append(f"the run's commit {run.sha[:12]} is not the commit of {tag} ({commit[:12]})")
    if run.sha and not on_main(root, run.sha, main_ref):
        would.append(f"the commit {run.sha[:12]} is not on main")
    if version:
        where = state(version)
        if where["pypi"] or where["crates"]:
            what = f"{version} is already on PyPI ({len(where['pypi'])} files) and on crates.io ({len(where['crates'])} of 8 crates)"
            if publish and run.attempt > 1:
                notes.append(f"{what}; re-run (attempt {run.attempt}): what is up is skipped, never replaced")
            else:
                would.append(what)
        else:
            notes.append(f"{version} is on neither PyPI nor crates.io")
    if publish:
        stops.extend(would)
    else:
        notes.extend(f"would stop a publishing run: {w}" for w in would)
    return Verdict(publish=publish and not stops, tag=tag, version=version, stops=stops, notes=notes)


def report(v: Verdict) -> str:
    head = "publishes" if v.publish else ("stopped" if v.stops else "dry run")
    lines = [
        f"## Release gate: {head}",
        "",
        f"- tag: {v.tag or '(none)'}",
        f"- version: {v.version or '(unknown)'}",
    ]
    lines += [f"- STOP: {s}" for s in v.stops] + [f"- {n}" for n in v.notes]
    return "\n".join(lines) + "\n"


def main(argv: list[str]) -> int:
    root = Path(__file__).resolve().parent.parent
    if argv[:1] == ["--state"]:
        where = published(argv[1])
        print(json.dumps(where, indent=1))
        return 0
    v = gate(Run.from_env(), root)
    text = report(v)
    sys.stderr.write(text)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(text)
    print(f"publish={'true' if v.publish else 'false'}")
    print(f"version={v.version}")
    print(f"tag={v.tag}")
    return 0 if v.ok else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
