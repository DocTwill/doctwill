"""Generated pages that know their printed lines, and the check of a reader's order on them.

Each page is drawn word by word, and the generator records every unit it made: a printed line of a
paragraph, a caption or a footnote, a table cell and a table row. A reader keeps a unit when its words
stand in the reader's text in the same order with nothing between them, compared as letters and digits
after NFKC and case folding. Some pages are painted in another order than they are read: note marks
painted last, lines painted from right to left, table cells painted column by column, columns painted line
by line across the page, a running header painted last. Pages without any of these are plain.

  python -I benchmarks/order/pages.py make SEED COUNT DIR [--writer reportlab|office]
  python -I benchmarks/order/pages.py read DIR OUT.jsonl

`make` draws the pages with reportlab, or writes documents that LibreOffice (`soffice`) turns into PDF.
`read` reads them with the installed doctwill. compare.py sets two readers side by side.
"""

import argparse
import html
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
import time
import unicodedata
from pathlib import Path

W, H = 595, 842
FONT_DIRS = [Path(p) for p in os.environ.get("ORDER_FONTS", "/usr/share/fonts").split(os.pathsep)]
LATIN = [
    "growth",
    "rate",
    "cost",
    "total",
    "share",
    "mean",
    "median",
    "value",
    "region",
    "county",
    "budget",
    "revenue",
    "staff",
    "income",
    "report",
    "survey",
    "sample",
    "patients",
    "cohort",
    "dose",
    "effect",
    "trial",
    "method",
    "result",
    "analysis",
    "period",
    "quarter",
    "über",
    "naïve",
    "café",
    "résumé",
    "façade",
    "données",
    "año",
    "coração",
    "mañana",
    "straße",
    "søster",
    "łódź",
    "žena",
]
OTHER = ["Ελλάδα", "Россия", "данные", "πίνακας"]
NUMBERS = [
    "12.5",
    "1,234",
    "45%",
    "$1,200",
    "€3.50",
    "(12)",
    "n=12",
    "0.05",
    "2019",
    "2,045,000",
    "−3.4",
    "7.25%",
    "18",
    "3/4",
]
# Characters that the Latin fonts lack: drawn as boxes that give no text.
GAPS = ["東京", "数据", "𝑥", "表"]
LABELS = ["Table", "Figure", "Tabelle", "Tableau", "Tabla", "Fig."]
CHINESE = [
    "数据",
    "分析",
    "增长",
    "地区",
    "预算",
    "收入",
    "报告",
    "样本",
    "效果",
    "方法",
    "结果",
    "季度",
    "成本",
    "总计",
    "份额",
]
JAPANESE = [
    "データ",
    "分析",
    "成長",
    "地域",
    "予算",
    "収入",
    "報告",
    "標本",
    "効果",
    "方法",
    "結果",
    "四半期",
    "費用",
    "合計",
]
HEBREW = ["דוח", "תקציב", "הכנסה", "אזור", "צמיחה", "שיעור", "סקר", "מדגם", "תוצאה", "שיטה", "עלות", "סך"]
# Paint orders other than the reading order.
ORDERS = ("marks_last", "reverse_line", "column_major", "interleave", "header")
FAMILIES = {
    "dejavu-sans": ("DejaVuSans.ttf", "DejaVuSans-Bold.ttf"),
    "dejavu-serif": ("DejaVuSerif.ttf", "DejaVuSerif-Bold.ttf"),
    "liberation-sans": ("LiberationSans-Regular.ttf", "LiberationSans-Bold.ttf"),
    "liberation-serif": ("LiberationSerif-Regular.ttf", "LiberationSerif-Bold.ttf"),
}
SCRIPT_FONTS = {"zh": "DroidSansFallbackFull.ttf", "ja": "ipag.ttf", "he": "DejaVuSans.ttf"}


def key(word):
    word = unicodedata.normalize("NFKC", word).casefold()
    return "".join(c for c in word if c.isalnum())


