"""The same content in another wrapping, on files that other projects published.

rewrap.py ROOT SUITE [--per-format N]      SUITE is foreign/open with an agree-*.jsonl, as for damage_cases.py
rewrap.py ROOT --tag TAG                   after all.sh: per rule and engine, the copies whose text changed, and how

Every rule changes only how the content is written, and the standard named at the rule says that the meaning stays.
So one engine must give the same text for both files (mode "text"), or the same words in the same order (mode "words")
where the rule also changes something that a reader may show, such as bookmarks. No expected text is needed.
A rule is left out for a file when it cannot be applied with certainty: after each change of XML or HTML the elements,
attributes and texts are compared with those of the original. Nothing is changed by guess.
"""

from __future__ import annotations

import argparse
import base64
import email
import email.policy
import io
import json
import quopri
import re
import sys
import tempfile
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

from lxml import etree, html

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, damage_cases, isolate, run, samples, wrap

OPC = {"docx", "docm", "dotx", "xlsx", "xlsm", "pptx", "pptm", "ppsx", "potx", "xltx"}
ODF = {"odt", "ods", "odp"}
UNPACKED = 60_000_000


# ZIP. Every rule keeps the bytes of every part.


def zipped(parts, write=None, comment=b"", folders=()):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as z:
        z.comment = comment
        for name in folders:
            z.writestr(zipfile.ZipInfo(name), b"")
        for name, data in parts.items():
            info = zipfile.ZipInfo(name)
            info.compress_type = zipfile.ZIP_STORED if name == "mimetype" else zipfile.ZIP_DEFLATED
            if write and name != "mimetype":
                write(z, info, data)
            else:
                z.writestr(info, data)
    return out.getvalue()


def comment(parts):
    """ZIP APPNOTE 4.3.16 permits a comment at the end of the file."""
    return zipped(parts, comment=b"Written again for a test")


def folders(parts):
    """ZIP entries whose name ends in a slash are folders, not parts (ECMA-376 Part 2, 7.3.4)."""
    names = {name.rsplit("/", 1)[0] + "/" for name in parts if "/" in name}
    if "mimetype" in parts:
        return None  # ODF: mimetype comes first.
    return zipped(parts, folders=sorted(names))


def zip64(parts):
    """ZIP APPNOTE 4.5.3 permits sizes in the ZIP64 field. Writers that stream use it for parts of any size."""

    def write(z, info, data):
        with z.open(info, "w", force_zip64=True) as stream:
            stream.write(data)

    return zipped(parts, write)


# XML, in every part of the package that the rule can change with certainty.


def mentioned(raw, prefix):
    """Whether an attribute value uses the prefix: mc:Ignorable, Requires, xsi:type, formulas of ODF."""
    p = re.escape(prefix.encode())
    return re.search(rb"""=\s*["'](?:[^"'<>]*\s)?""" + p + rb"""(?:[:\s"'])""", raw)


def prefixes(raw):
    """Namespaces in XML 1.0, 2.1: a name is its namespace and local name. Prefixes that a value uses are kept."""
    for i, prefix in enumerate(wrap.parse(raw).nsmap):
        new = f"alias{i}".encode()
        if prefix is None:
            raw = re.sub(rb"(<[^<>]*?\s)xmlns=", rb"\1xmlns:" + new + b"=", raw)
            raw = re.sub(rb"(</?)([a-zA-Z_][\w.-]*)(?=[\s/>])", rb"\1" + new + rb":\2", raw)
        elif not mentioned(raw, prefix):
            old = re.escape(prefix.encode())
            raw = raw.replace(b"xmlns:" + prefix.encode() + b"=", b"xmlns:" + new + b"=")
            raw = re.sub(rb"(</?|\s)" + old + rb":", rb"\1" + new + b":", raw)
    return raw


def escaped(raw):
    """Capital letters of the text as character references, existing references kept."""

    def letters(m):
        return re.sub(rb"&[^;]*;|[A-Z]", lambda c: c[0] if c[0][:1] == b"&" else b"&#x%X;" % c[0][0], m[0])

    return re.sub(rb">[^<>]+<", letters, raw)


