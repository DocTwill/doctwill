"""Prove that ``pip install doctwill`` alone reads every format.

Builds the wheel of this checkout (or takes one), installs it alone into a new virtual environment
and runs probe.py there over the development split of the corpus, including the layout and
agent readers and the typed workbook reader on spreadsheets.

  python benchmarks/install/one_install.py --corpus CORPUS --out REPORT.json [--wheel WHEEL]

The environment is checked to hold doctwill and nothing else before the probe runs.
"""

import argparse
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--wheel", type=Path)
    parser.add_argument("--python", default=f"{sys.version_info.major}.{sys.version_info.minor}")
    args = parser.parse_args()
    uv = shutil.which("uv")
    if uv is None:
        sys.exit("uv is needed to make the environment")
    with tempfile.TemporaryDirectory(prefix="doctwill-one-install-") as tmp:
        wheel = args.wheel
        if wheel is None:
            subprocess.run(
                ["maturin", "build", "--release", "--locked", "-q", "-o", tmp], cwd=ROOT, check=True
            )
            wheel = next(Path(tmp).glob("doctwill-*.whl"))
        env = Path(tmp) / "env"
        subprocess.run([uv, "venv", "-q", "--python", args.python, str(env)], check=True)
        python = str(env / "bin" / "python")
        subprocess.run([uv, "pip", "install", "-q", "--python", python, str(wheel)], check=True)
        frozen = subprocess.run(
            [uv, "pip", "freeze", "--python", python], check=True, capture_output=True, text=True
        ).stdout.splitlines()
        if [line.split("==")[0].split(" @ ")[0].strip() for line in frozen if line.strip()] != ["doctwill"]:
            sys.exit(f"the environment holds more than doctwill: {frozen}")
        print("environment:", frozen, flush=True)
        probe = subprocess.run(
            [python, "-I", str(HERE / "probe.py"), "--corpus", str(args.corpus), "--out", str(args.out)],
            cwd=tmp,
            check=False,
        )
        return probe.returncode


if __name__ == "__main__":
    sys.exit(main())