def norm_output(text):
    """The letters and digits of a reader's text, without link targets and HTML tags."""
    text = re.sub(r"\]\([^)\s]*\)", " ", text)
    text = re.sub(r"</?[A-Za-z][^>]{0,200}>", " ", text)
    return key(html.unescape(text))


def keys_of(unit):
    return [key(w) for w in unit["words"] if key(w) and w not in GAPS]


def check(units, text):
    """The units that the text does not keep, and how: a word missing, other text between, or another order."""
    stream = norm_output(text)
    out = []
    for i, unit in enumerate(units):
        keys = keys_of(unit)
        if len(keys) < 2 or "".join(keys) in stream:
            continue
        if any(k not in stream for k in keys):
            out.append({"i": i, "kind": unit["kind"], "why": "missing", "at": None, "n": len(keys)})
            continue
        n = 1
        while n < len(keys) and "".join(keys[: n + 1]) in stream:
            n += 1
        head = "".join(keys[:n])
        later = stream.find(keys[n], stream.find(head) + len(head))
        why = "interrupted" if later >= 0 else "reordered"
        out.append({"i": i, "kind": unit["kind"], "why": why, "at": n, "n": len(keys)})
    return out


def counted(units):
    return sum(len(keys_of(u)) >= 2 for u in units)


def find_font(name):
    for root in FONT_DIRS:
        found = next(iter(sorted(root.rglob(name))), None) if root.is_dir() else None
        if found:
            return found
    return None


class Fonts:
    """The fonts of one page: a family for Latin text and one for each other script."""

    def __init__(self, family):
        from reportlab.pdfbase import pdfmetrics
        from reportlab.pdfbase.ttfonts import TTFont

        self.metrics = pdfmetrics
        self.regular, self.bold = "Helvetica", "Helvetica-Bold"
        self.latin1 = True
        files = FAMILIES.get(family)
        paths = [find_font(f) for f in files] if files else []
        if paths and all(paths):
            self.regular, self.bold = family, family + "-bold"
            for name, path in zip((self.regular, self.bold), paths):
                if name not in pdfmetrics.getRegisteredFontNames():
                    pdfmetrics.registerFont(TTFont(name, str(path)))
            self.latin1 = False
        self.scripts = {}
        for script, file in SCRIPT_FONTS.items():
            path = None if self.latin1 else find_font(file)
            if path:
                name = "script-" + script
                if name not in pdfmetrics.getRegisteredFontNames():
                    pdfmetrics.registerFont(TTFont(name, str(path)))
                self.scripts[script] = name

    def width(self, text, font, size):
        return self.metrics.stringWidth(text, font, size)

    def usable(self, word):
        return not self.latin1 or all(ord(c) < 256 for c in word)