def entities(raw):
    """XML 1.0, 4.1: a numeric character reference is the character."""
    return escaped(raw)


def line_ends(raw):
    """XML 1.0, 2.11: CR LF is read as LF."""
    return wrap.line_ends(raw.replace(b"\r\n", b"\n"))


XML_RULES = (prefixes, wrap.attributes, entities, wrap.utf16, wrap.cdata, line_ends)


def package(data, fmt):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        infos = z.infolist()
        if sum(i.file_size for i in infos) > UNPACKED or len({i.filename for i in infos}) < len(infos):
            return
        parts = {i.filename: z.read(i) for i in infos if not i.filename.endswith("/")}
    rules = [wrap.stored, wrap.reordered, comment, folders, zip64]
    if fmt in OPC:
        rules.append(wrap.descriptors)
        if b'Extension="xml"' in parts.get("[Content_Types].xml", b""):
            rules.append(wrap.unrelated)
    for rule in rules:
        yield rule.__name__, rule(parts), "text"
    before = {}
    for name, raw in parts.items():
        if name.endswith((".xml", ".rels")):
            try:
                before[name] = wrap.infoset(raw)
            except (etree.XMLSyntaxError, ValueError):
                pass
    for rule in XML_RULES:
        changed = {}
        for name, meaning in before.items():
            if rule is not wrap.utf16 and parts[name][:2] in (b"\xff\xfe", b"\xfe\xff"):
                continue
            try:
                new = rule(parts[name])
                if new != parts[name] and wrap.infoset(new) == meaning:
                    changed[name] = new
            except (etree.XMLSyntaxError, ValueError):
                pass
        if changed:
            yield rule.__name__, samples.archive({**parts, **changed}), "text"


# PDF, written again by qpdf, only for files in which qpdf finds no fault.


def pdf(data, _fmt):
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        (work / "source.pdf").write_bytes(data)

        def qpdf(*args):
            isolate.transform(work, "qpdf", *args)

        try:
            qpdf("--check", "source.pdf")
            for key, source, option in (
                ("objects", "source", "--object-streams=generate"),
                ("plain", "objects", "--object-streams=disable"),
                ("linear", "source", "--linearize"),
                ("decoded", "source", "--stream-data=uncompress"),
            ):
                qpdf(source + ".pdf", "--deterministic-id", option, key + ".pdf")
                yield key, (work / (key + ".pdf")).read_bytes(), "text"
            yield "update", update((work / "plain.pdf").read_bytes()), "text"
            qpdf("source.pdf", "--split-pages", "page-%d.pdf")
            pages = sorted(work.glob("page-*.pdf"))
            decoded = (work / "decoded.pdf").read_bytes()
            # Parting the pages leaves out the structure tree, outlines and forms: only files without them.
            if 1 < len(pages) <= 60 and not re.search(rb"/StructTreeRoot|/AcroForm|/Outlines", decoded):
                qpdf("--empty", "--deterministic-id", "--pages", *(p.name for p in pages), "--", "joined.pdf")
                yield "split-join", (work / "joined.pdf").read_bytes(), "words"
        except RuntimeError as exc:
            print("pdf", cases.sha(data)[:12], "left out:", str(exc)[:90])


def update(plain):
    """ISO 32000-1, 7.5.6: an incremental update, here one that changes no object."""
    trailer = re.search(rb"trailer\s*<<(.*?)>>\s*startxref\s+(\d+)\s+%%EOF\s*$", plain, re.DOTALL)
    if not trailer:
        return None
    keys = b" ".join(re.findall(rb"/(?:Size\s+\d+|Root\s+\d+\s+\d+\s+R|Info\s+\d+\s+\d+\s+R)", trailer[1]))
    return plain + b"xref\n0 0\ntrailer\n<<%b/Prev %b>>\nstartxref\n%d\n%%%%EOF\n" % (
        keys,
        trailer[2],
        len(plain),
    )


