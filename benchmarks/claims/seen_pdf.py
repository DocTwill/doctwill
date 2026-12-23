"""Which words of a PDF a person sees: the rule of a study of lost PDF text, taken into the benchmark on 17 December 2026.

The rule and its pipeline come from `reports/pdf-lost/` (REPORT.md, seen_reference.py and tools/seen1.py, status1.py
and classify.py), as the corpus numbers of that report apply it; nothing here is fitted to a reader. It reads the PDF
alone, through pdftotext and pdfinfo (poppler, the program of the old reference), Ghostscript and MuPDF, and never a
reader's output.

The words are those of `pdftotext -bbox`. A word is not seen when
  - its centre lies outside the crop box (`outside`);
  - more than half of its glyphs are clipped away: MuPDF finds them without its clip test and not with it (`clipped`);
  - more than half are drawn in render mode 3 or 7 (`invisible`), unless more than half lie on a picture painted
    before them, which keeps the text layer of a scan;
  - more than half have an opacity under 0.05 (`transparent`);
  - its box shows no pixel change between the page rendered with and without text, and more than half of its glyphs
    lie under a picture or fill painted later (`covered`) or are white (`white`);
  - MuPDF finds no glyph for it and its box shows no ink (`no glyph`).
A token of a seen word painted again over itself counts once: of two seen occurrences of one token on a page whose
word boxes overlap by IoU 0.3 or more, the later one is a `second paint`, looked for among the next 39 occurrences of
the token. Everything else is seen, page numbers, running heads and watermarks included. The seen reference is the
old reference less the tokens that are not seen, counted as a multiset.

Since 23 December 2026 (rule 18 of CONDITIONS-040.md) it also names the seen words that belong to a later copy of a
running head or foot, by Poppler's words and their places alone (later_copies()), and the two halves of the words that
the end of a line divides, by Poppler's lines alone (rule 19, divided()).
"""

from __future__ import annotations

import html
import itertools
import math
import re
import subprocess
import tempfile
import unicodedata
from collections import defaultdict
from pathlib import Path

REASONS = ("outside", "clipped", "invisible", "transparent", "covered", "white", "no glyph", "second paint")
DPI = 72  # Ghostscript's renders for the pixel change in a word's box
INK = 48  # a pixel changes when its grey level moves by more than this
TIMEOUT = 1200
WORD = re.compile(
    r'<word xMin="(-?[\d.]+)" yMin="(-?[\d.]+)" xMax="(-?[\d.]+)" yMax="(-?[\d.]+)">(.*?)</word>'
)
BOX = re.compile(r"Page\s+(\d+)\s+(MediaBox|CropBox|rot):\s+(.*)")
HEIGHT = re.compile(r'width="[\d.]+" height="([\d.]+)"')
EDGE = 1 / 8  # running heads stand in the top eighth of a page, running feet in the bottom eighth
LEVEL = 3.0  # points between the heights of two copies of a running head, at most
COPIES = 3  # pages on which it stands, at least
PART = 1.5  # a gap wider than this many heights of a word parts the left, the middle and the right of a head
LINE_OR_WORD = re.compile(r"<(line)\b|<word [^>]*>([^<]*)</word>")
HYPHENS = "-\u00ad\u2010"  # the hyphen, the soft hyphen and U+2010, at the end of a line


def transparent(span):
    """Whether a span is drawn with an opacity under 0.05; an opacity of 0 is the most transparent of all, and a span
    without one is opaque."""
    opacity = span.get("opacity")
    return opacity is not None and opacity < 0.05


def crop_frame(found):
    """The crop box in pdftotext's frame of a page (media box, origin top left, turned with the page), or None."""
    if "MediaBox" not in found or "CropBox" not in found:
        return None
    mx0, my0, mx1, my1 = found["MediaBox"]
    cx0, cy0, cx1, cy1 = found["CropBox"]
    wide, high = mx1 - mx0, my1 - my0
    rot = int(found.get("rot", [0])[0]) % 360
    points = []
    for u, v in ((cx0 - mx0, my1 - cy1), (cx1 - mx0, my1 - cy0)):
        points.append(
            {0: (u, v), 90: (high - v, u), 180: (wide - u, high - v), 270: (v, wide - u)}.get(rot, (u, v))
        )
    (a, b), (c, d) = points
    return [min(a, c), min(b, d), max(a, c), max(b, d)]


