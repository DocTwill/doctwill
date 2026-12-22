"""Fetch the files of a question set from their public places and check their hashes. Needs Python 3.10 or later only.

  python benchmarks/questions/fetch.py b DATA                the files that the questions of set b stand on
  python benchmarks/questions/fetch.py b DATA --index        every file of the index of set b
  python benchmarks/questions/fetch.py b DATA --sample 20    20 files, spread over the sources
  python benchmarks/questions/fetch.py b DATA --file 3f8a    the file whose hash begins so

DATA receives files/ (each file under its hash), sources.jsonl (their lines of the lists), questions.jsonl (each question
with its answer in one line, for the files that are there) and fetch.jsonl (what every place gave). Only a file with
the listed hash is kept. What is there already is not fetched again, so a stopped run goes on with the same command.

A copy in a public archive comes first where the list names one, because it does not change; then the address. A site
gets one request at a time and two seconds of rest between two requests. The files that our own programs made come
in one download from the release page.
"""

import argparse
import collections
import concurrent.futures
import contextlib
import gzip
import hashlib
import http.client
import io
import json
import shutil
import ssl
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
MADE = "made by this benchmark"
MADE_ZIP = "https://github.com/DocTwill/doctwill/releases/download/v0.3.2/doctwill-benchmark-made-files.zip"
MADE_HASH = "bfb0a81e9bfeca40cc68ce991f34576c92d2aee01266ba6d694828897ba825a0"
AGENT = "Mozilla/5.0 (compatible; file-check/1.0)"
PAUSE = 2.0  # seconds between two requests to one site
TAIL = 1 << 20  # bytes at the end of an archive, read first: its table of contents, or a part of it
SAFE = "%/:=&?~#+!$,;'@()*[]"  # characters that stay as they are in an address
# The hash decides whether a file is the listed one, so a site with a broken certificate may still give it.
ANY_CERTIFICATE = ssl.create_default_context()
ANY_CERTIFICATE.check_hostname = False
ANY_CERTIFICATE.verify_mode = ssl.CERT_NONE
# What can go wrong at a place: no answer, half an answer, a broken archive, a member that is not in it.
FAILURES = (
    OSError,
    http.client.HTTPException,
    zipfile.BadZipFile,
    zlib.error,
    EOFError,
    LookupError,
    ValueError,
)
FAILURES += (RuntimeError, StopIteration)  # a locked member or an unknown packing; a record without a length


def rows(path):
    return [json.loads(line) for line in path.read_text(encoding="utf-8").split("\n") if line]


def write(path, lines):
    path.write_text("".join(json.dumps(r, ensure_ascii=False) + "\n" for r in lines), encoding="utf-8")


class Sites:
    """One request at a time to a site, and a rest between two of them."""

    def __init__(self):
        self.guard, self.locks, self.last = threading.Lock(), {}, {}

    @contextlib.contextmanager
    def turn(self, url):
        site = urllib.parse.urlsplit(url).netloc.lower()
        with self.guard:
            lock = self.locks.setdefault(site, threading.Lock())
        with lock:
            time.sleep(max(0.0, self.last.get(site, -PAUSE) + PAUSE - time.monotonic()))
            try:
                yield
            finally:
                self.last[site] = time.monotonic()


SITES = Sites()


def get(url, part=None, limit=None, to=None):
    """What an address gives: (status, total size or None, bytes). `part` is a Range header's value, `limit` the most
    bytes to read, `to` a file that receives them instead."""
    headers = {"User-Agent": AGENT, "Accept": "*/*", **({"Range": f"bytes={part}"} if part else {})}
    request = urllib.request.Request(urllib.parse.quote(url, safe=SAFE), headers=headers)
    for again in (True, False):
        wait = 0.0
        with SITES.turn(url):
            try:
                try:
                    answer = urllib.request.urlopen(request, timeout=30)
                except urllib.error.URLError as e:
                    if not isinstance(e.reason, ssl.SSLCertVerificationError):
                        raise
                    answer = urllib.request.urlopen(request, timeout=30, context=ANY_CERTIFICATE)
                with answer:
                    total = (answer.headers.get("Content-Range") or "").rpartition("/")[2]
                    if to is not None:
                        shutil.copyfileobj(answer, to, 1 << 20)
                        return answer.status, None, b""
                    if part and answer.status != 206:
                        return answer.status, None, b""
                    return answer.status, int(total) if total.isdigit() else None, answer.read(limit)
            except urllib.error.HTTPError as e:
                wait = e.headers.get("Retry-After") or "10"
                if not again or e.code not in (429, 503):
                    raise
        time.sleep(min(60.0, float(wait) if wait.isdigit() else 10.0))


