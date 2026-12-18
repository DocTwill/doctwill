"""Read every file again that showed a fault, and say which faults are repaired.

findings.py FOLDER [--env ENV] [--write]     read them with our reader
findings.py FOLDER --suite SUITE             make a suite of them, so that all.sh gives them to every engine
findings.py FOLDER --suite SUITE --tag TAG   judge what every engine gave

FOLDER holds the test files of other projects. They are found by their digest, whatever their names are, and never go
into Git. Files that were made for this purpose come out of `own()`. findings.json says what a right reading has:

must   words that the text has                  not   words that the text must not have
told   a warning, an error or a count of what was left out is good enough
seconds  processor time that is enough for a file of this size (60 if it is not given)
ocr    the recognizer that reads the file, for faults that only a picture given to one shows: tesseract, or caller
       (one of the caller's own, which answers at once)

Each file is read in a process of its own, once as the main thread and once with the small stack of a batch worker.
--write puts the own files into FOLDER. The files were chosen because our reader failed on them. So the table of all
engines says what is possible with such a file, and not which engine is better.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import resource
import subprocess
import sys
import unicodedata
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases, reader
from robust import run as runs

READ = r"""
import json, resource, sys, threading, warnings
resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
import doctwill
name, small, ocr, png = sys.argv[1], sys.argv[2] == "small", sys.argv[3], (sys.argv[4:] or [""])[0]
ocr, images = ocr.removesuffix("+images"), ocr.endswith("+images")
raw, out = sys.stdin.buffer.read(), {}
class Caller:
    def recognize(self, picture, pages):
        return "A picture of %d bytes." % len(picture)
def draw():
    if not hasattr(doctwill, "to_png"):
        return out.update(absent="no to_png in this build")
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        # PDF pages at 72 dpi, so that a page that cannot be drawn whole is found fast; a finding about the time of
        # to_png ("png": "time") is drawn as a caller draws it, at the default resolution.
        got = doctwill.to_png(raw, dpi=72) if name.endswith(".pdf") and png == "png" else doctwill.to_png(raw)
    out.update(pages=len(got), told=[str(w.message) for w in caught])
def read():
    try:
        if png:
            return draw()
        opts = ({"ocr": Caller() if ocr == "caller" else ocr} if ocr else {}) | ({"extract_images": True} if images else {})
        d = doctwill.Loader(**opts).load_bytes(name, raw)
        hidden = d.metadata.get("hidden_content")
        # An embedded document left unread is told in the metadata alone, for DOCX as for ODT, ODS and ODP
        # (docs/ingestion.md); that counts as told (finding 71, decided on 17 December 2026), so it is a notice here.
        omitted = ["told in metadata: embedded_packages_omitted"] if d.metadata.get("embedded_packages_omitted") else []
        out.update(text=d.content, told=[str(w) for w in d.warnings] + ([f"left out: {hidden}"] if hidden else []) + omitted)
    except Exception as e:
        out.update(error=f"{type(e).__name__}: {e}")
    except BaseException as e:
        out.update(panic=f"{type(e).__name__}: {e}")
if small:
    threading.stack_size(2 << 20)
    t = threading.Thread(target=read); t.start(); t.join()
else:
    read()
