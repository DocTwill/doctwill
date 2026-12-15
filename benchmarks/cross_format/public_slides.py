"""Use the same public slide content and reference anchors in a second file encoding."""

import argparse
import json
import subprocess
from pathlib import Path

from capture import capture, record

if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--soffice", default="soffice")
    args = p.parse_args()
    root = args.root
    docs = [
        d
        for d in json.loads((root / "real-inputs.json").read_text())
        if d["format"] == "pptx" and d["group"] == "public"
    ]
    if len(docs) != 10:
        raise ValueError("Expected ten public decks")
    dest = root / "slides"
    dest.mkdir(exist_ok=True)
    subprocess.run(
        [
            args.soffice,
            "-env:UserInstallation=" + (root / "slide-profile").resolve().as_uri(),
            "--headless",
            "--convert-to",
            "pps:MS PowerPoint 97 AutoPlay",
            "--outdir",
            str(dest),
            *[d["path"] for d in docs],
        ],
        check=True,
        timeout=180,
    )
    tasks = [record("converted", dest / (d["sha"] + ".pps"), d["queries"]) for d in docs]
    capture(root, tasks, "converted", 3)
