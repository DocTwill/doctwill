"""Local public-corpus replays. Read-only inputs, fresh artifacts and no hosted services."""

import argparse
import os
import shutil
import subprocess
import sys
from pathlib import Path

BASE = Path(__file__).resolve().parents[1]
ROOT = BASE.parent


def run(script, *args, env=None):
    print(script, *args, flush=True)
    subprocess.run([sys.executable, str(BASE / script), *map(str, args)], cwd=ROOT, env=env, check=True)


def mount(source, dest):
    if not source.is_dir():
        raise FileNotFoundError(source)
    dest.parent.mkdir(parents=True, exist_ok=True)
    if not dest.exists():
        dest.symlink_to(source.resolve(), target_is_directory=True)
    if dest.resolve() != source.resolve():
        raise ValueError("Unexpected input link " + str(dest))


def outline(source, out):
    out.mkdir(exist_ok=True, parents=True)
    mount(source / "pdf", out / "files")
    run("outline/corpus.py", out, "capture", "--jobs", 4)
    sizes = (128, 256, 384, 512, 768, 1024)
    for n in sizes:
        folder = out / f"size{n}"
        for part in ("graphs", "files"):
            mount(out / part, folder / part)
        run("outline/prepare.py", folder, "context", "--budget", n)
    for mode in ("baseline", "selective"):
        run("outline/prepare.py", out / "size256", mode)
    run("outline/check_mig.py", out / "size256", out / "mig-packets.csv")
    run(
        "outline/score.py",
        out / "size256",
        "baseline",
        "context",
        "selective",
        "--split",
        "all",
        "--dest",
        out / "queries.csv",
    )
    run("outline/summarize.py", out / "queries.csv", out / "summary.csv")
    run("outline/audit_sizes.py", out, out / "size-audit.csv", *sizes)
    for cap in (2048, 4096):
        run("outline/sizes.py", out, out / f"cap{cap}", *sizes, "--cap", cap)


def sources(source, out):
    out.mkdir(exist_ok=True, parents=True)
    run("cross_format/retention.py", out / "retention.csv", env={**os.environ, "CORPUS": str(source / "gov")})
    run("outline/check_real.py", source / "domain", "--output", out / "graph-files.csv")
    for group in ("drawings", "sector", "field"):
        mount(source / "cad" / group, out / group)
    if not (ROOT / "target/debug/doctwill-cad-oracle").is_file():
        raise FileNotFoundError("Build benchmarks/accuracy/oracle before the CAD audit")
    env = os.environ.copy()
    env.pop("DOCTWILL_DWG2DXF", None)
    run("accuracy/cad_audit.py", out, "audit", env=env)
    run("accuracy/placements.py", source / "cad/scenes", "check")
    run("complete/grids.py", out, "--office", source / "gov/files")


def extended(source, out):
    for name in ("ref", "public", "matched"):
        mount(source / "additional" / name, out / name)
    run("cross_format/capture.py", out, "--jobs", 3)
    run(
        "cross_format/real.py",
        out,
        "--cad",
        source / "cad",
        "--domain",
        source / "domain",
        "--corpus",
        source / "gov",
    )
    converter = shutil.which("soffice") or "/Applications/LibreOffice.app/Contents/MacOS/soffice"
    run("cross_format/public_slides.py", out, "--soffice", converter)
    run("cross_format/evaluate.py", out, out / "results")
    run("cross_format/diagnose.py", out, out / "results")


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("profile", choices=("outline", "sources", "extended"))
    cli.add_argument("datasets", type=Path)
    cli.add_argument("out", type=Path)
    a = cli.parse_args()
    {"outline": outline, "sources": sources, "extended": extended}[a.profile](
        a.datasets.resolve(), a.out.resolve()
    )
