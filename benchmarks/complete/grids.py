"""Score primary Markdown, native geometry, and both lossless span projections."""

import argparse
import json
import sys
from pathlib import Path
from tempfile import TemporaryDirectory

import doctwill

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "engines"))
from merged_eval import checked_inputs, chunk_audit, public_audit, save
from merged_inputs import generate
from merged_score import score


def compare(root):
    generate(root)
    cases, truth = checked_inputs(root)
    files = root / "files"
    for case in cases:
        data = truth[case["case"]]
        path = files / case["file"]
        for mode in ("md", "native"):
            try:
                doc = doctwill.load(path, include_table_cells=mode == "native")
                body = (
                    doc.content
                    if mode == "md"
                    else json.dumps(
                        [
                            (
                                t["rows"],
                                t["columns"],
                                [
                                    (c["row"] - 1, c["column"] - 1, c["rowspan"], c["colspan"], c["text"])
                                    for c in t["cells"]
                                ],
                            )
                            for t in doc.tables
                        ]
                    )
                )
                stats = score(data, body, mode)
                status = "ok"
            except (ValueError, OSError) as e:
                stats = score(data, "", mode)
                status = type(e).__name__
            yield dict(case=case["case"], format=case["ext"], mode=mode, status=status, **stats)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("out", type=Path)
    p.add_argument("--office", type=Path)
    args = p.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    if args.office:
        rows = list(public_audit(args.office))
        save(args.out / "office.csv", rows)
        print(
            "Public declarations",
            len(rows),
            sum(r["matched"] for r in rows),
            sum(r["expected"] for r in rows),
        )
        return
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        rows = list(compare(root))
        cases, truth = checked_inputs(root)
        chunks = list(chunk_audit(root / "files", cases, truth))
        if len(rows) != 308 or len(chunks) != 288:
            raise ValueError("Incomplete geometry or chunk replay")
        save(args.out / "tables.csv", rows)
        save(args.out / "table_chunks.csv", chunks)
        for mode in ("md", "native"):
            group = [r for r in rows if r["mode"] == mode and r["expected"] > 0]
            print(mode, len(group), sum(r["exact"] for r in group), sum(r["matched"] for r in group))
        print("Both chunk paths", sum(r["exact"] for r in chunks), len(chunks))


if __name__ == "__main__":
    main()
