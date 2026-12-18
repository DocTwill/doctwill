"""The maker of every file, from the source records only (coordinator, 17 December 2026): the floor of a claim counts
makers, not collections. A file's maker is its publisher, that is the host or department, project or author that its
source record names:

- a record that names its maker (the unseen set and dist/fresh): that maker;
- else the host of the file's address (`url`, then `final_url`, `download`, `page`), without `www.`. A catalogue that
  lists other people's files (a data portal, govdocs1, a crawl) is so split by the original host. On a code host
  (GitHub and the like) the maker is the project (owner/name of the address); on a storage host (S3, Google Cloud
  Storage) the bucket: a test suite or a bucket of other people's files whose record names no original host counts as
  one maker;
- a file with no record: its collection (the corpus group) counts as one maker; the files that this benchmark generated
  (GENERATED groups) count as one maker together.

No file is opened: only the corpus manifest, the unseen set's sources and the source lists (SOURCES) are read.

  python -I benchmarks/claims/makers.py OUT [--dist DIST]

OUT/makers.jsonl has one line per file (corpus and unseen): file, format, split (dev, held, unseen), maker, basis.
OUT/makers.json is its record: the SHA-256 of this makers.py and of makers.jsonl, and the number of files. The page
(build.py --makers OUT) reads them and refuses a makers.jsonl that another makers.py made or that changed since: the
source lists stay on this Mac, so the page, built where the texts are, takes the makers that were found here.
OUT/makers.md is the table: per format, the files and makers of the held-out and the unseen files, the share of the
largest maker, the makers of both together, and whether a claim can reach the floor (build.py's floor of makers).
"""

from __future__ import annotations

import argparse
import collections
import hashlib
import json
import re
from pathlib import Path
from urllib.parse import urlsplit

BASE = Path(__file__).resolve().parents[1]
DIST = Path.home() / "code/doctwill/dist"
CORPUS = "benchmark-0.2.0.dev7/corpus/manifest.jsonl"
UNSEEN = "unseen/sources.jsonl"
FRESH = "fresh/sources.jsonl"  # the files outside the corpus that the fresh lane asks about
SOURCES = (  # the records of where the corpus files come from; the first record of a file counts
    "dist:fresh/sources.jsonl",
    "dist:real-world-1000/manifest.jsonl",
    "dist:real-world-1000/dev8-vs-doc2mark/blind/manifest.jsonl",
    "dist:real-world-1000/dev8-vs-doc2mark/fresh/manifest.jsonl",
    "dist:real-world-1000/dev9-vs-doc2mark/validation/manifest.jsonl",
    "complete/manifests/government.jsonl",
    "complete/manifests/civil.jsonl",
    "complete/manifests/rich.jsonl",
    "complete/papers.jsonl",
    "accuracy/cad-inputs.jsonl",
    "accuracy/lookup-inputs.jsonl",
    "cross_format/sources.jsonl",
    "cross_format/markdown.jsonl",
    "domain/sources.jsonl",
    "outline/manifest.jsonl",
    "engines/public.jsonl",
    "engines/warmup.jsonl",
    "rules/public.jsonl",
)
GENERATED = frozenset(
    {"earlier-grids", "matched", "field-controls", "merged", "aligned", "assembly", "offline"}
)
OURS = "this benchmark (generated)"
CODE_HOSTS = frozenset(
    {
        "raw.githubusercontent.com",
        "github.com",
        "media.githubusercontent.com",
        "codeload.github.com",
        "gitlab.com",
    }
    | {"bitbucket.org", "sourceforge.net", "git.sr.ht"}
)
ADDRESS = ("url", "final_url", "download", "page")
# The second level under a country's two letters that a registry gives out (gov.au, co.uk, go.jp, ...): there the
# registered domain has three labels. A mechanical rule in place of the public suffix list, which is not on this Mac
# and would be a new dependency.
SECOND_LEVEL = frozenset(
    {
        "ac",
        "co",
        "com",
        "edu",
        "go",
        "gob",
        "gouv",
        "gov",
        "govt",
        "gv",
        "k12",
        "lg",
        "ltd",
        "mil",
        "ne",
        "net",
    }
    | {"nhs", "nic", "nom", "or", "org", "plc", "police", "sch"}
)
URL = re.compile(r"https?://", re.IGNORECASE)
DEV = frozenset("0123")


