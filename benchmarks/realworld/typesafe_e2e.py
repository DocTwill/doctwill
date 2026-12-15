"""Live TypeSafe integration on a generated three-page PDF. Requires local Tesseract."""

import argparse
import json
import logging
import os
import time
from pathlib import Path

from ocr_cases import page, score

HEADER = "Internal use only - Quill Research"
SAMPLES = [
    "The first regional report covers March sales. The opening balance was 125 units.",
    "The second regional report covers April sales. The closing balance was 203 units.",
]


def mixed_pdf():
    import pymupdf

    with pymupdf.open() as pdf:
        for content in SAMPLES:
            p = pdf.new_page(width=520, height=500)
            p.insert_text((25, 21), HEADER, fontsize=9)
            p.insert_text((25, 130), content, fontsize=11)
        pdf.new_page(width=520, height=320).insert_image((0, 0, 520, 320), stream=page("ledger"))
        return pdf.tobytes(no_new_id=True)


def run(out):
    import doctwill

    if not os.getenv("TYPESAFE_API_KEY"):
        raise RuntimeError("TYPESAFE_API_KEY is required")
    out.mkdir(parents=True, exist_ok=False)
    path = out / "mixed.pdf"
    path.write_bytes(mixed_pdf())

    class ObservedJudge(doctwill.TypeSafeJudge):
        def score_with_usage(self, hook, text):
            result = super().score_with_usage(hook, text)
            seen.append(
                {"hook": hook, "probability": result[0], "cached": result[1], "tokens": result[2]}
                if result
                else {"hook": hook, "failed": True}
            )
            return result

    seen = []
    judge = ObservedJudge(hooks=("legibility", "boilerplate", "non_content"), cache_dir=False, timeout=5)
    try:
        loader = doctwill.Loader(ocr="tesseract", languages="eng", judge=judge, location_markers=True)
        results = []
        for _ in range(2):
            seen.clear()
            start = time.perf_counter()
            doc = loader.load(path)
            meta = doc.metadata
            results.append(
                {
                    "elapsed_s": round(time.perf_counter() - start, 4),
                    "calls": list(seen),
                    "stats": meta.get("judge"),
                    "routes": meta["page_routes"],
                    "incomplete": bool(meta.get("incomplete")),
                    "header_count": doc.content.count(HEADER),
                    "body_kept": all(x in doc.content for x in ("125 units", "203 units")),
                    "ledger": score("ledger", doc.content),
                }
            )
            if len(results) == 1:
                original = doc.content
                (out / "mixed.md").write_text(original)
        usage = judge.usage()
        a, b = results
        passed = bool(
            usage["failed"] == 0
            and usage["input_tokens"] > 0
            and {c["hook"] for c in a["calls"]} == set(judge.hooks)
            and a["routes"] == ["native", "native", "ocr"]
            and a["header_count"] == 1
            and a["body_kept"]
            and a["ledger"]["matched"] == 5
            and not a["incomplete"]
            and b["calls"]
            and all(c.get("cached") for c in b["calls"])
            and doc.content == original
        )
        receipt = {
            "model": judge.model,
            "passed": passed,
            "reads": results,
            "usage": {k: usage[k] for k in ("asked", "fresh", "cached", "failed", "input_tokens")},
        }
        (out / "typesafe.json").write_text(json.dumps(receipt, indent=2, ensure_ascii=False))
        print(receipt["model"], receipt["usage"], "PASS" if passed else "FAIL")
        return passed
    finally:
        judge.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--live", action="store_true", required=True, help="Allow paid TypeSafe verdicts on generated content"
    )
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    logging.disable(logging.CRITICAL)
    try:
        raise SystemExit(0 if run(args.out) else 1)
    except Exception as exc:  # noqa: BLE001 - exclude credential-bearing SDK error bodies
        print(type(exc).__name__)
        raise SystemExit(1) from None