# Text formats.


def plain(data):
    """The text of a UTF-8 file without a mark, else None."""
    if data[:3] == b"\xef\xbb\xbf" or b"\0" in data:
        return None
    try:
        return data.decode()
    except UnicodeDecodeError:
        return None


def encodings(data, fmt):
    """Unicode 23.8: the mark at the start is no text. HTML 13.2.3.2: it wins over every other declaration."""
    text = plain(data)
    if text is None:
        return
    yield "utf8-bom", b"\xef\xbb\xbf" + data, "text"
    yield "utf16", text.encode("utf-16"), "text"
    if "\r" not in text:
        # HTML 13.2.3.5 reads CR LF as LF. For plain text and tables the words must stay.
        yield "crlf", text.replace("\n", "\r\n").encode(), "text" if "htm" in fmt else "words"


def table(data, fmt):
    yield from encodings(data, fmt)
    text = plain(data)
    if fmt == "csv" and text and '"' not in text and "," in text and "\r" not in text:
        # RFC 4180, 2.5: every field may stand in quotes.
        lines = ['"' + line.replace(",", '","') + '"' if line else "" for line in text.split("\n")]
        yield "quote-all", "\n".join(lines).encode(), "text"


def meaning(raw):
    root = html.document_fromstring(raw)
    return [(e.tag, sorted(e.attrib.items()), e.text, e.tail) for e in root.iter()]


def page(data, fmt):
    yield from encodings(data, fmt)
    if plain(data) is None or re.search(
        rb"<(?:textarea|xmp|plaintext|noscript|template|svg|math)\b|<!\[CDATA", data, re.IGNORECASE
    ):
        return
    # Scripts, styles, comments and the title are kept as they are.
    kept = re.compile(rb"(<!--.*?-->|<(script|style|title)\b.*?</\2\s*>)", re.DOTALL | re.IGNORECASE)
    rules = {"entities": escaped}
    if fmt != "xhtml" and b"<?xml" not in data[:100]:
        # HTML 13.1.2: names of elements are the same in capital letters.
        rules["tags"] = lambda raw: re.sub(rb"</?[a-z][a-z0-9]*(?=[\s/>])", lambda m: m[0].upper(), raw)
    for key, rule in rules.items():
        pieces, at = [], 0
        for m in kept.finditer(data):
            pieces += [rule(data[at : m.start()]), m[0]]
            at = m.end()
        new = b"".join(pieces) + rule(data[at:])
        try:
            if new != data and meaning(new) == meaning(data):
                yield key, new, "text"
        except (etree.ParserError, ValueError):
            pass


def mail(data, _fmt):
    """RFC 2045, 6: the transfer encoding is no part of the content."""
    policy = email.policy.compat32
    first = email.message_from_bytes(data, policy=policy)
    if first.defects:
        return

    def leaves(message):
        return [
            (p.get_content_type(), p.get_payload(decode=True)) for p in message.walk() if not p.is_multipart()
        ]

    for key, encode in (("base64", base64.encodebytes), ("quoted", lambda raw: quopri.encodestring(raw))):
        message = email.message_from_bytes(data, policy=policy)
        for part in message.walk():
            if part.is_multipart() or part.get_content_maintype() != "text":
                continue
            payload = part.get_payload(decode=True)
            del part["Content-Transfer-Encoding"]
            part["Content-Transfer-Encoding"] = "base64" if key == "base64" else "quoted-printable"
            part.set_payload(encode(payload).decode("ascii"))
        try:
            new = message.as_bytes(policy=policy.clone(max_line_length=None))
        except (UnicodeError, KeyError, ValueError):
            continue
        if leaves(email.message_from_bytes(new, policy=policy)) == leaves(first):
            yield key, new, "text"


ASIDE = {
    b"fonttbl",
    b"colortbl",
    b"stylesheet",
    b"info",
    b"pict",
    b"objdata",
    b"listtable",
    b"object",
    b"shppict",
    b"nonshppict",
    b"themedata",
    b"datastore",
    b"field",
    b"fldinst",
    b"listtext",
    b"pntext",
}


