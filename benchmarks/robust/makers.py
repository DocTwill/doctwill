"""The same short document written by the PDF programs that people use, the words known.

makers.py ROOT               writes the suite with every program that is installed; prints the ones left out
ways.py ROOT --tag TAG       after all.sh: per program and engine, the words found and the words added

The document has a heading with letter spacing, ligatures, small capitals, subscripts, accents, a dropped capital
and, where the program can set them, Hebrew and Japanese. Each program writes it in its own way: TeX with and without
a ToUnicode map, XeTeX and LuaTeX with OpenType fonts, LibreOffice, Chromium, WeasyPrint, groff, Ghostscript, Cairo,
ReportLab, fpdf2 and Typst. A word counts when it stands whole in the reading. Case is not compared, since small
capitals may be mapped to capitals. The sources are written here; the programs run on them without network.

This is the second group of ways, dated 17 December 2026, fixed since 10:40 Taipei time, before any repair was made for it.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from robust import cases

HEAD = "INTRODUCTION AND METHODS"
LIGATURES = "The office staff filed fluent reports on the affinity of seven quick foxes."
CAPS = ("Small capitals:", "The Annual Report")
CHEMISTRY = "Chemistry: CO2 and H2O."
ACCENTS = "Accents: café naïve façade Zürich."
DROP = "Once upon a time there were seven quick foxes in the green valley near the river. " * 3
HEBREW = "שלום עולם"
JAPANESE = "東京都庁で会議"
VERTICAL = "大阪の天気は晴れ"


def expected(*more):
    return " ".join([HEAD, LIGATURES, " ".join(CAPS), CHEMISTRY, ACCENTS, DROP, *more])


def run(folder, *command, env=None):
    done = subprocess.run(
        command,
        cwd=folder,
        capture_output=True,
        timeout=600,
        stdin=subprocess.DEVNULL,
        env={**os.environ, "HOME": str(folder), "TEXMFVAR": str(folder / "texmf-var"), **(env or {})},
        check=False,
    )
    if done.returncode:
        raise RuntimeError(f"{command[0]} exited {done.returncode}: {(done.stdout + done.stderr)[-400:]!r}")


LATEX = r"""\documentclass[12pt]{article}
\usepackage[letterspace=200]{microtype}
\usepackage{lettrine}
%(preamble)s
\pagestyle{empty}
\begin{document}
\section*{\textls[200]{%(head)s}}
%(ligatures)s

%(caps0)s \textsc{%(caps1)s}.

Chemistry: CO\textsubscript{2} and H\textsubscript{2}O.

%(accents)s

\lettrine{O}{nce} %(drop)s
%(more)s
\end{document}
"""


def latex(engine, preamble, accents=r"Accents: caf\'e na\"\i ve fa\c{c}ade Z\"urich.", more="", words=()):
    def make(folder):
        source = LATEX % {
            "preamble": preamble,
            "head": HEAD,
            "ligatures": LIGATURES,
            "caps0": CAPS[0],
            "caps1": CAPS[1],
            "accents": accents,
            "drop": DROP.removeprefix("Once "),
            "more": more,
        }
        (folder / "doc.tex").write_text(source)
        run(folder, engine, "-interaction=nonstopmode", "-halt-on-error", "doc.tex")
        return (folder / "doc.pdf").read_bytes(), expected(*words)

    return make


HTML = """<!DOCTYPE html><html lang="en"><head><meta charset="utf-8"><style>
@page { size: A4; margin: 2cm; }
body { font-family: "Linux Libertine O", "DejaVu Serif", serif; font-size: 12pt; }
h1 { letter-spacing: 0.2em; font-size: 14pt; }
.sc { font-variant: small-caps; }
p.drop::first-letter { float: left; font-size: 3.4em; line-height: 0.8; padding-right: 4px; }
.he { font-family: "DejaVu Sans", "DejaVu Sans", sans-serif; }
.ja { font-family: "Noto Serif CJK JP", serif; }
.v { writing-mode: vertical-rl; height: 8em; }
</style></head><body>
<h1>%(head)s</h1>
<p>%(ligatures)s</p>
<p>%(caps0)s <span class="sc">%(caps1)s</span>.</p>
<p>Chemistry: CO<sub>2</sub> and H<sub>2</sub>O.</p>
<p>%(accents)s</p>
<p class="drop">%(drop)s</p>
<p class="he" dir="rtl" lang="he">%(hebrew)s</p>
<p class="ja" lang="ja">%(japanese)s</p>
<div class="ja v" lang="ja">%(vertical)s</div>
</body></html>
"""


def html():
    return HTML % {
        "head": HEAD,
        "ligatures": LIGATURES,
        "caps0": CAPS[0],
        "caps1": CAPS[1],
        "accents": ACCENTS,
        "drop": DROP,
        "hebrew": HEBREW,
        "japanese": JAPANESE,
        "vertical": VERTICAL,
    }


def chromium(folder):
    script = (
        "from playwright.sync_api import sync_playwright\n"
        "with sync_playwright() as p:\n"
        "    b = p.chromium.launch(args=['--no-sandbox'])\n"
        "    page = b.new_page()\n"
        "    page.set_content(open('doc.html', encoding='utf-8').read())\n"
        "    page.pdf(path='doc.pdf', format='A4')\n"
        "    b.close()\n"
    )
    (folder / "doc.html").write_text(html())
    (folder / "make.py").write_text(script)
    run(
        folder,
        MAKERS / "bin/python",
        "-I",
        "make.py",
        env={"PLAYWRIGHT_BROWSERS_PATH": str(Path.home() / ".cache/ms-playwright")},
    )
    return (folder / "doc.pdf").read_bytes(), expected(HEBREW, JAPANESE, VERTICAL)


def weasyprint(folder):
    (folder / "doc.html").write_text(html())
    run(folder, MAKERS / "bin/weasyprint", "doc.html", "doc.pdf")
    return (folder / "doc.pdf").read_bytes(), expected(HEBREW, JAPANESE, VERTICAL)


FODT = """<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.3"
 office:mimetype="application/vnd.oasis.opendocument.text">