class Remote(io.RawIOBase):
    """An archive at an address, read in parts: its table of contents once, then one request for each member."""

    def __init__(self, url):
        self.url, self.at = url, 0
        status, self.size, self.held = get(url, f"-{TAIL}")
        if status != 206 or self.size is None:
            raise io.UnsupportedOperation("no ranges")
        self.start = self.size - len(self.held)

    def load(self, start, length):
        _, _, self.held = get(self.url, f"{start}-{min(self.size, start + length) - 1}")
        self.start = start

    def seekable(self):
        return True

    def readable(self):
        return True

    def tell(self):
        return self.at

    def seek(self, offset, whence=io.SEEK_SET):
        self.at = offset + (0, self.at, self.size)[whence]
        return self.at

    def read(self, n=-1):
        end = self.size if n is None or n < 0 else min(self.size, self.at + n)
        if self.at >= end:
            return b""
        if not (self.start <= self.at and end <= self.start + len(self.held)):
            self.load(self.at, max(end - self.at, 1 << 16))
        found = self.held[self.at - self.start : end - self.start]
        self.at += len(found)
        return found


class Archives:
    """The zip archives that hold listed files, each opened once."""

    def __init__(self, folder):
        self.folder, self.guard, self.open = folder, threading.Lock(), {}

    def member(self, url, name):
        with self.guard:
            lock, held = self.open.setdefault(url, (threading.Lock(), {}))
        with lock:
            if "error" in held:
                raise held["error"]
            if "zip" not in held:
                try:
                    self.enter(url, held)
                except Exception as e:
                    held["error"] = e
                    raise
            info = held["zip"].getinfo(name)
            if held["remote"]:
                held["remote"].load(info.header_offset, info.compress_size + len(name.encode()) + 4096)
            return held["zip"].read(info)

    def enter(self, url, held):
        try:
            held["remote"] = Remote(url)
            held["zip"] = zipfile.ZipFile(held["remote"])
        except io.UnsupportedOperation:  # the site gives whole files only
            self.folder.mkdir(exist_ok=True)
            path = self.folder / (hashlib.sha256(url.encode()).hexdigest()[:16] + ".zip")
            if not path.exists():
                part = path.with_suffix(".part")
                with part.open("wb") as to:
                    get(url, to=to)
                part.replace(path)
            held["remote"], held["zip"] = None, zipfile.ZipFile(path)


def warc_body(record):
    """The file inside one record of a web archive: after the record's own header and the header of the site's answer."""
    head, _, rest = gzip.decompress(record).partition(b"\r\n\r\n")
    length = next(
        int(x.split(b":")[1]) for x in head.split(b"\r\n") if x.lower().startswith(b"content-length:")
    )
    return rest[:length].partition(b"\r\n\r\n")[2]


def places(row, wanted):
    """The places of a file in their order: (name, function that gives its bytes)."""
    archive = row.get("archive")
    if archive and wanted != "address":
        if "member" in archive:
            yield "archive", lambda c: c.member(archive["url"], archive["member"])
        else:
            first, length = archive["offset"], archive["length"]
            yield "archive", lambda c: warc_body(get(archive["url"], f"{first}-{first + length - 1}")[2])
    if "url" in row and wanted != "archive":
        if "member" in row:
            yield "address", lambda c: c.member(row["url"], row["member"])
        else:
            yield "address", lambda c: get(row["url"], limit=row["bytes"] + 1)[2]


def keep(folder, row, data):
    part = folder / (row["file"] + ".part")
    part.write_bytes(data)
    part.replace(folder / row["file"])


def fetch(row, folder, archives, wanted):
    """Try the places of a file until one gives the listed hash. Returns what each of them gave."""
    tried = []
    for name, read in places(row, wanted):
        start = time.monotonic()
        try:
            data = read(archives)
        except urllib.error.HTTPError as e:
            result = f"HTTP {e.code}"
        except FAILURES as e:  # it is written down, and the next place is tried
            result = f"{type(e).__name__}: {e}"[:200]
        else:
            same = hashlib.sha256(data).hexdigest() == row["sha256"]
            result = "same hash" if same else "nothing" if not data else "another hash"
            if same:
                keep(folder, row, data)
        tried.append({"place": name, "result": result, "seconds": round(time.monotonic() - start, 1)})
        if result == "same hash":
            break
    return tried