def rtf(data, _fmt):
    """RTF 1.9.1: a letter may be written as its code, and line ends in the source are no text."""
    if b"\\bin" in data or not data.startswith(b"{\\rtf"):
        return
    token = re.compile(rb"\\'[0-9a-fA-F]{2}|\\[a-zA-Z]+(?:-?\d+)? ?|\\[^a-zA-Z]|[{}]|[^\\{}]+", re.DOTALL)
    hexed, broken, aside = [], [], [False]
    for m in token.finditer(data):
        t = m[0]
        if t == b"{":
            aside.append(aside[-1])
        elif t == b"}":
            if len(aside) > 1:
                aside.pop()
        elif t == b"\\*" or t[:1] == b"\\" and t[1:].strip().rstrip(b"-0123456789") in ASIDE:
            aside[-1] = True
        text = t[:1] not in b"\\{}" and not aside[-1]
        hexed.append(re.sub(rb"[A-Z]", lambda c: b"\\'%02x" % c[0][0], t) if text else t)
        broken.append(re.sub(rb" ", b" \r\n", t) if text else t)
    for key, new in (("hex", b"".join(hexed)), ("breaks", b"".join(broken))):
        if new != data:
            yield key, new, "text"


def drawing(data, _fmt):
    """ASCII DXF is read by lines. Their ends are not fixed."""
    if b"\0" in data or data[:22].startswith(b"AutoCAD Binary DXF"):
        return
    lf = data.replace(b"\r\n", b"\n")
    if b"\r" not in lf:
        yield "line-ends", lf if lf != data else data.replace(b"\n", b"\r\n"), "text"


RULES = {
    **dict.fromkeys(OPC | ODF, package),
    "pdf": pdf,
    "txt": encodings,
    "md": encodings,
    "csv": table,
    "tsv": table,
    "html": page,
    "htm": page,
    "xhtml": page,
    "eml": mail,
    "rtf": rtf,
    "dxf": drawing,
}


def generate(root, suite, count):
    for fmt, files in damage_cases.from_suite(suite, count, RULES):
        for project, raw in files:

            def item(kind, data, mode="text", project=project, fmt=fmt, raw=raw):
                return cases.case(root, "wrap", project, fmt, raw, kind, data, mode=mode)

            yield item("good", raw)
            copies = RULES[fmt](raw, fmt)
            while True:
                try:
                    kind, data, mode = next(copies)
                except StopIteration:
                    break
                except (zipfile.BadZipFile, NotImplementedError, RuntimeError, KeyError, EOFError) as exc:
                    print(fmt, cases.sha(raw)[:12], "left out:", str(exc)[:90])
                    break
                if data is not None and data != raw and len(data) < cases.MAX_INPUT:
                    yield item(kind, data, mode)


def cause(row):
    """One word for how a copy differs from the intact file in the reading of the same engine."""
    if row["status"] in run.FATAL:
        return "ended"
    if row["status"] not in run.READ:
        return "refused"
    if row["kept"] < row["expected"]:
        return "loses"
    if row["novel"]:
        return "adds"
    return "order" if not row["same_words"] else "layout"


GROUPS = {
    "ZIP container": {"stored", "reordered", "folders", "comment", "zip64", "descriptors", "unrelated"},
    "XML prefixes": {"prefixes"},
    "XML in UTF-16": {"utf16"},
    "XML references, CDATA": {"entities", "cdata"},
    "XML attribute order, line ends": {"attributes", "line_ends"},
}


def group(row):
    """The rows of the short table: the rules of packages by kind, the others by format."""
    if row["format"] in OPC | ODF:
        return next(name for name, kinds in GROUPS.items() if row["kind"] in kinds)
    if row["format"] == "pdf":
        return "PDF pages parted and joined" if row["kind"] == "split-join" else "PDF written again"
    return {"eml": "mail transfer encodings", "rtf": "RTF letters as codes, line breaks"}.get(
        row["format"], "text: mark, UTF-16, CR LF, quotes, references, tags"
    )