class Page:
    def __init__(self, seed, family=None, plain=False, marks=True):
        self.rng = random.Random(seed)
        rng = self.rng
        self.features = {f for f in ORDERS + ("gaps",) if rng.random() < 0.25}
        if plain:
            self.features -= set(ORDERS)
        self.marks = marks
        self.family = family or rng.choice(sorted(FAMILIES))
        self.fonts = Fonts(self.family)
        self.features.add("font:" + self.family)
        self.size = rng.choice((7.5, 8, 9, 9, 10, 11, 12))
        self.features.add(f"size:{self.size:g}")
        self.scripts = [s for s in self.fonts.scripts if rng.random() < 0.3]
        self.features.update("script:" + s for s in self.scripts)
        self.ops = []
        self.late = []
        self.lines = []
        self.units = []

    def width(self, text, font, size):
        return self.fonts.width(text, font, size)

    def latin_word(self, pool):
        word = self.rng.choice(pool)
        while not self.fonts.usable(word):
            word = self.rng.choice(pool)
        return word

    def paragraph(self, x0, y, width, lines, font, kind="para", mark=False):
        rng, size = self.rng, self.size
        pitch = size * 1.3
        script = rng.choice(self.scripts) if self.scripts and kind == "para" and rng.random() < 0.4 else None
        if script == "he":
            return self.right_to_left(x0, y, width, lines)
        first = True
        for _ in range(lines):
            words, marks, line_ops, x = [], [], [], x0
            while True:
                if script:
                    word = rng.choice(CHINESE if script == "zh" else JAPANESE)
                elif "gaps" in self.features and rng.random() < 0.08 and not self.fonts.latin1:
                    word = rng.choice(GAPS)
                elif first and kind == "caption":
                    word = rng.choice(LABELS)
                elif len(words) == 1 and kind == "caption":
                    word = f"{rng.randint(1, 30)}."
                else:
                    word = self.latin_word(LATIN * 3 + NUMBERS + OTHER)
                first = False
                face = self.fonts.scripts[script] if script else font
                gap = "" if script else " "
                step = self.width(word + gap, face, size)
                if x + step > x0 + width and words:
                    break
                if not script and rng.random() < 0.08:
                    face = self.fonts.bold if font == self.fonts.regular else self.fonts.regular
                    self.features.add("emphasis")
                line_ops.append((face, size, x, y, word))
                words.append(word)
                x += step
                if mark and self.marks and not script and rng.random() < 0.06 and word not in GAPS:
                    number = str(rng.randint(1, 9))
                    at = x - self.width(" ", face, size)
                    op = (self.fonts.regular, size * 0.6, at, y + size * 0.35, number)
                    (self.late if "marks_last" in self.features else line_ops).append(op)
                    marks.append(len(words))
                    words.append(number)
                    x = at + self.width(number + " ", self.fonts.regular, size * 0.6)
                    self.features.add("marks")
            reversed_ = "reverse_line" in self.features and rng.random() < 0.15 and len(line_ops) > 3
            if reversed_:
                line_ops.reverse()
                self.features.add("reversed_once")
            self.ops.extend(line_ops)
            self.units.append(
                {
                    "kind": kind,
                    "words": words,
                    "marks": marks,
                    "reversed": reversed_,
                    "script": script or "latin",
                }
            )
            y -= pitch
        return y - pitch * 0.6

    def right_to_left(self, x0, y, width, lines):
        """Hebrew lines, each word placed from the right edge leftwards, its letters in the order shown."""
        size, face = self.size, self.fonts.scripts["he"]
        pitch = size * 1.3
        for _ in range(lines):
            words, x = [], x0 + width
            while True:
                word = self.rng.choice(HEBREW)
                step = self.width(word + " ", face, size)
                if x - step < x0 and words:
                    break
                x -= self.width(word, face, size)
                self.ops.append((face, size, x, y, word[::-1]))
                x -= self.width(" ", face, size)
                words.append(word)
            self.units.append(
                {"kind": "para", "words": words, "marks": [], "reversed": False, "script": "he"}
            )
            y -= pitch
        return y - pitch * 0.6

    def table(self, x0, y, width, ruled):
        rng = self.rng
        cols, rows = rng.randint(3, 5), rng.randint(3, 7)
        cw, size = width / cols, max(7, self.size - 1)
        cells, row_words, top = {}, [], y
        for r in range(rows):
            words_of_row = []
            for c in range(cols):
                if r == 0:
                    words = [self.latin_word(LATIN) for _ in range(rng.randint(1, 2))]
                elif c == 0:
                    words = [self.latin_word(LATIN) for _ in range(rng.randint(1, 3))]
                else:
                    words = [self.latin_word(NUMBERS)] if rng.random() < 0.9 else []
                x, ops = x0 + c * cw + 3, []
                face = self.fonts.bold if r == 0 else self.fonts.regular
                for w in words:
                    if x + self.width(w, face, size) > x0 + (c + 1) * cw - 2:
                        break
                    ops.append((face, size, x, y, w))
                    x += self.width(w + " ", face, size)
                cells[(r, c)] = ops
                used = [o[4] for o in ops]
                if len(used) >= 2:
                    self.units.append({"kind": "cell", "words": used, "script": "latin"})
                words_of_row.extend(used)
            row_words.append(words_of_row)
            y -= size * 1.9
        order = (
            sorted(cells, key=lambda rc: (rc[1], rc[0])) if "column_major" in self.features else sorted(cells)
        )
        for rc in order:
            self.ops.extend(cells[rc])
        for words in row_words:
            self.units.append({"kind": "row", "words": words, "ruled": ruled, "script": "latin"})
        if ruled:
            self.features.add("ruled")
            for r in range(rows + 1):
                yy = top + size * 1.2 - r * size * 1.9
                self.lines.append((x0, yy, x0 + width, yy))
            for c in range(cols + 1):
                xx = x0 + c * cw
                self.lines.append((xx, top + size * 1.2, xx, top + size * 1.2 - rows * size * 1.9))
        return y - 10

    def draw(self):
        rng = self.rng
        columns = rng.choice((1, 2, 2, 3))
        self.features.add(f"cols{columns}")
        margin, gutter = 50, 18
        cw = (W - 2 * margin - gutter * (columns - 1)) / columns
        if "header" in self.features:
            words = ["Annual", "report", "2024"]
            ops = [(self.fonts.regular, 8, margin + 30 * i, H - 30, w) for i, w in enumerate(words)]
            (self.late if rng.random() < 0.5 else self.ops).extend(ops)
            self.units.append({"kind": "header", "words": words, "script": "latin"})
        streams = []
        for c in range(columns):
            x0, y, start = margin + c * (cw + gutter), H - 60, len(self.ops)
            while y > 120:
                r = rng.random()
                if r < 0.12:
                    y = self.paragraph(x0, y, cw, rng.randint(1, 2), self.fonts.bold, "caption")
                    if rng.random() < 0.7:
                        y = self.table(x0, y, cw, ruled=rng.random() < 0.4)
                elif r < 0.2:
                    y = self.table(x0, y, cw, ruled=rng.random() < 0.4)
                else:
                    y = self.paragraph(x0, y, cw, rng.randint(2, 7), self.fonts.regular, mark=True)
            streams.append(self.ops[start:])
            del self.ops[start:]
        if "interleave" in self.features and columns > 1:
            # Line by line across the columns, as some producers paint.
            while any(streams):
                for s in streams:
                    if s:
                        y = s[0][3]
                        while s and abs(s[0][3] - y) < 1:
                            self.ops.append(s.pop(0))
        else:
            for s in streams:
                self.ops.extend(s)
        words = ["1"] + [self.latin_word(LATIN) for _ in range(rng.randint(4, 9))]
        x = margin
        for i, w in enumerate(words):
            self.ops.append((self.fonts.regular, 7, x, 80 + (2 if i == 0 else 0), w))
            x += self.width(w + " ", self.fonts.regular, 7)
        self.units.append({"kind": "footnote", "words": words, "script": "latin"})

    def save(self, path):
        from reportlab.pdfgen import canvas

        c = canvas.Canvas(str(path), pagesize=(W, H), invariant=1)
        for font, size, x, y, word in self.ops + self.late:
            c.setFont(font, size)
            c.drawString(x, y, word)
        c.setLineWidth(0.5)
        for x0, y0, x1, y1 in self.lines:
            c.line(x0, y0, x1, y1)
        c.showPage()
        c.save()