def pgm(path):
    """A binary PGM picture as a numpy array."""
    import numpy as np

    data = Path(path).read_bytes()
    at, fields = 2, []
    while len(fields) < 3:
        while data[at : at + 1].isspace():
            at += 1
        if data[at : at + 1] == b"#":
            at = data.index(b"\n", at) + 1
            continue
        end = at
        while not data[end : end + 1].isspace():
            end += 1
        fields.append(int(data[at:end]))
        at = end
    at += 1
    wide, high = fields[0], fields[1]
    return np.frombuffer(data[at : at + wide * high], dtype=np.uint8).reshape(high, wide)


def printed(pdf):
    """[(crop, [[x0, y0, x1, y1, word], ...], height)] per page: the crop box in pdftotext's frame (None where pdfinfo
    gives none), pdftotext's words and the height of the page as pdftotext gives it."""
    found = subprocess.run(
        ["pdftotext", "-bbox", str(pdf), "-"], capture_output=True, text=True, timeout=TIMEOUT, check=False
    ).stdout
    info = subprocess.run(
        ["pdfinfo", "-box", "-f", "1", "-l", "100000", str(pdf)],
        capture_output=True,
        text=True,
        timeout=TIMEOUT,
        check=False,
    ).stdout
    frames = defaultdict(dict)
    for n, kind, values in BOX.findall(info):
        frames[int(n)][kind] = [float(v) for v in values.split()]
    pages = []
    for n, chunk in enumerate(found.split("<page ")[1:], 1):
        words = [
            [float(a), float(b), float(c), float(d), html.unescape(t)]
            for a, b, c, d, t in WORD.findall(chunk)
        ]
        size = HEIGHT.match(chunk)
        pages.append((crop_frame(frames.get(n, {})), words, float(size[1]) if size else 0.0))
    return pages


def boxes(pdf, scratch):
    """The pages of printed(), each word with two values more: the pixels of its box that change when Ghostscript
    renders the page without text, and all pixels of its box (both None where a page did not render)."""
    import numpy as np

    pages = printed(pdf)
    with (
        tempfile.TemporaryDirectory(dir=scratch) as with_text,
        tempfile.TemporaryDirectory(dir=scratch) as without,
    ):
        for folder, flags in ((with_text, []), (without, ["-dFILTERTEXT"])):
            command = ["gs", "-q", "-dNOPAUSE", "-dBATCH", "-dSAFER", "-sDEVICE=pgmraw", f"-r{DPI}"]
            command += [
                "-dTextAlphaBits=1",
                "-dGraphicsAlphaBits=1",
                f"-sOutputFile={folder}/p%05d.pgm",
                *flags,
            ]
            subprocess.run([*command, str(pdf)], capture_output=True, timeout=TIMEOUT, check=False)
        for i, (_crop, words, _height) in enumerate(pages, 1):
            one, two = Path(with_text) / f"p{i:05d}.pgm", Path(without) / f"p{i:05d}.pgm"
            a = pgm(one) if one.exists() else None
            b = pgm(two) if two.exists() else None
            if a is None or b is None or a.shape != b.shape:
                for word in words:
                    word += [None, None]
                continue
            change = np.abs(a.astype(np.int16) - b.astype(np.int16)) > INK
            scale = DPI / 72
            for word in words:
                x0, y0 = max(0, int(word[0] * scale)), max(0, int(word[1] * scale))
                x1 = min(a.shape[1], max(math.ceil(word[2] * scale), x0 + 1))
                y1 = min(a.shape[0], max(math.ceil(word[3] * scale), y0 + 1))
                area = max(0, x1 - x0) * max(0, y1 - y0)
                word += [int(change[y0:y1, x0:x1].sum()) if area else 0, area]
            one.unlink(missing_ok=True)
            two.unlink(missing_ok=True)
    return pages


def light(colour):
    if not colour:
        return False
    if len(colour) == 1:
        return colour[0] >= 0.95
    if len(colour) == 3:
        return min(colour) >= 0.95
    if len(colour) == 4:
        return max(colour) <= 0.05
    return False


