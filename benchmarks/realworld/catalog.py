"""Cache public metadata, including Government Digital Service attachment lists."""

import concurrent.futures as cf
import hashlib
import json
import os
import threading
import time
from pathlib import Path

import requests

ROOT = Path(os.environ["CORPUS"])
SRC = ROOT / "sources"
SRC.mkdir(parents=True, exist_ok=True)
UK = SRC / "uk"
UK.mkdir(exist_ok=True)
LOCAL = threading.local()
QUERIES = [
    ("form", "form"),
    ("guidance", "template"),
    ("guidance", "powerpoint"),
    ("guidance", "training+slides"),
    ("official_statistics", "data"),
    ("research", "research"),
    ("guidance", "checklist"),
    ("policy_paper", "framework"),
]


def download(target, url):
    if target.exists() and target.stat().st_size > 80:
        return
    if not hasattr(LOCAL, "session"):
        LOCAL.session = requests.Session()
    try:
        with LOCAL.session.get(
            url, timeout=22, headers={"User-Agent": "DocTwill-Evaluation/0.1 (document format research)"}
        ) as r:
            if r.ok and r.content:
                if target.suffix == ".json":
                    r.json()
                target.write_bytes(r.content)
    except (requests.RequestException, ValueError):
        pass


def catalog():
    for i, (kind, term) in enumerate(QUERIES):
        url = f"https://www.gov.uk/api/search.json?count=85&fields=title,link,format&filter_content_store_document_type={kind}&q={term}"
        download(SRC / f"pub-{i}.json", url)
    for tag, server in [
        ("canada", "open.canada.ca/data"),
        ("ca", "data.ca.gov"),
        ("aus", "www.data.qld.gov.au"),
    ]:
        for ext in ["DOCX", "XLSX", "XLS", "PDF", "PPTX", "DOC", "PPT", "CSV", "ODS", "RTF"]:
            for start, n, prefix in [(0, 35, ""), (35, 100, "more-")]:
                file = SRC / f"{prefix}{tag}-{ext}.json"
                download(
                    file,
                    f"https://{server}/api/3/action/package_search?rows={n}&fq=res_format:{ext}&start={start}",
                )
    download(SRC / "taiwan.csv", "https://data.gov.tw/datasets/export/csv")
    for i in range(4):
        download(
            SRC / ("irs" + (str(i) if i else "") + ".html"),
            "https://www.irs.gov/downloads/irs-pdf" + (f"?page={i}" if i else ""),
        )
    for year in (2018, 2019, 2020):
        download(
            SRC / f"fed{year}.html", f"https://www.federalreserve.gov/monetarypolicy/fomchistorical{year}.htm"
        )


def uk():
    seen = set()
    for n in (2, 1, 3, 0, 6, 4, 5, 7):
        for item in json.loads((SRC / f"pub-{n}.json").read_text())["results"][:75]:
            path = item["link"]
            if path in seen or not path.startswith(("/government/publications/", "/government/statistics/")):
                continue
            seen.add(path)
            yield path


def fetch(path):
    out = UK / (hashlib.sha256(path.encode()).hexdigest() + ".json")
    if not out.exists():
        download(out, "https://www.gov.uk/api/content" + path)
        time.sleep(0.45)


if __name__ == "__main__":
    with cf.ThreadPoolExecutor(4) as pool:
        if not (SRC / "pub-0.json").exists():
            catalog()
        rest = pool.submit(catalog)
        for _ in pool.map(fetch, list(uk())):
            pass
        rest.result()
    print("UK metadata pages", len(list(UK.glob("*.json"))))
