"""One construct of a format again and again, at three sizes: does the time grow with the length, or with its square?

grow.py ROOT                 writes the suite: every construct at 256 KB, 1 MB and 4 MB of content
grow.py ROOT --tag TAG       after all.sh: the time of each engine at each size, and how it grew from 1 MB to 4 MB

The constructs are the plain ones of each format: many paragraphs, rows, pages or elements, one long line, deep
nesting. They are not chosen after looking at any reader. Content four times as long takes about four times as long
in a linear reader and sixteen times in a quadratic one. An input over 60 s or 2 GiB counts as an end like any other.
"""

from __future__ import annotations

import argparse
import io
import json
import sys
import zipfile
from collections import defaultdict
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, findings, run, samples

SIZES = {"256k": 256_000, "1m": 1_000_000, "4m": 4_000_000}
W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'
S = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'
P = (
    'xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main" '
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" '
    f'xmlns:r="{samples.OFFICE}"'
)
ODF = (
    'xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" '
    'xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" '
    'xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"'
)


def zipped(parts):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as z:
        for name, data in parts.items():
            z.writestr(zipfile.ZipInfo(name), data)
    return out.getvalue()


def package(main, kind, body, more=()):
    """An OPC package with one main part. more: {name: (content type, data, relationship type)}."""
    types = "".join(f'<Override PartName="/{n}" ContentType="{t}"/>' for n, (t, _, _) in dict(more).items())
    links = "".join(
        f'<Relationship Id="r{i}" Type="{samples.OFFICE}/{r}" Target="{Path(n).name}"/>'
        for i, (n, (_, _, r)) in enumerate(dict(more).items(), 1)
    )
    return zipped(
        {
            "[Content_Types].xml": f'<Types xmlns="{samples.PACKAGE}/content-types"><Default Extension="rels" '
            'ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            f'<Override PartName="/{main}" ContentType="{kind}"/>{types}</Types>',
            "_rels/.rels": f'<Relationships xmlns="{samples.PACKAGE}/relationships"><Relationship Id="r1" '
            f'Type="{samples.OFFICE}/officeDocument" Target="{main}"/></Relationships>',
            main: body,
            f"{Path(main).parent}/_rels/{Path(main).name}.rels": f'<Relationships xmlns="{samples.PACKAGE}/relationships">{links}</Relationships>',
            **{n: d for n, (_, d, _) in dict(more).items()},
        }
    )


def docx(body):
    return package(
        "word/document.xml",
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml",
        f"<w:document {W}><w:body>{body}</w:body></w:document>",
    )


def xlsx(rows, after=""):
    return package(
        "xl/workbook.xml",
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        f'<workbook {S} xmlns:r="{samples.OFFICE}"><sheets><sheet name="Sheet1" sheetId="1" r:id="r1"/></sheets></workbook>',
        {
            "xl/sheet1.xml": (
                "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
                f"<worksheet {S}><sheetData>{rows}</sheetData>{after}</worksheet>",
                "worksheet",
            )
        },
    )


def pptx(slides):
    kind = "application/vnd.openxmlformats-officedocument.presentationml"
    more = {
        f"ppt/slide{i}.xml": (
            f"{kind}.slide+xml",
            f"<p:sld {P}><p:cSld><p:spTree>{s}</p:spTree></p:cSld></p:sld>",
            "slide",
        )
        for i, s in enumerate(slides, 1)
    }
    ids = "".join(f'<p:sldId id="{255 + i}" r:id="r{i}"/>' for i in range(1, len(slides) + 1))
    return package(
        "ppt/presentation.xml",
        f"{kind}.presentation.main+xml",
        f"<p:presentation {P}><p:sldIdLst>{ids}</p:sldIdLst></p:presentation>",
        more,
    )


