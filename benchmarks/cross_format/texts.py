"""Read captured, source-bound evidence for offline ranking."""

import json
import zlib


def dataset(root):
    for label in ["controlled", "real", "retry", "converted"]:
        if label == "retry" and not (root / "retry.json").is_file():
            continue
        for key in json.loads((root / (label + ".json")).read_text()):
            yield json.loads(zlib.decompress((root / "captured" / (key + ".z")).read_bytes()))
