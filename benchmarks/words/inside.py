"""The words of the files that lie inside a document, read by none of the readers that we compare.

  python -I benchmarks/words/inside.py FILES OUT [JOBS]

They count neither for nor against any reader (rule 24 of claims/CONDITIONS-040.md, 24 December 2026). FILES is a
folder with FORMAT/files/SHA256[.EXT] for docx, pptx, xlsx, xlsm and pdf. OUT/words/SHA256.txt.z gets, for each
document that holds a file inside, the words of all its inner files and their names; OUT/documents.jsonl one line
each: how many inner files, of which kinds, how many of them stayed unread and why.

The files are read with LibreOffice (with Calc, Writer, Impress and Draw), poppler and olefile, without macros. Run it
where a file can do no harm: as a user of its own, without a network.

An inner file is a member of the folder "embeddings" of an Office package, a file attached to a PDF, and whatever lies
inside of these, three levels down. Its content tells its type, never its name. How it is read:

  xlsx, xlsm      every cell as the XML stores it, strings, sheet names, comments, headers, text of drawings and
                  charts; and every cell as LibreOffice shows it
  xls, xlsb       LibreOffice makes an xlsx of it, which is read like one, and shows its cells
  docx, pptx      every text node of every part
  doc, ppt, rtf   LibreOffice makes a docx or pptx of it
  pdf             pdftotext
  vsdx, vsd       the text of its pages; of a vsd LibreOffice makes a drawing first
  text, HTML, XML its text, without tags
  zip             its members, one level deeper
  OLE object      the package, file or document in it, told by its streams

A word of an inner file counts as often as the stored or the shown form holds it, whichever is more. A picture, a
sound, an equation or a control has no words to read and is not counted as unread.
"""

import collections
import csv
import hashlib
import html
import importlib.util
import io
import json
import multiprocessing
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import zipfile
import zlib
from pathlib import Path

import olefile

BASE = Path(__file__).resolve().parents[1]
DEPTH, BIG, SECONDS = 3, 300 << 20, 90
FORMATS = ("docx", "pptx", "xlsx", "xlsm", "pdf")
CSV_FILTER = "csv:Text - txt - csv (StarCalc):44,34,76,1,,1033,false,true,true,false,false,-1"  # seen.py's: every sheet, each cell as shown
PICTURE = (
    b"\x89PNG",
    b"\xff\xd8\xff",
    b"GIF8",
    b"BM",
    b"II*\x00",
    b"MM\x00*",
    b"\xd7\xcd\xc6\x9a",
    b"RIFF",
    b"ID3",
    b"\x01\x00\x00\x00",
)
TEXT_NODE = re.compile(
    rb"<(?:\w+:)?(?:t|v|f|instrText|delText|author|oddHeader|oddFooter|evenHeader|evenFooter|firstHeader|firstFooter)(?:\s[^>]*)?>([^<]*)</"
)
CELL = re.compile(rb"<(?:\w+:)?c\b((?:[^>/]|/(?!>))*)(?:/>|>(.*?)</(?:\w+:)?c>)", re.DOTALL)
ITEM = re.compile(rb"<(?:\w+:)?si\b(?:[^>/]|/(?!>))*(?:/>|>(.*?)</(?:\w+:)?si>)", re.DOTALL)
OFFICE = {
    "xlsx": (),
    "xlsb": ("xlsx",),
    "xls": ("xlsx",),
    "ods": ("xlsx",),
    "doc": ("docx",),
    "rtf": ("docx",),
    "ppt": ("pptx",),
    "vsd": ("odg",),
}  # what LibreOffice makes of each
SHEETS = ("xlsx", "xlsb", "xls", "ods")  # and the shown cells of these
STATE = {}


def words(text):
    """The words of a text, cut as every text of the count is (claims/seen.py, words)."""
    if "words" not in STATE:
        spec = importlib.util.spec_from_file_location("words_seen", BASE / "claims/seen.py")
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        STATE["words"] = module.words
    return collections.Counter(STATE["words"](text))


def convert(raw, ending, to):
    """What LibreOffice made of the file: {name: bytes}. In the first pass the file is only put down for it."""
    h = hashlib.sha256(raw).hexdigest()
    if STATE.get("collect"):
        target = Path(STATE["scratch"]) / "todo" / f"{h}.{ending}"
        if not target.exists():
            part = target.with_suffix(f".{os.getpid()}.part")
            part.write_bytes(raw)
            part.replace(target)
        return {}
    folder = Path(STATE["scratch"]) / "made" / ("csv" if to == CSV_FILTER else to) / h
    return (
        {p.name: p.read_bytes() for p in folder.iterdir() if p.stat().st_size < BIG}
        if folder.is_dir()
        else {}
    )