def made_files(todo, folder, given):
    """Take the files that our own programs made out of their one download, and check that its hash is right."""
    path = given or folder.parent / MADE_ZIP.rpartition("/")[2]
    if not path.exists():
        print(f"fetching {MADE_ZIP}", flush=True)
        part = path.with_suffix(".part")
        with part.open("wb") as to:
            get(MADE_ZIP, to=to)
        part.replace(path)
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != MADE_HASH:
        raise SystemExit(f"{path} is not the published download of the made files: its hash is another one")
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        for row in todo:
            content = z.read(row["file"])
            if hashlib.sha256(content).hexdigest() != row["sha256"]:
                raise SystemExit(f"{row['file']}: another hash in {path}")
            keep(folder, row, content)


def spread(found, count):
    """`count` files, one from each source in turn, always the same ones."""
    by = collections.defaultdict(list)
    for r in sorted(found, key=lambda r: hashlib.sha256(("sample" + r["file"]).encode()).digest()):
        by[r["source"]].append(r)
    turns = sorted((n, source, r["file"], r) for source, rs in by.items() for n, r in enumerate(rs))
    return [r for *_, r in turns[:count]]


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("set", choices=sorted(d.name for d in HERE.iterdir() if (d / "files.jsonl").exists()))
    p.add_argument("data", type=Path, metavar="DATA")
    p.add_argument(
        "--index", action="store_true", help="every file of the index, not only those with questions"
    )
    p.add_argument("--sample", type=int, metavar="N", help="only N files, spread over the sources")
    p.add_argument("--file", metavar="HASH", help="only the file whose hash begins so")
    p.add_argument("--only", choices=("archive", "address"), help="use only this kind of place")
    p.add_argument(
        "--made", type=Path, metavar="ZIP", help="the download of the made files, if it is here already"
    )
    a = p.parse_args()

    listed = rows(HERE / a.set / "files.jsonl")
    common = rows(HERE / "files.jsonl")
    if a.set != "a":  # the questions of the common list are those of set a
        common = [{**r, "questions": 0} for r in common]
    listed += common
    wanted = listed if a.index or a.file else [r for r in listed if r["questions"]]
    if a.file:
        wanted = [r for r in wanted if r["file"].startswith(a.file.lower())]
        if not wanted:
            raise SystemExit("No file of this index has that hash")
    made = [r for r in wanted if r["source"] == MADE and "made_from" not in r]
    public = [r for r in wanted if "url" in r or "archive" in r]
    without = len(wanted) - len(made) - len(public)
    if a.sample:
        chosen = spread(made + public, a.sample)
        made, public = [r for r in made if r in chosen], [r for r in public if r in chosen]
    folder = a.data / "files"
    folder.mkdir(parents=True, exist_ok=True)
    here = {f.name for f in folder.iterdir()}
    todo = [r for r in made if r["file"] not in here]
    if todo:
        made_files(todo, folder, a.made)
    todo = [r for r in public if r["file"] not in here]
    size = sum(r["bytes"] for r in todo)
    print(
        f"{len(made) + len(public) - len(todo):,} files are here, {len(todo):,} to fetch ({size / 1e6:,.0f} MB)"
    )
    if without:
        print(f"{without:,} files have no public place (the field no_url says why)")

    archives, tally, done = Archives(a.data / "archives"), collections.defaultdict(collections.Counter), 0
    with (
        (a.data / "fetch.jsonl").open("a", encoding="utf-8") as log,
        concurrent.futures.ThreadPoolExecutor(8) as pool,
    ):
        jobs = {pool.submit(fetch, r, folder, archives, a.only): r for r in todo}
        for job in concurrent.futures.as_completed(jobs):
            r, tried, done = jobs[job], job.result(), done + 1
            print(
                json.dumps({"file": r["file"], "source": r["source"], "tried": tried}), file=log, flush=True
            )
            for t in tried:
                tally[r["source"], t["place"]][t["result"].split(":")[0]] += 1
            last = tried[-1] if tried else {"place": "-", "result": "no such place in the list"}
            print(f"{done:>5} {r['file'][:12]} {r['source']}: {last['result']} ({last['place']})", flush=True)
    for (source, place), found in sorted(tally.items()):
        print(f"{source}, {place}: " + ", ".join(f"{n} {what}" for what, n in found.most_common()))

    here = {f.name for f in folder.iterdir()}
    write(a.data / "sources.jsonl", [r for r in listed if r["file"] in here])
    asked, told = (rows(HERE / a.set / f"{n}.jsonl") for n in ("questions", "answers"))
    both = [{**q, **r} for q, r in zip(asked, told, strict=True)]
    write(a.data / "questions.jsonl", [r for r in both if r["file"] in here])
    print(
        f"{sum(r['file'] in here for r in both):,} of {len(both):,} questions stand on the {len(here):,} files that are here"
    )
    return 0 if all(r["file"] in here for r in made + public) else 1


if __name__ == "__main__":
    sys.exit(main())