<office:font-face-decls>
 <style:font-face style:name="Libertine" svg:font-family="'Linux Libertine G'" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"/>
 <style:font-face style:name="David" svg:font-family="'DejaVu Sans'" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"/>
 <style:font-face style:name="Noto" svg:font-family="'Noto Serif CJK JP'" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"/>
</office:font-face-decls>
<office:automatic-styles>
 <style:style style:name="Body" style:family="paragraph"><style:text-properties style:font-name="Libertine" fo:font-size="12pt" style:font-name-complex="David" style:font-name-asian="Noto"/></style:style>
 <style:style style:name="Head" style:family="paragraph" style:parent-style-name="Body"><style:text-properties fo:letter-spacing="0.08cm" fo:font-size="14pt" fo:font-weight="bold"/></style:style>
 <style:style style:name="Drop" style:family="paragraph" style:parent-style-name="Body"><style:paragraph-properties><style:drop-cap style:length="1" style:lines="3" style:distance="0.1cm"/></style:paragraph-properties></style:style>
 <style:style style:name="Rtl" style:family="paragraph" style:parent-style-name="Body"><style:paragraph-properties style:writing-mode="rl-tb" fo:text-align="end"/><style:text-properties style:language-complex="he" style:country-complex="IL"/></style:style>
 <style:style style:name="Caps" style:family="text"><style:text-properties fo:font-variant="small-caps"/></style:style>
 <style:style style:name="Sub" style:family="text"><style:text-properties style:text-position="sub 58%%"/></style:style>
</office:automatic-styles>
<office:body><office:text>
 <text:p text:style-name="Head">%(head)s</text:p>
 <text:p text:style-name="Body">%(ligatures)s</text:p>
 <text:p text:style-name="Body">%(caps0)s <text:span text:style-name="Caps">%(caps1)s</text:span>.</text:p>
 <text:p text:style-name="Body">Chemistry: CO<text:span text:style-name="Sub">2</text:span> and H<text:span text:style-name="Sub">2</text:span>O.</text:p>
 <text:p text:style-name="Body">%(accents)s</text:p>
 <text:p text:style-name="Drop">%(drop)s</text:p>
 <text:p text:style-name="Rtl">%(hebrew)s</text:p>
 <text:p text:style-name="Body">%(japanese)s</text:p>