def maker(record, group):
    """(maker, basis) of a file from its source record (None: no record) and its corpus group."""
    if record is None:
        return (
            (OURS, "generated")
            if group in GENERATED
            else (f"collection {group}", "no record: its collection")
        )
    if str(record.get("maker") or "").strip():
        return str(record["maker"]).strip(), "the record's maker"
    address = next((str(record[k]) for k in ADDRESS if URL.match(str(record.get(k) or ""))), "")
    if not address:
        return (
            (OURS, "generated")
            if group in GENERATED
            else (f"collection {group}", "no address: its collection")
        )
    parts = urlsplit(address)
    host = parts.netloc.lower().split("@")[-1].split(":")[0].removeprefix("www.")
    path = [p for p in parts.path.split("/") if p]
    if host in CODE_HOSTS and len(path) >= 2:
        return f"{path[0]}/{path[1]}".lower(), "project"
    if host.endswith(".s3.amazonaws.com") or re.fullmatch(r"[^.]+\.s3[.-][a-z0-9-]+\.amazonaws\.com", host):
        return host.split(".s3")[0], "bucket"
    if (
        host == "s3.amazonaws.com"
        or re.fullmatch(r"s3[.-][a-z0-9-]+\.amazonaws\.com", host)
        or host == ("storage.googleapis.com")
    ) and path:
        return path[0], "bucket"
    return host, "host"


def key(record):
    """The sha256 that a record names, as its own field or as its file's name."""
    sha = str(record.get("sha256") or "")
    if re.fullmatch(r"[0-9a-f]{64}", sha):
        return sha
    stem = str(record.get("file") or "").rsplit("/", 1)[-1].split(".", 1)[0]
    return stem if re.fullmatch(r"[0-9a-f]{64}", stem) else ""


def jsonl(path):
    return [json.loads(line) for line in Path(path).read_text(encoding="utf-8").splitlines() if line.strip()]


def records(dist=DIST, sources=SOURCES):
    """sha256 -> the first source record that names it."""
    found = {}
    for name in sources:
        path = dist / name.removeprefix("dist:") if name.startswith("dist:") else BASE / name
        for r in jsonl(path):
            if isinstance(r, dict) and key(r) and key(r) not in found:
                found[key(r)] = r
    return found


def split_of(sha):
    return "dev" if sha[:1] in DEV else "held"


def registered(host):
    """The registered domain of a host: its last two labels, or three where the last is a country's two letters and
    the one before it a second level that a registry gives out (SECOND_LEVEL); www. set aside."""
    labels = [x for x in host.lower().strip(".").removeprefix("www.").split(".") if x]
    if len(labels) >= 3 and len(labels[-1]) == 2 and labels[-2] in SECOND_LEVEL:
        return ".".join(labels[-3:])
    return ".".join(labels[-2:])


def named(name):
    """A maker's name for the meeting: case, punctuation and a leading www. set aside."""
    return " ".join(re.sub(r"[\W_]+", " ", name.casefold().removeprefix("www.")).split())


def keys(record, group, who, basis):
    """What a file's maker is known by, for the meeting of makers: the name that its record gives, and its address:
    the registered domain of its host, or its project on a code host, or its bucket on a storage host."""
    if basis == "generated":
        return {("ours",)}
    if basis.endswith("its collection"):
        return {("collection", group)}
    found = set()
    if basis == "the record's maker":
        found.add(("name", named(who)))
        record = {k: v for k, v in record.items() if k != "maker"}
        who, basis = maker(record, group)
    if basis == "host":
        found.add(("domain", registered(who)))
    elif basis in ("project", "bucket"):
        found.add((basis, who))
    return found


