"""Independent locator probes from the publisher PDF, extracted by Poppler, not by DocTwill."""

import argparse
import collections
import json
import re
import subprocess
from pathlib import Path

from corpus import ROOT, rows, verified


def labels(path):
    data = subprocess.check_output(["pdftotext", "-layout", "-enc", "UTF-8", str(path), "-"]).decode()
    chapters = {}
    fields = collections.defaultdict(set)
    code = None
    for page, body in enumerate(data.split("\f"), 1):
        heading = re.match(r"^\s*[壹貳參肆伍陸柒捌玖拾]+\s*、\s*([A-Z]\d{4})\s*", body)
        if heading:
            code = heading[1]
            chapters[code] = page
        if not code or "元素名稱" not in body or "Schema" not in body:
            continue
        for line in body.splitlines():
            if m := re.match(r"^ {0,15}[(（]([A-Z][a-zA-Z0-9]{3,})[)）]", line):
                fields[code, m[1]].add(page)
    counts = collections.Counter(field for code, field in fields)
    return [
        {
            "code": code,
            "field": field,
            "page": next(iter(pages)),
            "start": chapters[code],
            "question": f"{code} 訊息中，{field} 欄位的 XML Schema 資料元規格在哪裡？",
        }
        for (code, field), pages in sorted(fields.items())
        if len(pages) == 1 and counts[field] > 1
    ]


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    a = p.parse_args()
    path = verified(a.root, next(r for r in rows(ROOT / "manifest.jsonl") if r["split"] == "tw"))
    cases = labels(path)
    dest = ROOT / "taiwan.jsonl"
    if dest.exists():
        if rows(dest) != cases:
            raise ValueError("Generated locator probes differ from the frozen set")
    else:
        with dest.open("x", encoding="utf-8") as out:
            for case in cases:
                print(json.dumps(case, ensure_ascii=False), file=out)
    print(len(cases), len({c["code"] for c in cases}), len({c["field"] for c in cases}))
