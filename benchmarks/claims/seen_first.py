"""Version A of the reference of the text a person sees, for DOCX and PPTX: the first rule as it stood before its
first repair (ce36888), with the last repair after the blind check (fe22a97), which both versions take. The page
shows it beside the repaired version, B, with no claim on either (CONDITIONS.md, 17 December 2026).

  python -I benchmarks/claims/seen_first.py refs OUT [--split dev] --formats docx pptx [--jobs 4]

It runs seen.py's own builder with the pieces of the first rule in place of the repaired ones: the kinds (no `alt`,
no `values`), the white text and the paragraphs of Word, the parts of Word (every header and footer part, each
time), the charts (the text of every cache: series names and text categories, once for each series; no numbers),
and the shapes of layouts and masters (also those wholly off the slide). The last repair, the same as in seen.py:
what a chart does not draw is out (the series of a pie after its first, the names it draws nowhere, labels of points
that a series lacks), the dates that a date axis draws are in, slide numbers are page numbers, and the layout and
master shapes that an opaque shape of every slide covers are out.
"""

from __future__ import annotations

import importlib.util
import multiprocessing
import sys
from collections import defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
if "claims_seen" not in sys.modules:
    _spec = importlib.util.spec_from_file_location("claims_seen", HERE / "seen.py")
    _module = importlib.util.module_from_spec(_spec)
    sys.modules["claims_seen"] = _module
    _spec.loader.exec_module(_module)
seen = sys.modules["claims_seen"]
from claims_seen import (  # loaded by path above
    MAIN,
    NEUTRAL,
    OFF,
    Numbering,
    attr,
    category_axis,
    category_numbers,
    covers,
    drawing_lines,
    drawn_series,
    drop_fallbacks,
    flag,
    hidden_shape,
    local,
    page_numbers,
    parse,
    rels,
    rid,
    shaded,
    shown_run,
    slide_lines,
    smartart_lines,
    under,
    word_styles,
)

KINDS = {  # the kinds of the first rule
    **seen.KINDS,
    "docx": {
        "body": MAIN,
        "headers": MAIN,
        "notes": MAIN,
        "charts": MAIN,
        "smartart": MAIN,
        "comments": NEUTRAL,
        "white": NEUTRAL,
        "labels": NEUTRAL,
    },
    "pptx": {
        "slides": MAIN,
        "master": MAIN,
        "charts": MAIN,
        "smartart": MAIN,
        "notes": NEUTRAL,
        "comments": NEUTRAL,
        "labels": NEUTRAL,
    },
}


def chart_lines(z, part):
    """The first rule: a chart's titles and other rich text, and the text of every cache, the names of its series
    and its text categories, once for each series. The last repair: what the chart does not draw is out, and the
    dates that its axes draw are in."""
    if part not in z.namelist():
        return []
    tree = parse(z.read(part))
    named, _ = drawn_series(tree)
    date1904 = flag(tree, "date1904")
    lines = drawing_lines(tree)
    unnamed = {
        c for ser, drawn in named.items() if not drawn for c in ser.iterfind("{*}tx/{*}strRef/{*}strCache")
    }
    for cache in tree.iter("{*}strCache"):
        if cache not in unnamed:
            lines += [v.text for v in cache.iter("{*}v") if v.text and v.text.strip()]
    dated = set()
    for ser in named:
        for cat in ser.iterfind("{*}cat"):
            caches = list(cat.iter("{*}numCache", "{*}numLit"))
            found = tuple(v.text or "" for c in caches for v in c.iter("{*}v"))
            if found and found not in dated:
                dated.add(found)
                source = next(
                    (c.findtext("{*}formatCode") for c in caches if c.findtext("{*}formatCode")), None
                )
                axis = category_axis(ser, tree)
                lines += category_numbers([v for v in found if v.strip()], source, axis, date1904)[0]
    return lines


def white_run(run, para, coloured):
    """White text on a page without colour, with no highlight or shading of its own and outside text boxes: its
    visibility is not settled by the file (it may stand on a picture)."""
    rpr = run.find("{*}rPr")
    color = rpr.find("{*}color") if rpr is not None else None
    if coloured or color is None:
        return False
    if (attr(color, "val") or "").upper() != "FFFFFF" and attr(color, "themeColor") not in (
        "background1",
        "light1",
    ):
        return False
    if (attr(rpr.find("{*}highlight"), "val") or "none") != "none" or shaded(rpr):
        return False
    if para is not None and shaded(para.find("{*}pPr")):
        return False
    if any(local(a.tag) == "txbxContent" for a in run.iterancestors()):
        return False
    return not any(shaded(cell.find("{*}tcPr")) for cell in run.iterancestors("{*}tc"))


def word_lines(tree, styles, numbering, kinds, coloured=False):
    """The paragraphs of a WordprocessingML part as shown. White text and list labels go to their neutral kinds."""
    hidden_styles, default_style, _ = styles
    lines = []
    for para in tree.iter("{*}p"):
        if local(para.tag) != "p":
            continue
        pstyle = attr(para.find("{*}pPr/{*}pStyle"), "val") or default_style
        pieces = []
        for c in para.iter():
            name = local(c.tag)
            if name not in ("t", "br", "cr", "tab", "ptab", "noBreakHyphen"):
                continue
            if next(c.iterancestors("{*}p"), None) is not para:
                continue
            run = c.getparent()
            if local(run.tag) == "r" and not shown_run(run, pstyle, hidden_styles):
                continue
            if name == "t":
                if local(run.tag) == "r" and white_run(run, para, coloured):
                    kinds["white"].append(c.text or "")
                else:
                    pieces.append(c.text or "")
            elif name == "noBreakHyphen":
                pieces.append("-")
            else:
                pieces.append("\n" if name in ("br", "cr") else " ")
        text = "".join(pieces)
        if text.strip():
            if numbering is not None and (label := numbering.label(para, pstyle)):
                kinds["labels"].append(label)
            lines.append(text)
    return lines


