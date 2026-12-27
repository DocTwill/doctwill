# Releasing DocTwill

Publishing a GitHub release publishes the version. Nobody uploads anything by hand: the workflow
[`.github/workflows/release.yml`](../.github/workflows/release.yml) gates, tests and builds the release's tag, uploads the
Python package to PyPI and the eight crates to crates.io side by side, and then looks at both from outside.

## A release in four steps

1. **Version and changelog on `main`.** Every Cargo package of the workspace (the crate behind the Python package
   included) carries the new version, and `CHANGELOG.md` has a heading `## X.Y.Z (D Month YYYY)` with the date.
2. **A green dry run** of that commit: *Actions → Release → Run workflow* on `main` with *dry_run* checked, or
   `gh workflow run release.yml --ref main -f dry_run=true`. It runs everything up to the uploads: the gate, all tests,
   all builds, `cargo publish --dry-run` of the eight crates and the package checker on the six PyPI files.
3. **Approval by the maintainer.**
4. **Publish the release:** *Releases → Draft a new release*, tag `vX.Y.Z` on `main`, the notes, *Publish release*.

The rest happens by itself in the run that the published release starts.

## What the run does

| Step | Jobs | When it fails |
|---|---|---|
| Gate | `gate` | Nothing else runs; the release goes back to a draft |
| Tests | `rust-lint` (rustfmt, clippy with `-D warnings`), `rust-test`, `rust-msrv` (Rust 1.92), `python-test` (pytest, ruff) | Nothing is uploaded; the release goes back to a draft |
| Builds | `source`, `wheels` (Linux x86-64 and ARM64, macOS Intel and Apple silicon, Windows), each wheel installed and checked on its runner; `crates-verify` (`cargo publish --dry-run` of the eight crates); `cli` (the command-line program of each system, inspected, packed and run on a runner of that system); `command` (the command of the Python package on the same five systems: the wheel of the run in an empty environment, called from outside and compared with the program of the run); `bench` (the benchmarks archive) | Nothing is uploaded; the release goes back to a draft |
| Uploads | `pypi` (trusted publishing, environment `pypi`), `crates` (environment `crates-io`, `cargo publish --no-verify`) | The run is red; run the failed jobs again |
| Files of the release | `release-files`: the five command-line archives, the benchmarks archive and `SHA256SUMS`, attached after both uploads and compared with GitHub's digests | The run is red; run the failed jobs again; a file already attached is never replaced |
| Look from outside | `after`: PyPI holds this run's six files by SHA-256, crates.io all eight crates; a fresh install of each runs the README's first example | The run is red; nothing is yanked by itself |

The jobs that hold a credential or may write compile nothing: building a crate runs the build scripts and procedural
macros of its dependencies, so everything is built in jobs without any secret, the `crates` job only uploads, and
`release-files`, which may write to the release, only attaches files that the build jobs made.

The gate stops a run before any build when:
- the tag is not `vX.Y.Z`, or it does not name the commit of the run;
- that commit is not on `main`;
- a Cargo package has another version than the tag;
- `CHANGELOG.md` has no dated heading for the version;
- the version is already on PyPI or on crates.io.

**A draft does nothing.** **A pre-release publishes nothing:** its run tests and builds as a dry run and says so in the
log. A bare tag without a release does nothing.

The macOS and Windows command jobs also run the hosted OCR agent tests against local servers using the wheel built for each platform. They check cancellation, provider protocols and TLS with temporary test certificates. The Rust client tests run on the same hosts. Linux runs these tests in the full suites and covers the threaded fork test that macOS cannot run safely.

## When something fails

- **Gate, tests or builds:** nothing was uploaded, and the run sets the release back to a draft, so that the page does
  not promise a version that does not exist. Its summary names the failed jobs. If the fault was the runner's or the
  network's, publish the draft again as it is. If the code needs a repair, repair it on `main` and release the next
  patch version: a tag is never moved. If the version is already on PyPI or crates.io, the release stays published and
  only the run is red.
