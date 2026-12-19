"""The jobs that hold a publishing credential compile nothing, shown from the sources without network.

    python -I -m unittest discover -s scripts -p "test_release_*.py"

A `cargo publish` without --no-verify builds the crate, which runs the build scripts and procedural macros of every
dependency. That must happen only in crates-verify, a job without any secret, and never in the crates job, which holds
the crates.io token, nor in the pypi job, which can mint a PyPI token.
"""

import ast
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
WORKFLOW = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
PUBLISH = (ROOT / "scripts/publish_crates.py").read_text(encoding="utf-8")


def jobs(text):
    """{job: its lines} for the jobs of a workflow written with two-space indentation."""
    out, name, inside = {}, None, False
    for line in text.splitlines():
        if line == "jobs:":
            inside = True
            continue
        if not inside:
            continue
        m = re.fullmatch(r"  ([a-z][a-z0-9-]*):", line)
        if m:
            name = m.group(1)
            out[name] = []
        elif name:
            out[name].append(line)
    return out


def runs(lines):
    """The shell text of each `run:` of a job, block or inline, without comments."""
    out, i = [], 0
    while i < len(lines):
        m = re.match(r"^(\s*)(?:- )?run: ?(.*)$", lines[i])
        if not m:
            i += 1
            continue
        indent, inline = len(m.group(1)), m.group(2).strip()
        if inline and inline != "|":
            out.append(inline)
            i += 1
            continue
        body, i = [], i + 1
        while i < len(lines) and (not lines[i].strip() or len(lines[i]) - len(lines[i].lstrip()) > indent):
            body.append(lines[i].strip())
            i += 1
        out.append("\n".join(b for b in body if b and not b.startswith("#")))
    return out


def uses(lines):
    return sorted(
        {re.sub(r"@.*", "", m.group(1)) for line in lines if (m := re.search(r"uses: (\S+)", line))}
    )


def needs(lines):
    for line in lines:
        m = re.match(r"\s*needs: \[(.*)\]\s*$", line)
        if m:
            return {n.strip() for n in m.group(1).split(",")}
        m = re.match(r"\s*needs: (\S+)\s*$", line)
        if m:
            return {m.group(1)}
    return set()


J = jobs(WORKFLOW)


class CratesJob(unittest.TestCase):
    def test_it_runs_only_the_upload_script(self):
        self.assertEqual(runs(J["crates"]), ["python3 scripts/publish_crates.py"])

    def test_it_uses_only_checkout_and_the_token_action(self):
        self.assertEqual(uses(J["crates"]), ["actions/checkout", "rust-lang/crates-io-auth-action"])

    def test_the_script_never_builds(self):
        calls = [
            [e.value for e in node.elts if isinstance(e, ast.Constant) and isinstance(e.value, str)]
            for node in ast.walk(ast.parse(PUBLISH))
            if isinstance(node, (ast.List, ast.Tuple))
        ]
        cargo = [c for c in calls if c[:1] == ["cargo"]]
        publishes = [c for c in cargo if "publish" in c]
        self.assertTrue(publishes, "no cargo publish call found")
        for c in publishes:
            self.assertIn("--no-verify", c, c)
            self.assertNotIn("--dry-run", c, c)
        for c in cargo:
            self.assertFalse({"build", "test", "check", "run", "install", "package"} & set(c[1:2]), c)
        self.assertNotIn("shell=True", PUBLISH)
        self.assertNotIn("os.system", PUBLISH)


class PypiJob(unittest.TestCase):
    def test_it_only_checks_and_uploads(self):
        self.assertEqual(
            uses(J["pypi"]), ["actions/checkout", "actions/download-artifact", "pypa/gh-action-pypi-publish"]
        )
        for text in runs(J["pypi"]):
            self.assertNotRegex(text, r"\b(cargo|maturin|pip|rustup)\b", text)


class Verification(unittest.TestCase):
    def test_crates_verify_builds_without_any_secret(self):
        body = "\n".join(J["crates-verify"])
        self.assertIn("cargo publish --workspace --exclude doctwill-python --dry-run --locked", body)
        self.assertNotIn("environment:", body)
        self.assertNotIn("secrets.", body)
        self.assertNotIn("id-token", body)

    def test_both_uploads_need_it(self):
        for job in ("pypi", "crates"):
            self.assertIn("crates-verify", needs(J[job]), job)

    def test_the_secret_appears_only_in_the_crates_upload(self):
        holders = [name for name, lines in J.items() if any("secrets." in line for line in lines)]
        self.assertEqual(holders, ["crates"])
        lines = [line for line in J["crates"] if "secrets." in line]
        self.assertEqual(len(lines), 1, lines)
        self.assertIn("CARGO_REGISTRY_TOKEN:", lines[0])

    def test_only_the_upload_jobs_can_mint_a_token(self):
        holders = sorted(
            name for name, lines in J.items() if any("id-token: write" in line for line in lines)
        )
        self.assertEqual(holders, ["crates", "pypi"])

    def test_only_the_draft_job_can_write(self):
        holders = sorted(
            name for name, lines in J.items() if any("contents: write" in line for line in lines)
        )
        self.assertEqual(holders, ["draft"])


if __name__ == "__main__":
    unittest.main()
