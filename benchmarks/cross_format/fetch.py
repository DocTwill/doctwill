"""Fetch the pinned additional public fixtures and create independent text references."""

import argparse
import hashlib
import subprocess
from pathlib import Path
from urllib.request import urlopen

from loader import records


def fetch(root):
    for name in ("sources.jsonl", "markdown.jsonl"):
        for row in records(Path(__file__).with_name(name)):
            if any(Path(row[k]).name != row[k] or row[k] in (".", "..") for k in ("set", "file")):
                raise ValueError("Bad path")
            path = root / "public" / row["set"] / row["file"]
            path.parent.mkdir(exist_ok=True, parents=True)
            if path.exists():
                data = path.read_bytes()
            else:
                if not row["url"].startswith("https://"):
                    raise ValueError("Expected HTTPS")
                with urlopen(row["url"], timeout=45) as response:
                    data = response.read(16 << 20)
            if hashlib.sha256(data).hexdigest() != row["sha256"]:
                raise ValueError("Changed input " + path.name)
            if not path.exists():
                path.write_bytes(data)


def render(root, soffice):
    # Render only the pinned non-macro presentation and RTF fixtures.
    inputs = records(Path(__file__).with_name("sources.jsonl"))
    for kind in ("ppt", "rtf"):
        output = root / "ref" / kind
        output.mkdir(parents=True, exist_ok=True)
        files = [
            root / "public/tika" / row["file"]
            for row in inputs
            if row["set"] == "tika" and row["file"].endswith("." + kind)
        ]
        subprocess.run(
            [
                soffice,
                "-env:UserInstallation=" + (root / "ref-profile").resolve().as_uri(),
                "--headless",
                "--convert-to",
                "pdf",
                "--outdir",
                str(output),
                *map(str, files),
            ],
            check=True,
            timeout=120,
        )
        for f in files:
            subprocess.run(
                ["pdftotext", "-layout", str(output / (f.stem + ".pdf")), str(output / (f.stem + ".txt"))],
                check=True,
                timeout=40,
            )


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    p.add_argument("--soffice", default="soffice")
    p.add_argument("--render", action="store_true")
    a = p.parse_args()
    fetch(a.root)
    if a.render:
        render(a.root, a.soffice)
