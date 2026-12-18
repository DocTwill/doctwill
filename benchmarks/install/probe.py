"""Run inside an environment that holds the built wheel and nothing else.

Every (group, format) pair of the development split of the corpus goes through ``convert`` in each
output, ``ingest``, ``load``, ``read_layout`` and ``read_agent``. For spreadsheets we also stream the
rows of ``read_workbook`` and the visible chunks of supported workbooks. The probe records every
attempt to import openpyxl, pptx or chardet and the call that made it, even if the import fails.
It writes one JSON report and exits 1 on any such attempt or an unexpected exception.
"""

import argparse
import html.parser
import importlib.abc
import importlib.util
import json
import statistics
import sys
import time
import warnings
import xml.etree.ElementTree as ET
from collections import defaultdict
from pathlib import Path

BANNED = ("openpyxl", "pptx", "chardet")
OUTPUTS = ("markdown", "text", "html", "xml", "json", "chunks")
# Looked up before the watch below, so that the probe's own look is not an attempt.
INSTALLED = {name: importlib.util.find_spec(name) is not None for name in BANNED}
attempts = []
current = ["start"]


class Watch(importlib.abc.MetaPathFinder):
    def find_spec(self, name, path=None, target=None):
        if name.split(".")[0] in BANNED:
            attempts.append({"module": name, "call": current[0]})


sys.meta_path.insert(0, Watch())

import doctwill

READING = (doctwill.DocumentError, doctwill.LimitError, doctwill.UnsupportedFormatError)


def check(to, out):
    if to == "xml":
        ET.fromstring(out.encode())
    elif to == "json":
        json.loads(out)
    elif to == "html":
        parser = html.parser.HTMLParser()
        parser.feed(out)
        parser.close()
    elif to == "chunks":
        json.dumps(out)
        assert isinstance(out, list)
    else:
        assert isinstance(out, str)


def run(label, call):
    current[0] = label
    started = time.perf_counter()
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        try:
            result = call()
            outcome = "ok"
        except READING as exc:
            result, outcome = None, f"error: {type(exc).__name__}: {exc}"
        except Exception as exc:  # noqa: BLE001 - every other exception is a crash to report
            result, outcome = None, f"crash: {type(exc).__name__}: {exc}"
    incomplete = sum(issubclass(w.category, doctwill.IncompleteWarning) for w in caught)
    return result, {
        "outcome": outcome,
        "ms": round((time.perf_counter() - started) * 1000),
        "incomplete": incomplete,
    }


def workbook_rows(path):
    # Keep legacy XLS on the native path. A separate LibreOffice installation could
    # otherwise mask a missing reader, and the probe must never launch a converter.
    with doctwill.read_workbook(path, include_formulas=True, xls_engine="native") as book:
        return sum(1 for sheet in book.sheets for table in sheet.tables for _ in table.iter_rows())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--corpus", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    manifest = (args.corpus / "manifest.jsonl").read_text(encoding="utf-8")
    rows = [json.loads(line) for line in manifest.splitlines() if line.strip()]
    pairs = defaultdict(list)
    for row in rows:
        if row["sha256"][0] in "0123":
            pairs[(row["group"], row["format"])].append(row)
    report = {
        "python": sys.version.split()[0],
        "installed": INSTALLED,
        "files": [],
    }
    for (group, fmt), members in sorted(pairs.items()):
        members.sort(key=lambda r: (r["bytes"], r["sha256"]))
        row = members[len(members) // 2]
        path = args.corpus / "files" / row["file"]
        entry = {"group": group, "format": fmt, "file": row["file"], "bytes": row["bytes"], "calls": {}}
        for to in OUTPUTS:
            out, entry["calls"][f"convert:{to}"] = run(
                f"{group}/{fmt}/convert:{to}", lambda path=path, to=to: doctwill.convert(path, to=to)
            )
            if out is not None:
                try:
                    check(to, out)
                except Exception as exc:  # noqa: BLE001
                    entry["calls"][f"convert:{to}"]["outcome"] = f"crash: output does not parse: {exc}"
        items, entry["calls"]["ingest"] = run(
            f"{group}/{fmt}/ingest", lambda path=path: list(doctwill.ingest(str(path)))
        )
        if items:
            entry["calls"]["ingest"]["status"] = items[0].status
            entry["calls"]["ingest"]["warnings"] = items[0].warnings[:3]
        for name in ("load", "read_layout", "read_agent"):
            _, entry["calls"][name] = run(
                f"{group}/{fmt}/{name}", lambda path=path, name=name: getattr(doctwill, name)(path)
            )
        if fmt in {"csv", "tsv", "xls", "xlsx", "xlsm"}:
            count, entry["calls"]["read_workbook"] = run(
                f"{group}/{fmt}/read_workbook", lambda path=path: workbook_rows(path)
            )
            if count is not None:  # iter_spreadsheet_chunks uses the default XLS engine
                _, entry["calls"]["iter_spreadsheet_chunks"] = run(
                    f"{group}/{fmt}/iter_spreadsheet_chunks",
                    lambda path=path: sum(1 for _ in doctwill.iter_spreadsheet_chunks(path)),
                )
        report["files"].append(entry)
        print(
            group,
            fmt,
            {k: v["outcome"][:40] for k, v in entry["calls"].items() if v["outcome"] != "ok"},
            flush=True,
        )
    report["import_attempts"] = attempts
    crashes = [
        (f["group"], f["format"], call, c["outcome"])
        for f in report["files"]
        for call, c in f["calls"].items()
        if c["outcome"].startswith("crash")
    ]
    report["summary"] = {
        "pairs": len(report["files"]),
        "formats": len({f["format"] for f in report["files"]}),
        "calls": sum(len(f["calls"]) for f in report["files"]),
        "ok": sum(c["outcome"] == "ok" for f in report["files"] for c in f["calls"].values()),
        "reading_errors": sum(
            c["outcome"].startswith("error") for f in report["files"] for c in f["calls"].values()
        ),
        "crashes": crashes,
        "import_attempts_by_format": sorted(
            {
                a["call"].split("/")[1] + " " + a["call"].split("/")[2] + " " + a["module"].split(".")[0]
                for a in attempts
                if a["call"].count("/") >= 2
            }
        ),
        "median_ms": statistics.median(c["ms"] for f in report["files"] for c in f["calls"].values()),
    }
    args.out.parent.mkdir(parents=True, exist_ok=True)
    args.out.write_text(json.dumps(report, indent=1, ensure_ascii=False), encoding="utf-8")
    print(json.dumps(report["summary"], indent=1, ensure_ascii=False))
    return 1 if attempts or crashes or any(report["installed"].values()) else 0


if __name__ == "__main__":
    sys.exit(main())
