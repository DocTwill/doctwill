"""Each stop of the release gate, shown without network and without publishing anything.

    python -I -m unittest discover -s scripts -p "test_release_*.py"

The registries are faked, cargo metadata is faked, and the git checks run in a throwaway repository.
"""

import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import release_gate as g

GOOD = dict.fromkeys(g.CRATES, "1.2.3") | {"doctwill-python": "1.2.3"}
NOWHERE = {"pypi": [], "crates": []}
EVERYWHERE = {"pypi": ["doctwill-1.2.3.tar.gz"], "crates": list(g.CRATES)}


IDENTITY = {
    "GIT_AUTHOR_NAME": "t",
    "GIT_AUTHOR_EMAIL": "t@example.invalid",
    "GIT_COMMITTER_NAME": "t",
    "GIT_COMMITTER_EMAIL": "t@example.invalid",
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_NOSYSTEM": "1",
}


def git(cwd, *args):
    return subprocess.run(
        ["git", *args], cwd=cwd, check=True, capture_output=True, text=True, env={**os.environ, **IDENTITY}
    ).stdout.strip()


class Repo:
    """A throwaway repository: main with a released commit, and a side commit that is not on main."""

    def __init__(self, test, changelog="# Changelog\n\n## 1.2.3 (20 December 2026)\n\n- A fix.\n"):
        self.tmp = tempfile.TemporaryDirectory()
        test.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        git(self.root, "init", "-q", "-b", "main")
        (self.root / "CHANGELOG.md").write_text(changelog, encoding="utf-8")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-qm", "release")
        self.main = git(self.root, "rev-parse", "HEAD")
        git(self.root, "tag", "v1.2.3")
        git(self.root, "checkout", "-q", "-b", "side")
        (self.root / "x").write_text("x", encoding="utf-8")
        git(self.root, "add", "-A")
        git(self.root, "commit", "-qm", "side")
        self.side = git(self.root, "rev-parse", "HEAD")
        git(self.root, "tag", "v1.2.4")
        git(self.root, "checkout", "-q", "main")


def release(repo, tag="v1.2.3", sha=None, prerelease="false", attempt=1):
    return g.Run(
        event="release",
        ref_type="tag",
        ref_name=tag,
        sha=sha or repo.main,
        prerelease=prerelease,
        release_tag=tag,
        attempt=attempt,
    )


def check(run, repo, versions=GOOD, state=NOWHERE):
    return g.gate(
        run, repo.root, versions=lambda root: dict(versions), state=lambda v: state, main_ref="main"
    )


