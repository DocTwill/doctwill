"""Reproduce interrupted saves, media errors and inconsistent document parts.

The seed is local to a file. Changing traversal order or the number of jobs
does not change the copies. Never extract a member or resolve a link.
"""

import hashlib
import io
import itertools
import random
import re
import struct
import warnings
import zipfile

TEXT = [
    "txt",
    "md",
    "markdown",
    "csv",
    "tsv",
    "json",
    "jsonl",
    "xml",
    "xhtml",
    "html",
    "htm",
    "eml",
    "rtf",
    "dxf",
]
PACKAGES = ["docx", "pptx", "xlsx", "xlsm", "odt", "ods", "odp", "epub"]
MAIN = {
    "docx": r"word/document\.xml",
    "pptx": r"ppt/slides/slide\d+\.xml",
    "xlsx": r"xl/worksheets/[^/]+\.xml",
    "xlsm": r"xl/worksheets/[^/]+\.xml",
    "epub": r".*\.x?html?",
}
SEED = 20261217


def declaration(data, fmt):
    if fmt in ("xml", "xhtml"):
        head = b'<?xml version="1.0" encoding="windows-1251"?>'
        return head + re.sub(
            rb"^\s*<\?xml\b.*?\?>", b"", data.removeprefix(b"\xef\xbb\xbf"), count=1, flags=re.DOTALL
        )
    if fmt in ("html", "htm"):
        return b'<meta charset="windows-1251">' + data
    if fmt == "eml":
        changed, n = re.subn(
            rb"(?i)charset\s*=\s*['\x22]?[\w.-]+['\x22]?", b"charset=windows-1251", data, count=1
        )
        return changed if n else b"Content-Type: text/plain; charset=windows-1251\r\n" + data
    if fmt == "rtf":
        return re.sub(rb"\\rtf\d+", lambda m: m[0] + rb"\ansi\ansicpg1251 ", data, count=1)
    # Plain text formats can carry a byte order mark even without a header.
    return b"\xfe\xff" + data.removeprefix(b"\xff\xfe").removeprefix(b"\xef\xbb\xbf")


def text_copies(data, fmt):
    yield "encoding", declaration(data, fmt)
    ends = itertools.cycle((b"\r", b"\n", b"\r\n"))
    mixed = re.sub(rb"\r\n?|\n", lambda _: next(ends), data)
    yield "mixed-ends", mixed if mixed != data else data + b"\r\r\n\n"
    if fmt in ("html", "htm", "xhtml", "xml"):
        missing, n = re.subn(rb"</[^>]+>", b"", data, count=1)
        broken = missing if n else b"<open>" + data
    elif fmt in ("json", "jsonl", "rtf"):
        broken = re.sub(rb"[\]}]", b"", data, count=1)
    elif fmt in ("md", "markdown"):
        broken = b"\x60\x60\x60\n" + data
    else:
        broken = b'"' + data
    yield "unclosed", broken if broken != data else b"[" + data
    # The final element, record terminator or EOF marker was never written.
    tail = data.rstrip()
    at = tail.rfind(b"</") if fmt in ("html", "htm", "xml", "xhtml") else -1
    if fmt == "dxf" and tail.endswith(b"EOF"):
        at = len(tail) - 3
    yield "no-end", tail[:at] if at >= 0 or tail == data or fmt in ("rtf", "json", "jsonl") else tail


def repack(parts, name, content=None, duplicate=False):
    # ZipInfo's fixed epoch also makes the bytes reproducible across runs.
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for part, raw in parts.items():
            if part == name and not duplicate:
                if content is None:
                    continue
                raw = content
            method = zipfile.ZIP_STORED if part == "mimetype" else zipfile.ZIP_DEFLATED
            z.writestr(zipfile.ZipInfo(part), raw, method)
        if duplicate:
            with warnings.catch_warnings():
                warnings.filterwarnings("ignore", "Duplicate name", UserWarning)
                z.writestr(zipfile.ZipInfo(name), content, zipfile.ZIP_DEFLATED)
    return out.getvalue()


