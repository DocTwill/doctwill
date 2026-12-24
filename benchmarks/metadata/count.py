"""How much of what items.py found stands in the text of a reader, and how much of that text is form.

  python -I benchmarks/metadata/count.py items FILES.jsonl.gz CONFIG.json OUT.json --refs REFS [--files 2500] [--jobs 12]
  python -I benchmarks/metadata/count.py form FILES.jsonl.gz CONFIG.json OUT.json [--files 2500] [--jobs 12]

FILES for `items` is what items.py wrote: the files that have an item. For `form` it is a list of all files that are
compared, one line {"sha256", "format"} each. REFS is the folder with what the pages of each file show, by claims/seen.py:
SHA-256.json.z, {"kinds": {name: text}} packed by zlib. CONFIG names the readers and the files that are left out:
{"readers": {NAME: [LEDGER.jsonl, TEXTS, ENGINE]}, "leave out": [SHA-256, ...]}. A text of a reader lies in
TEXTS/ENGINE/ab/abcd....gz, by the SHA-256 that its line in the ledger names as "text_sha".

ITEMS. An item counts whole. One that the pages show themselves is text and is not counted here: its words stand in a
row in what the pages show, an address also without mailto:, http:// or www. An item of fewer than four letters or digits
is left out, because it would be found anywhere, and so is what comes after the first 200 of a kind in one file. An item
is given when its words stand in a row in the reader's text as the reader returned it, marks and addresses included. %20,
&amp; and the like are read as the letters that they stand for, in the item and in every text.

FORM. What falls away from a text when tags, the marks and addresses of pictures and links, the bars and dashes of tables,
the marks of headings, lists and emphasis, escapes, the labels above notes and charts, runs of blanks and empty lines are
taken off: in characters, and on 1,000 files of a format in tokens of o200k_base (texts of at most 300,000 characters).

The files are drawn by lot, the same for every reader. A file for which one reader's text is over 1.5 MB packed is left
out for all: a few giant workbooks would take longer than all others together.
"""

from __future__ import annotations

import argparse
import collections
import gzip
import html
import importlib.util
import json
import multiprocessing
import random
import re
import sys
import urllib.parse
import zlib
from pathlib import Path

CODE = Path(__file__).resolve().parents[1]
FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")
LOT, WITH_TOKENS, MOST, LONGEST, LONGEST_TOKENS, PACKED = 27, 1000, 200, 3_000_000, 300_000, 1_500_000
SCHEME = re.compile(r"^(?:mailto:|https?://|ftp://|file:/*|tel:)(?:www\.)?", re.IGNORECASE)
LINK = re.compile(
    r"(?<=\])\((?:[a-z][a-z0-9+.\-]{0,30}:|#|/|\.{1,2}/)[^()\n]{0,4096}(?:\([^()\n]{0,1024}\)[^()\n]{0,1024}){0,4}\)",
    re.IGNORECASE,
)
START = re.compile(r"^[ \t]{0,8}(?:#{1,6}[ \t]+|>[ \t]?|[-*+][ \t]+)+", re.MULTILINE)
LABEL = re.compile(
    r"^[ \t]*(?:notes:?|(?:\[unsupported )?(?:[a-z]+ ){0,3}chart\]?:?)[ \t]*$", re.MULTILINE | re.IGNORECASE
)
STATE = {}


def seen():
    """claims/seen.py: which parts of a file its pages show, and what a word is."""
    if "seen" not in STATE:
        spec = importlib.util.spec_from_file_location("metadata_seen", CODE / "claims/seen.py")
        STATE["seen"] = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(STATE["seen"])
        STATE["seen"].words("")  # loads engines/evaluate.py with the tokenizer of the benchmark
        STATE["evaluate"] = sys.modules["claims_evaluate"]
    return STATE["seen"]


def evaluate():
    """engines/evaluate.py: the words, tags and picture marks as every text of the benchmark is counted."""
    seen()
    return STATE["evaluate"]


def row(text):
    """The words of a text in a row."""
    return " " + " ".join(evaluate().tokens(urllib.parse.unquote(html.unescape(text)), False)) + " "


def wanted(kind, items, page):
    """The items of a kind that the pages do not show, each as its words in a row."""
    out = []
    for item in items[:MOST]:
        words = row(item)
        bare = row(SCHEME.sub("", item).rstrip("/")) if kind == "addresses" else words
        shown = words in page or len(bare.replace(" ", "")) >= 4 and bare in page
        if len(words.replace(" ", "")) >= 4 and not shown:
            out.append(words)
    return out