class Grid:
    """Rectangles by the cells of a grid, to find those near a box."""

    def __init__(self, rects, cell):
        self.cell, self.cells, self.rects = cell, defaultdict(list), rects
        for i, r in enumerate(rects):
            for gx in range(int(r[0] // cell), int(r[2] // cell) + 1):
                for gy in range(int(r[1] // cell), int(r[3] // cell) + 1):
                    self.cells[gx, gy].append(i)

    def near(self, x0, y0, x1, y1):
        found, c = set(), self.cell
        if (x1 - x0) * (y1 - y0) > 4e6:
            return found
        for gx in range(int(x0 // c), int(x1 // c) + 1):
            for gy in range(int(y0 // c), int(y1 // c) + 1):
                for i in self.cells.get((gx, gy), ()):
                    r = self.rects[i]
                    if r[0] <= x1 and r[2] >= x0 and r[1] <= y1 and r[3] >= y0:
                        found.add(i)
        return found


def glyphs(pdf, pages):
    """MuPDF's view of every pdftotext word, in the same order: per page a list of rows [glyphs, clipped, invisible,
    white, transparent, covered, on a picture], counting the glyphs that make the word (a run of glyphs in paint order
    that spells it inside its box; of two copies the one that fits the box best, and one that is not clipped wins a
    tie; else every glyph in the box whose letter is in the word); None for a page that MuPDF cannot read."""
    import pymupdf

    plain = pymupdf.TEXT_PRESERVE_LIGATURES | pymupdf.TEXT_PRESERVE_WHITESPACE | pymupdf.TEXT_PRESERVE_SPANS
    clipped_too = plain | pymupdf.TEXT_CLIP

    def keys(page, flags):
        out = set()
        for block in page.get_text("rawdict", flags=flags)["blocks"]:
            for line in block.get("lines", []):
                for span in line["spans"]:
                    for c in span["chars"]:
                        out.add((round(c["origin"][0], 2), round(c["origin"][1], 2), c["c"]))
        return out

    result = []
    with pymupdf.open(pdf) as doc:
        for n, (_crop, words, _height) in enumerate(pages):
            if n >= doc.page_count:
                result.append(None)
                continue
            page = doc[n]
            cx, cy = page.cropbox_position
            mw, mh = page.mediabox.width, page.mediabox.height
            rot = page.rotation % 360

            def turn(x, y, cx=cx, cy=cy, mw=mw, mh=mh, rot=rot):
                x, y = x + cx, y + cy
                return {0: (x, y), 90: (mh - y, x), 180: (mw - x, mh - y), 270: (y, mw - x)}.get(rot, (x, y))

            def rect(r, turn=turn):
                a, b = turn(r[0], r[1]), turn(r[2], r[3])
                return (min(a[0], b[0]), min(a[1], b[1]), max(a[0], b[0]), max(a[1], b[1]))

            try:
                visible, every = keys(page, clipped_too), keys(page, plain)
                trace, log = page.get_texttrace(), page.get_bboxlog()
            except Exception:  # noqa: BLE001 - a page MuPDF cannot read is judged by its pixels alone
                result.append(None)
                continue
            page_area = max(1.0, mw * mh)
            pictures, fills = [], []
            for k, entry in enumerate(log):
                kind, r = entry[0], rect(entry[1])
                if kind in ("fill-image", "fill-imgmask", "fill-shade"):
                    pictures.append((r, k))
                elif kind == "fill-path" and (r[2] - r[0]) * (r[3] - r[1]) >= 0.25 * 0.25 * page_area * 0.05:
                    fills.append((r, k))
            covers = pictures + fills
            chars = []
            for span in trace:
                invisible = span["type"] == 3
                white = light(span.get("color"))
                faint = transparent(span)
                for c in span["chars"]:
                    letter = unicodedata.normalize("NFKC", chr(c[0])).casefold()
                    if not letter.strip():
                        continue
                    key = (round(c[2][0], 2), round(c[2][1], 2), chr(c[0]))
                    r = rect(c[3])
                    hidden = key in every and key not in visible
                    centre = ((r[0] + r[2]) / 2, (r[1] + r[3]) / 2)
                    chars.append((*centre, letter, hidden, invisible, white, faint, span["seqno"], r))
            grid = Grid([(c[0], c[1], c[0], c[1]) for c in chars], 12.0)

            def inside(c, box, tol):
                return box[0] - tol <= c[0] <= box[2] + tol and box[1] - tol <= c[1] <= box[3] + tol

            def run(k, target, box, chars=chars, inside=inside):
                got, found = "", []
                while k < len(chars) and len(got) < len(target):
                    c = chars[k]
                    if not inside(c, box, 2.0):
                        return None
                    got += c[2]
                    if not target.startswith(got):
                        return None
                    found.append(k)
                    k += 1
                return found if got == target else None

            rows = []
            for word in words:
                x0, y0, x1, y1, text = word[:5]
                target = "".join(unicodedata.normalize("NFKC", text).casefold().split())
                close = grid.near(x0 - 2, y0 - 2, x1 + 2, y1 + 2)
                best, best_fit = None, -1.0
                for k in sorted(close):
                    c = chars[k]
                    if not target or not target.startswith(c[2]) or not inside(c, (x0, y0, x1, y1), 1.0):
                        continue
                    found = run(k, target, (x0, y0, x1, y1))
                    if found is None:
                        continue
                    union_box = (
                        min(chars[i][8][0] for i in found),
                        min(chars[i][8][1] for i in found),
                        max(chars[i][8][2] for i in found),
                        max(chars[i][8][3] for i in found),
                    )
                    fit = iou(union_box, (x0, y0, x1, y1)) + 1e-3 * (not any(chars[i][3] for i in found))
                    if fit > best_fit:
                        best, best_fit = found, fit
                if best is not None:
                    hits = [chars[i] for i in best]
                else:
                    letters = set(target)
                    hits = [
                        chars[i]
                        for i in close
                        if chars[i][2] in letters and inside(chars[i], (x0, y0, x1, y1), 1.0)
                    ]
                covered = on_picture = 0
                for c in hits:
                    if any(k > c[7] and r[0] <= c[0] <= r[2] and r[1] <= c[1] <= r[3] for r, k in covers):
                        covered += 1
                    if any(k < c[7] and r[0] <= c[0] <= r[2] and r[1] <= c[1] <= r[3] for r, k in pictures):
                        on_picture += 1
                rows.append(
                    [
                        len(hits),
                        sum(c[3] for c in hits),
                        sum(bool(c[4]) for c in hits),
                        sum(c[5] for c in hits),
                        sum(c[6] for c in hits),
                        covered,
                        on_picture,
                    ]
                )
            result.append(rows)
    return result


def iou(a, b):
    """The overlap of two boxes over their union."""
    ix = max(0.0, min(a[2], b[2]) - max(a[0], b[0]))
    iy = max(0.0, min(a[3], b[3]) - max(a[1], b[1]))
    inter = ix * iy
    if inter <= 0:
        return 0.0
    union = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - inter
    return inter / union if union > 0 else 0.0


def reason(row, diff, area, inside):
    """Why a word is not seen, or None."""
    if not inside:
        return "outside"
    count, clipped, invisible, white, faint, covered, on_picture = row[:7]
    if count == 0:
        return "no glyph" if diff == 0 and area > 0 else None
    half = count / 2
    if clipped > half:
        return "clipped"
    if invisible > half:
        return None if on_picture > half else "invisible"
    if faint > half:
        return "transparent"
    if diff == 0 and area > 0:
        if covered > half:
            return "covered"
        if white > half:
            return "white"
    return None


def edge_lines(crop, found, height, words):
    """The lines in the top and in the bottom eighth of a page (of its crop box, where it has one), parted at wide
    gaps: [(edge, distance of the line's middle from that edge, its tokens, the indices of its words)]."""
    top, bottom = (crop[1], crop[3]) if crop else (0.0, height)
    middle = [(w[1] + w[3]) / 2 for w in found]
    out = []
    for edge in ("top", "bottom"):
        away = [y - top if edge == "top" else bottom - y for y in middle]
        rows = []  # [distance of the first word, its words]
        for j in sorted(range(len(found)), key=lambda j: (middle[j], found[j][0])):
            if not 0 <= away[j] <= EDGE * (bottom - top):
                continue
            if rows and abs(away[j] - rows[-1][0]) <= (found[j][3] - found[j][1]) / 2:
                rows[-1][1].append(j)
            else:
                rows.append((away[j], [j]))
        for _, row in rows:
            row.sort(key=lambda j: found[j][0])
            lines = [[row[0]]]
            for a, b in itertools.pairwise(row):
                high = max(found[a][3] - found[a][1], found[b][3] - found[b][1])
                if found[b][0] - found[a][2] > PART * high:
                    lines.append([])
                lines[-1].append(b)
            for line in lines:
                tokens = [t for j in line for t in words(found[j][4])]
                if tokens:
                    out.append((edge, sum(away[j] for j in line) / len(line), tokens, line))
    return out


def head_names(tokens, page):
    """The names under which a line may be the same as a line of another page: its tokens with every number as "#"; of
    a line of numbers alone, each number as it is or, for a page number, less the number of the page."""
    numbers = [t.isascii() and t.isdigit() for t in tokens]
    if not all(numbers):
        return [tuple("#" if n else t for t, n in zip(tokens, numbers))]
    if len(tokens) > 3:
        return []  # the row of a table
    return list(itertools.product(*((("stays", int(t)), ("grows", int(t) - page)) for t in tokens)))


def later_copies(pages, words):
    """Per page, the indices of the words that belong to a later copy of a running head or foot.

    A running head or foot is a line in the top or the bottom eighth of a page whose words, numbers aside, stand at
    the same height (from that edge of the page, 3 points apart at most) on three pages or more. A wide gap parts a
    line, so that the left, the middle and the right of a head are each judged alone. A line of numbers alone is one
    where each number stays the same or grows with the pages, as a page number does. The first copy in the order of
    the pages is no later copy. The rule reads the page and knows of no reader."""
    groups = defaultdict(list)  # (edge, name) -> [[height of the first copy, {page: [copy, ...]}], ...]
    for n, (crop, found, height, *_) in enumerate(pages):
        for edge, away, tokens, line in edge_lines(crop, found, height, words):
            for name in head_names(tokens, n):
                for group in groups[edge, name]:
                    if abs(group[0] - away) <= LEVEL:
                        break
                else:
                    group = [away, defaultdict(list)]
                    groups[edge, name].append(group)
                group[1][n].append(line)
    later = [set() for _ in pages]
    for _, copies in (group for found in groups.values() for group in found):
        if len(copies) >= COPIES:
            for n, line in [(page, line) for page in sorted(copies) for line in copies[page]][1:]:
                later[n].update(line)
    return later


def divided(pdf, words):
    """The words that the end of a line divides, in the order of the pages: [(first half, second half), ...], by the
    tokenizer `words`. The lines and their order are Poppler's (pdftotext -bbox-layout), over the ends of columns and
    pages too. The last word of a line ends with a hyphen after a letter, and the next line begins with a letter; the
    halves are the last token of the one word and the first of the other. The page does not say whether the hyphen
    belongs to the word. The rule knows of no reader."""
    found = subprocess.run(
        ["pdftotext", "-bbox-layout", str(pdf), "-"],
        capture_output=True,
        text=True,
        errors="replace",
        timeout=TIMEOUT,
        check=False,
    ).stdout
    pairs, last, begins = [], "", False
    for line, text in LINE_OR_WORD.findall(found):
        if line:
            begins = True
            continue
        word = unicodedata.normalize("NFKC", html.unescape(text))
        if begins and last[-1:] in HYPHENS and last[-2:-1].isalpha() and word[:1].isalpha():
            pair = [*words(last)[-1:], *words(word)[:1]]
            if len(pair) == 2 and words(" ".join(pair)) == pair:
                pairs.append(tuple(pair))
        last, begins = word, False
    return pairs


def places(pdf, scratch, words):
    """Every word of a PDF where pdftotext puts it: per page a list of {"page", "box", "word", "reason", "unseen"},
    with `reason` the cause by which the word is not seen (None where it is seen, "second paint" where every token
    of it is one), `unseen` the tokens of it that are not seen, by the tokenizer `words`, and `copies` those that are
    seen and belong to a later copy of a running head or foot (later_copies())."""
    pages = boxes(pdf, scratch)
    status = glyphs(pdf, pages)
    later = later_copies(pages, words)
    out = []
    for n, (crop, found, _height) in enumerate(pages):
        rows = status[n] if n < len(status) and status[n] is not None else None
        tokens = []  # [token, word index, reason]
        for j, word in enumerate(found):
            row = rows[j] if rows is not None and j < len(rows) else [0] * 7
            cx, cy = (word[0] + word[2]) / 2, (word[1] + word[3]) / 2
            inside = crop is None or (crop[0] - 1 <= cx <= crop[2] + 1 and crop[1] - 1 <= cy <= crop[3] + 1)
            why = reason(row, word[5] if word[5] is not None else 1, word[6] or 0, inside)
            tokens += [[t, j, why] for t in words(word[4])]
        by_token = defaultdict(list)
        for k, (t, _j, why) in enumerate(tokens):
            if why is None:
                by_token[t].append(k)
        again = set()
        for ks in by_token.values():
            for a in range(len(ks)):
                if ks[a] in again:
                    continue
                first = found[tokens[ks[a]][1]]
                for b in range(a + 1, min(len(ks), a + 40)):
                    if ks[b] in again:
                        continue
                    if tokens[ks[a]][1] != tokens[ks[b]][1] and iou(first, found[tokens[ks[b]][1]]) >= 0.3:
                        again.add(ks[b])
        for k in again:
            tokens[k][2] = "second paint"
        per_word = defaultdict(list)
        for t, j, why in tokens:
            per_word[j].append((t, why))
        page = []
        for j, word in enumerate(found):
            parts = per_word.get(j, [])
            hidden = next((why for _t, why in parts if why not in (None, "second paint")), None)
            if hidden is None and parts and all(why == "second paint" for _t, why in parts):
                hidden = "second paint"
            page.append(
                {
                    "page": n + 1,
                    "box": [round(v, 2) for v in word[:4]],
                    "word": word[4],
                    "reason": hidden,
                    "unseen": [t for t, why in parts if why is not None],
                    "copies": [t for t, why in parts if why is None] if j in later[n] else [],
                }
            )
        out.append(page)
    return out