def drawn(seed, folder, family=None, plain=False, marks=True):
    page = Page(seed, family, plain, marks)
    page.draw()
    page.save(Path(folder) / f"{seed}.pdf")
    return {"case": seed, "writer": "reportlab", "features": sorted(page.features), "units": page.units}


class Office:
    """A document for LibreOffice: paragraphs in one to three columns, captions and tables, in the order a
    word processor keeps them. Units are whole paragraphs, since the program chooses the line breaks."""

    def __init__(self, seed):
        import docx

        self.rng = random.Random(seed)
        self.doc = docx.Document()
        self.units = []
        rng = self.rng
        self.family = rng.choice(("Liberation Sans", "Liberation Serif", "DejaVu Sans", "DejaVu Serif"))
        self.size = rng.choice((8, 9, 10, 11, 12))
        self.columns = rng.choice((1, 2, 2, 3))
        self.features = {"font:" + self.family, f"size:{self.size:g}", f"cols{self.columns}"}

    def run(self, paragraph, text, bold=False, raised=False):
        from docx.shared import Pt

        run = paragraph.add_run(text)
        run.font.name, run.font.size, run.font.bold = self.family, Pt(self.size), bold
        run.font.superscript = raised
        return run

    def text(self, kind="para"):
        from docx.enum.text import WD_ALIGN_PARAGRAPH
        from docx.oxml import OxmlElement
        from docx.oxml.ns import qn

        rng = self.rng
        paragraph = self.doc.add_paragraph()
        script = rng.choice(("latin", "latin", "latin", "zh", "ja", "he")) if kind == "para" else "latin"
        self.features.add("script:" + script)
        n = rng.randint(4, 12) if kind == "caption" else rng.randint(8, 60)
        words, marks = [], []
        if kind == "caption":
            words = [rng.choice(LABELS), f"{rng.randint(1, 30)}."]
            self.run(paragraph, " ".join(words) + " ", bold=True)
        pool = {"zh": CHINESE, "ja": JAPANESE, "he": HEBREW}.get(script, LATIN * 3 + NUMBERS + OTHER)
        joiner = "" if script in ("zh", "ja") else " "
        for i in range(n):
            word = rng.choice(pool)
            self.run(paragraph, word + (joiner if i + 1 < n else ""))
            words.append(word)
            if script == "latin" and kind == "para" and rng.random() < 0.05:
                number = str(rng.randint(1, 9))
                self.run(paragraph, number, raised=True)
                marks.append(len(words))
                words.append(number)
                self.features.add("marks")
        if script == "he":
            ppr = paragraph._p.get_or_add_pPr()
            ppr.append(OxmlElement("w:bidi"))
            for run in paragraph.runs:
                run._r.get_or_add_rPr().append(OxmlElement("w:rtl"))
        elif rng.random() < 0.4:
            paragraph.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
            self.features.add("justified")
        if script in ("zh", "ja"):
            for run in paragraph.runs:
                fonts = run._r.get_or_add_rPr().get_or_add_rFonts()
                fonts.set(qn("w:eastAsia"), "Droid Sans Fallback" if script == "zh" else "IPAGothic")
        self.units.append({"kind": kind, "words": words, "marks": marks, "script": script})

    def table(self):
        from docx.shared import Emu

        rng = self.rng
        cols, rows = rng.randint(3, 5), rng.randint(3, 7)
        table = self.doc.add_table(rows=rows, cols=cols)
        if rng.random() < 0.5:
            table.style = "Table Grid"
            self.features.add("ruled")
        # As wide as the column of the page, so that the program draws it whole.
        table.autofit = False
        for row in table.rows:
            for cell in row.cells:
                cell.width = Emu(int(self.width / cols))
        for r in range(rows):
            row_words = []
            for c in range(cols):
                if r == 0 or c == 0:
                    words = [rng.choice(LATIN) for _ in range(rng.randint(1, 2))]
                else:
                    words = [rng.choice(NUMBERS)] if rng.random() < 0.9 else []
                cell = table.cell(r, c).paragraphs[0]
                if words:
                    self.run(cell, " ".join(words), bold=r == 0)
                if len(words) >= 2:
                    self.units.append({"kind": "cell", "words": words, "script": "latin"})
                row_words.extend(words)
            self.units.append({"kind": "row", "words": row_words, "script": "latin"})

    def write(self, path):
        from docx.oxml import OxmlElement
        from docx.oxml.ns import qn

        rng = self.rng
        section = self.doc.sections[0]
        cols = section._sectPr.find(qn("w:cols"))
        if cols is None:
            cols = OxmlElement("w:cols")
            section._sectPr.append(cols)
        space = 425  # twentieths of a point between the columns, 0.75 cm
        cols.set(qn("w:num"), str(self.columns))
        cols.set(qn("w:space"), str(space))
        text = section.page_width - section.left_margin - section.right_margin
        self.width = (text - (self.columns - 1) * space * 635) / self.columns
        for _ in range(rng.randint(4, 9)):
            r = rng.random()
            if r < 0.15:
                self.text("caption")
                self.table()
            elif r < 0.25:
                self.table()
            else:
                self.text()
        self.doc.save(str(path))