use = resource.getrusage(resource.RUSAGE_SELF)
out.update(seconds=round(use.ru_utime + use.ru_stime, 1), mib=use.ru_maxrss // (1 << 20 if sys.platform == "darwin" else 1024))
print(json.dumps(out))
"""


def pdf(objects, table=True):
    """A PDF of these objects: {number: content}. Object 1 is the catalog."""
    out, at = b"%PDF-1.7\n", {}
    for n, body in objects.items():
        at[n] = len(out)
        out += b"%d 0 obj\n%b\nendobj\n" % (n, body)
    if not table:
        return out
    size = max(objects) + 1
    rows = b"".join(b"%010d 00000 n \n" % at[n] if n in at else b"0000000000 65535 f \n" for n in range(size))
    return out + b"xref\n0 %d\n%btrailer\n<</Root 1 0 R/Size %d>>\nstartxref\n%d\n%%%%EOF\n" % (
        size,
        rows,
        size,
        len(out),
    )


def page(
    content=b"BT /F1 24 Tf 72 720 Td (Potato) Tj ET",
    extra=b"",
    font=b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
    **more,
):
    """One page that says "Potato"."""
    return {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 5 0 R/Resources<</Font<</F1 6 0 R>>>>%b>>"
        % extra,
        5: b"<</Length %d>>\nstream\n%b\nendstream" % (len(content), content),
        6: font,
    }


def own():
    """The smallest files for faults that need no file of another project."""
    from robust.grow import docx, odf, package, pptx, shape, w_p, xlsx  # grow.py imports this module
    from robust.samples import OFFICE

    SML = 'xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"'

    def embedded_cut():
        """A presentation whose one slide comes first and whose chart workbook is stored whole after it, cut right
        after that workbook: the last end of a ZIP directory in the bytes is the workbook's own."""
        import io
        import zipfile

        inner = package(
            "xl/workbook.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            f'<workbook {SML} xmlns:r="{OFFICE}"><sheets><sheet name="Sheet1" sheetId="1" r:id="r1"/></sheets>'
            "</workbook>",
            {
                "xl/sheet1.xml": (
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
                    (
                        f'<worksheet {SML}><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>embeddedword'
                        "</t></is></c></row></sheetData></worksheet>"
                    ),
                    "worksheet",
                )
            },
        )
        rel = "http://schemas.openxmlformats.org/package/2006/relationships"
        pml, dml = (
            "http://schemas.openxmlformats.org/presentationml/2006/main",
            "http://schemas.openxmlformats.org/drawingml/2006/main",
        )
        parts = [
            (
                "[Content_Types].xml",
                (
                    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
                    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
                    '<Default Extension="xml" ContentType="application/xml"/><Default Extension="xlsx" '
                    'ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"/><Override PartName='
                    '"/ppt/presentation.xml" ContentType="application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"/>'
                    '<Override PartName="/ppt/slides/slide1.xml" ContentType="application/vnd.openxmlformats-officedocument.'
                    'presentationml.slide+xml"/></Types>'
                ),
            ),
            (
                "_rels/.rels",
                (
                    f'<Relationships xmlns="{rel}"><Relationship Id="r1" Type="{OFFICE}/officeDocument" '
                    'Target="ppt/presentation.xml"/></Relationships>'
                ),
            ),
            (
                "ppt/presentation.xml",
                (
                    f'<p:presentation xmlns:p="{pml}" xmlns:r="{OFFICE}"><p:sldIdLst><p:sldId id="256" '
                    'r:id="r1"/></p:sldIdLst></p:presentation>'
                ),
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                (
                    f'<Relationships xmlns="{rel}"><Relationship Id="r1" Type="{OFFICE}/slide" '
                    'Target="slides/slide1.xml"/></Relationships>'
                ),
            ),
            (
                "ppt/slides/slide1.xml",
                (
                    f'<p:sld xmlns:p="{pml}" xmlns:a="{dml}"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id="1" '
                    'name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id="2" name="t"/><p:cNvSpPr/>'
                    "<p:nvPr/></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:p><a:r><a:t>slideword</a:t></a:r></a:p></p:txBody></p:sp>"
                    "</p:spTree></p:cSld></p:sld>"
                ),
            ),
            (
                "ppt/slides/_rels/slide1.xml.rels",
                (
                    f'<Relationships xmlns="{rel}"><Relationship Id="r1" Type="{OFFICE}/package" '
                    'Target="../embeddings/Microsoft_Excel_Worksheet.xlsx"/></Relationships>'
                ),
            ),
        ]
        out = io.BytesIO()
        with zipfile.ZipFile(out, "w") as z:
            for name, text in parts:
                z.writestr(zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0)), text, zipfile.ZIP_DEFLATED)
            z.writestr(
                zipfile.ZipInfo("ppt/embeddings/Microsoft_Excel_Worksheet.xlsx", (1980, 1, 1, 0, 0, 0)),
                inner,
                zipfile.ZIP_STORED,
            )
            end = out.tell()
            z.writestr(
                zipfile.ZipInfo("docProps/app.xml", (1980, 1, 1, 0, 0, 0)),
                "<Properties/>",
                zipfile.ZIP_DEFLATED,
            )
        raw = out.getvalue()[:end]
        assert raw.endswith(inner)
        return raw

    wide, cell = 3200, "<w:tc>" + w_p("a") + "</w:tc>"
    cmap = b"begincmap\n1 begincodespacerange <00> <ff> endcodespacerange\nbeginbfchar\n<3> <\xa0\xae\xb7> <c> <c>\nendbfchar\nendcmap"
    junk = b"startx ref\n9223372036854775807\n>>x82\n,%%ref\n2d\n1 0 obj \n"
    return {
        # The page tree names itself, and the pages are looked for a second time because no page was found.
        "page-tree-loop.pdf": pdf(
            {
                1: b"<</Type/Catalog/Pages 2 0 R/MarkInfo<<>>/StructTreeRoot 3 0 R>>",
                2: b"<</Type/Pages/Kids[2 0 R]>>",
                4: b"<</MediaBox[0 0 110 110]>>",
            },
            table=False,
        ),
        "nested-arrays-4000.pdf": pdf(page(extra=b"/X" + b"[" * 4000 + b"]" * 4000)),
        "nested-arrays-32000.pdf": pdf(page(extra=b"/X" + b"[" * 32000 + b"]" * 32000)),
        "nested-dictionaries-32000.pdf": pdf(page(extra=b"/X" + b"<</X" * 32000 + b" 0" + b">>" * 32000)),
        "digest-boundary.eml": b"Content-Type: multipart/digest; boundary=b\n\n--b\n\nContent-Type: message/rfc822\n\n\n"
        b"--bContent-Type: message/rfc822\n\n\n--b--",
        "object-header-byte.pdf": pdf(page()).replace(b"\n6 0 obj", b"\n6 \xb0 obj"),
        "cmap-byte-cut.pdf": pdf(
            page()
            | {
                6: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/ToUnicode 7 0 R>>",
                7: b"<</Length %d>>\nstream\n%b\nendstream" % (len(cmap), cmap),
            }
        ),
        # One thing again and again. Twice the length must not take four times as long.
        "open-strings.pdf": pdf(page(b"BT /F1 12 Tf 10 20 Td " + b"(Hello W" * 40_000 + b") Tj ET")),
        "many-object-starts.pdf": b"2 0 obj \n3 0 ob\n" + b"\0" * 11 + b" \n" + junk * 14_000,
        "open-div.html": b"<html><body><p>start " + b"<div>" * 80_000 + b" end</body></html>",
        "hidden.html": b"<html><body><p>Seen</p><p style='display:none'>Unseen words</p><div hidden>Attribute words</div></body></html>",
        # One byte that is not UTF-8 in a text that is UTF-8 everywhere else.
        "one-bad-byte.csv": bad_byte(
            "Prénom;Nom;Ville\nJosé;Müller;Zürich\nRenée;Østergård;Kraków\n東京;大阪;京都\n" * 20
        ),
        "one-bad-byte.html": b"<html><body><p>"
        + bad_byte("Ein schöner Tag in Köln. Morgen fahren wir nach Zürich. " * 30)
        + b"</p></body></html>",
        # The first closing tag is missing: by the HTML standard the rest of the page is the title.
        "unclosed-title.html": b"<html><head><title>Page</head><body><p>Words of the page</p></body></html>",
        # One letter or ligature in a span that names it. The word goes on after the span.
        "actualtext-fi.pdf": pdf(
            page(
                b"BT /F1 10 Tf 72 700 Td (The of) Tj /Span<</ActualText<feff00660069>>> BDC (\256) Tj EMC "
                b"(ce of the town was open on that day.) Tj ET"
            )
        ),
        "actualtext-letter.pdf": pdf(
            page(
                b"BT /F1 10 Tf 72 700 Td (MATER) Tj /Span<</ActualText<feff0049>>> BDC (I) Tj EMC "
                b"(ALS AND METHODS) Tj ET"
            )
        ),
        "many-pages.pdf": pages(4000),
        "font-never-closed.html": b"<html><body>"
        + b"<font size=2>word<br>" * 170
        + b"last words</body></html>",
        "one-wide-row.csv": b",".join(b"c%d" % i for i in range(6400)) + b"\n" + b"a\n" * 6400,
        # A mail of many parts, and one nested deeper than the limit: read up to the limit, not refused whole.
        "many-parts.eml": b"MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=B\n\n"
        + b"--B\nContent-Type: text/plain\n\nPart words.\n" * 5000
        + b"--B--\n",
        # Groups and sections deeper than the reader goes: the words before them are read, the rest is told.
        "deep-groups.rtf": rb"{\rtf1\ansi first words\par "
        + rb"{\b " * 10_100
        + b"deep words"
        + b"}" * 10_100
        + b"}",
        "deep-sections.odt": odf(
            "text",
            "<text:p>first words</text:p>"
            + "<text:section>" * 250
            + "<text:p>deep words</text:p>"
            + "</text:section>" * 250,
        ),
        # One wide row above many short ones: the table as a full rectangle has more cells than the limit.
        "wide-row.html": b"<html><body><p>first words</p><table><tr>"
        + b"<td>a</td>" * wide
        + b"</tr>"
        + b"<tr><td>a</td></tr>" * wide
        + b"</table></body></html>",
        "wide-row.docx": docx(
            w_p("first words")
            + "<w:tbl><w:tr>"
            + cell * wide
            + "</w:tr>"
            + f"<w:tr>{cell}</w:tr>" * wide
            + "</w:tbl>"
        ),
        "wide-row.xlsx": xlsx(
            '<row r="1"><c t="inlineStr"><is><t>first words</t></is></c>'
            + '<c t="inlineStr"><is><t>a</t></is></c>' * (wide - 1)
            + "</row>"
            + '<row><c t="inlineStr"><is><t>a</t></is></c></row>' * wide
        ),
        # A package of more parts than the limit: here slides.
        "many-slides.pptx": pptx([shape(2, f"Slide {i}") for i in range(1, 4201)]),
        # XML or JSON nested deeper than the reader goes.
        "nested.xml": b"<r><p>first words</p>" + b"<a>" * 200 + b"deep words" + b"</a>" * 200 + b"</r>",
        "nested.json": b'{"text": "first words", "deep": '
        + b"[" * 1000
        + b'"deep words"'
        + b"]" * 1000
        + b"}",
        # Arrays nested in a content stream: twice the depth takes four times as long.
        "nested-text-arrays.pdf": pdf(page(b"BT /F1 11 Tf 72 700 Td " + b"[(Y)-2(0)" * 4000 + b" ET")),
        # Shrunk by ddmin from a file that fuzzing round 9 kept (4,387 bytes): the reader panics on both.
        "upright-panic.pdf": b"%PDF-1 0 obj<</Type/Page/<</<</ 5>>>>/Contents 4 0R>>4 0 obj<</ 3>>streamm/%Doendstream",
        # A number format that begins with a letter of more than one byte and a locale tag without "[$".
        # A page whose picture object is cut away: to_png must say so, not draw the page without the picture.
        "cut-picture.pdf": pdf(
            {
                1: b"<</Type/Catalog/Pages 2 0 R>>",
                2: b"<</Type/Pages/Count 1/Kids[3 0 R]>>",
                3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 100 100]/Resources<</XObject<</Im1 5 0 R>>>>"
                b"/Contents 4 0 R>>",
                4: b"<</Length 30>>stream\nq 100 0 0 100 0 0 cm /Im1 Do Q\nendstream",
            },
            table=False,
        ),
        # A presentation cut right after its chart workbook, which is stored whole: the slide must not give way to the
        # workbook read as if it were the file.
        "embedded-cut.pptx": embedded_cut(),
        "numfmt-panic.xlsx": package(
            "xl/workbook.xml",
            "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
            f'<workbook {SML} xmlns:r="{OFFICE}"><sheets><sheet name="Sheet1" sheetId="1" r:id="r1"/></sheets></workbook>',
            {
                "xl/sheet1.xml": (
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml",
                    f'<worksheet {SML}><sheetData><row r="1"><c r="A1" s="1"><v>1</v></c></row></sheetData></worksheet>',
                    "worksheet",
                ),
                "xl/styles.xml": (
                    "application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml",
                    (
                        f'<styleSheet {SML}><numFmts count="1"><numFmt numFmtId="164" formatCode="\u00e9-409]General"/>'
                        '</numFmts><fonts count="1"><font/></fonts><fills count="1"><fill/></fills><borders count="1">'
                        '<border/></borders><cellStyleXfs count="1"><xf/></cellStyleXfs><cellXfs count="2"><xf/>'
                        '<xf numFmtId="164" applyNumberFormat="1"/></cellXfs></styleSheet>'
                    ),
                    "styles",
                ),
            },
        ),
        "nested-mail.eml": b"MIME-Version: 1.0\nContent-Type: multipart/mixed; boundary=B0\n\n--B0\n"
        b"Content-Type: text/plain\n\nfirst words\n"
        + b"".join(b"--B%d\nContent-Type: multipart/mixed; boundary=B%d\n\n" % (i, i + 1) for i in range(40))
        + b"--B40\nContent-Type: text/plain\n\ndeep words\n--B40--\n",
    }


