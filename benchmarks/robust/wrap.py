"""Generate equivalent serializations. All originals here are synthetic and contain no links or macros."""

from __future__ import annotations

import argparse
import csv
import io
import re
import sys
import tempfile
import zipfile
from pathlib import Path

from lxml import etree

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, isolate, samples


def stored(parts):
    """ZIP APPNOTE 4.4.5 permits stored entries. The part bytes must match."""
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, data in parts.items():
            z.writestr(zipfile.ZipInfo(name), data)
    return out.getvalue()


def reordered(parts):
    """OPC resolves part URIs by name. ODF 1.2 Part 3 §3.3 requires mimetype first."""
    # mimetype first, then the other parts in reverse order.
    names = [name for name in parts if name == "mimetype"] + [
        name for name in reversed(parts) if name != "mimetype"
    ]
    return samples.archive({key: parts[key] for key in names})


def descriptors(parts):
    """ZIP APPNOTE 4.3.9 permits streaming sizes (flag bit 3). Leave ODF mimetype untouched."""

    class Pipe(io.BytesIO):
        def seek(self, *args):
            raise io.UnsupportedOperation

    out = Pipe()
    with zipfile.ZipFile(out, "w") as z:
        for name, data in parts.items():
            z.writestr(zipfile.ZipInfo(name), data, zipfile.ZIP_DEFLATED)
    return out.getvalue()


def unrelated(parts):
    """OPC document traversal follows relationships. An unreferenced XML part has no body text."""
    return samples.archive({**parts, "extras/notes.xml": b"<x>Unrelated payload</x>"})


def parse(raw):
    parser = etree.XMLParser(resolve_entities=False, no_network=True, load_dtd=False)
    root = etree.fromstring(raw, parser=parser)
    if root.getroottree().docinfo.doctype:
        raise ValueError("DTD is outside the XML rule")
    return root


def infoset(raw):
    return [(e.tag, sorted(e.attrib.items()), e.text, e.tail) for e in parse(raw).iter()]


def prefixes(raw):
    """Namespaces in XML §2.1 identifies a name by namespace URI and local name."""
    root = parse(raw)
    for i, prefix in enumerate(root.nsmap):
        new = f"alias{i}".encode()
        if prefix:
            old = prefix.encode()
            raw = raw.replace(b"xmlns:" + old + b"=", b"xmlns:" + new + b"=")
            raw = re.sub(rb"(<\/?|\s)" + re.escape(old) + rb":", rb"\1" + new + b":", raw)
        else:
            raw = raw.replace(b"xmlns=", b"xmlns:" + new + b"=")
            raw = re.sub(rb"(<\/?)([a-zA-Z_][\w.-]*)(?=[\s/>])", rb"\1" + new + rb":\2", raw)
    return raw


def attributes(raw):
    """XML 1.0 §3.1 makes attribute order insignificant."""
    root = parse(raw)
    for element in root.iter():
        pairs = list(element.attrib.items())
        element.attrib.clear()
        element.attrib.update(dict(reversed(pairs)))
    return etree.tostring(root, encoding="UTF-8")


def entities(raw):
    """XML 1.0 §4.1 numeric character references denote the corresponding character."""
    return re.sub(
        rb">([^<>]+)<",
        lambda m: b">" + re.sub(rb"[A-Z]", lambda letter: f"&#x{letter[0][0]:X};".encode(), m[1]) + b"<",
        raw,
    )


def utf16(raw):
    """XML 1.0 §4.3.3 requires support for UTF-16 with a byte order mark."""
    return etree.tostring(parse(raw), encoding="UTF-16", xml_declaration=True)


def cdata(raw):
    """XML 1.0 §2.7 permits CDATA for literal character data."""
    root = parse(raw)
    for element in root.iter():
        if element.text and element.text.strip():
            element.text = etree.CDATA(element.text)
    return etree.tostring(root, encoding="UTF-8")


def line_ends(raw):
    """XML 1.0 §2.11 normalizes CRLF or CR to LF. A prolog separator is not body text."""
    body = re.sub(rb"^<\?xml.*?\?>\s*", b"", raw, count=1)
    return b'<?xml version="1.0" encoding="UTF-8"?>\r\n' + body.replace(b"\n", b"\r\n")


XML_RULES = (prefixes, attributes, entities, utf16, cdata, line_ends)
MAIN = {
    "docx": "word/document.xml",
    "xlsx": "xl/worksheets/sheet1.xml",
    "pptx": "ppt/slides/slide1.xml",
    "odt": "content.xml",
    "ods": "content.xml",
    "odp": "content.xml",
}