- **One upload went up and the other did not** (for example crates.io throttled the run longer than the job waits):
  open the run and choose *Re-run failed jobs*. Files and crates that are already up are skipped, never replaced.
  Inside the job each crate is tried up to five times, about ten minutes apart, when crates.io throttles. The same
  holds when only some files were attached to the release. Never choose *Re-run all jobs* once anything is up or
  attached: it builds the programs again, not byte for byte the same, and the files attached already would no longer
  match the run.
- **The look from outside fails:** the run is red and nothing is yanked. Check by hand what the job names.
- **A pre-release later marked as a full release does not start a run** (GitHub sends no *published* event then). Run
  the workflow on its tag with *dry_run* unchecked, or set the release back to a draft and publish it again.
- **One run at a time:** runs that may publish wait for each other, so two releases published at once go one after
  the other, and a version is never uploaded twice. GitHub keeps only one waiting run, though: if a third release is
  published while one runs and one waits, the waiting run is cancelled, and its version needs a manual run on its tag
  with *dry_run* unchecked.

## The crates.io token

The `crates` job uses the secret `CARGO_REGISTRY_TOKEN` of the environment `crates-io`. Both environments, `pypi` and
`crates-io`, accept only tags `v*`, so no branch and no pull request reaches a secret, and the workflow has no
pull-request trigger at all.

**When the token has expired or been revoked,** the `crates` job stops at the first crate that is not yet published,
with an error from crates.io such as `403 Forbidden` or a message that the token is invalid, while PyPI may already
hold the version. Then:

1. create a new token on crates.io (*Account Settings → API Tokens*) with the scope `publish-update` for the crates
   `doctwill`, `doctwill-cli`, `doctwill-core`, `doctwill-layout`, `doctwill-renderers`, `doctwill-chunking`,
   `doctwill-pdf` and `doctwill-parsers` (`publish-new` too, if a new crate joins);
2. `gh secret set CARGO_REGISTRY_TOKEN --env crates-io --repo DocTwill/doctwill` (it asks for the value; never put a
   token on a command line);
3. *Re-run failed jobs* in the red run.

## Trusted publishing for crates.io

crates.io can accept a short-lived token that it gives this workflow for its own identity, as PyPI already does, so
that no long-lived token is needed. It works only for crates that already have a published version. To switch:

1. in the settings of each of the eight crates on crates.io, add a trusted publisher of the kind GitHub: repository
   owner `DocTwill`, repository `doctwill`, workflow `release.yml`, environment `crates-io`;
2. `gh variable set CRATES_IO_TRUSTED_PUBLISHING --body true --repo DocTwill/doctwill`.

From then on the `crates` job asks crates.io for a token with `rust-lang/crates-io-auth-action` and uses the secret
only when the variable is not `true`. A crate that is new to crates.io still needs a token with `publish-new` for its
first version.

## The files of the release

The run attaches to the published release, after both uploads:
- `doctwill-X.Y.Z-linux-x86_64.tar.gz` and `-linux-arm64.tar.gz`, built with Zig for glibc 2.28;
- `-macos-arm64.tar.gz` (macOS 11 or newer) and `-macos-x86_64.tar.gz` (macOS 10.12 or newer), signed ad hoc;
- `-windows-x86_64.zip`, with the C runtime inside the program;
- `doctwill-X.Y.Z-benchmarks.zip`: `benchmarks/` and `docs/` with the published questions (`benchmarks/questions/`),
  without documents and without any other question or answer;
- `SHA256SUMS` of all six.

Each archive holds the program, `LICENSE-MIT`, `LICENSE-APACHE`, `THIRD-PARTY-NOTICES.txt`, `DOC2MARK-LICENSE.txt` and
`PACKAGE.md`, packed the same way every time and dated at the commit. Each program is inspected for what it needs from
the system and runs on a runner of its own system before anything is uploaded. Write the release notes with this list
in mind; the run does not change them.
