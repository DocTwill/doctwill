"""Re-encode exactly ten public slide decks from the historical 1,000-file set."""

import argparse
import hashlib
import subprocess
from pathlib import Path


def convert(source, extra, soffice):
    names = Path(__file__).with_name("decks.txt").read_text().splitlines()
    if len(names) != 10 or len(set(names)) != 10:
        raise ValueError("Expected ten distinct public decks")
    decks = []
    for sha in names:
        deck = source / "files" / (sha + ".pptx")
        if hashlib.sha256(deck.read_bytes()).hexdigest() != sha:
            raise ValueError("Changed deck " + deck.name)
        decks.append(deck)
    dest = extra / "slides"
    dest.mkdir(exist_ok=True, parents=True)
    subprocess.run(
        [
            soffice,
            "-env:UserInstallation=" + (extra / "slide-profile").resolve().as_uri(),
            "--headless",
            "--convert-to",
            "pps:MS PowerPoint 97 AutoPlay",
            "--outdir",
            str(dest),
            *map(str, decks),
        ],
        timeout=180,
        check=True,
    )
    for name in names:
        if not (dest / (name + ".pps")).is_file():
            raise ValueError("Missing conversion " + name)


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("source", type=Path)
    cli.add_argument("extra", type=Path)
    cli.add_argument("--soffice", default="soffice")
    a = cli.parse_args()
    convert(a.source, a.extra, a.soffice)
