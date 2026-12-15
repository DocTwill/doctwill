"""Explicit second pass through the native OCR callback on empty receipt reads only."""

import argparse
import json
import subprocess
import zlib
from pathlib import Path

from capture import export


class Vision:
    def __init__(self, binary):
        self.binary = str(binary.resolve())

    def recognize(self, png, neighbors):
        if neighbors:
            raise ValueError("Expected only the current receipt")
        proc = subprocess.run([self.binary], input=png, capture_output=True, timeout=45, check=True)
        return json.loads(proc.stdout)


def run(root, tool):
    keys = []
    for key in json.loads((root / "controlled.json").read_text()):
        source = root / "captured" / (key + ".z")
        data = json.loads(zlib.decompress(source.read_bytes()))
        if data["group"] != "receipts":
            continue
        if not any(data["chunks"].values()):
            if data["errors"].get("load"):
                raise ValueError("Loader failed")
            item = {k: data[k] for k in ["queries", "file", "format", "sha", "sizes"]}
            item.update(path=str(root / "scans" / data["file"]), group="retry")
            new, name, errors = export((root, item), ocr=Vision(tool))
            print(name, errors)
        else:
            data["group"] = "retry"
            new = "retry-" + key
            (root / "captured" / (new + ".z")).write_bytes(zlib.compress(json.dumps(data).encode()))
        keys.append(new)
    if len(keys) != 192:
        raise ValueError("Expected 24 receipts in 8 formats")
    (root / "retry.json").write_text(json.dumps(keys))


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("binary", type=Path)
    args = p.parse_args()
    run(args.root, args.binary)