def pages(count):
    """One line of text on each page."""
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        3: b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
        2: b"<</Type/Pages/Count %d/Kids[%b]>>"
        % (count, b" ".join(b"%d 0 R" % (4 + 2 * i) for i in range(count))),
    }
    for i in range(count):
        text = b"BT /F1 12 Tf 72 720 Td (Page %d words) Tj ET" % (i + 1)
        objects[4 + 2 * i] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F1 3 0 R>>>>>>" % (5 + 2 * i)
        )
        objects[5 + 2 * i] = b"<</Length %d>>\nstream\n%b\nendstream" % (len(text), text)
    return pdf(objects)


def bad_byte(text):
    raw = text.encode()
    return raw[:400] + b"\xff" + raw[400:]


def plain(text):
    """Without the marks of writing direction, which some readers add, and without the marks of Markdown emphasis."""
    return "".join(c for c in text if unicodedata.category(c) != "Cf").replace("*", "").replace("\\", "")


def read(python, name, raw, small, ocr="", png=False):
    def limits():
        resource.setrlimit(resource.RLIMIT_CPU, (90, 91))
        if sys.platform == "linux":
            resource.setrlimit(resource.RLIMIT_AS, (4 << 30, 4 << 30))

    try:
        run = subprocess.run(
            [python, "-I", "-c", READ, "input." + name.rsplit(".", 1)[-1], "small" if small else "main", ocr]
            + (["png-time" if png == "time" else "png"] if png else []),
            input=raw,
            capture_output=True,
            timeout=300,
            preexec_fn=limits,
            check=False,
        )
    except subprocess.TimeoutExpired:
        return {"end": "over 300 s"}
    if run.returncode:
        said = run.stderr.decode("utf-8", "replace").strip().splitlines()
        return {"end": f"ended by signal {-run.returncode}" + (f" ({said[0][:80]})" if said else "")}
    return json.loads(run.stdout)


