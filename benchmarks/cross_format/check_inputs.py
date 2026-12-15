"""Test canonical types, all extension aliases and mixed in-memory archive reads."""

import argparse
import csv
import re
import sys
import tarfile
import tempfile
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile

import doctwill

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "accuracy"))
from formats import supported_formats, verify_family


def run(root):
    folder = root / "matched"
    core = Path(__file__).resolve().parents[2] / "crates/core/src/lib.rs"
    matches = re.findall(r'((?:"[a-z]+"(?: \| )?)+) => Self::(\w+),', core.read_text())
    aliases = {name: kind.lower() for choices, kind in matches for name in re.findall(r'"([a-z]+)"', choices)}
    if set(aliases.values()) != supported_formats():
        raise ValueError("Uncovered extensions")
    files = sorted(folder.glob("Finance.*"))
    verify_family([f for f in files if f.suffix != ".dxfb"])
    loader = doctwill.Loader(ocr="tesseract")
    for alias, ext in sorted(aliases.items()):
        source = folder / ("Finance." + ("dxfb" if alias == "dxfb" else ext))
        doc = loader.load_bytes("sample." + alias, source.read_bytes())
        if doc.metadata["format"] != ext or "Invoice" not in doc.content:
            raise ValueError("Alias mismatch " + alias)
        yield ("extension", alias, 1)
    with tempfile.TemporaryDirectory() as tmp:
        for ext in ("zip", "tar", "tar.gz", "tgz"):
            path = Path(tmp) / ("mixed." + ext)
            if ext == "zip":
                with ZipFile(path, "w", ZIP_DEFLATED) as archive:
                    for f in files:
                        archive.write(f, "reports/" + f.name)
            else:
                with tarfile.open(path, "w" if ext == "tar" else "w:gz") as archive:
                    for f in files:
                        archive.add(f, "reports/" + f.name, recursive=False)
            seen = []
            for item in loader.batch(path, workers=3):
                if item.error or "Invoice" not in item.document.content:
                    raise ValueError(item.path)
                seen.append(Path(item.path).name)
            if seen != [f.name for f in files]:
                raise ValueError("Missing or reordered member")
            yield ("archive", ext, len(seen))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("dest", type=Path)
    a = p.parse_args()
    result = list(run(a.root))
    with a.dest.open("w") as f:
        writer = csv.writer(f, lineterminator="\n")
        writer.writerow(["route", "extension", "members"])
        writer.writerows(result)
    print(len(result) - 4, "extension routes plus four archives")