</office:text></office:body></office:document>
"""


def libreoffice(tagged):
    def make(folder):
        (folder / "doc.fodt").write_text(
            FODT
            % {
                "head": HEAD,
                "ligatures": LIGATURES,
                "caps0": CAPS[0],
                "caps1": CAPS[1],
                "accents": ACCENTS,
                "drop": DROP,
                "hebrew": HEBREW,
                "japanese": JAPANESE,
            }
        )
        export = 'pdf:writer_pdf_Export:{"UseTaggedPDF":{"type":"boolean","value":"%s"}}' % (
            "true" if tagged else "false"
        )
        run(
            folder,
            "soffice",
            "--headless",
            "--norestore",
            f"-env:UserInstallation=file://{folder}/profile",
            "--convert-to",
            export,
            "doc.fodt",
        )
        return (folder / "doc.pdf").read_bytes(), expected(HEBREW, JAPANESE)

    return make


TROFF = """.ps 12
.vs 15
.ft B
INTRODUCTION AND METHODS
.ft R
.sp
%(ligatures)s
.sp
%(caps0)s The Annual Report.
.sp
Chemistry: CO\\d2\\u and H\\d2\\uO.
.sp
Accents: caf\\['e] na\\[:i]ve fa\\[,c]ade Z\\[:u]rich.
.sp
%(drop)s
"""


def troff():
    return TROFF % {"ligatures": LIGATURES, "caps0": CAPS[0], "drop": DROP}


def groff_pdf(folder):
    (folder / "doc.tr").write_text(troff())
    done = subprocess.run(
        ["groff", "-Tpdf", "doc.tr"], cwd=folder, capture_output=True, timeout=120, check=True
    )
    return done.stdout, expected()


def ghostscript(folder):
    (folder / "doc.tr").write_text(troff())
    ps = subprocess.run(
        ["groff", "-Tps", "doc.tr"], cwd=folder, capture_output=True, timeout=120, check=True
    ).stdout
    (folder / "doc.ps").write_bytes(ps)
    run(folder, "ps2pdf", "doc.ps", "doc.pdf")
    return (folder / "doc.pdf").read_bytes(), expected()


def again(program, first):
    """A PDF of another program written again: Ghostscript and Cairo write the text in their own way."""

    def make(folder):
        raw, words = MAKERS_LIST[first](folder)
        (folder / "in.pdf").write_bytes(raw)
        if program == "gs":
            run(
                folder,
                "gs",
                "-q",
                "-dNOPAUSE",
                "-dBATCH",
                "-dSAFER",
                "-sDEVICE=pdfwrite",
                "-o",
                "out.pdf",
                "in.pdf",
            )
        else:
            run(folder, "pdftocairo", "-pdf", "in.pdf", "out.pdf")
        return (folder / "out.pdf").read_bytes(), words

    return make


def reportlab(folder):
    script = r"""
from reportlab.pdfgen import canvas
c = canvas.Canvas("doc.pdf")
t = c.beginText(72, 760)
t.setFont("Helvetica-Bold", 14); t.setCharSpace(2.5); t.textLine(%(head)r); t.setCharSpace(0)
t.setFont("Helvetica", 12)
t.textLine(%(ligatures)r)
t.textOut(%(caps0)r + " "); t.setFont("Helvetica", 9); t.textLine(%(caps1)r.upper())
t.setFont("Helvetica", 12); t.textOut("Chemistry: CO"); t.setRise(-3); t.textOut("2"); t.setRise(0); t.textOut(" and H")
t.setRise(-3); t.textOut("2"); t.setRise(0); t.textLine("O.")
t.textLine(%(accents)r)
for line in %(drop)r.split(". "):
    t.textLine(line)
c.drawText(t); c.showPage(); c.save()
"""
    (folder / "make.py").write_text(
        script
        % {
            "head": HEAD,
            "ligatures": LIGATURES,
            "caps0": CAPS[0],
            "caps1": CAPS[1],
            "accents": ACCENTS,
            "drop": DROP,
        }
    )
    run(folder, MAKERS / "bin/python", "-I", "make.py")
    return (folder / "doc.pdf").read_bytes(), expected()


def fpdf(folder):
    script = r"""
from fpdf import FPDF
p = FPDF(); p.add_page()
p.add_font("Serif", "", "/usr/share/fonts/truetype/dejavu/DejaVuSerif.ttf")
p.set_font("Serif", size=12)
try:
    p.set_text_shaping(True)
except Exception:
    pass
p.set_char_spacing(3); p.cell(text=%(head)r, new_x="LMARGIN", new_y="NEXT"); p.set_char_spacing(0)
for line in (%(ligatures)r, %(caps0)r + " " + %(caps1)r, "Chemistry: CO2 and H2O.", %(accents)r, *%(drop)r.strip().split(". ")):
    p.cell(text=line, new_x="LMARGIN", new_y="NEXT")
p.output("doc.pdf")
"""
    (folder / "make.py").write_text(
        script
        % {
            "head": HEAD,
            "ligatures": LIGATURES,
            "caps0": CAPS[0],
            "caps1": CAPS[1],
            "accents": ACCENTS,
            "drop": DROP,
        }
    )
    run(folder, MAKERS / "bin/python", "-I", "make.py")
    return (folder / "doc.pdf").read_bytes(), expected()


TYPST = """#set page(paper: "a4")
#set text(size: 12pt)
#text(tracking: 0.2em, weight: "bold")[%(head)s]

%(ligatures)s

%(caps0)s #smallcaps[%(caps1)s].

Chemistry: CO#sub[2] and H#sub[2]O.

%(accents)s

%(drop)s

#text(lang: "he", font: "DejaVu Sans")[%(hebrew)s]

#text(lang: "ja", font: "Noto Serif CJK JP")[%(japanese)s]
"""


def typst(folder):
    (folder / "doc.typ").write_text(
        TYPST
        % {
            "head": HEAD,
            "ligatures": LIGATURES,
            "caps0": CAPS[0],
            "caps1": CAPS[1],
            "accents": ACCENTS,
            "drop": DROP,
            "hebrew": HEBREW,
            "japanese": JAPANESE,
        }
    )
    script = "import typst\nopen('doc.pdf', 'wb').write(typst.compile('doc.typ', font_paths=['/usr/share/fonts']))\n"
    (folder / "make.py").write_text(script)
    run(folder, MAKERS / "bin/python", "-I", "make.py")
    return (folder / "doc.pdf").read_bytes(), expected(HEBREW, JAPANESE)


MAKERS = Path(os.environ.get("MAKERS", Path.home() / "run/cache/envs/makers"))
XE = (
    r"\usepackage{fontspec}\setmainfont{Linux Libertine O}\renewcommand\textls[2][]{{\addfontfeature{LetterSpace=20}#2}}"
    r"\usepackage{xeCJK}\setCJKmainfont{Noto Serif CJK JP}"
)  # Hebrew needs bidi, which breaks lettrine
MAKERS_LIST = {
    "pdflatex-type1-no-tounicode": latex("pdflatex", ""),
    "pdflatex-t1-tounicode": latex(
        "pdflatex", r"\usepackage[T1]{fontenc}\usepackage{lmodern}\input{glyphtounicode}\pdfgentounicode=1"
    ),
    "xelatex-opentype": latex("xelatex", XE, accents=ACCENTS, more=f"\n{JAPANESE}\n", words=(JAPANESE,)),
    "lualatex-opentype": latex(
        "lualatex", r"\usepackage{fontspec}\setmainfont{Linux Libertine O}", accents=ACCENTS
    ),
    "libreoffice": libreoffice(False),
    "libreoffice-tagged": libreoffice(True),
    "chromium": chromium,
    "weasyprint": weasyprint,
    "groff": groff_pdf,
    "ghostscript-from-postscript": ghostscript,
    "ghostscript-from-chromium": again("gs", "chromium"),
    "cairo-from-chromium": again("cairo", "chromium"),
    "ghostscript-from-pdflatex": again("gs", "pdflatex-t1-tounicode"),
    "cairo-from-pdflatex": again("cairo", "pdflatex-t1-tounicode"),
    "reportlab": reportlab,
    "fpdf2": fpdf,
    "typst": typst,
}


def suite(root):
    rows = []
    for name, make in MAKERS_LIST.items():
        with tempfile.TemporaryDirectory() as folder:
            try:
                raw, text = make(Path(folder))
            except (RuntimeError, OSError, subprocess.SubprocessError) as exc:
                print(f"{name}: left out, {str(exc)[:300]}")
                continue
        rows.append(
            cases.case(
                root, "makers", "synthetic", "pdf", raw, "good", raw, way=name, expected=text, fold=True
            )
        )
        print(f"{name}: {len(raw):,} bytes")
    cases.write(root, rows)
    (root / "limits.json").write_text(json.dumps({"programs": [r["way"] for r in rows]}) + "\n")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("root", type=Path)
    args = p.parse_args()
    if not shutil.which("pdftotext"):
        print("poppler-utils is missing: Cairo is left out")
    suite(args.root)


if __name__ == "__main__":
    main()