def batch(job):
    """One start of LibreOffice for some files: every process has a profile of its own, without macros. (files that got nothing)"""
    to, files, seconds = job
    scratch = Path(STATE["scratch"])
    work = Path(tempfile.mkdtemp(prefix="lo-", dir=scratch))
    profile = scratch / f"profile-{os.getpid()}"
    try:
        (work / "in").mkdir()
        (work / "out").mkdir()
        for f in files:
            os.link(f, work / "in" / Path(f).name)
        env = {
            **os.environ,
            "LANG": "en_US.UTF-8",
            "LC_ALL": "en_US.UTF-8",
            "HOME": str(work),
            "TMPDIR": str(work),
            "SAL_USE_VCLPLUGIN": "svp",
        }
        command = [
            "soffice",
            f"-env:UserInstallation=file://{profile}",
            "--headless",
            "--norestore",
            "--nolockcheck",
            "--convert-to",
            to,
            "--outdir",
            str(work / "out"),
        ]
        process = subprocess.Popen(
            [*command, *(str(work / "in" / Path(f).name) for f in files)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            env=env,
            start_new_session=True,
        )
        try:
            process.wait(timeout=seconds)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.wait()
            shutil.rmtree(profile, ignore_errors=True)
            if len(files) > 1:
                return to, list(files)  # each again, alone
        got = set()
        for p in (work / "out").iterdir():
            h = p.name[:64]
            into = scratch / "made" / ("csv" if to == CSV_FILTER else to) / h
            into.mkdir(parents=True, exist_ok=True)
            p.replace(into / (p.name[64:].lstrip("-.") or "x"))
            got.add(h)
        return to, [f for f in files if Path(f).name[:64] not in got] if len(files) > 1 else []
    finally:
        shutil.rmtree(work, ignore_errors=True)


def office(pool, scratch):
    """All conversions, the largest files alone, the others by sixteens; what got nothing in company is tried again alone."""
    jobs = []
    for ending, makes in OFFICE.items():
        files = sorted(Path(scratch, "todo").glob(f"*.{ending}"), key=lambda p: -p.stat().st_size)
        for to in (*makes, *((CSV_FILTER,) if ending in SHEETS else ())):
            large = [f for f in files if f.stat().st_size > 1_000_000]
            rest = files[len(large) :]
            jobs += [(to, [str(f)], SECONDS) for f in large]
            jobs += [
                (to, [str(f) for f in rest[i :: max(1, -(-len(rest) // 16))]], SECONDS)
                for i in range(max(1, -(-len(rest) // 16)))
                if rest[i:]
            ]
    alone = [(to, [f], SECONDS) for to, files in pool.imap_unordered(batch, jobs, chunksize=1) for f in files]
    for _ in pool.imap_unordered(batch, alone, chunksize=1):
        pass
    return sum(len(j[1]) for j in jobs), len(jobs), len(alone)


def nodes(raw):
    return html.unescape(b" ".join(TEXT_NODE.findall(raw)).decode("utf-8", "replace"))


def shown(raw, ending):
    """The cells of all sheets as LibreOffice shows them."""
    out = []
    for name, data in convert(raw, ending, CSV_FILTER).items():
        for row in csv.reader(io.StringIO(data.decode("utf-8", "replace"))):
            out.append(" ".join(row))
        out.append(name.rsplit(".", 1)[0])
    return words("\n".join(out))


def stored(z):
    """The cells and strings of an Excel package as its XML stores them."""
    names = z.namelist()
    strings = []
    if "xl/sharedStrings.xml" in names:
        for item in ITEM.findall(z.read("xl/sharedStrings.xml")):
            strings.append(
                html.unescape(
                    b"".join(re.findall(rb"<(?:\w+:)?t(?:\s[^>]*)?>([^<]*)</", item)).decode(
                        "utf-8", "replace"
                    )
                )
            )
    out = []
    for name in names:
        if not name.endswith(".xml") or name.startswith(
            ("xl/sharedStrings", "xl/styles", "xl/theme", "docProps", "customXml")
        ):
            continue
        raw = z.read(name)
        if re.match(r"xl/(?:work|chart|macro|dialog)?sheets/", name):
            for attrs, body in CELL.findall(raw):
                v = re.search(rb"<(?:\w+:)?v(?:\s[^>]*)?>([^<]*)</", body)
                if b't="s"' in attrs and v and v[1].strip().isdigit() and int(v[1]) < len(strings):
                    out.append(strings[int(v[1])])
                else:
                    out.append(nodes(body))
            a, b = raw.find(b"sheetData"), raw.rfind(b"sheetData>")
            raw = raw[:a] + raw[b:] if 0 <= a < b else raw
        elif name == "xl/workbook.xml":
            out += [
                html.unescape(x.decode("utf-8", "replace"))
                for x in re.findall(rb'<(?:\w+:)?sheet\b[^>]*?\sname="([^"]*)"', raw)
            ]
        out.append(nodes(raw))
    return words("\n".join(out))


def kind_of(raw):
    if raw[:4] == b"PK\x03\x04":
        try:
            names = zipfile.ZipFile(io.BytesIO(raw)).namelist()
        except (zipfile.BadZipFile, OSError):
            return "broken zip"
        for part, kind in (
            ("xl/workbook.xml", "xlsx"),
            ("xl/workbook.bin", "xlsb"),
            ("word/document.xml", "docx"),
            ("visio/", "vsdx"),
            ("ppt/", "pptx"),
            ("xl/", "xlsx"),
            ("word/", "docx"),
            ("content.xml", "odf"),
        ):
            if any(n.startswith(part) for n in names):
                return kind
        return "zip"
    if raw[:8] == b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1":
        return "ole"
    if raw[:5] == b"%PDF-":
        return "pdf"
    if raw[:5] == b"{\\rtf":
        return "rtf"
    if raw.startswith(PICTURE) or not raw.strip(b"\0 \r\n"):
        return "no words"
    head = raw[:4096]
    if b"\0" not in head and sum(c < 9 or 13 < c < 32 for c in head) == 0:
        return "text"
    return "other"


def native(data):
    """(names, the file) of a stream \\x01Ole10Native."""
    size, at = int.from_bytes(data[:4], "little"), 4
    if data[4:6] != b"\x02\x00":
        return [], data[4 : 4 + size]
    at, names = 6, []
    for _ in range(2):
        end = data.index(b"\0", at)
        names.append(data[at:end].decode("cp1252", "replace"))
        at = end + 1
    at += 4  # flags
    n = int.from_bytes(data[at : at + 4], "little")
    names.append(data[at + 4 : at + 4 + n].rstrip(b"\0").decode("cp1252", "replace"))
    at += 4 + n
    n = int.from_bytes(data[at : at + 4], "little")
    return names, data[at + 4 : at + 4 + n]


def inner(raw, kind):
    """[(name, bytes)] of the files inside an Office package or a zip."""
    out = []
    with zipfile.ZipFile(io.BytesIO(raw)) as z:
        for i in z.infolist():
            if (
                not i.is_dir()
                and i.file_size < BIG
                and (kind == "zip" or "/embeddings/" in f"/{i.filename.lower()}")
            ):
                out.append((i.filename.rsplit("/", 1)[-1], z.read(i)))
    return out


def read(raw, depth, ends):
    """The words of one inner file and of what lies inside it; `ends` counts kinds and what stays unread."""
    kind = kind_of(raw)
    found = collections.Counter()
    try:
        if kind == "ole":
            with olefile.OleFileIO(io.BytesIO(raw)) as ole:
                streams = {"/".join(x).lower(): x for x in ole.listdir()}
                take = lambda name: ole.openstream(streams[name]).read()
                if "package" in streams:
                    return read(take("package"), depth, ends)
                if "\x01ole10native" in streams:
                    names, data = native(take("\x01ole10native"))
                    found += words(" ".join(re.split(r"[\\/]", n)[-1] for n in names[:2]))
                    return found + read(data, depth, ends)
                if "embeddedodf" in streams or "package_stream" in streams:
                    return read(
                        take("embeddedodf" if "embeddedodf" in streams else "package_stream"), depth, ends
                    )
                for name, k in (
                    ("workbook", "xls"),
                    ("book", "xls"),
                    ("worddocument", "doc"),
                    ("powerpoint document", "ppt"),
                    ("visiodocument", "vsd"),
                ):
                    if name in streams:
                        kind = k
                        break
                else:
                    if "contents" in streams and take("contents")[:5] == b"%PDF-":
                        return read(take("contents"), depth, ends)
                    for name in streams:  # an object with objects of its own (think-cell)
                        if name.endswith("/package"):
                            found += read(take(name), depth, ends)
                    if any("think-cell" in x for x in streams):
                        ends["think-cell object", "UNREAD"] += 1
                    elif any(
                        "corel" in x or x.startswith(("cdr", "vgcore", "cdraw", "jnb", "gpdoc"))
                        for x in streams
                    ):
                        ends["drawing of another program", "UNREAD"] += 1
                    elif "equation native" in streams or any(
                        x.startswith("\x03") or x in ("contents", "\x01ole", "\x01compobj") for x in streams
                    ):
                        ends["picture, equation or control", "read"] += 1
                    else:
                        ends["other ole object", "UNREAD"] += 1
                    return found
        if kind in ("xlsx", "xlsb", "xls", "odf"):
            package = (
                raw
                if kind == "xlsx"
                else next(iter(convert(raw, kind if kind != "odf" else "ods", "xlsx").values()), b"")
            )
            as_stored = collections.Counter()
            if package:
                with zipfile.ZipFile(io.BytesIO(package)) as z:
                    as_stored = stored(z)
            as_shown = shown(raw, "ods" if kind == "odf" else kind)
            found += as_stored | as_shown
            ends[kind, "read" if as_shown or as_stored else "UNREAD"] += 1
            if as_stored and not as_shown and kind == "xlsx":
                ends["xlsx that LibreOffice does not show", "read as stored"] += 1
        elif kind in ("docx", "pptx", "vsdx"):
            with zipfile.ZipFile(io.BytesIO(raw)) as z:
                for name in z.namelist():
                    if name.endswith(".xml") and not name.startswith(("docProps", "customXml")):
                        part = z.read(name)
                        found += (
                            words(nodes(part))
                            if kind != "vsdx"
                            else words(
                                html.unescape(
                                    re.sub(
                                        r"<[^>]+>",
                                        " ",
                                        " ".join(
                                            re.findall(
                                                r"<Text\b.*?</Text>",
                                                part.decode("utf-8", "replace"),
                                                re.DOTALL,
                                            )
                                        ),
                                    )
                                )
                            )
                        )
            ends[kind, "read"] += 1
        elif kind in ("doc", "ppt", "rtf"):
            to = "pptx" if kind == "ppt" else "docx"
            made = next(iter(convert(raw, kind, to).values()), b"")
            if made:
                with zipfile.ZipFile(io.BytesIO(made)) as z:
                    for name in z.namelist():
                        if name.endswith(".xml") and not name.startswith(("docProps", "customXml")):
                            found += words(nodes(z.read(name)))
            ends[kind, "read" if made else "UNREAD"] += 1
        elif kind == "vsd":
            made = next(iter(convert(raw, kind, "odg").values()), b"")
            if made:
                with zipfile.ZipFile(io.BytesIO(made)) as z:
                    for name in ("content.xml", "styles.xml"):
                        text = re.sub(
                            r"</?text:(?:span|a)\b[^>]*>", "", z.read(name).decode("utf-8", "replace")
                        )
                        found += words(html.unescape(re.sub(r"<[^>]+>", " ", text)))
            ends[kind, "read" if made else "UNREAD"] += 1
        elif kind == "pdf":
            done = subprocess.run(
                ["pdftotext", "-enc", "UTF-8", "-", "-"],
                input=raw,
                capture_output=True,
                timeout=SECONDS,
                check=False,
            )
            found += words(done.stdout.decode("utf-8", "replace"))
            ends["pdf", "read" if done.returncode == 0 else "UNREAD"] += 1
        elif kind == "text":
            body = raw.decode("utf-8", "replace")
            found += words(body) | words(html.unescape(re.sub(r"<[^>]+>", " ", body)))
            ends["text", "read"] += 1
        elif kind == "no words":
            ends["picture or empty", "read"] += 1
        elif kind != "zip":
            ends[kind, "UNREAD"] += 1
        if depth < DEPTH and raw[:4] == b"PK\x03\x04" and kind not in ("broken zip", "vsdx"):
            for name, data in inner(raw, kind):
                found += words(name) + read(data, depth + 1, ends)
    except Exception as exc:  # noqa: BLE001 - an inner file that cannot be read is counted
        ends[f"{kind}: {type(exc).__name__}", "UNREAD"] += 1
    return found


def packages(job):
    """The files inside one document: [(name, bytes)]."""
    fmt, path = job
    raw = Path(path).read_bytes()
    try:
        if fmt == "pdf":
            if b"/EmbeddedFile" not in raw:
                return []
            work = Path(tempfile.mkdtemp(prefix="pdf-", dir=STATE["scratch"]))
            try:
                subprocess.run(
                    ["pdfdetach", "-saveall", "-o", str(work), str(path)],
                    capture_output=True,
                    timeout=SECONDS,
                    check=False,
                )
                return [
                    (p.name, p.read_bytes())
                    for p in sorted(work.iterdir())
                    if p.is_file() and p.stat().st_size < BIG
                ]
            finally:
                shutil.rmtree(work, ignore_errors=True)
        return inner(raw, fmt)
    except Exception:  # noqa: BLE001 - a document that is broken itself holds nothing that anybody could take out
        return []


def take(job):
    """Stage 1: the inner files of a document, each stored once by its hash."""
    fmt, path = job
    out = []
    for name, data in packages(job):
        h = hashlib.sha256(data).hexdigest()
        to = Path(STATE["scratch"]) / "taken" / h
        if not to.exists():
            part = to.with_suffix(f".{os.getpid()}")
            part.write_bytes(data)
            part.replace(to)
        out.append((name, h))
    return fmt, Path(path).name.split(".")[0], out


def one(h):
    ends = collections.Counter()
    found = read((Path(STATE["scratch"]) / "taken" / h).read_bytes(), 1, ends)
    return h, found, ends


def collect(h):
    """First pass: put down for LibreOffice what lies in the inner file, however deep."""
    STATE["collect"] = True
    try:
        one(h)
    finally:
        STATE["collect"] = False


def start(scratch):
    STATE.update(scratch=scratch)
    os.umask(0o077)


def main():
    files, out, jobs = Path(sys.argv[1]), Path(sys.argv[2]), int(sys.argv[3]) if len(sys.argv) > 3 else 4
    out.mkdir(parents=True, exist_ok=True)
    (out / "words").mkdir(exist_ok=True)
    scratch = tempfile.mkdtemp(prefix="inside-", dir=out)
    for name in ("taken", "todo", "made"):
        (Path(scratch) / name).mkdir()
    start(scratch)
    begun = time.time()
    documents = [
        (f, str(p))
        for f in FORMATS
        if (files / f / "files").is_dir()
        for p in sorted((files / f / "files").iterdir())
    ]
    held = []
    with multiprocessing.get_context("spawn").Pool(jobs, initializer=start, initargs=(scratch,)) as pool:
        for fmt, sha, inside in pool.imap_unordered(take, documents, chunksize=16):
            if inside:
                held.append((fmt, sha, inside))
        hashes = {h for _, _, inside in held for _, h in inside}
        order = sorted(hashes, key=lambda h: -(Path(scratch) / "taken" / h).stat().st_size)
        print(
            f"{time.time() - begun:.0f} s: {len(documents)} documents, {len(held)} hold files inside, {sum(len(x[2]) for x in held)} inner files, {len(hashes)} different",
            flush=True,
        )
        for _ in pool.imap_unordered(collect, order, chunksize=1):
            pass
        print(
            f"{time.time() - begun:.0f} s: {sum(1 for _ in Path(scratch, 'todo').iterdir())} files for LibreOffice",
            flush=True,
        )
        n, starts, alone = office(pool, scratch)
        print(
            f"{time.time() - begun:.0f} s: {n} conversions in {starts} starts, {alone} files again alone",
            flush=True,
        )
        read_as = {}
        for n, (h, found, ends) in enumerate(pool.imap_unordered(one, order, chunksize=1), 1):
            read_as[h] = found, ends
            if n % 500 == 0 or n in (50, 200) or n == len(order):
                print(f"{time.time() - begun:.0f} s: {n} read", flush=True)
    total, unread, by = collections.Counter(), collections.Counter(), collections.Counter()
    with (out / "documents.jsonl").open("w", encoding="utf-8") as f:
        for fmt, sha, inside in held:
            every, ends = collections.Counter(), collections.Counter()
            for name, h in inside:
                every += read_as[h][0] + words(name)
                ends += read_as[h][1]
            by[fmt] += 1
            for (kind, state), n in ends.items():
                total[kind, state] += n
                unread[fmt] += n if state == "UNREAD" else 0
            text = " ".join(w for w, n in sorted(every.items()) for _ in range(n))
            (out / "words" / f"{sha}.txt.z").write_bytes(zlib.compress(text.encode(), 6))
            f.write(
                json.dumps(
                    {
                        "sha256": sha,
                        "format": fmt,
                        "inner files": len(inside),
                        "words": every.total(),
                        "ends": {f"{k}|{s}": n for (k, s), n in ends.items()},
                    }
                )
                + "\n"
            )
    shutil.rmtree(scratch, ignore_errors=True)
    print(f"{time.time() - begun:.0f} s; documents by format {dict(by)}")
    print("inner files by kind:", {f"{k} {s}": n for (k, s), n in total.most_common()})
    print("unread, by format of the document:", dict(unread))


if __name__ == "__main__":
    main()
