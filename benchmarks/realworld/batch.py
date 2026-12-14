"""Replay a frozen corpus through the public concurrent and archive loaders."""

import argparse
import hashlib
import json
import tarfile
import tempfile
import time
import zipfile
from collections import Counter
from pathlib import Path

import doctwill
from run import ROOT, files
from score import lookup, read_output, tokens


def volumes(items):
    size = 0
    part = []
    for item in items:
        if size + item["bytes"] > 48 << 20:
            yield part
            part, size = [], 0
        part.append(item)
        size += item["bytes"]
    if part:
        yield part


def build(path, items):
    if path.suffix == ".zip":
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z:
            for r in items:
                z.write(ROOT / "files" / r["file"], r["file"])
    else:
        with tarfile.open(path, "w:gz", compresslevel=1, format=tarfile.USTAR_FORMAT) as t:
            for r in items:
                t.add(ROOT / "files" / r["file"], r["file"], recursive=False)


def main():
    p = argparse.ArgumentParser()
    p.add_argument("native")
    p.add_argument("--workers", type=int, default=4)
    args = p.parse_args()
    items = files("all")
    base = lookup(args.native)
    loader = doctwill.Loader()
    for suffix in ["list", "zip", "tar.gz"]:
        results, seconds = [], 0
        with tempfile.TemporaryDirectory() as temp:
            for volume in [items] if suffix == "list" else volumes(items):
                archive = Path(temp, "input." + suffix)
                if suffix != "list":
                    build(archive, volume)
                start = time.monotonic()
                stream = (
                    loader.batch_files([ROOT / "files" / r["file"] for r in volume], workers=args.workers)
                    if suffix == "list"
                    else loader.batch(archive, workers=args.workers)
                )
                for item, r in zip(stream, volume, strict=True):
                    name = r["file"]
                    doc = item.document
                    digest = None
                    if Path(item.path).name != name:
                        raise ValueError("Batch order changed for " + name)
                    if doc is not None:
                        if doc.metadata["sha256"] != r["sha256"]:
                            raise ValueError("Source identity changed for " + name)
                        text = doc.content
                        digest = hashlib.sha256(text.encode()).hexdigest()
                        status = "ok" if text.strip() else "empty"
                    else:
                        status = "error"
                    if status != base[name]["status"]:
                        raise ValueError("Batch status changed for " + name)
                    same = base[name].get("digest") == digest
                    missing = added = 0
                    if not same:
                        before = Counter(tokens(read_output(args.native, name), True))
                        after = Counter(tokens(text, True))
                        missing = sum((before - after).values())
                        added = sum((after - before).values())
                        if missing >= 3 and missing >= 0.03 * sum(before.values()):
                            raise ValueError("Batch token drift for " + name)
                    results.append(
                        {
                            "file": name,
                            "status": status,
                            "digest": digest,
                            "same": same,
                            "missing": missing,
                            "added": added,
                        }
                    )
                seconds += time.monotonic() - start
        result = {"mode": suffix, "seconds": seconds, "workers": args.workers, "records": results}
        (ROOT / (args.native + "-batch-" + suffix + ".json")).write_text(json.dumps(result))
        print(
            suffix,
            len(results),
            round(seconds, 2),
            sum(not x["same"] for x in results),
            "different digests",
            flush=True,
        )


if __name__ == "__main__":
    main()