def written(seeds, folder):
    """Documents for LibreOffice, turned into PDF in one call of soffice."""
    soffice = shutil.which("soffice") or shutil.which("libreoffice")
    if not soffice:
        sys.exit("soffice is needed for --writer office")
    folder = Path(folder)
    metas = []
    with tempfile.TemporaryDirectory() as work:
        for seed in seeds:
            doc = Office(seed)
            doc.write(Path(work) / f"{seed}.docx")
            metas.append(
                {"case": seed, "writer": "office", "features": sorted(doc.features), "units": doc.units}
            )
        profile = Path(work) / "profile"
        names = sorted(str(p) for p in Path(work).glob("*.docx"))
        command = [soffice, f"-env:UserInstallation=file://{profile}", "--headless", "--convert-to", "pdf"]
        subprocess.run(
            [*command, "--outdir", str(folder), *names], check=True, capture_output=True, timeout=3600
        )
    return [m for m in metas if (folder / f"{m['case']}.pdf").exists()]


def make(seed, count, folder, writer):
    folder = Path(folder)
    folder.mkdir(parents=True, exist_ok=True)
    seeds = [seed * 100000 + k for k in range(count)]
    metas = written(seeds, folder) if writer == "office" else [drawn(s, folder) for s in seeds]
    for meta in metas:
        (folder / f"{meta['case']}.json").write_text(json.dumps(meta, ensure_ascii=False))