def bare(text):
    """The text without its form."""
    t = LINK.sub("", evaluate().PICTURE.sub(" ", text))
    t = re.sub(r"[^\S\n]+", " ", html.unescape(evaluate().TAGS.sub(" ", t)))
    t = "\n".join(
        line for line in t.split("\n") if line.strip(" :|-=+")
    )  # lines of bars and dashes alone, empty lines
    t = LABEL.sub("", START.sub("", t)).replace("|", " ")
    t = re.sub(r"\*\*|__|~~|==|`+", "", t)
    t = re.sub(r"(?<![\w*_\\])[*_](?=\S)|(?<=[^\s\\])[*_](?![\w*_])", "", t)
    t = re.sub(r"\\([!-/:-@\[-`{-~])", r"\1", t)
    return re.sub(r"\s*\n\s*", "\n", re.sub(r"[^\S\n]+", " ", t)).strip()


def tokens(text):
    """Tokens of o200k_base, counted in pieces of 1,000 characters: a run of thousands of blanks takes minutes else."""
    if "tokens" not in STATE:
        import tiktoken

        STATE["tokens"] = tiktoken.get_encoding("o200k_base")
    lines = (line[i : i + 1000] for line in text.splitlines(keepends=True) for i in range(0, len(line), 1000))
    return sum(len(STATE["tokens"].encode(piece, disallowed_special=())) for piece in lines)


def read(texts, engine, line):
    """What a reader returned for a file; nothing where it failed or refused."""
    if line["status"] not in ("ok", "partial"):
        return ""
    at = Path(texts) / engine / line["text_sha"][:2] / f"{line['text_sha']}.gz"
    return gzip.decompress(at.read_bytes()).decode("utf-8")


def items_of(job):
    """(SHA-256, format, {reader: {kind: (given, all)}})."""
    sha, fmt, kinds, outputs, where = job
    page = ""
    if (ref := Path(where) / f"{sha}.json.z").exists():
        parts = json.loads(zlib.decompress(ref.read_bytes()))["kinds"]
        page = row(
            "\n".join(t for k, t in parts.items() if seen().KINDS[fmt].get(k) in (seen().MAIN, seen().OWN))
        )
    items = {kind: some for kind, found in kinds.items() if (some := wanted(kind, found, page))}
    out = {}
    for name, output in outputs.items():
        words = row(read(*output)) if items else ""
        out[name] = {kind: (sum(x in words for x in some), len(some)) for kind, some in items.items()}
    return sha, fmt, out


def form_of(job):
    """(SHA-256, format, {reader: [length, length without form, tokens, tokens without form]})."""
    sha, fmt, with_tokens, outputs, _ = job
    out = {}
    for name, output in outputs.items():
        text = read(*output)
        out[name] = []
        if text.strip() and len(text) <= LONGEST:
            rest = bare(text)
            out[name] = [len(text), len(rest)]
            if with_tokens and len(text) <= LONGEST_TOKENS:
                out[name] += [tokens(text), tokens(rest)]
    return sha, fmt, out


def main(argv=None):
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("what", choices=("items", "form"))
    for name in ("list", "config", "out"):
        p.add_argument(name, type=Path)
    p.add_argument("--refs", type=Path, help="what the pages show; needed for items")
    p.add_argument("--files", type=int, default=2500, help="files of each format")
    p.add_argument("--jobs", type=int, default=12)
    a = p.parse_args(argv)
    if a.what == "items" and not a.refs:
        p.error("items needs --refs")
    config, have = json.loads(a.config.read_text(encoding="utf-8")), {}
    with gzip.open(a.list, "rt", encoding="utf-8") as f:
        for r in map(json.loads, f):
            have[r["sha256"]] = r["format"], r.get("kinds")
    chosen, first, left = set(), set(), set(config["leave out"])
    for fmt in FORMATS:
        there = sorted(s for s, (f, _) in have.items() if f == fmt and s not in left)
        random.Random(LOT).shuffle(there)
        chosen |= set(there[: a.files])
        first |= set(there[:WITH_TOKENS])
    outputs, giant = collections.defaultdict(dict), set()
    for name, (ledger, texts, engine) in config["readers"].items():
        with open(ledger, encoding="utf-8") as f:
            for r in map(json.loads, f):
                if r["sha256"] not in chosen:
                    continue
                outputs[r["sha256"]][name] = texts, engine, {k: r.get(k) for k in ("status", "text_sha")}
                if r.get("text_sha"):
                    at = Path(texts) / engine / r["text_sha"][:2] / f"{r['text_sha']}.gz"
                    giant |= {r["sha256"]} if at.stat().st_size >= PACKED else set()
    work = []
    for s in sorted(chosen - giant):
        work.append((s, have[s][0], have[s][1] if a.what == "items" else s in first, outputs[s], str(a.refs)))
    with multiprocessing.get_context("spawn").Pool(a.jobs) as pool:
        found = list(pool.imap_unordered(items_of if a.what == "items" else form_of, work, chunksize=2))
    a.out.write_text(json.dumps(found), encoding="utf-8")
    print(len(found), "files,", len(giant), "left out because a text is a giant")


if __name__ == "__main__":
    main()
