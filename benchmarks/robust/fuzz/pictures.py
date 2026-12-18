"""First documents for fuzzing pictures with a local recognizer: OCR=tesseract makes the reader decode them.

pictures.py SUITE RUN : SUITE is the folder foreign/open, RUN the folder of fuzz.sh. Writes RUN/seeds/EXT+ocr for
pictures taken out of the packages of SUITE (PNG, JPEG, GIF, BMP, TIFF, WebP), and RUN/seeds/pdf+ocr for small PDF
files with pictures: those of SUITE, and one page made around each JPEG 2000, JBIG2 and CCITT picture of SUITE, so that
the picture is most of the bytes that the fuzzer changes. A JPEG 2000 file alone is not read; inside a PDF it is.
"""

from __future__ import annotations

import io
import re
import sys
import zipfile
import zlib
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from robust import cases
from robust.fuzz import seeds

EACH, LARGEST = 200, 40_000
MAGIC = (
    ("png", b"\x89PNG"),
    ("jpg", b"\xff\xd8\xff"),
    ("gif", b"GIF8"),
    ("bmp", b"BM"),
    ("tiff", b"II*\x00"),
    ("tiff", b"MM\x00*"),
)
FILTERS = (b"JPXDecode", b"JBIG2Decode", b"CCITTFaxDecode", b"DCTDecode")
IMAGE = re.compile(rb"<<((?:(?!>>)[\s\S]){0,600}?/Subtype\s*/Image[\s\S]{0,600}?)>>\s*stream\r?\n", re.DOTALL)


def kind(raw):
    if raw[:4] == b"RIFF" and raw[8:12] == b"WEBP":
        return "webp"
    return next((name for name, magic in MAGIC if raw.startswith(magic)), None)


def page(head, data):
    """One page that shows one picture: the dictionary of the picture as it was, its bytes as they were."""
    head = re.sub(rb"/Length\s+\d+(\s+\d+\s+R)?", b"", head)
    head = re.sub(
        rb"/(SMask|Mask|JBIG2Globals|ColorSpace)\s+\d+\s+\d+\s+R",
        lambda m: b"/ColorSpace /DeviceGray" if m.group(1) == b"ColorSpace" else b"",
        head,
    )
    content = b"q 200 0 0 200 0 0 cm /Im0 Do Q"
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << /XObject << /Im0 5 0 R >> >> "
            b"/Contents 4 0 R >>"
        ),
        b"<< /Length %d >>\nstream\n%s\nendstream" % (len(content), content),
        b"<<%s /Length %d >>\nstream\n%s\nendstream" % (head, len(data), data),
    ]
    out, offsets = bytearray(b"%PDF-1.7\n"), []
    for n, body in enumerate(objects, 1):
        offsets.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(objects) + 1)
    out += b"".join(b"%010d 00000 n \n" % o for o in offsets)
    out += b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(objects) + 1, start)
    return bytes(out)


def main(suite, run):
    found = defaultdict(dict)
    for row in cases.load(suite / "cases.jsonl"):
        raw = cases.fetch(suite, row["sha"])
        if raw.startswith(b"PK"):
            try:
                with zipfile.ZipFile(io.BytesIO(raw)) as z:
                    for info in z.infolist():
                        if 64 < info.file_size <= LARGEST:
                            part = z.read(info)
                            if (name := kind(part)) and len(found[name]) < EACH:
                                found[name].setdefault(cases.sha(part), part)
            except (zipfile.BadZipFile, OSError, ValueError, NotImplementedError, EOFError, zlib.error):
                continue
        elif raw.startswith(b"%PDF") and b"/Subtype" in raw:
            if row["size"] <= LARGEST and re.search(rb"/Subtype\s*/Image", raw) and len(found["pdf"]) < EACH:
                try:
                    found["pdf"].setdefault(row["sha"], seeds.pdf(raw))
                except (RuntimeError, OSError):
                    found["pdf"].setdefault(row["sha"], raw)
            for m in IMAGE.finditer(raw):
                head = m.group(1)
                if not any(f in head for f in FILTERS):
                    continue
                length = re.search(rb"/Length\s+(\d+)(?!\s+\d+\s+R)", head)
                end = m.end() + int(length.group(1)) if length else raw.find(b"endstream", m.end())
                data = raw[m.end() : end]
                if 32 < len(data) <= LARGEST and len(found["pdf"]) < 2 * EACH:
                    made = page(head, data)
                    found["pdf"].setdefault(cases.sha(made), made)
    for name, items in sorted(found.items()):
        folder = run / "seeds" / f"{name}+ocr"
        folder.mkdir(parents=True, exist_ok=True)
        for raw in items.values():
            (folder / cases.sha(raw)[:20]).write_bytes(raw)
        (run / "seeds" / f"{name}+ocr.dict").write_text("\n".join(seeds.words(items.values())) + "\n")
        print(
            name, len(items), "seeds", sum(map(len, items.values())) // max(1, len(items)), "bytes on average"
        )


if __name__ == "__main__":
    cases.require_isolated()
    main(Path(sys.argv[1]), Path(sys.argv[2]))