def odf(kind, body):
    mime = f"application/vnd.oasis.opendocument.{kind}"
    part = {"text": "text", "spreadsheet": "spreadsheet"}[kind]
    return zipped(
        {
            "mimetype": mime,
            "content.xml": f'<office:document-content {ODF} office:version="1.2"><office:body><office:{part}>{body}'
            f"</office:{part}></office:body></office:document-content>",
            "META-INF/manifest.xml": '<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0">'
            f'<manifest:file-entry manifest:full-path="/" manifest:media-type="{mime}"/>'
            '<manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>'
            "</manifest:manifest>",
        }
    )


def shape(i, text):
    return (
        f'<p:sp><p:nvSpPr><p:cNvPr id="{i}" name="T{i}"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/>'
        f"<a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
    )


def w_p(text):
    return f"<w:p><w:r><w:t>{text}</w:t></w:r></w:p>"


def constructs(size):
    """{(format, construct): bytes} with about size bytes of content."""

    def n(unit):
        return max(1, size // len(unit))

    text = "The quick brown fox jumps over the lazy dog. "
    rows = [f"Row {i};{i * 7};Place {i % 97}\n" for i in range(size // 24)]
    out = {
        ("txt", "lines"): text.replace(". ", ".\n") * n(text),
        ("txt", "one-line"): text * n(text),
        ("txt", "one-word"): "abcdefghij" * (size // 10),
        ("md", "headings"): "# Head\n\nWords here.\n\n" * (size // 23),
        ("md", "nested-list"): "".join("  " * (i % 60) + f"- item {i}\n" for i in range(size // 70)),
        ("csv", "rows"): "".join(rows),
        ("csv", "one-row"): ",".join(f"c{i}" for i in range(size // 7)) + "\n",
        ("csv", "one-field"): 'A,B\n"' + text * n(text) + '",1\n',
        ("json", "objects"): "["
        + ",".join(f'{{"id":{i},"name":"Item {i}"}}' for i in range(size // 28))
        + "]",
        ("json", "nested"): "[" * min(size // 2, 100_000) + "1" + "]" * min(size // 2, 100_000),
        ("json", "one-string"): '{"text":"' + text * n(text) + '"}',
        ("xml", "elements"): "<r>" + "<item>word</item>" * (size // 17) + "</r>",
        ("xml", "nested"): "<r>"
        + "<a>" * min(size // 7, 100_000)
        + "x"
        + "</a>" * min(size // 7, 100_000)
        + "</r>",
        ("xml", "attributes"): "<r " + " ".join(f'a{i}="v"' for i in range(size // 9)) + "/>",
        ("html", "paragraphs"): "<html><body>" + "<p>Some words here.</p>" * (size // 23) + "</body></html>",
        ("html", "table"): "<html><body><table>"
        + "<tr><td>a</td><td>b</td></tr>" * (size // 29)
        + "</table></body></html>",
        ("html", "nested"): "<html><body>"
        + "<div>" * min(size // 11, 100_000)
        + "x"
        + "</div>" * min(size // 11, 100_000)
        + "</body></html>",
        ("html", "open-tags"): "<html><body>" + "<b>w </b><i>w " * (size // 15) + "</body></html>",
        ("rtf", "paragraphs"): r"{\rtf1\ansi " + r"\pard Some words here.\par " * (size // 27) + "}",
        ("rtf", "nested-groups"): r"{\rtf1\ansi " + r"{\b " * (size // 8) + "word" + "}" * (size // 8) + "}",
        ("rtf", "table-rows"): r"{\rtf1\ansi "
        + r"\trowd\cellx1000\cellx2000 a\cell b\cell\row " * (size // 43)
        + "}",
        ("eml", "parts"): "MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=B\n\n"
        + "--B\nContent-Type: text/plain\n\nPart words.\n" * (size // 44)
        + "--B--\n",
        ("eml", "long-header"): "Subject: " + "word " * (size // 5) + "\n\nBody words.\n",
        ("eml", "nested"): "".join(
            f"Content-Type: multipart/mixed; boundary=B{i}\n\n--B{i}\n" for i in range(min(size // 50, 2000))
        )
        + "Content-Type: text/plain\n\nDeep words.\n",
        ("dxf", "lines"): "0\nSECTION\n2\nENTITIES\n"
        + "".join(f"0\nTEXT\n8\n0\n10\n{i}\n20\n0\n40\n1\n1\nWord {i}\n" for i in range(size // 44))
        + "0\nENDSEC\n0\nEOF\n",
        ("docx", "paragraphs"): docx(w_p("Some words here.") * (size // 50)),
        ("docx", "runs"): docx("<w:p>" + "<w:r><w:t>word </w:t></w:r>" * (size // 28) + "</w:p>"),
        ("docx", "table-rows"): docx(
            "<w:tbl>"
            + f"<w:tr><w:tc>{w_p('a')}</w:tc><w:tc>{w_p('b')}</w:tc></w:tr>" * (size // 110)
            + "</w:tbl>"
        ),
        ("docx", "nested-tables"): docx(
            "<w:tbl><w:tr><w:tc>" * min(size // 60, 300)
            + w_p("deep")
            + "</w:tc></w:tr></w:tbl><w:p/>" * min(size // 60, 300)
        ),
        ("docx", "sections"): docx(
            "".join(
                f"<w:p><w:pPr><w:sectPr/></w:pPr><w:r><w:t>Part {i}</w:t></w:r></w:p>"
                for i in range(size // 70)
            )
        ),
        ("xlsx", "rows"): xlsx(
            "".join(
                f'<row r="{i}"><c r="A{i}" t="inlineStr"><is><t>Name {i}</t></is></c><c r="B{i}"><v>{i}</v></c></row>'
                for i in range(1, size // 90 + 1)
            )
        ),
        ("xlsx", "columns"): xlsx(
            '<row r="1">'
            + "".join(f'<c t="inlineStr"><is><t>c{i}</t></is></c>' for i in range(min(size // 40, 16_000)))
            + "</row>"
        ),
        ("xlsx", "merges"): xlsx(
            '<row r="1"><c r="A1"><v>1</v></c></row>',
            "<mergeCells>"
            + "".join(f'<mergeCell ref="A{2 * i}:B{2 * i}"/>' for i in range(1, size // 30))
            + "</mergeCells>",
        ),
        ("pptx", "slides"): pptx([shape(2, f"Slide {i}") for i in range(max(1, size // 900))]),
        ("pptx", "shapes"): pptx(["".join(shape(i, f"Text {i}") for i in range(2, size // 180))]),
        ("odt", "paragraphs"): odf("text", "<text:p>Some words here.</text:p>" * (size // 33)),
        ("odt", "nested-sections"): odf(
            "text",
            "<text:section>" * min(size // 30, 3000)
            + "<text:p>deep</text:p>"
            + "</text:section>" * min(size // 30, 3000),
        ),
        ("ods", "rows"): odf(
            "spreadsheet",
            '<table:table table:name="T">'
            + "".join(
                f"<table:table-row><table:table-cell><text:p>Name {i}</text:p></table:table-cell></table:table-row>"
                for i in range(size // 90)
            )
            + "</table:table>",
        ),
        ("ods", "repeats"): odf(
            "spreadsheet",
            '<table:table table:name="T">'
            + "".join(
                f'<table:table-row table:number-rows-repeated="{1 + i % 9}"><table:table-cell table:number-columns-repeated="16384"/>'
                f"</table:table-row>"
                for i in range(size // 110)
            )
            + "</table:table>",
        ),
        ("pdf", "pages"): findings.pages(max(1, size // 260)),
        ("pdf", "text-operators"): findings.pdf(
            findings.page(b"BT /F1 9 Tf 14 TL 20 780 Td " + b"(Some words) Tj T* " * (size // 20) + b"ET")
        ),
        ("pdf", "objects"): findings.pdf(
            {**findings.page(), **{i: b"<</X(word)>>" for i in range(7, 7 + size // 40)}}
        ),
        ("pdf", "long-string"): findings.pdf(
            findings.page(b"BT /F1 9 Tf 20 780 Td (" + b"word " * (size // 5) + b") Tj ET")
        ),
    }
    # One wide row above many narrow ones: a table drawn as a full rectangle grows with the product of both.
    w = h = size // 40
    cell = "<w:tc>" + w_p("a") + "</w:tc>"
    out |= {
        ("csv", "wide-row"): ",".join(["a"] * w) + "\n" + "a\n" * h,
        ("html", "wide-row"): "<html><body><table><tr>"
        + "<td>a</td>" * w
        + "</tr>"
        + "<tr><td>a</td></tr>" * h
        + "</table></body></html>",
        ("docx", "wide-row"): docx(
            "<w:tbl><w:tr>" + cell * w + "</w:tr>" + f"<w:tr>{cell}</w:tr>" * h + "</w:tbl>"
        ),
        ("xlsx", "wide-row"): xlsx(
            '<row r="1">'
            + '<c t="inlineStr"><is><t>a</t></is></c>' * min(w, 16_384)
            + "</row>"
            + '<row><c t="inlineStr"><is><t>a</t></is></c></row>' * h
        ),
    }
    return {k: v.encode() if isinstance(v, str) else v for k, v in out.items()}


def suite(root):
    """Every input is its own original. Constructs with a limit to their depth have the same bytes at the larger sizes."""
    rows, seen = [], set()
    for length in SIZES.values():
        for (fmt, name), raw in constructs(length).items():
            if len(raw) < cases.MAX_INPUT and cases.sha(raw) not in seen:
                seen.add(cases.sha(raw))
                rows.append(
                    cases.case(
                        root,
                        "grow",
                        "synthetic",
                        fmt,
                        raw,
                        "good",
                        raw,
                        construct=f"{fmt} {name}",
                        content=length,
                    )
                )
    cases.write(root, rows)
    (root / "limits.json").write_text(
        json.dumps({"sizes": SIZES, "constructs": len({r["construct"] for r in rows})}, indent=1) + "\n"
    )


def table(root, tags):
    """TAGS is TAG or TAG+TAG:ENGINE,...: the readings of a later tag take the place of those of its engines."""
    got = defaultdict(dict)
    for spec in tags.split("+"):
        tag, *only = spec.split(":")
        found = defaultdict(dict)
        for path in sorted((root / f"reads-{tag}").glob("*.jsonl")):
            for row in cases.load(path):
                if (
                    row["threads"] == 1
                    and row["repeat"] == 0
                    and (not only or row["engine"] in only[0].split(","))
                ):
                    found[row["construct"], row["engine"]][row["content"]] = row
        got.update(found)
    engines = [e for e in run.VERSIONS if any(e == k[1] for k in got)]
    print(
        "seconds of processor time at "
        + ", ".join(SIZES)
        + " (growth from 1m to 4m); END = over 60 s, 2 GiB or a crash"
    )
    print(f"{'':24}" + "".join(f"{e[:11]:26}" for e in engines))
    for construct in sorted({c for c, _ in got}):
        line = f"{construct:24}"
        for engine in engines:
            rows = got.get((construct, engine), {})
            cells = []
            for length in SIZES.values():
                r = rows.get(length)
                cells.append(
                    "-"
                    if r is None or r["status"] == "unsupported"
                    else "END"
                    if r["status"] in run.FATAL
                    else ("x" if r["status"] == "error" else "") + f"{r.get('cpu', 0):.1f}"
                )
            small, big = rows.get(1_000_000), rows.get(4_000_000)
            growth = ""
            if (
                small
                and big
                and big["status"] in run.READ
                and small["status"] in run.READ
                and small.get("cpu", 0) > 0.3
            ):
                growth = f" ({big['cpu'] / small['cpu']:.0f}x)"
            line += f"{'/'.join(cells) + growth:26}"
        print(line)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    p.add_argument("--tag", help="TAG, or TAG+TAG:ENGINE,... where the later readings of these engines count")
    args = p.parse_args()
    table(args.root, args.tag) if args.tag else suite(args.root)


if __name__ == "__main__":
    main()