def judge(want, got):
    """(state, why). The state is repaired, told or open; absent for to_png in a build that has none.

    A finding with "png" is about to_png: a page that cannot be drawn whole must be an error (repaired), never PNG files
    without a word (open); PNG files with a Python warning count as told."""
    if want.get("png") and "absent" in got:
        return "absent", got["absent"]
    if "end" in got or "panic" in got:
        return "open", got.get("end") or got["panic"].replace("\n", " ")[:110]
    if got["seconds"] > want.get("seconds", 60):
        return "open", f"{got['seconds']} s"
    if want.get("refuse"):
        # Refusing is the right answer, as decided for this release: an ordinary error is repaired, a reading open.
        if "error" in got:
            return "repaired", "refused by decision: " + got["error"][:90]
        return "open", "read; refusing it is the rule"
    if want.get("time"):
        # Only the time is judged: a reading or an ordinary error within the seconds.
        return "repaired", got["error"][:110] if "error" in got else f"read in {got['seconds']} s"
    if want.get("png") == "time":
        # Only the time of to_png is judged: drawn within the seconds, or an ordinary error that says why.
        return (
            ("told", got["error"][:110])
            if "error" in got
            else ("repaired", f"{got['pages']} PNG in {got['seconds']} s")
        )
    if want.get("png"):
        if "error" in got:
            return "repaired", got["error"][:110]
        return ("told" if got["told"] else "open"), f"{got['pages']} PNG" + (
            f", warned: {got['told'][0][:80]}" if got["told"] else " without a word"
        )
    text = plain(got.get("text", ""))
    missing = [w for w in want.get("must", []) if w not in text]
    wrong = [w for w in want.get("not", []) if w in text]
    if not missing and not wrong and ("error" not in got or not want.get("must")):
        return "repaired", f"{got['seconds']} s"
    said = got.get("error") or "; ".join(n for n in got.get("told", []) if reader.told(n))
    if want.get("told") and said:
        return "told", said[:110]
    return "open", said[:110] if got.get(
        "error"
    ) else f"lacks {missing[:3]}" if missing else f"has {wrong[:3]}"