def relation(parts, fmt):
    # OOXML points at a document part, ODF lists the streams in its
    # manifest, EPUB lists its resources in the package document.
    if fmt == "epub":
        names, key = [p for p in parts if p.endswith(".opf")], b"href"
    elif fmt in ("odp", "ods", "odt"):
        names, key = ["META-INF/manifest.xml"], b"full-path"
    else:
        names, key = [p for p in parts if p.endswith(".rels")], b"Target"
        names.sort(key=lambda p: p != "_rels/.rels")
    pattern = re.compile(rb"\b" + key + rb"""\s*=\s*["']([^"']+)["']""")
    fallback = None
    for name in names:
        xml = parts.get(name, b"")
        for m in pattern.finditer(xml):
            if m[1].endswith(b"/") or b":" in m[1]:
                continue
            value = (name, xml[: m.start(1)] + b"absent-part.xml" + xml[m.end(1) :])
            if m[1].endswith(
                (b"document.xml", b"workbook.xml", b"presentation.xml", b"content.xml", b".xhtml")
            ):
                return value
            fallback = value
    return fallback


def package_copies(data, fmt, rng):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        infos = z.infolist()
        if len(infos) > 16384 or sum(i.file_size for i in infos) > 128 << 20:
            raise ValueError("package too large to rewrite")
        parts = {i.filename: z.read(i) for i in infos}
        names = [p for p in parts if re.fullmatch(MAIN.get(fmt, "content[.]xml"), p, re.IGNORECASE)]
        if not names:
            raise ValueError("no content part")
        name = max(names, key=lambda n: len(parts[n]))
        xml = parts[name]
        # Corrupt the directory's lengths, leaving the local record alone.
        at = z.start_dir
        for info in infos:
            if info.filename == name:
                break
            at += 46 + sum(struct.unpack_from("<HHH", data, at + 28))
        wrong = bytearray(data)
        struct.pack_into("<II", wrong, at + 20, info.compress_size // 2, info.file_size + 1)
    yield "bad-sizes", bytes(wrong)
    yield "missing-part", repack(parts, name)
    half = xml[: len(xml) // 2]
    yield "cut-part", repack(parts, name, half)
    yield "not-xml", repack(parts, name, b"\x00\xff\x00")
    yield "duplicate", repack(parts, name, half, duplicate=True)
    target = relation(parts, fmt)
    if target:
        yield "bad-link", repack(parts, *target)
    attributes = re.compile(rb"""\s(?!xmlns)([\w.:-]+)\s*=\s*["']([^"']+)["']""")
    # Reservoir sample, so a large sheet does not need one object per cell.
    chosen = None
    for i, m in enumerate(attributes.finditer(xml, 0, 3_000_000), 1):
        if not rng.randrange(i):
            chosen = m
    if chosen:
        value = rng.choice([b"", b"-1", b"1.5e400", b"99999999999", b"x"])
        changed = xml[: chosen.start(2)] + value + xml[chosen.end(2) :]
        yield "bad-value", repack(parts, name, changed)


def copies(data, fmt, seed=SEED):
    rng = random.Random(str(seed).encode() + hashlib.sha256(data).digest())
    size = len(data)
    yield "good", fmt, data
    for pct in (10, 50, 90, 99):
        yield f"cut-{pct}", fmt, data[: size * pct // 100]
    yield "tail-100", fmt, data[:-100]
    for n in (512, 4096):
        width = min(n, size)
        start = rng.randrange(size - width + 1)
        for kind, bad in [("zero", bytes(width)), ("noise", rng.randbytes(width))]:
            yield f"{kind}-{n}", fmt, data[:start] + bad + data[start + width :]
    for n in (1, 10, 100):
        buf = bytearray(data)
        for at in rng.sample(range(size), min(n, size)):
            buf[at] ^= rng.randrange(1, 256)
        yield f"change-{n}", fmt, bytes(buf)
    wrong = {"pdf": "docx", "html": "xls", "htm": "xls", "csv": "xlsx"}.get(fmt, "pdf")
    yield "renamed", wrong, data
    yield "empty", fmt, b""
    yield "one-byte", fmt, data[:1] or b"\x00"
    if fmt in TEXT and not data.startswith(b"AutoCAD Binary DXF"):
        for kind, raw in text_copies(data, fmt):
            yield kind, fmt, raw
    if fmt in PACKAGES:
        for kind, raw in package_copies(data, fmt, rng):
            yield kind, fmt, raw