def table(root, tags, short=False, known=frozenset()):
    """Markdown: per rule (or group of rules) and engine, changed copies / copies, and the causes.

    TAGS is TAG or TAG+TAG:ENGINE,...: the readings of a later tag take the place of those of its engines. Copies of
    the files in KNOWN are left out, as in report.py.
    """
    counts, changed = defaultdict(Counter), defaultdict(lambda: defaultdict(Counter))
    readings = {}
    for spec in tags.split("+"):
        tag, *only = spec.split(":")
        found = defaultdict(list)
        for path in sorted((root / f"reads-{tag}").glob("*.jsonl")):
            for row in cases.load(path):
                if (
                    (not only or row["engine"] in only[0].split(","))
                    and row.get("repeat", 0) == 0
                    and row.get("threads", 1) == 1
                ):
                    found[row["engine"]].append(row)
        readings.update(found)
    for row in (r for got in readings.values() for r in got):
        if (
            row["kind"] == "good"
            or "same_text" not in row
            or row["status"] == "unsupported"
            or row["doc"] in known
        ):
            continue
        key = group(row) if short else row["kind"]
        counts[key][row["engine"]] += 1
        if not row["same_" + row["mode"]]:
            changed[key][row["engine"]][cause(row)] += 1
    engines = [e for e in run.VERSIONS if any(e in c for c in counts.values())]
    lines = ["| rule | " + " | ".join(engines) + " |", "|---|" + "---|" * len(engines)]
    total, causes = Counter(), defaultdict(Counter)
    for kind in (
        sorted(counts)
        if not short
        else [
            k
            for k in [
                *GROUPS,
                "PDF written again",
                "PDF pages parted and joined",
                "text: mark, UTF-16, CR LF, quotes, references, tags",
                "mail transfer encodings",
                "RTF letters as codes, line breaks",
            ]
            if k in counts
        ]
    ):
        cells = []
        for e in engines:
            n, bad = counts[kind][e], changed[kind][e]
            total[e, "n"] += n
            total[e, "bad"] += sum(bad.values())
            causes[e].update(bad)
            cells.append(
                "–"
                if not n
                else f"{sum(bad.values())}/{n}"
                + (" " + ", ".join(f"{k} {v}" for k, v in bad.most_common()) if bad else "")
            )
        lines.append(f"| {kind} | " + " | ".join(cells) + " |")
    lines.append(
        "| all | "
        + " | ".join(
            f"**{total[e, 'bad']}/{total[e, 'n']}** "
            + ", ".join(f"{k} {v}" for k, v in causes[e].most_common())
            for e in engines
        )
        + " |"
    )
    print("\n".join(lines))


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("suite", type=Path, nargs="?")
    p.add_argument(
        "--per-format", type=int, default=20, help="originals for each format, three times as many PDF files"
    )
    p.add_argument("--tag", help="TAG, or TAG+TAG:ENGINE,... where the later readings of these engines count")
    p.add_argument("--short", action="store_true", help="groups of rules instead of every rule")
    p.add_argument("--known", type=Path, help="known.json of outside.py: copies of these files are left out")
    args = p.parse_args()
    if args.tag:
        known = set(json.loads(args.known.read_text())) if args.known else set()
        return table(args.root, args.tag, args.short, known)
    cases.require_isolated()
    cases.write(args.root, generate(args.root, args.suite, args.per_format))
    rules = Counter(r["kind"] for r in cases.load(args.root / "cases.jsonl"))
    (args.root / "limits.json").write_text(
        json.dumps(
            {
                "per_format": args.per_format,
                "largest_original": 999_999,
                "rules": dict(sorted(rules.items())),
            },
            indent=1,
        )
        + "\n"
    )
    print(json.dumps(dict(sorted(rules.items()))))


if __name__ == "__main__":
    main()