def every_engine(args, wanted, content):
    """One row for each finding, one column for each engine."""
    got = {}
    for path in sorted((args.suite / f"reads-{args.tag}").glob("*.jsonl")):
        for row in cases.load(path):
            if row["repeat"] == 0 and row["threads"] == 1:
                got.setdefault(row["sha"], {})[row["engine"]] = row
    engines = [e for e in runs.VERSIONS if any(e in g for g in got.values())]
    print(f"{'':3} {'':34}" + "".join(f"{e[:11]:12}" for e in engines))
    for want in wanted:
        if want.get("png"):  # to_png is ours alone
            continue
        raw = content(want)
        line = f"{want['n']:>3} {want['name']:34}"
        for engine in engines:
            row = got.get(cases.sha(raw), {}).get(engine) if raw else None
            if row is None or row["status"] == "unsupported":
                state = "-"
            elif row["status"] in runs.FATAL:
                state = row["status"].upper()
            else:
                said = row.get("notices") or []
                one = {
                    "seconds": row.get("cpu", 0),
                    "told": said + ([f"left out: {row['left_out']}"] if row.get("left_out") else []),
                }
                if row["status"] == "error":
                    one["error"] = row["message"]
                else:
                    one["text"] = cases.fetch(args.suite / "cache/texts", row["text_sha"]).decode()
                state = judge(want, one)[0].replace("repaired", "right").replace("open", "wrong")
                state = "refused" if state == "wrong" and "error" in one else state
            line += f"{state:12}"
        print(line)


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("folder", type=Path)
    p.add_argument("--env", type=Path, help="environment of the reader (default: the one that runs this)")
    p.add_argument("--write", action="store_true")
    p.add_argument("--suite", type=Path)
    p.add_argument("--tag")
    args = p.parse_args()
    made = own()
    if args.write:
        args.folder.mkdir(parents=True, exist_ok=True)
        for name, raw in made.items():
            (args.folder / name).write_bytes(raw)
    files = {
        hashlib.sha256(f.read_bytes()).hexdigest(): f.read_bytes()
        for f in args.folder.rglob("*")
        if f.is_file()
    }
    python = str(args.env / "bin/python") if args.env else sys.executable
    wanted = json.loads(Path(__file__).with_name("findings.json").read_text("utf-8"))

    def content(want):
        return made.get(want["name"]) or files.get(want.get("sha256"))

    if args.suite and not args.tag:
        rows = []
        for want in wanted:
            if raw := content(want):
                fmt = want["name"].rsplit(".", 1)[-1]
                rows.append(
                    cases.case(args.suite, "findings", want.get("project", "own"), fmt, raw, "good", raw)
                )
        return cases.write(args.suite, rows)
    if args.suite:
        return every_engine(args, wanted, content)

    def one(want):
        raw = content(want)
        if raw is None:
            return want, "absent", want.get("sha256", "")[:8]
        with ThreadPoolExecutor(2) as two:
            # "images": true reads with extract_images on as well (finding 70: the picture is made again per place)
            ocr = want.get("ocr", "") + ("+images" if want.get("images") else "")
            both = list(
                two.map(
                    lambda small: judge(
                        want, read(python, want["name"], raw, small, ocr, want.get("png", False))
                    ),
                    (False, True),
                )
            )
        worst = min(both, key=lambda s: ["open", "told", "repaired", "absent"].index(s[0]))
        return want, *worst

    with ThreadPoolExecutor(max(1, (os.cpu_count() or 2) // 4)) as pool:
        rows = list(pool.map(one, wanted))
    for want, state, why in rows:
        print(f"{want['n']:>3} {state:9}{want['name']:34}{why}")
    count = {s: sum(r[1] == s for r in rows) for s in ("repaired", "told", "open", "absent")}
    print(", ".join(f"{v} {k}" for k, v in count.items()))


if __name__ == "__main__":
    main()