def joined(rows):
    """Reading A, a hurdle only (coordinator, 17 December 2026): one group per name or registered domain, joined
    transitively over every file: two makers are one group when the name that a record gives or the registered domain
    of the address of one equals that of the other (keys()). Returns file -> the first, in sorted order, of its group's
    makers."""
    parent = {}

    def root(x):
        while parent.setdefault(x, x) != x:
            parent[x] = parent[parent[x]]
            x = parent[x]
        return x

    for r in rows:
        mine = root(("maker", r["maker"]))
        for k in r["keys"]:
            other = root(k)
            if other != mine:
                parent[other] = mine
    names = collections.defaultdict(set)
    for r in rows:
        names[root(("maker", r["maker"]))].add(r["maker"])
    first = {top: min(found) for top, found in names.items()}
    return {r["file"]: first[root(("maker", r["maker"]))] for r in rows}


def met(rows):
    """Reading B, the floor: each set keeps its makers as the fourth reading names them, and an unseen maker is one
    with a held-out maker when its name or the registered domain of its address equals a key of that maker (keys()).
    Returns {unseen maker: the held-out maker that it meets, the first in sorted order}."""
    held = collections.defaultdict(set)
    for r in rows:
        if r["split"] == "held":
            for k in r["keys"]:
                held[k].add(r["maker"])
    found = {}
    for r in rows:
        if r["split"] == "unseen":
            hits = set().union(*(held.get(k, set()) for k in r["keys"]))
            if hits:
                found[r["maker"]] = min(found.get(r["maker"], min(hits)), min(hits))
    return found


def makers_of(dist=DIST, sources=SOURCES):
    """One row per file of the corpus, of the unseen set and of the fresh lane: file, format, split, maker (reading B:
    the fourth reading's maker, an unseen one that meets a held-out maker under that one's name, met()), joined (the
    group of reading A, joined()), address (the keys of its address: registered domain, project or bucket) and
    basis."""
    found = records(dist, sources)
    rows = []

    def add(record, group, file, fmt, split):
        who, basis = maker(record, group)
        rows.append(
            {
                "file": file,
                "format": fmt,
                "split": split,
                "maker": who,
                "basis": basis,
                "keys": keys(record, group, who, basis),
            }
        )

    for r in jsonl(dist / CORPUS):
        add(found.get(r["sha256"]), r.get("group", ""), r["file"], r["format"], split_of(r["sha256"]))
    for r in jsonl(dist / UNSEEN):
        add(r, "unseen", r["file"], r["format"], "unseen")
    for r in jsonl(dist / FRESH):
        add(r, "fresh", r["file"], r.get("format") or r["file"].rsplit(".", 1)[-1], "fresh")
    meeting, groups = met(rows), joined(rows)
    for r in rows:
        r["maker"] = meeting.get(r["maker"], r["maker"]) if r["split"] == "unseen" else r["maker"]
        r["joined"] = groups[r["file"]]
        r["address"] = sorted(":".join(k) for k in r.pop("keys") if k[0] in ("domain", "project", "bucket"))
    return rows