def read(folder, out):
    import doctwill

    folder = Path(folder)
    with open(out, "w") as f:
        for path in sorted(folder.glob("*.json"), key=lambda p: int(p.stem)):
            meta = json.loads(path.read_text())
            start = time.perf_counter()
            try:
                doc = doctwill.load(folder / f"{meta['case']}.pdf")
                text, reflowed, error = doc.content, bool(doc.metadata.get("reflowed_pages")), None
            except BaseException as e:  # noqa: BLE001 - a Rust panic is no Exception, and every page counts
                text, reflowed, error = "", False, f"{type(e).__name__}: {e}"[:200]
            record = {
                "case": meta["case"],
                "writer": meta.get("writer", "reportlab"),
                "features": meta["features"],
                "units": counted(meta["units"]),
                "breaks": check(meta["units"], text) if error is None else [],
                "reflowed": reflowed,
                "error": error,
                "seconds": round(time.perf_counter() - start, 3),
                "text": text,
            }
            f.write(json.dumps(record, ensure_ascii=False) + "\n")


def main():
    cli = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = cli.add_subparsers(dest="mode", required=True)
    m = sub.add_parser("make")
    m.add_argument("seed", type=int)
    m.add_argument("count", type=int)
    m.add_argument("dir")
    m.add_argument("--writer", choices=("reportlab", "office"), default="reportlab")
    r = sub.add_parser("read")
    r.add_argument("dir")
    r.add_argument("out")
    a = cli.parse_args()
    if a.mode == "make":
        make(a.seed, a.count, a.dir, a.writer)
    else:
        read(a.dir, a.out)


if __name__ == "__main__":
    main()
