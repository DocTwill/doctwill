"""Stratified sample of public documents. No loader results are consulted here."""

import argparse
import collections
import concurrent.futures as cf
import csv
import hashlib
import io
import json
import random
import re
import threading
import time
import urllib.parse as url
import zipfile
from pathlib import Path

import requests
from bs4 import BeautifulSoup
from catalog import ROOT, SRC

FILES = ROOT / "files"
LEDGER = ROOT / "downloads.jsonl"
ATTEMPTS = ROOT / "attempts.jsonl"
CAP = 8 << 20
# Caps are for the source, before conversion.
TARGET = {
    "pdf": 320,
    "docx": 140,
    "xlsx": 200,
    "pptx": 100,
    "xls": 50,
    "ods": 35,
    "doc": 15,
    "csv": 85,
    "xml": 25,
    "json": 30,
}
QUOTA = {
    "pdf": {"TW": 85, "CA": 45, "CAN": 36, "AU": 42, "UK": 52, "IRS": 36, "FED": 24},
    "docx": {"CA": 25, "AU": 12, "CAN": 56, "UK": 44, "TW": 3},
    "xlsx": {"TW": 60, "AU": 48, "CA": 36, "CAN": 36, "UK": 20},
    "pptx": {"CAN": 60, "CA": 10, "UK": 30},
    "xls": {"AU": 12, "CA": 12, "CAN": 10, "TW": 16},
    "ods": {"TW": 35},
    "doc": {"UK": 9, "CAN": 6},
    "csv": {"TW": 55, "AU": 15, "CA": 15},
    "xml": {"TW": 25},
    "json": {"TW": 30},
}
assert sum(TARGET.values()) == 1000
assert all(sum(QUOTA[k].values()) == n for k, n in TARGET.items())
HOSTS = (
    ".gov.tw",
    ".edu.tw",
    ".gov.uk",
    ".ca.gov",
    ".gov.au",
    ".gc.ca",
    ".canada.ca",
    ".gov.on.ca",
    ".gov.bc.ca",
    ".gouv.qc.ca",
    ".ontario.ca",
    ".yukon.ca",
    ".gov.nl.ca",
    ".gov.ab.ca",
    ".irs.gov",
    ".federalreserve.gov",
    ".alberta.ca",
    ".gov.sk.ca",
    ".novascotia.ca",
    ".manitoba.ca",
)


def safe(uri):
    try:
        p = url.urlsplit(uri)
        return (
            p.scheme == "https"
            and p.hostname
            and p.hostname.endswith(HOSTS)
            and p.port in (443, None)
            and not p.username
            and not p.password
        )
    except ValueError:
        return False


def make(ext, country, org, title, uri, source, group):
    return {
        "ext": ext,
        "collection": country,
        "publisher": str(org)[:200],
        "title": str(title)[:340],
        "url": uri,
        "source": source,
        "group": str(group),
    }


def candidates():
    with (SRC / "taiwan.csv").open(encoding="utf-8-sig") as f:
        for r in csv.DictReader(f):
            pid = r["資料集識別碼"]
            if re.search(
                r"名冊|名單|人事異動|通訊錄|聯絡人|失蹤|違規人|個人資料|陳情|裁判|犯罪|槍|軍事|彈藥|武器",
                r["資料集名稱"],
            ):
                continue
            for fmt, uri in zip(r["檔案格式"].lower().split(";"), r["資料下載網址"].split(";")):
                if fmt not in TARGET or not uri.lower().split("?")[0].endswith("." + fmt):
                    continue
                yield make(
                    fmt, "TW", r["提供機關"], r["資料集名稱"], uri, "https://data.gov.tw/dataset/" + pid, pid
                )
    for tag, code, home in [
        ("canada", "CAN", "https://open.canada.ca/data/en/dataset/"),
        ("ca", "CA", "https://data.ca.gov/dataset/"),
        ("aus", "AU", "https://www.data.qld.gov.au/dataset/"),
    ]:
        for file in sorted(SRC.glob("*" + tag + "-*.json")):
            try:
                entries = json.loads(file.read_text())["result"]["results"]
            except (ValueError, KeyError):
                continue
            for d in entries:
                org = d.get("organization") or {}
                for r in d["resources"]:
                    ext = (r.get("format") or "").lower().lstrip(".")
                    if ext not in TARGET:
                        continue
                    uri = r["url"]
                    if uri.startswith("/"):
                        uri = url.urljoin(home, uri)
                    if not uri.lower().split("?")[0].endswith("." + ext) and "/download/" not in uri:
                        continue
                    title = f"{d.get('title', '')} • {r.get('name') or ''}"
                    yield make(
                        ext,
                        code,
                        org.get("title") or d.get("owner_org", ""),
                        title,
                        uri,
                        home + d["name"],
                        d["name"],
                    )
    for f in sorted((SRC / "uk").glob("*.json")):
        doc = json.loads(f.read_text())
        link = doc.get("base_path", "")
        for r in doc.get("details", {}).get("attachments", []):
            if not r.get("filename") or (r.get("file_size") or 0) > CAP:
                continue
            ext = Path(r["filename"]).suffix.lower()[1:]
            if ext in TARGET:
                yield make(
                    ext,
                    "UK",
                    doc.get("publishing_app", "GOV.UK"),
                    r.get("title", ""),
                    r.get("url", ""),
                    "https://www.gov.uk" + link,
                    link,
                )
    for kind in ("irs", "fed"):
        for f in sorted(SRC.glob(kind + "*.html")):
            src = (
                "https://www.irs.gov/downloads/irs-pdf"
                if kind == "irs"
                else f"https://www.federalreserve.gov/monetarypolicy/fomchistorical{f.stem[-4:]}.htm"
            )
            for a in BeautifulSoup(f.read_bytes(), "html.parser").select("a[href]"):
                uri = url.urljoin(src, a["href"])
                if not uri.lower().endswith(".pdf"):
                    continue
                title = " ".join((a.find_parent("tr") or a.parent).stripped_strings)
                yield make(
                    "pdf", kind.upper(), "IRS" if kind == "irs" else "Federal Reserve", title, uri, src, uri
                )


