"""How the blocks of the run on all public files were cut (rule 13 of ../claims/CONDITIONS-032.md). Prints totals only.

python cut.py plan    checks every file in ~/parts/*.tar by its SHA-256 (its name) and writes to ~/kit: blocks.json
                      (block -> format, files in the block's own order), queue.tsv (block, format, files, bytes, order
                      of the readers) and warm.json (format -> the warm-up list). It reads ~/kit/facts.jsonl.gz (for
                      each file its format, the readers that did not finish it before, and whether it may warm up a
                      reader) and ~/kit/sample.txt (the hashes of the 2,000 files timed before).
python cut.py tars    ~/blocks/BLOCK.tar: files/NAME, manifest.jsonl (file, format, bytes, sha256, skip) and block.json;
                      warm-FORMAT.tar the same way. run.py takes such a folder as its corpus.

It ran on 22 December 2026 as it stands here; new are only this text, the line breaks, one import on each line, two
notes for the linter and the condition before the last line. middling_first was a program of its own there: it ran once
after `plan`, before any public file was timed, and `tars` then packed the warm-up lists again."""

import collections
import concurrent.futures as cf
import gzip
import hashlib
import io
import json
import os
import sys
import tarfile
from pathlib import Path

H = Path.home()
READERS = ("doctwill", "doctwill-ingest", "tika", "xberg", "markitdown", "docling", "pymupdf4llm")
# a reader that takes no file of a format is not started for it (statuses of the reading of all files; pymupdf4llm reads PDF only)
NOT = {
    "docx": {"pymupdf4llm"},
    "pptx": {"pymupdf4llm"},
    "xlsx": {"pymupdf4llm"},
    "xlsm": {"pymupdf4llm"},
    "xls": {"pymupdf4llm"},
    "doc": {"pymupdf4llm", "markitdown"},
    "ppt": {"pymupdf4llm", "markitdown"},
    "dxf": {"pymupdf4llm", "docling"},
    "dwg": {"pymupdf4llm", "docling", "markitdown", "xberg"},
}
LONGEST = (
    "pdf",
    "xlsm",
    "doc",
    "ppt",
    "pptx",
    "xls",
    "docx",
    "xlsx",
    "dxf",
    "dwg",
)  # expected seconds a file, from the 2,000 files
SIZE, WARM = 250, 200
h = lambda s: hashlib.sha256(f"time-all:{s}".encode()).hexdigest()


