"""Apply the changes of benchmarks/damage once, before any engine runs: every engine gets the same bytes.

damage_cases.py ROOT --corpus FOLDER    originals from the development files of a local corpus
damage_cases.py ROOT --suite SUITE      originals from test files that other projects published (outside.py, agree.py)
"""

from __future__ import annotations

import argparse
import io
import json
import re
import sys
import zipfile
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from damage import mutate

from robust import cases

NAME = re.compile(r"([0-3][0-9a-f]{63})\.([a-z0-9]+)")
# For these formats, a complete, unchanged line can witness surviving text. Whole binary
# files are witnesses only when every original byte is present or just the ZIP directory changed.
LINES = {"txt", "md", "csv", "tsv", "json", "jsonl", "html", "xml", "xhtml", "dxf"}
FORMATS = set(mutate.TEXT + mutate.PACKAGES + ["pdf", "doc", "xls", "ppt", "pps", "dwg", "dxfb"])


def from_corpus(folder, count):
    """Half of the files of a format are its smallest, as in benchmarks/damage, half are taken by digest up to 1 MB."""
    projects = {}
    manifest = folder.parent / "manifest.jsonl"
    if manifest.exists():
        for row in cases.load(manifest):
            projects[row.get("sha256")] = row.get("group", "development")
    groups = defaultdict(list)
    for p in folder.iterdir():
        m = NAME.fullmatch(p.name)
        if (
            m
            and m[2] in FORMATS
            and not p.is_symlink()
            and p.is_file()
            and 0 < p.stat().st_size < cases.MAX_INPUT // 2
        ):
            groups[m[2]].append(p)
    for ext, paths in sorted(groups.items()):
        # Size and digest are known before any reading.
        small = sorted(paths, key=lambda p: (p.stat().st_size, p.name))[: count // 2]
        others = sorted(p for p in paths if p not in small and p.stat().st_size < 1_000_000)
        yield (
            ext,
            [(projects.get(p.stem, "development"), read(p)) for p in small + others[: count - len(small)]],
        )


def from_suite(suite, count, formats=FORMATS):
    """Files in which two other readers agree on at least 30 words, by digest, one from each project in turn."""
    agreed = {r["sha"] for r in cases.load(suite / "agree-f1.jsonl") if r["agreed"] >= 30}
    groups = defaultdict(lambda: defaultdict(list))
    for row in cases.load(suite / "cases.jsonl"):
        if row["sha"] in agreed and row["format"] in formats and row["size"] < 1_000_000:
            groups[row["format"]][row["project"]].append(row["sha"])
    for fmt, projects in sorted(groups.items()):
        turns = [(p, keys[i]) for i in range(count) for p, keys in sorted(projects.items()) if i < len(keys)]
        wanted = count * 3 if fmt == "pdf" else count
        yield fmt, [(project, cases.fetch(suite, key)) for project, key in turns[:wanted]]


def read(path):
    if not NAME.fullmatch(path.name) or path.is_symlink():
        raise ValueError("requires development hash name")
    raw = path.read_bytes()
    if cases.sha(raw) != path.stem:
        raise ValueError("original digest mismatch")
    return raw


def damage(raw, fmt, other):
    yield from mutate.copies(raw, fmt)
    if fmt in mutate.PACKAGES:
        with zipfile.ZipFile(io.BytesIO(raw)) as z:
            yield "lost-directory", fmt, raw[: z.start_dir]
    # Append the next selected file in the same format, cycling back to the first.
    # A format with a single document uses a second intact copy of the same file.
    yield "concatenated", fmt, raw + other


def surviving_lines(original, damaged):
    """Witness only complete, byte-identical UTF-8 records at their original offsets."""
    if b"\x00" in original:
        return None
    try:
        original.decode()
    except UnicodeDecodeError:
        return None
    at = 0
    lines = []
    for line in original.splitlines(keepends=True):
        end = at + len(line)
        if original[max(0, at - 1) : end] == damaged[max(0, at - 1) : end]:
            lines.append(line)
        at = end
    return b"\n".join(lines)


def generate(root, originals):
    for fmt, files in originals:
        for i, (project, raw) in enumerate(files):
            other = files[(i + 1) % len(files)][1]
            copies = damage(raw, fmt, other)
            while True:
                try:
                    kind, ext, data = next(copies)
                except StopIteration:
                    break
                except (ValueError, KeyError, zipfile.BadZipFile, NotImplementedError) as exc:
                    # A test file can be broken from the start. The changes inside of its package are left out then.
                    print(fmt, cases.sha(raw)[:12], "only the changes of bytes:", exc)
                    break
                if len(data) >= cases.MAX_INPUT:
                    continue
                fields = {}
                if kind in ("renamed", "concatenated", "bad-sizes", "lost-directory") or data == raw:
                    fields["all_intact"] = True
                elif fmt in LINES:
                    witness = surviving_lines(raw, data)
                    if witness and len(witness) < cases.MAX_INPUT:
                        fields["witness"] = cases.store(root, witness)
                if kind == "concatenated":
                    fields["second_doc"] = cases.sha(other)
                yield cases.case(root, "damage", project, fmt, raw, kind, data, ext=ext, **fields)


if __name__ == "__main__":
    cases.require_isolated()
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    source = p.add_mutually_exclusive_group(required=True)
    source.add_argument("--corpus", type=Path)
    source.add_argument("--suite", type=Path)
    p.add_argument(
        "--per-format", type=int, default=12, help="originals for each format, three times as many PDF files"
    )
    args = p.parse_args()
    files = (
        from_corpus(args.corpus, args.per_format) if args.corpus else from_suite(args.suite, args.per_format)
    )
    cases.write(args.root, generate(args.root, files))
    limits = {
        "per_format": args.per_format,
        "largest_original": 999_999,
        "seed": mutate.SEED,
        "mutator_sha256": cases.sha(Path(mutate.__file__).read_bytes()),
    }
    (args.root / "limits.json").write_text(json.dumps(limits, indent=1) + "\n")
    print(json.dumps(limits))
