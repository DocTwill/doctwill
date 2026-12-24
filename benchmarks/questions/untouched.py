"""Does the answering model get the readers' own text? Every passage of every request, letter for letter.

  python benchmarks/questions/untouched.py REQUESTS --texts NAME=TEXTS [...] [--packets NAME=PACKETS ...]

REQUESTS  a folder with tasks.jsonl (what is sent) and control.jsonl (which reader and which files), as ask.py writes it;
          several folders with commas between them
TEXTS     what a reader gave: a folder with FILE.txt for every file, or a JSON file {file: path of its text}. A path that
          ends in .z is packed with zlib
PACKETS   what DocTwill's ingest() gave: a folder with FILE.z for every file, or a JSON file {file: path}. Each holds a line
          for a packet: its text, and its units with their excerpts

For every request the message itself is read, not a copy of it. Then:

  a reader's text    each passage is one window of the text of its file: 256 words from where the cutter begins one, sign for
                     sign, with nothing taken out, added, rewritten or joined
  ingest()           each passage is one excerpt as ingest() gives it: its heading and one stretch of its packet
  the room           a request holds at most 8,000 characters. Only its last passage may be cut, and only when it is full
  the message        it holds the question and the numbered passages and nothing else; no key names the reader

The first exception ends the program with its place. At the end it prints for every reader how many requests and passages
it read. Rule 26 of claims/CONDITIONS-040.md is what it proves. Needs Python 3.10 and nothing else.
"""

import argparse
import bisect
import collections
import concurrent.futures
import functools
import json
import re
import zlib
from pathlib import Path

ROOM = 8000
TERM = re.compile(  # what the cutter counts, chunking/rag/prepare.py
    r"\d+(?:,\d{3}(?!\d))*|[\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]|[^\W\d_\u3400-\u9fff\uf900-\ufaff\u3040-\u30ff]+"
)
SIZE, STEP = 256, 224


def lines(path):
    with Path(path).open(encoding="utf-8", newline="\n") as f:
        return [json.loads(line) for line in f if line.strip()]


def held(folder, file, ending):
    """The bytes of a reader's text or packets, as they lie there."""
    path = Path(folder[file]) if isinstance(folder, dict) else Path(folder) / f"{file}{ending}"
    data = path.read_bytes()
    return zlib.decompress(data) if path.suffix == ".z" else data


def plain(text):
    """A lone half of a sign of two halves, which no request can hold, as the search writes it."""
    return text.encode("utf-8", "surrogatepass").decode("utf-8", "replace")


@functools.lru_cache(4)
def windows(name, file):
    """The windows of the reader's text of a file, cut here anew."""
    text = held(SOURCES[name], file, ".txt").decode("utf-8", "surrogatepass")
    at = [m.start() for m in TERM.finditer(text)]
    cuts = [(at[i], at[i + SIZE]) for i in range(0, len(at) - SIZE, STEP)]
    if at:
        cuts.append((at[len(cuts) * STEP], len(text)))
    return chunks(text[a:b].rstrip() for a, b in cuts)


@functools.lru_cache(4)
def excerpts(name, file):
    """The excerpts that ingest() gives for the units of a file: a heading and a stretch of the packet's text."""
    found = []
    for line in held(SOURCES[name], file, ".z").decode("utf-8").split("\n"):
        if line:
            item = json.loads(line)
            units = item.get("units") or [[item["index"], 0, len(item["text"]), item.get("lead", "")]]
            for u in units:
                begin, end = u[4:6] if len(u) > 5 else u[1:3]
                found.append((u[3] if len(u) > 3 else "") + item["text"][begin:end])
    return chunks(found)


def chunks(found):
    """All of them, and all in order, so that the beginning of one is found quickly."""
    found = {plain(x) for x in found}
    return found, sorted(found)


def is_one(passage, cut, found):
    every, ordered = found
    if passage in every:
        return True
    i = bisect.bisect_left(ordered, passage)
    return cut and i < len(ordered) and ordered[i].startswith(passage)