def xml_variants(raw):
    expected = infoset(raw)
    for rule in XML_RULES:
        changed = rule(raw)
        if infoset(changed) != expected:
            raise ValueError(f"{rule.__name__} changed XML semantics")
        if changed != raw:
            yield rule.__name__, changed


def package_variants(fmt, data):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        parts = {name: z.read(name) for name in z.namelist()}
    rules = [stored, reordered]
    if "mimetype" not in parts:
        rules.extend((descriptors, unrelated))
    for rule in rules:
        yield rule.__name__, rule(parts)
    name = MAIN[fmt]
    for key, changed in xml_variants(parts[name]):
        yield key, samples.archive({**parts, name: changed})


def csv_variants():
    """RFC 4180 §2 allows quoted fields. Other dialects and charsets are detection probes."""
    yield "quote-all", samples.csv_data(quoting=csv.QUOTE_ALL)
    yield "semicolon", samples.csv_data(delimiter=";")
    yield "tab", samples.csv_data(delimiter="\t")
    yield "utf16", samples.csv_data(encoding="utf-16")
    yield "utf8-bom", samples.csv_data(encoding="utf-8-sig")
    yield "lf", samples.csv_data(end="\n")


def dxf_variants():
    """ASCII DXF group codes are line-oriented. Permuting independent empty sections tests tolerance."""
    yield "crlf", samples.dxf(end="\r\n")
    yield "sections", samples.dxf(order=("HEADER", "BLOCKS", "TABLES", "ENTITIES"))


def pdf_variants(data):
    """ISO 32000-1 §§7.4, 7.5 and Annex F change storage. Preserve the ordered page content."""
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        (work / "source.pdf").write_bytes(data)
        for key, option in [
            ("objects", "--object-streams=generate"),
            ("plain", "--object-streams=disable"),
            ("linear", "--linearize"),
            ("flate", "--stream-data=compress"),
            ("decoded", "--stream-data=uncompress"),
        ]:
            source = "objects.pdf" if key in ("plain", "decoded") else "source.pdf"
            isolate.transform(work, "qpdf", source, "--deterministic-id", option, key + ".pdf")
            yield key, (work / (key + ".pdf")).read_bytes()
        isolate.transform(work, "qpdf", "source.pdf", "--split-pages", "page-%d.pdf")
        pages = sorted(work.glob("page-*.pdf"))
        if len(pages) != 5:
            raise ValueError("did not split all five pages")
        isolate.transform(
            work,
            "qpdf",
            "--empty",
            "--deterministic-id",
            "--pages",
            *(p.name for p in pages),
            "--",
            "joined.pdf",
        )
        yield "split-join", (work / "joined.pdf").read_bytes()


def office_variants(data):
    """Simple paragraphs can cross the Writer text filters. Compare ordered words and ignore layout."""
    with tempfile.TemporaryDirectory() as folder:
        work = Path(folder)
        (work / "source.docx").write_bytes(data)
        for fmt in ("odt", "doc", "rtf"):
            opts = ["--headless", "--norestore", "--convert-to"]
            isolate.transform(work, "soffice", *opts, fmt, "source.docx")
            other = work / ("other." + fmt)
            (work / ("source." + fmt)).rename(other)
            yield fmt, fmt, other.read_bytes()
            isolate.transform(work, "soffice", *opts, "docx", other.name)
            yield fmt + "-back", "docx", (work / "other.docx").read_bytes()
            (work / "other.docx").unlink()


def generate(root, *, external=True):
    for fmt, raw in samples.originals():

        def item(kind, data, ext=None, mode="text", fmt=fmt, raw=raw):
            return cases.case(root, "wrap", "synthetic", fmt, raw, kind, data, ext=ext, mode=mode)

        yield item("good", raw)
        if fmt in MAIN:
            variants = package_variants(fmt, raw)
        elif fmt == "xml":
            variants = xml_variants(raw)
        elif fmt == "csv":
            variants = csv_variants()
        elif fmt == "dxf":
            variants = dxf_variants()
        elif fmt == "pdf" and external:
            variants = pdf_variants(raw)
        else:
            continue
        for key, data in variants:
            mode = "text"
            if fmt == "xml" or (fmt == "csv" and key != "quote-all") or key == "sections":
                mode = "probe"
            yield item(key, data, mode=mode)
        if fmt == "docx" and external:
            for key, ext, data in office_variants(raw):
                yield item("writer-" + key, data, ext, mode="words")


if __name__ == "__main__":
    cases.require_isolated()
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    cases.write(args.root, generate(args.root))
