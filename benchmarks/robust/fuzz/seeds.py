"""Choose the first documents for the fuzz target from the open test files of other projects, and bring them into a
form in which a change of bytes reaches the parser: parts of packages stored, streams of PDF files not compressed.

seeds.py SUITE RUN : SUITE is the folder foreign/open, RUN the folder of fuzz.sh.
"""

from __future__ import annotations

import io
import re
import subprocess
import sys
import tempfile
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from robust import cases, isolate

EACH, LARGEST = 400, 60_000
DEEP = 3000
WORDS = re.compile(rb"[A-Za-z][A-Za-z0-9:*_.-]{1,30}|/[A-Za-z0-9]{1,30}|\\[a-z]{1,20}")


def package(raw):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(raw)) as source, zipfile.ZipFile(out, "w") as target:
        for info in source.infolist():
            if info.file_size > 1 << 20:
                raise ValueError("large part")
            # Pictures, fonts and previews only make a seed long.
            if not re.search(
                r"\.(png|jpe?g|gif|emf|wmf|tiff?|bmp|ttf|odttf|bin|wdp|svm)$|Thumbnails/",
                info.filename,
                re.IGNORECASE,
            ):
                target.writestr(zipfile.ZipInfo(info.filename), source.read(info))
    return out.getvalue()


def pdf(raw):
    with tempfile.TemporaryDirectory() as name:
        folder = Path(name)
        (folder / "in.pdf").write_bytes(raw)
        isolate.transform(
            folder,
            "qpdf",
            "--warning-exit-0",
            "--qdf",
            "--object-streams=disable",
            "--decode-level=generalized",
            "in.pdf",
            "out.pdf",
        )
        return (folder / "out.pdf").read_bytes()


def deep():
    """Elements, groups and lists inside each other, as no writer makes them but a broken file may."""
    n = DEEP
    yield "json", b"[" * n + b"]" * n
    yield "json", b'{"a":' * n + b"1" + b"}" * n
    yield "rtf", rb"{\rtf1 " + b"{" * n + b"text" + b"}" * n + b"}"
    yield "rtf", rb"{\rtf1 " + rb"{\*\shptxt " * n + b"text" + b"}" * n + b"}"
    for tag in ("div", "table><tr><td", "ul><li", "blockquote", "b", "span"):
        names = [t.strip("<>") for t in tag.split(">")]
        yield "html", (("".join(f"<{t}>" for t in (x.lstrip("<") for x in names))) * n + "text").encode()
    yield "xml", b"<a>" * n + b"text" + b"</a>" * n
    yield "md", b"> " * n + b"text\n"
    yield "md", b"[" * n + b"text" + b"](a)" * n
    yield "md", "".join("  " * i + "- text\n" for i in range(400)).encode()
    edge = "".join(f"Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n" for i in range(400))
    yield "eml", (edge + "Content-Type: text/plain\n\ntext\n").encode()


def words(seeds):
    """The words that most seeds of a format have, for the dictionary of libFuzzer."""
    count = Counter()
    for raw in seeds:
        count.update(set(WORDS.findall(raw)))
    for word, n in count.most_common(800):
        if n > 2:
            yield (
                '"'
                + "".join(f"\\x{b:02x}" if b in b'"\\' or not 32 <= b < 127 else chr(b) for b in word)
                + '"'
            )


def main(suite, run):
    groups, left = defaultdict(list), Counter()
    for row in cases.load(suite / "cases.jsonl"):
        groups[row["format"]].append((row["size"] > LARGEST, row["sha"], row["project"]))
    deeper = defaultdict(list)
    for ext, raw in deep():
        deeper[ext].append(raw)
    for ext in sorted({*groups, *deeper}):
        folder = run / "seeds" / ext
        folder.mkdir(parents=True, exist_ok=True)
        seeds = []
        # One after the other from each project, so that none of them fills the list.
        by_project = defaultdict(list)
        for large, key, project in sorted(groups[ext]):
            if not large:
                by_project[project].append(key)
        turns = [k for turn in range(EACH) for keys in by_project.values() for k in keys[turn : turn + 1]]
        for key in turns[:EACH]:
            raw = cases.fetch(suite, key)
            try:
                raw = package(raw) if raw.startswith(b"PK") else pdf(raw) if raw.startswith(b"%PDF") else raw
            except (
                ValueError,
                RuntimeError,
                OSError,
                zipfile.BadZipFile,
                NotImplementedError,
                subprocess.SubprocessError,
            ):
                # Broken ones are good seeds as they are.
                left["as they are"] += 1
            if len(raw) < 400_000:
                seeds.append(raw)
        seeds += deeper[ext]
        for raw in seeds:
            (folder / cases.sha(raw)[:20]).write_bytes(raw)
        (run / "seeds" / f"{ext}.dict").write_text("\n".join(words(seeds)) + "\n")
        print(
            ext,
            len(seeds),
            "seeds",
            sum(map(len, seeds)) // max(1, len(seeds)),
            "bytes on average",
            flush=True,
        )
    print(dict(left))


if __name__ == "__main__":
    cases.require_isolated()
    main(Path(sys.argv[1]), Path(sys.argv[2]))