SOURCES = {}


def check(job):
    """All passages that one reader's requests hold from one file. Raises at the first that is not a chunk of it."""
    sources, name, kind, items = job
    SOURCES.update(sources)
    cuts = excerpts if kind == "packets" else windows
    for request, number, file, passage, cut in items:
        if not is_one(passage, cut, cuts(name, file)):
            raise SystemExit(
                f"request {request}: passage {number} is no chunk of {name}'s own text of {file}"
            )
    return len(items)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("requests", metavar="REQUESTS")
    p.add_argument("--texts", nargs="*", default=[], metavar="NAME=TEXTS")
    p.add_argument("--packets", nargs="*", default=[], metavar="NAME=PACKETS")
    p.add_argument("--jobs", type=int, default=8)
    a = p.parse_args()
    kinds, sources = {}, {}
    for kind in ("texts", "packets"):
        for pair in getattr(a, kind):
            name, _, where = pair.partition("=")
            kinds[name] = kind
            sources[name] = (
                json.loads(Path(where).read_text(encoding="utf-8")) if Path(where).is_file() else where
            )
    count, work = collections.defaultdict(collections.Counter), collections.defaultdict(list)
    for folder in map(Path, a.requests.split(",")):
        control = {c["id"]: c for c in lines(folder / "control.jsonl")}
        for task in lines(folder / "tasks.jsonl"):
            c = control.pop(task["id"])
            system, user = task["messages"]
            said = json.loads(user["content"])
            passages = [x["內容"] for x in said["片段"]]
            place = f"{folder}, request {task['id']}"
            if (
                set(task) != {"id", "messages"}
                or set(said) != {"問題", "片段"}
                or [set(x) for x in said["片段"]] != [{"編號", "內容"}] * len(passages)
                or [x["編號"] for x in said["片段"]] != list(range(1, len(passages) + 1))
                or (system["role"], user["role"]) != ("system", "user")
            ):
                raise SystemExit(
                    f"{place}: the message holds something else than a question and numbered passages"
                )
            if c["arm"] not in kinds:
                raise SystemExit(f"{place}: no texts were named for {c['arm']}")
            if len(passages) != len(c["documents"]) or sum(map(len, passages)) > ROOM:
                raise SystemExit(f"{place}: {len(passages)} passages, {sum(map(len, passages))} characters")
            full, x = sum(map(len, passages)) == ROOM, count[c["arm"], c["scope"]]
            x["requests"], x["passages"] = x["requests"] + 1, x["passages"] + len(passages)
            x["characters"] += sum(map(len, passages))
            for n, (file, passage) in enumerate(zip(c["documents"], passages), 1):
                last = n == len(passages)
                work[c["arm"], file].append((task["id"], n, file, passage, full and last))
        if any(c["sent"] for c in control.values()):
            raise SystemExit(f"{folder}: a request that was sent is missing")
    jobs = [
        ({name: sources[name]}, name, kinds[name], items)
        for (name, _), items in sorted(work.items(), key=lambda x: -len(x[1]))
    ]
    with concurrent.futures.ProcessPoolExecutor(a.jobs) as pool:
        seen = sum(pool.map(check, jobs))
    print(f"{'reader':<20}{'search in':<16}{'requests':>10}{'passages':>10}{'characters':>14}")
    for (name, scope), x in sorted(count.items()):
        where = {"known": "the right file", "global": "all files"}.get(scope, scope)
        print(f"{name:<20}{where:<16}{x['requests']:>10,}{x['passages']:>10,}{x['characters']:>14,}")
    total = sum(count.values(), collections.Counter())
    if not seen or seen != total["passages"]:
        raise SystemExit(f"{seen:,} passages were read, {total['passages']:,} were sent")
    print(
        f"{total['requests']:,} requests with {seen:,} passages: each is one chunk of its reader's own text, letter for letter"
    )


if __name__ == "__main__":
    main()