def docx(z):
    kinds = defaultdict(list)
    doc = "word/document.xml"
    tree = parse(z.read(doc))
    drop_fallbacks(tree)
    styles = word_styles(z)
    numbering = Numbering(z, styles[2])
    links = rels(z, doc)
    coloured = tree.find("{*}background") is not None
    kinds["body"] += word_lines(tree, styles, numbering, kinds, coloured)
    cited = {
        (local(r.tag).removesuffix("Reference"), attr(r, "id"))
        for r in tree.iter("{*}footnoteReference", "{*}endnoteReference")
    }
    for kind, part in sorted(set(links.values())):
        if part not in z.namelist():
            continue
        if kind in ("header", "footer"):
            t = parse(z.read(part))
            drop_fallbacks(t)
            kinds["headers"] += word_lines(t, styles, None, kinds)
        elif kind in ("footnotes", "endnotes"):
            for note in parse(z.read(part)):
                if (local(note.tag), attr(note, "id")) in cited:
                    drop_fallbacks(note)
                    kinds["notes"] += word_lines(note, styles, None, kinds)
        elif kind == "comments":
            kinds["comments"] += word_lines(parse(z.read(part)), styles, None, defaultdict(list))
        elif kind == "chart":
            kinds["charts"] += chart_lines(z, part)
    kinds["smartart"] += smartart_lines(z, links.values())
    return kinds


def statics(root, width, height, views=()):
    """The first rule: the shapes of a layout or master that are not placeholders and not hidden, also those wholly
    off the slide. The last repair: not those under a cover on every slide that shows them, and without slide
    number fields."""
    tree = root.find("{*}cSld/{*}spTree")
    if tree is None:
        return []
    drop_fallbacks(tree)
    lines = []
    for shape in tree:
        nv = next((c for c in shape if local(c.tag).startswith("nv")), None)
        if (
            nv is None
            or nv.find("{*}nvPr/{*}ph") is not None
            or hidden_shape(shape)
            or under(shape, views, width, height)
        ):
            continue
        page_numbers(shape)
        lines += drawing_lines(shape)
    return lines


def pptx(z):
    kinds = defaultdict(list)
    pres = parse(z.read("ppt/presentation.xml"))
    size = pres.find("{*}sldSz")
    width = int(size.get("cx", 9144000)) if size is not None else 9144000
    height = int(size.get("cy", 6858000)) if size is not None else 6858000
    links = rels(z, "ppt/presentation.xml")
    layouts, charts, art = [], set(), set()
    views = defaultdict(list)  # layout -> the covers of each slide that shows it
    for s in pres.iter("{*}sldId"):
        r = rid(s)
        if r not in links or links[r][1] not in z.namelist():
            continue
        part = links[r][1]
        slide = parse(z.read(part))
        if slide.get("show") in OFF:
            continue
        drop_fallbacks(slide)
        kinds["slides"] += slide_lines(slide, width, height, kinds)
        slide_links = rels(z, part)
        cover = covers(slide, slide_links)
        for kind, target in slide_links.values():
            if target not in z.namelist():
                continue
            if kind == "slideLayout" and slide.get("showMasterSp") not in OFF:
                layouts += [] if target in layouts else [target]
                views[target].append(cover)
            elif kind == "chart" and target not in charts:
                charts.add(target)
                kinds["charts"] += chart_lines(z, target)
            elif kind == "notesSlide":
                notes = parse(z.read(target))
                for sp in notes.iter("{*}sp"):
                    ph = sp.find("{*}nvSpPr/{*}nvPr/{*}ph")
                    if ph is not None and ph.get("type") == "body":
                        kinds["notes"] += drawing_lines(sp)
            elif kind == "comments":
                kinds["comments"] += [t for t in parse(z.read(target)).itertext() if t.strip()]
        kinds["smartart"] += smartart_lines(z, slide_links.values(), art)
    masters, master_views = [], defaultdict(list)
    for layout in layouts:
        root = parse(z.read(layout))
        layout_links = rels(z, layout)
        kinds["master"] += statics(root, width, height, views[layout])
        if root.get("showMasterSp") not in OFF:
            own = covers(root, layout_links, placeholders=False)
            for k, t in layout_links.values():
                if k == "slideMaster":
                    masters += [] if t in masters else [t]
                    master_views[t] += [view + own for view in views[layout]]
    for master in masters:
        if master in z.namelist():
            kinds["master"] += statics(parse(z.read(master)), width, height, master_views[master])
    return kinds


def main():
    if sys.argv[1:2] != ["refs"] or not set(sys.argv).issuperset({"--formats"}):
        sys.exit("seen_first.py builds references only: refs OUT --formats docx pptx ...")
    multiprocessing.set_start_method("fork", force=True)  # the workers keep the first rule
    seen.KINDS, seen.docx, seen.pptx = KINDS, docx, pptx
    seen.__doc__ = __doc__
    seen.main()


if __name__ == "__main__":
    main()