def table(rows, floor=(30, 10, 10, 5)):
    """Per format, counts only, no maker named: the held-out files, their makers (B) and the largest maker's share;
    the unseen files, their makers (B), how many of those meet a held-out maker, and the registered domains (or
    projects, buckets) that they are fetched from; the makers of both together (B); the groups of reading A (held-out,
    unseen, together); and whether a row of the format can reach the floor at all, by B (`floor`: held-out files,
    makers together, unseen files, unseen makers)."""
    by = collections.defaultdict(lambda: collections.defaultdict(list))
    for r in rows:
        by[r["format"]][r["split"]].append(r)
    head = (
        "| Format | Held-out files | Held-out makers | Largest maker | Unseen files | Unseen makers | Met in held-out | "
        "Unseen fetched from | Makers together | Groups of A, held-out / unseen / together | Can reach the floor |\n"
        "|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|"
    )
    lines = [head]
    order = ["pdf", "docx", "pptx", "xlsx", "xlsm"]
    for fmt in order + sorted(set(by) - set(order) - {""}):
        held, unseen = by[fmt]["held"], by[fmt]["unseen"]
        makers = [len({r["maker"] for r in x}) for x in (held, unseen, held + unseen)]
        groups = [len({r["joined"] for r in x}) for x in (held, unseen, held + unseen)]
        named = {r["maker"] for r in held}
        meeting = len({r["maker"] for r in unseen if r["maker"] in named})
        fetched = len({a for r in unseen for a in r["address"]})
        top = max(collections.Counter(r["maker"] for r in held).values(), default=0)
        why = [
            "too few held-out files" if len(held) < floor[0] else "",
            "too few makers" if makers[2] < floor[1] else "",
            "no unseen files" if not unseen else "",
            "too few unseen files or makers"
            if unseen and (len(unseen) < floor[2] or makers[1] < floor[3])
            else "",
        ]
        reach = "; ".join(w for w in why if w) or "yes"
        share = f"{top / len(held):.0%}" if held else "-"
        lines.append(
            f"| {fmt.upper()} | {len(held):,} | {makers[0]:,} | {share} | {len(unseen):,} | {makers[1]:,} | {meeting:,} | "
            f"{fetched:,} | {makers[2]:,} | {groups[0]:,} / {groups[1]:,} / {groups[2]:,} | {reach} |"
        )
    return "\n".join(lines) + "\n"


def script():
    return hashlib.sha256(Path(__file__).read_bytes()).hexdigest()


def save(out, rows):
    """OUT/makers.jsonl and its record, OUT/makers.json."""
    body = "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows).encode()
    out.mkdir(parents=True, exist_ok=True)
    (out / "makers.jsonl").write_bytes(body)
    record = {"script": script(), "makers": hashlib.sha256(body).hexdigest(), "files": len(rows)}
    (out / "makers.json").write_text(json.dumps(record, indent=1) + "\n", encoding="utf-8")
    return record


def load(out):
    """(record, rows) of OUT/makers.jsonl; refused where another makers.py made it or it changed since."""
    try:
        made = json.loads((out / "makers.json").read_text(encoding="utf-8"))
        body = (out / "makers.jsonl").read_bytes()
    except OSError as e:
        raise SystemExit(f"{out} has no makers: run benchmarks/claims/makers.py {out} ({e})") from e
    if made.get("script") != script():
        raise SystemExit(f"{out} was made by another makers.py: run benchmarks/claims/makers.py {out} again")
    if made.get("makers") != hashlib.sha256(body).hexdigest():
        raise SystemExit(f"{out}/makers.jsonl is not the one that makers.py wrote")
    rows = [json.loads(line) for line in body.decode("utf-8").splitlines() if line.strip()]
    return {"script": made["script"], "makers": made["makers"], "files": len(rows)}, rows


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("out", type=Path)
    p.add_argument("--dist", type=Path, default=DIST)
    a = p.parse_args()
    rows = makers_of(a.dist)
    save(a.out, rows)
    (a.out / "makers.md").write_text(table(rows), encoding="utf-8")
    unseen = {r["maker"] for r in rows if r["split"] == "unseen"}
    held = {r["maker"] for r in rows if r["split"] == "held"}
    print(
        f"{len(unseen & held):,} of the {len(unseen):,} unseen makers meet a held-out maker (B); groups of A over every "
        f"file: {len({r['joined'] for r in rows}):,}, makers: {len({r['maker'] for r in rows}):,}"
    )
    bases = collections.Counter(r["basis"] for r in rows)
    print(f"{len(rows):,} files; " + ", ".join(f"{b} {n:,}" for b, n in bases.most_common()))


if __name__ == "__main__":
    main()
