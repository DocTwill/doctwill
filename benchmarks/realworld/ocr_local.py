"""Compare local OCR with the same language packs on image-only PDF inputs."""

import argparse
import json
import logging
import time
from collections import Counter
from pathlib import Path

from ocr_cases import CASES, page, scan, score
from run import ROOT, files, read_output
from score import tokens


def inputs(directory):
    import pymupdf

    for name in CASES:
        path = directory / (name + ".pdf")
        path.write_bytes(scan(page(name)))
        yield "generated", path, "chi_tra+eng" if name == "traditional" else "eng", None
    # One page per source. No converter output is used for selection.
    entries = sorted(files("all"), key=lambda r: r["sha256"])
    for region, n in [("TW", 6), ("UK", 6), ("CA", 4), ("IRS", 4), ("FED", 4)]:
        for row in entries:
            if row["ext"] != "pdf" or row["collection"] != region:
                continue
            name = row["file"]
            witness = read_output("witness", name).split("\f")
            with pymupdf.open(ROOT / "files" / name) as pdf:
                for i, p in enumerate(pdf):
                    source = tokens(witness[i], False)
                    if not 80 <= len(source) <= 1300 or max(p.rect) > 1200:
                        continue
                    path = directory / (name + "-" + str(i + 1) + ".pdf")
                    png = p.get_pixmap(dpi=170, alpha=False).tobytes("png")
                    with pymupdf.open() as doc:
                        doc.new_page(width=p.rect.width, height=p.rect.height).insert_image(
                            p.rect, stream=png
                        )
                        doc.save(path)
                    yield "rendered", path, "chi_tra+eng" if region == "TW" else "eng", source
                    n -= 1
                    break
            if n == 0:
                break
        if n:
            raise RuntimeError(region)
    for r in json.loads((ROOT / "ocr-v3.json").read_text()):
        yield "scan", ROOT / "files" / r["file"], r["languages"], None


def main():
    import doc2mark
    import doctwill
    from doc2mark.ocr import OCRConfig
    from doc2mark.ocr.tesseract import TesseractOCR

    logging.disable(logging.CRITICAL)
    parser = argparse.ArgumentParser()
    parser.add_argument("out", type=Path)
    args = parser.parse_args()
    work = args.out / "raster"
    work.mkdir(exist_ok=True, parents=True)
    with (args.out / "local.jsonl").open("w") as journal:
        for index, (kind, path, language, reference) in enumerate(inputs(work)):
            loaders = {
                "doc2mark": doc2mark.UnifiedDocumentLoader(
                    ocr_provider=TesseractOCR(config=OCRConfig(language=language, max_concurrency=1)),
                    judge="none",
                ),
                "doctwill": doctwill.Loader(ocr="tesseract", languages=language),
            }
            for key in list(loaders)[:: (-1) ** index]:
                r = {"engine": key, "case": path.name, "kind": kind, "language": language}
                try:
                    start = time.perf_counter()
                    doc = (
                        loaders[key].load(path, ocr_images=True)
                        if key == "doc2mark"
                        else loaders[key].load(path)
                    )
                    text = doc.content
                    r.update(seconds=time.perf_counter() - start, chars=len(text.strip()))
                    if kind == "generated":
                        r.update(score(path.stem, text))
                    if reference:
                        words = tokens(text, True)
                        hit = (Counter(reference) & Counter(words)).total()
                        r.update(
                            precision=hit / max(1, len(words)),
                            recall=hit / len(reference),
                            f1=2 * hit / (len(words) + len(reference)),
                        )
                    if key == "doctwill":
                        r.update(
                            routes=doc.metadata.get("page_routes"),
                            incomplete=bool(doc.metadata.get("incomplete")),
                        )
                except Exception as exc:  # noqa: BLE001 - record failed documents without losing earlier scores
                    r.update(error=type(exc).__name__)
                print(json.dumps(r), file=journal, flush=True)
                print(kind, key, r.get("chars"), r.get("matched"), r.get("error"), flush=True)


if __name__ == "__main__":
    main()
