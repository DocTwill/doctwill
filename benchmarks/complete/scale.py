"""Lossless row streaming, archive ordering, borderless tables and column reading order."""

import csv
import hashlib
import io
import json
import os
import sys
import tarfile
import time
import zipfile
from pathlib import Path
from tempfile import TemporaryDirectory

import doctwill
from reportlab.pdfgen.canvas import Canvas

HERE = Path(__file__).resolve().parents[1]
# The shared scoring helper imports the optional real-world harness.
os.environ.setdefault("CORPUS", str(HERE))
sys.path[:0] = [str(HERE / "engines"), str(HERE / "realworld")]
from aligned import create
from evaluate import table_result


def main(out):
    from merged_eval import save

    observed = []
    with TemporaryDirectory() as tmp:
        root = Path(tmp)
        for seed in range(32):
            f = root / f"table-{seed}.pdf"
            truth = create(f, seed)
            observed.append(dict(seed=seed, **table_result(doctwill.load(f).content, truth)))
        save(out / "borderless.csv", observed)
        order = []
        for n in range(12):
            path = root / f"column-{n}.pdf"
            doc = Canvas(str(path), pagesize=(612, 792), invariant=1)
            columns = [("West", 44), ("East", 345)]
            if n % 2:
                columns.reverse()
            for column, x in columns:
                doc.setFont("Helvetica-Bold", 14)
                doc.drawString(x, 735, column + " plant")
            doc.setFont("Helvetica", 10)
            for r in range(9):
                for column, x in columns:
                    key = f"{column[0]}{n:02}{r:02}"
                    doc.drawString(x, 700 - r * 29, f"{key}  Shipment of packing materials.")
            doc.save()
            expected = [f"{s}{n:02}{r:02}" for s in ("W", "E") for r in range(9)]
            layout = doctwill.read_layout(path)
            text = "\n".join(b.text for b in layout.blocks)
            positions = [text.find(k) for k in expected]
            order.append(
                {
                    "seed": n,
                    "found": sum(i >= 0 for i in positions),
                    "expected": len(expected),
                    "exact": int(
                        positions == sorted(positions)
                        and min(positions) >= 0
                        and all(text.count(k) == 1 for k in expected)
                    ),
                }
            )
        save(out / "order.csv", order)
        cases = []
        times = {}
        for ext in ("csv", "jsonl"):
            file = root / ("orders." + ext)

            def sample(i):
                return [f"ID{i:07d}", str(i - 50000), f"工廠-{i % 37}"]

            with file.open("w", encoding="utf8", newline="") as f:
                writer = csv.writer(f)
                for i in range(100000):
                    if ext == "csv":
                        writer.writerow(sample(i))
                    else:
                        print(json.dumps(sample(i), ensure_ascii=False), file=f)
            loader = doctwill.Loader()
            start = time.perf_counter()
            iterator = loader.rows(file) if ext == "csv" else loader.records(file)
            count = matched = 0
            for i, v in enumerate(iterator):
                count += 1
                if ext == "jsonl" and isinstance(v, tuple):
                    v = v[-1]
                matched += v == sample(i)
            times[ext] = round(1000 * (time.perf_counter() - start), 2)
            cases.append({"route": ext, "expected": 100000, "observed": count, "matched": matched})
        inputs = {f"folder{n % 5}/order-{n}.txt": f"Dispatch number {n:06d} confirmed" for n in range(200)}
        for ext in ("zip", "tar", "tgz", "tar.gz"):
            file = root / ("mixed." + ext)
            if ext == "zip":
                with zipfile.ZipFile(file, "w", zipfile.ZIP_DEFLATED) as z:
                    for name, v in inputs.items():
                        z.writestr(name, v)
            else:
                with tarfile.open(file, "w" if ext == "tar" else "w:gz") as z:
                    for name, v in inputs.items():
                        member = tarfile.TarInfo(name)
                        member.size = len(v.encode())
                        z.addfile(member, io.BytesIO(v.encode()))
            start = time.perf_counter()
            reads = list(doctwill.Loader().batch(file, workers=4))
            times[ext] = round(1000 * (time.perf_counter() - start), 2)
            count = sum(
                i.path == n
                and not i.error
                and i.document.metadata["sha256"] == hashlib.sha256(v.encode()).hexdigest()
                for i, (n, v) in zip(reads, inputs.items(), strict=False)
            )
            cases.append({"route": ext, "expected": len(inputs), "observed": len(reads), "matched": count})
        save(out / "scale.csv", cases)
        (out / "scale-timing.json").write_text(json.dumps(times, indent=2) + "\n")
    print(cases)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