def order(fmt, i):
    ways = [w for w in READERS if w not in NOT.get(fmt, ())]
    k = i % len(ways)
    turned = ways[k:] + ways[:k]
    return turned[::-1] if (i // len(ways)) % 2 else turned


def check(part):
    """name -> bytes; every member's SHA-256 must be its name"""
    found = {}
    with tarfile.open(part) as t:
        for m in t:
            if not m.isfile():
                continue
            d = hashlib.sha256()
            f = t.extractfile(m)
            while b := f.read(1 << 20):
                d.update(b)
            name = Path(m.name).name
            if d.hexdigest() != name.split(".")[0]:
                raise SystemExit(f"{part.name}: a file is not what its name says")
            found[name] = [part.name, m.offset_data, m.size]
    return found


def middling_first(names, size):
    """The list with its first file of middling size (from the 40th to the 60th percentile) at the head, so that the time
    to the first document is that of a typical file and not of whatever file the hash put first"""
    sizes = sorted(size[n] for n in names)
    least, most = sizes[int(0.4 * len(sizes))], sizes[int(0.6 * len(sizes))]
    first = next(n for n in names if least <= size[n] <= most)
    return [first, *(n for n in names if n != first)]


def plan():
    where = {}
    with cf.ProcessPoolExecutor(8) as pool:
        for found in pool.map(check, sorted((H / "parts").glob("*.tar"))):
            assert not where.keys() & found.keys()
            where.update(found)
    print(len(where), "files in the parts, each SHA-256 right,", sum(w[2] for w in where.values()), "bytes")
    facts = {}
    for line in gzip.open(H / "kit/facts.jsonl.gz", "rt"):  # noqa: SIM115
        r = json.loads(line)
        facts[r["sha256"]] = r
    name_of = {n.split(".")[0]: n for n in where}
    size = {n: w[2] for n, w in where.items()}
    assert name_of.keys() == facts.keys(), (len(name_of), len(facts))
    sample = set((H / "kit/sample.txt").read_text().split())
    assert len(sample) == 2000 and sample <= facts.keys()
    groups = collections.defaultdict(list)
    for s, r in facts.items():
        groups[r["format"], s in sample].append(s)
    blocks, queue, warm = {}, [], {}
    for fmt in LONGEST:
        # the last hex digit 0-7 is the development half (benchmarks/harvest/halves.py)
        pool = sorted(
            (
                s
                for s, r in facts.items()
                if r["format"] == fmt and r["warm"] and s not in sample and s[-1] in "01234567"
            ),
            key=lambda s: h("warm:" + s),
        )
        warm[fmt] = middling_first([name_of[s] for s in pool[:WARM]], size)
        number = 0
        for is_sample in (True, False):
            files = sorted(groups[fmt, is_sample], key=h)
            n = max(1, round(len(files) / SIZE))
            for i in range(n):
                part = files[i * len(files) // n : (i + 1) * len(files) // n]
                b = f"{'s' if is_sample else 'b'}-{fmt}-{number:03d}"
                blocks[b] = {
                    "format": fmt,
                    "sample": is_sample,
                    "order": order(fmt, number),
                    "files": [name_of[s] for s in part],
                }
                number += 1
    for b, v in blocks.items():
        queue.append((0 if v["sample"] else 1, LONGEST.index(v["format"]), h("queue:" + b), b, v))
    queue.sort(key=lambda q: q[:3])
    (H / "kit/blocks.json").write_text(json.dumps(blocks))
    (H / "kit/warm.json").write_text(json.dumps(warm))
    (H / "kit/where.json").write_text(json.dumps(where))
    with open(H / "kit/queue.tsv", "w") as f:
        for _, _, _, b, v in queue:
            f.write(
                f"{b}\t{v['format']}\t{len(v['files'])}\t{sum(where[n][2] for n in v['files'])}\t{','.join(v['order'])}\n"
            )
    n = collections.Counter(v["format"] for v in blocks.values())
    print(
        len(blocks),
        "blocks",
        dict(n),
        "files",
        sum(len(v["files"]) for v in blocks.values()),
        "warm-up",
        {k: len(v) for k, v in warm.items()},
    )


def one(job):
    out, fmt, names, extra = job
    where, facts = G["where"], G["facts"]
    rows = []
    with tarfile.open(str(out) + ".part", "w") as t:
        for n in names:
            part, offset, size = where[n]
            fd = os.open(H / "parts" / part, os.O_RDONLY)
            data = os.pread(fd, size, offset)
            os.close(fd)
            s = n.split(".")[0]
            assert len(data) == size and hashlib.sha256(data).hexdigest() == s
            m = tarfile.TarInfo("files/" + n)
            m.size, m.mode = size, 0o644
            t.addfile(m, io.BytesIO(data))
            rows.append({"file": n, "format": fmt, "bytes": size, "sha256": s, "skip": facts[s]})
        for name, text in (
            ("manifest.jsonl", "".join(json.dumps(r) + "\n" for r in rows)),
            ("block.json", json.dumps(extra)),
        ):
            m = tarfile.TarInfo(name)
            m.size, m.mode = len(text.encode()), 0o644
            t.addfile(m, io.BytesIO(text.encode()))
    os.rename(str(out) + ".part", out)
    return sum(where[n][2] for n in names)


G = {}


def tars():
    G["where"] = json.loads((H / "kit/where.json").read_text())
    G["facts"] = {r["sha256"]: r["skip"] for r in map(json.loads, gzip.open(H / "kit/facts.jsonl.gz", "rt"))}  # noqa: SIM115
    blocks, warm = (
        json.loads((H / "kit/blocks.json").read_text()),
        json.loads((H / "kit/warm.json").read_text()),
    )
    (H / "blocks").mkdir(exist_ok=True)
    jobs = [(H / "blocks" / f"warm-{f}.tar", f, names, {"warm": f}) for f, names in warm.items()]
    jobs += [
        (
            H / "blocks" / f"{b}.tar",
            v["format"],
            v["files"],
            {"block": b, "format": v["format"], "sample": v["sample"], "order": v["order"]},
        )
        for b, v in blocks.items()
    ]
    jobs = [j for j in jobs if not j[0].exists()]
    with cf.ProcessPoolExecutor(8) as pool:  # G is inherited by the forked workers
        total = sum(pool.map(one, jobs))
    print(len(jobs), "tars written,", total, "bytes of files")


if __name__ == "__main__":
    {"plan": plan, "tars": tars}[sys.argv[1]]()
