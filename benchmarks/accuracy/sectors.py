"""Stratify the existing public corpus by publisher and subject. No engine output chooses a category."""

import collections
import csv
import hashlib
import json
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "realworld"))
import doctwill
from score import tokens
from sources import reference

TAGS = {
    "finance": r"\b(irs|federal reserve|tax|taxes|taxation|treasury|bank|financial|finance|budget|revenue|expenditure)\b|稅|金融|財政|預算|決算|經費|歲入",
    "procurement": r"procurement|purchasing|government contracts|supplier|採購|招標|決標",
    "environment": r"water|environment|climate|weather|conservation|ocean|agricult|fisheries|flood|sewer|rainfall|氣象|環境|農業|環保|海洋|水利|漁業",
    "health": r"health|hospital|medicare|medic(al|ine)|disability|drugs|surgery|醫療|衛生|健保|醫院|社會|長照",
    "education": r"educat|library|school|universit|tourism|culture|museum|heritage|教育|學校|文化|觀光|圖書|大學|旅遊|客家|藝文",
    "infrastructure": r"transport|traffic|highway|roads|infrastructure|railway|transit|energy|建設|交通|工程|地政|運輸|公路|港務|營建|土地|鐵路",
    "law": r"justice|tribunal|court|legal|regulat|immigration|legislat|judicial|司法|檢察|法律|法務|法院|法規",
    "employment": r"employment|human resources|public service commission|employee|pension|workforce|labour|勞工|人事|就業|勞動",
}


def tag(row):
    for text in (row["publisher"].split(" | ")[0], row["title"]):
        for k, v in TAGS.items():
            if re.search(v, text, re.IGNORECASE):
                return k
    return "unclassified"


def main():
    root = Path(os.environ["CORPUS"])
    out = Path(sys.argv[1])
    records = []
    for n, row in enumerate(map(json.loads, (root / "manifest.jsonl").read_text().splitlines()), 1):
        path = root / "files" / row["file"]
        assert hashlib.sha256(path.read_bytes()).hexdigest() == row["sha256"]
        status = "ok"
        try:
            doc = doctwill.load(path)
            result = doc.content
            if not result.strip():
                status = "empty"
        except Exception as exc:  # noqa: BLE001 - keep failed inputs in the denominator
            result = ""
            status = type(exc).__name__
        try:
            ref = collections.Counter(tokens(reference(path)[0], False))
            match = (ref & collections.Counter(tokens(result, True))).total()
            n_ref = ref.total()
            score = match / n_ref if n_ref else None
        except Exception:  # noqa: BLE001 - keep missing references as unscorable
            score = None
            n_ref = 0
            match = 0
        records.append((row["sha256"], row["ext"], tag(row), status, n_ref, match, score))
        if n % 100 == 0:
            print(n, flush=True)
    with (out / "sector-files.csv").open("w") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["sha256", "format", "subject", "status", "reference_tokens", "found", "token_recall"])
        w.writerows(records)
    with (out / "sectors.csv").open("w") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["format", "subject", "files", "nonempty", "scorable", "mean_token_recall"])
        for ext in sorted({r[1] for r in records}):
            for k in ["all", *TAGS, "unclassified"]:
                rs = [x for x in records if x[1] == ext and (x[2] == k or k == "all")]
                if not rs:
                    continue
                vals = [x[-1] for x in rs if x[-1] is not None]
                w.writerow(
                    [
                        ext,
                        k,
                        len(rs),
                        sum(r[3] == "ok" for r in rs),
                        len(vals),
                        round(sum(vals) / len(vals), 6) if vals else "",
                    ]
                )


if __name__ == "__main__":
    main()