def read(file):
    return [json.loads(line) for line in file.read_text().splitlines()] if file.exists() else []


def check(ext, body):
    if len(body) < 200:
        return "short"
    if ext == "pdf":
        if b"%PDF-" not in body[:512] or b"%%EOF" not in body[-8192:]:
            return "pdf"
    elif ext in ("doc", "xls"):
        if not body.startswith(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1"):
            return "ole"
    elif ext in ("docx", "xlsx", "pptx", "ods"):
        with zipfile.ZipFile(io.BytesIO(body)) as z:
            part = {
                "docx": "word/document.xml",
                "xlsx": "xl/workbook.xml",
                "pptx": "ppt/presentation.xml",
                "ods": "content.xml",
            }[ext]
            if part not in z.namelist():
                return "package"
            if len(z.infolist()) > 4096 or sum(i.file_size for i in z.infolist()) > (64 << 20):
                return "large-archive"
            if any(i.flag_bits & 1 or "vbaproject" in i.filename.lower() for i in z.infolist()):
                return "active-or-locked"
    else:
        if len(body) > 2 << 20:
            return "large-text"
        text = body.decode("utf-8-sig").lstrip()
        if text[:60].lower().startswith(("<html", "<!doctype")):
            return "html"
        if ext == "json":
            value = json.loads(text)
            if not isinstance(value, (dict, list)) or not value:
                return "json"
        if ext == "xml" and not text.startswith("<"):
            return "xml"
        if ext == "csv" and (text.count("\n") < 3 or "," not in text[:2048]):
            return "csv"
    return None


LOCAL = threading.local()
semaphores = collections.defaultdict(lambda: threading.Semaphore(3))


def fetch(r):
    if not hasattr(LOCAL, "http"):
        LOCAL.http = requests.Session()
    uri = r["url"]
    host = url.urlsplit(uri).hostname
    with semaphores[host]:
        try:
            for _ in range(5):
                if not safe(uri) and not (
                    _
                    and url.urlsplit(uri).scheme == "https"
                    and url.urlsplit(uri).hostname
                    in {
                        "opencanada.blob.core.windows.net",
                        "s3.amazonaws.com",
                        "83025b28472d6aa2bf5ae59f3724aa78.us.r2.cloudflarestorage.com",
                    }
                ):
                    return "off-domain", None
                with LOCAL.http.get(
                    uri,
                    timeout=(6, 14),
                    stream=True,
                    allow_redirects=False,
                    headers={"User-Agent": "DocTwill-Evaluation/0.1 (public document research)"},
                ) as res:
                    if res.is_redirect:
                        uri = url.urljoin(uri, res.headers["Location"])
                        continue
                    if res.status_code != 200:
                        if res.status_code == 429:
                            time.sleep(8)
                        return "http-" + str(res.status_code), None
                    if int(res.headers.get("Content-Length") or 0) > CAP:
                        return "large", None
                    data = bytearray()
                    for chunk in res.iter_content(65536):
                        data.extend(chunk)
                        if len(data) > CAP:
                            return "large", None
                    issue = check(r["ext"], data)
                    if issue:
                        return issue, None
                    return res.url.split("?")[0], bytes(data)
            return "redirect", None
        except (OSError, ValueError, zipfile.BadZipFile, requests.RequestException) as e:
            return type(e).__name__, None
        finally:
            time.sleep(0.22)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--fill", action="store_true")
    parser.add_argument("--freeze", action="store_true")
    args = parser.parse_args()
    FILES.mkdir(exist_ok=True)
    if (ROOT / "manifest.jsonl").exists():
        raise SystemExit("Frozen set already exists")
    done = read(LEDGER)
    tried = {r["url"] for r in read(ATTEMPTS) if r["result"] != "off-domain"} | {r["url"] for r in done}
    accepted = {r["sha256"] for r in done}
    totals = collections.Counter(r["ext"] for r in done)
    used = collections.Counter((r["ext"], r["collection"]) for r in done)
    used_group = {r["group"] for r in done if r["collection"] == "TW"}
    if args.freeze:
        assert len(accepted) == len(done) == 1000
        for row in done:
            assert hashlib.sha256((FILES / row["file"]).read_bytes()).hexdigest() == row["sha256"]
        with (ROOT / "manifest.jsonl").open("x") as f:
            for k in TARGET:
                group = [r for r in done if r["ext"] == k]
                group.sort(key=lambda r: hashlib.sha256(("doctwill-eval-1" + r["sha256"]).encode()).digest())
                for i, row in enumerate(group):
                    row["split"] = "holdout" if i < len(group) // 5 else "development"
                    print(json.dumps(row, ensure_ascii=False), file=f)
        return
    pool = collections.defaultdict(list)
    for r in candidates():
        if not safe(r["url"]) or r["url"] in tried:
            continue
        if re.search(
            r"\b(names of|employee list|register of individuals|firearm|weapon|ammunition|explosive|defence|missile|army|military)\b",
            r["title"],
            re.IGNORECASE,
        ):
            continue
        tried.add(r["url"])
        pool[r["ext"], r["collection"]].append(r)
    rng = random.Random(235711)
    for key, options in pool.items():
        rng.shuffle(options)
        ranks = collections.Counter()

        def priority(r, ranks=ranks):
            k = r["group"]
            rank = ranks[k]
            ranks[k] += 1
            return rank

        options.sort(key=priority, reverse=True)
    print({str(k): len(v) for k, v in pool.items()}, flush=True)
    live = collections.Counter()
    fs = {}
    with (
        cf.ThreadPoolExecutor(15) as ex,
        LEDGER.open("a", buffering=1) as successes,
        ATTEMPTS.open("a", buffering=1) as attempts,
    ):
        while True:
            while len(fs) < 15:
                keys = [
                    k
                    for k, v in pool.items()
                    if v
                    and (args.fill or used[k] + live[k] < QUOTA[k[0]].get(k[1], 0))
                    and totals[k[0]] + sum(v for other, v in live.items() if other[0] == k[0]) < TARGET[k[0]]
                ]
                if not keys:
                    break
                key = min(keys, key=lambda k: (live[k], -len(pool[k])))
                row = pool[key].pop()
                if row["collection"] == "TW":
                    if row["group"] in used_group:
                        continue
                    used_group.add(row["group"])
                live[key] += 1
                fs[ex.submit(fetch, row)] = (key, row)
            if not fs:
                break
            for ft in cf.wait(fs, return_when=cf.FIRST_COMPLETED).done:
                key, r = fs.pop(ft)
                live[key] -= 1
                outcome, data = ft.result()
                if data is not None:
                    sha = hashlib.sha256(data).hexdigest()
                    if sha in accepted:
                        outcome = "duplicate"
                    else:
                        accepted.add(sha)
                        used[key] += 1
                        totals[r["ext"]] += 1
                        name = sha + "." + r["ext"]
                        (FILES / name).write_bytes(data)
                        rec = dict(r, sha256=sha, bytes=len(data), file=name, final_url=outcome)
                        print(json.dumps(rec, ensure_ascii=False), file=successes)
                        if len(accepted) % 25 == 0:
                            print(len(accepted), dict(totals), flush=True)
                        outcome = "accepted"
                print(
                    json.dumps(
                        {"url": r["url"], "ext": r["ext"], "collection": r["collection"], "result": outcome}
                    ),
                    file=attempts,
                )
    print(len(accepted), dict(used), flush=True)


if __name__ == "__main__":
    main()
