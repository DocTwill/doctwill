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
CAPITAL = "8c5795606ab73ae40c2a6c61372404e63c98f1284a28fd86528178d9f9468ec3.pdf"
TIMELINE = "fd6112b1ce5d667e1487bbad676c388afe5303e94bf65c5d429f3aab87a5afc6.pdf"
REPORT = "b4bd11de35e2d7a484fdb985ba932c9dc535f857edee3ff6a75aef0e2c496b7a.pdf"
EURO = "88e880de0d7a28efc0da32721dbebc790fb93b78f268b71e6f85f413650a7c9e.pdf"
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


def verify_fields(uploads):
    # Compare fields on specific visually reviewed pages. Account numbers
    # are distinct from the following line number, even when the OCR-free
    # plain-text reader concatenates them.
    probes = {
        CAPITAL: (
            50,
            [
                r"(?<![0-9])0003000000(?![0-9])",
                r"(?<![0-9])0003910000(?![0-9])",
                r"(?<![0-9])3203910100(?![0-9])",
            ],
        ),
        TIMELINE: (114, [r"102年3月11日止", r"101年9月17日[|]?本行遴選", r"101年12月11日[|]?人行指定"]),
        REPORT: (22, [r"(?<![0-9])13%", r"(?<![0-9])78%", r"(?<![0-9])9%"]),
        EURO: (6, [r"privatecounterpartiesfor€1million", r"officialinstitutionfor€1million"]),
    }
    for name, (page, expressions) in probes.items():
        path = ROOT / "files" / name
        require(hashlib.sha256(path.read_bytes()).hexdigest() == path.stem, "Changed PDF")
        doc = doctwill.load(path)
        raw = doc.content.encode()
        page_text = "\n".join(
            raw[b["start"] : b["end"]].decode() for b in doc.blocks if b["source"].get("page") == page
        )
        if name == REPORT:
            figures = [f for f in doc.metadata.get("figure_text", []) if f["page"] == page]
            require(
                any(
                    {"Employee costs", "13%", "78%", "9%"} <= {r["text"] for r in f["runs"]} for f in figures
                ),
                "Missing placed chart text",
            )

        def matches(text, pattern, numeric=name == CAPITAL):
            # Whitespace is a real field boundary between adjacent numeric IDs.
            return re.search(pattern, text.replace("**", "") if numeric else compact(text))

        chunks = json.loads(read_output(uploads, name)) if uploads else []
        for pattern in expressions:
            require(matches(page_text, pattern), f"Missing {pattern} on page {page}")
            if uploads:
                require(
                    any(matches(chunk, pattern) for chunk in chunks),
                    f"Missing {pattern} after splitting",
                )
        print(name[:10], "passed", flush=True)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--uploads", help="Saved upload run with per-file chunk arrays")
    args = p.parse_args()
    verify_fields(args.uploads)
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
