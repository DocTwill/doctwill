"""Freeze the public benchmark before measuring any candidate engine."""

import hashlib
import json
from collections import Counter
from pathlib import Path
from urllib.parse import urlsplit

from score import files, lookup, read_output, tokens

# Separate collection targets for PDFs. Never rank by conversion results.
QUOTAS = {("pdf", k): 6 for k in ("AU", "CA", "CAN", "IRS", "TW", "UK")}
QUOTAS.update({("pdf", "FED"): 4, ("docx", None): 20, ("pptx", None): 20, ("xlsx", None): 20})


def selection():
    refs = lookup("witness")
    items = files("all")
    for (ext, collection), quota in QUOTAS.items():
        candidates = [
            r for r in items if r["ext"] == ext and (collection is None or r["collection"] == collection)
        ]
        remaining = quota
        for r in sorted(
            candidates, key=lambda x: hashlib.sha256(("public-engines-1/" + x["sha256"]).encode()).hexdigest()
        ):
            ref = refs[r["file"]]
            if (
                r["bytes"] > 3 * 1024 * 1024
                or ref["status"] != "ok"
                or ref.get("chars", 0) > 120_000
                or ref.get("cells", 0) > 10_000
                or ref.get("pages", 0) > (8 if ext == "pdf" else 30)
            ):
                continue
            count = len(tokens(read_output("witness", r["file"]), False))
            if count < 50:
                continue
            assert urlsplit(r["url"]).scheme == "https"
            record = {k: r[k] for k in ("file", "sha256", "bytes", "ext", "collection", "url", "source")}
            record.update(source_tokens=count, pages=ref.get("pages"), cells=ref.get("cells"))
            yield record
            remaining -= 1
            if not remaining:
                break
        if remaining:
            raise ValueError(f"Insufficient documents for {ext}/{collection}")


if __name__ == "__main__":
    records = list(selection())
    assert len({r["sha256"] for r in records}) == 100
    out = Path(__file__).with_name("public.jsonl")
    out.write_text("".join(json.dumps(r, ensure_ascii=False, sort_keys=True) + "\n" for r in records))
    print("frozen", hashlib.sha256(out.read_bytes()).hexdigest(), Counter(r["ext"] for r in records))
