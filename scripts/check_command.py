"""Run the outside tests of the command `doctwill` against one wheel and one command-line archive, as the release does on
each of its systems: python scripts/check_command.py FOLDER_WITH_WHEEL FOLDER_WITH_ARCHIVE

The tests get an environment of their own with the wheel and four packages of scripts/release-test-requirements.txt.
They install the wheel again into an empty one, call the command there and compare it with the program of the archive.
"""

import os
import re
import subprocess
import sys
import tarfile
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NEEDED = ("pytest", "pillow", "xlsxwriter", "python-pptx")


def main(wheels, archives):
    (wheel,), (archive,) = Path(wheels).glob("*.whl"), Path(archives).glob("doctwill-*")
    work = Path(tempfile.mkdtemp(prefix="command-"))
    if archive.name.endswith(".zip"):
        with zipfile.ZipFile(archive) as packed:
            packed.extractall(work / "program")
    else:
        with tarfile.open(archive) as packed:
            packed.extractall(work / "program", filter="data")
    name = "doctwill.exe" if os.name == "nt" else "doctwill"
    (program,) = (work / "program").glob(f"*/{name}")
    pins = (ROOT / "scripts/release-test-requirements.txt").read_text(encoding="utf-8")
    wanted = [re.search(rf"^{package}==\S+", pins, re.MULTILINE)[0] for package in NEEDED]
    subprocess.run([sys.executable, "-m", "venv", str(work / "tests")], check=True)
    python = work / "tests" / ("Scripts/python.exe" if os.name == "nt" else "bin/python")
    install = [str(python), "-m", "pip", "install", "-q", "--disable-pip-version-check", str(wheel), *wanted]
    subprocess.run(install, check=True)
    known = {**os.environ, "DOCTWILL_WHEEL": str(wheel.resolve()), "DOCTWILL_PROGRAM": str(program)}
    tests = [str(path) for path in sorted((ROOT / "bindings/python/tests").glob("test_command*.py"))]
    print(
        "wheel:",
        wheel.name,
        "program:",
        archive.name,
        "tests:",
        *(Path(test).name for test in tests),
        flush=True,
    )
    done = subprocess.run(
        [str(python), "-m", "pytest", "-q", "-rs", *tests], cwd=ROOT, env=known, check=False
    )
    return done.returncode


if __name__ == "__main__":
    raise SystemExit(main(*sys.argv[1:]))