class Gate(unittest.TestCase):
    def setUp(self):
        self.repo = Repo(self)

    def test_a_good_release_publishes(self):
        v = check(release(self.repo), self.repo)
        self.assertTrue(v.publish, v.stops)
        self.assertEqual(v.version, "1.2.3")

    def test_a_wrong_version_stops(self):
        v = check(release(self.repo), self.repo, versions=GOOD | {"doctwill-pdf": "1.2.2"})
        self.assertFalse(v.publish)
        self.assertTrue(any("doctwill-pdf 1.2.2" in s for s in v.stops), v.stops)

    def test_the_python_crate_counts_too(self):
        v = check(release(self.repo), self.repo, versions=GOOD | {"doctwill-python": "1.2.2"})
        self.assertFalse(v.publish)
        self.assertTrue(any("doctwill-python" in s for s in v.stops), v.stops)

    def test_a_missing_changelog_heading_stops(self):
        repo = Repo(self, changelog="# Changelog\n\n## 1.2.2 (19 December 2026)\n")
        v = check(release(repo), repo)
        self.assertFalse(v.publish)
        self.assertTrue(any("CHANGELOG.md has no heading" in s for s in v.stops), v.stops)

    def test_a_heading_without_a_valid_date_stops(self):
        for heading in (
            "## 1.2.3",
            "## 1.2.3 (Unreleased)",
            "## 1.2.3 (31 February 2026)",
            "## 1.2.3 (2026-12-20)",
        ):
            repo = Repo(self, changelog=f"# Changelog\n\n{heading}\n")
            v = check(release(repo), repo)
            self.assertFalse(v.publish, heading)

    def test_a_tag_off_main_stops(self):
        v = check(
            release(self.repo, tag="v1.2.4", sha=self.repo.side),
            self.repo,
            versions=dict.fromkeys(GOOD, "1.2.4"),
        )
        self.assertFalse(v.publish)
        self.assertTrue(any("is not on main" in s for s in v.stops), v.stops)

    def test_a_run_whose_commit_is_not_the_tag_stops(self):
        v = check(release(self.repo, sha=self.repo.side), self.repo)
        self.assertFalse(v.publish)
        self.assertTrue(any("is not the commit of v1.2.3" in s for s in v.stops), v.stops)

    def test_a_tag_that_is_not_a_version_stops(self):
        v = check(release(self.repo, tag="release-1"), self.repo)
        self.assertFalse(v.publish)
        self.assertTrue(any("is not vX.Y.Z" in s for s in v.stops), v.stops)

    def test_a_version_already_up_stops(self):
        for state in (
            EVERYWHERE,
            {"pypi": [], "crates": ["doctwill-core"]},
            {"pypi": ["x.whl"], "crates": []},
        ):
            v = check(release(self.repo), self.repo, state=state)
            self.assertFalse(v.publish, state)
            self.assertTrue(any("already on PyPI" in s for s in v.stops), v.stops)

    def test_a_rerun_goes_on_over_what_is_up(self):
        v = check(release(self.repo, attempt=2), self.repo, state=EVERYWHERE)
        self.assertTrue(v.publish, v.stops)
        self.assertTrue(any("re-run" in n for n in v.notes), v.notes)

    def test_a_prerelease_publishes_nothing(self):
        v = check(release(self.repo, prerelease="true"), self.repo, state=EVERYWHERE)
        self.assertFalse(v.publish)
        self.assertTrue(v.ok, v.stops)
        self.assertTrue(any("pre-release" in n for n in v.notes), v.notes)

    def test_a_manual_run_from_a_branch_never_publishes(self):
        run = g.Run(
            event="workflow_dispatch",
            ref_type="branch",
            ref_name="claude/x",
            sha=self.repo.side,
            dry_run_input="false",
        )
        v = check(run, self.repo)
        self.assertFalse(v.publish)
        self.assertTrue(any("publishes only from a tag" in s for s in v.stops), v.stops)

    def test_a_manual_dry_run_reports_but_does_not_stop(self):
        run = g.Run(
            event="workflow_dispatch",
            ref_type="branch",
            ref_name="claude/x",
            sha=self.repo.side,
            dry_run_input="true",
        )
        v = check(run, self.repo, state=EVERYWHERE)
        self.assertFalse(v.publish)
        self.assertTrue(v.ok, v.stops)
        self.assertTrue(
            any("would stop a publishing run" in n and "not on main" in n for n in v.notes), v.notes
        )
        self.assertTrue(
            any("would stop a publishing run" in n and "already on PyPI" in n for n in v.notes), v.notes
        )

    def test_a_manual_dry_run_still_stops_on_a_wrong_version(self):
        run = g.Run(
            event="workflow_dispatch",
            ref_type="branch",
            ref_name="claude/x",
            sha=self.repo.main,
            dry_run_input="true",
        )
        v = check(run, self.repo, versions=GOOD | {"doctwill-cli": "9.9.9"})
        self.assertFalse(v.ok)

    def test_a_manual_run_from_a_tag_publishes(self):
        run = g.Run(
            event="workflow_dispatch",
            ref_type="tag",
            ref_name="v1.2.3",
            sha=self.repo.main,
            dry_run_input="false",
        )
        self.assertTrue(check(run, self.repo).publish)

    def test_a_release_whose_run_stands_elsewhere_stops(self):
        run = g.Run(
            event="release", ref_type="branch", ref_name="main", sha=self.repo.main, release_tag="v1.2.3"
        )
        self.assertFalse(check(run, self.repo).publish)


class Registries(unittest.TestCase):
    def test_published_reads_both(self):
        pages = {
            "https://pypi.org/pypi/doctwill/1.2.3/json": {
                "urls": [{"filename": "b.whl"}, {"filename": "a.tar.gz"}]
            },
            "https://crates.io/api/v1/crates/doctwill-core/1.2.3": {"version": {}},
        }
        where = g.published("1.2.3", get=pages.get)
        self.assertEqual(where, {"pypi": ["a.tar.gz", "b.whl"], "crates": ["doctwill-core"]})

    def test_nothing_published(self):
        self.assertEqual(g.published("1.2.3", get=lambda url: None), NOWHERE)


if __name__ == "__main__":
    unittest.main()
