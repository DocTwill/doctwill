"""Exact, visually checked PDF regressions. No threshold can waive a wrong field."""

import argparse
import hashlib
import html
import json
import re
import unicodedata

import doctwill
import tiktoken
from run import ROOT, read_output

NOTICE = "c909824d306b1f03be83c8f675078570e18d677461c3fe08f781dd295d311881.pdf"
FORM = "141dd9c2678509db8032d42e8a92e5f14732076a5a22cb915e96a4b9fffefd62.pdf"
HEADERS = ["0級", "1級", "2級", "3級", "4級", "5弱", "5強", "6弱", "6強", "7級"]
SCALES = {
    "PGA(cm/sec²)": [
        "<0.8",
        "0.8~2.5",
        "2.5~8.0",
        "8.0~25",
        "25~80",
        "80~140",
        "140~250",
        "250~440",
        "440~800",
        ">800",
    ],
    "PGV(cm/sec)": [
        "<0.2",
        "0.2~0.7",
        "0.7~1.9",
        "1.9~5.7",
        "5.7~15",
        "15~30",
        "30~50",
        "50~80",
        "80~140",
        ">140",
    ],
}
LABELS = [
    "Filer’s name",
    "Employer identification number",
    "Name of person to contact",
    "Contact telephone number",
    "Street address",
    "City or town",
    "State or province",
    "Country and ZIP",
    "Total number of Forms",
]
DATES = [
    ("98年2月23日", "0980002109"),
    ("99年12月8日", "0990015167"),
    ("103年12月22日", "1030015380"),
    ("108年12月2日", "1080016036"),
    ("112年10月16日", "1120051308"),
]


def require(ok, what):
    if not ok:
        raise ValueError(what)


def compact(text):
    return re.sub(r"\s+", "", html.unescape(text).replace("**", ""))


def verify_notice(chunks, stage):
    for stamp, number in DATES:
        phrase = f"中華民國{stamp}中象地字第{number}號"
        require(
            any(phrase in unicodedata.normalize("NFKC", compact(c)) for c in chunks),
            f"{stage} missing date and ID pair {stamp} / {number}",
        )
    for unit, values in SCALES.items():
        match = False
        for chunk in chunks:
            rows = [
                [compact(x) for x in row.strip().strip("|").split("|")]
                for row in chunk.splitlines()
                if row.lstrip().startswith("|")
            ]
            if any(row[1:] == HEADERS for row in rows) and [unit, *values] in rows:
                match = True
        require(match, f"{stage} mismatched headers or thresholds for {unit}")


def verify_form(chunks, stage):
    for i, label in enumerate(LABELS, 1):
        require(
            any(str(i) + compact(label) in compact(text) for text in chunks),
            f"{stage} missing label {i} {label}",
        )


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--uploads", help="Saved upload run with per-file chunk arrays")
    args = p.parse_args()
    enc = tiktoken.encoding_for_model("gpt-4o")

    def measure(s):
        return len(enc.encode_ordinary(s))

    for name, check in [(NOTICE, verify_notice), (FORM, verify_form)]:
        path = ROOT / "files" / name
        require(hashlib.sha256(path.read_bytes()).hexdigest() == path.stem, "Changed PDF")
        doc = doctwill.load(path, include_table_cells=True)
        if name == NOTICE:
            require(doc.metadata["page_routes"] == ["native"] * 4, "Expected a native read")
            tables = [t for t in doc.tables if t["source"]["page"] == 4 and t["columns"] == 11]
            require(len(tables) == 2, "Missing scale table")
            for t, (unit, values) in zip(tables, SCALES.items(), strict=True):
                cells = {(c["row"], c["column"]): compact(c["text"]) for c in t["cells"]}
                require([cells[1, col] for col in range(2, 12)] == HEADERS, "Incorrect scale headings")
                require(
                    [cells[2, col] for col in range(1, 12)] == [unit, *values], "Incorrect threshold or unit"
                )
        check([doc.content], "native")
        check([doctwill.UnifiedDocumentLoader(ocr_provider=None).load(path).content], "compatibility loader")
        chunks = doctwill.read_layout(path).chunks(max_size=256, measure=measure)
        check([c.text for c in chunks], "layout chunks")
        if name == NOTICE:
            for item in chunks:
                if "0990015167" in item.text:
                    require(all(s.get("page") == 1 for s in item.sources), "Wrong page for the reference")
                if "cm/sec" in item.text:
                    require(all(s.get("page") == 4 for s in item.sources), "Wrong page for the scale")
        if args.uploads:
            check(json.loads(read_output(args.uploads, name)), "application chunks")
        print(name[:10], "passed", flush=True)


if __name__ == "__main__":
    main()
