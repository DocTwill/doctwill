"""Local evidence for adjacent PDF table parts. Never infer missing field values."""

from __future__ import annotations

import re
from collections import defaultdict
from itertools import pairwise

_LABEL = re.compile(
    r"^(?:\d{1,4}\s+)?(?:supplementary\s+)?(?:table|tab\.|表)\s*([a-z]?\s*\d+(?:[.-]\d+)*[a-z]?)\b",
    re.IGNORECASE,
)
# What stands before each match of `_LABEL` in the text of a block, so that no other block is cleaned for it.
_OPENS = re.compile(r"[\s*_#|]*(?:<table|\d|supplementary|table|tab\.|表)", re.IGNORECASE)
_CONT = re.compile(r"^[\s.:–—-]*[（(]?\s*(?:cont(?:inued|inuation|['’]?d)?\b|續|続|续)", re.IGNORECASE)
_VERB = re.compile(
    r"^\s+(?:presents?|shows?|reports?|lists?|illustrates?|summarizes?|includes?|contains?|indicates?|is|was|provides?|displays?)\b",
    re.IGNORECASE,
)
_STRIP = re.compile(r"[\s*_#|]+")
_WORD = re.compile(r"[^\W_]+")
# A `<` before anything else is text, as in `p < 0.05`.
_MARKUP = re.compile(r"<[A-Za-z/!][^>]{0,199}>")
_STOP = re.compile(
    r"^(?:figure|fig\.|section|chapter|part|appendix|第.+?[章節]|圖)\s*[A-Z]?\d", re.IGNORECASE
)


def _text(block):
    text = block.text[:384]
    if text.startswith("<table"):
        text = _MARKUP.sub(" ", text)
    return _STRIP.sub(" ", text).strip()


def _resumes(suffix):
    if _CONT.match(suffix):
        return True
    # A damaged text layer can substitute one glyph in a continuation marker.
    # Require the same table number on the preceding page before using this cue.
    word = re.match(r"^[\s.:–—(\-]*(cont[a-z]{4}d)\b", suffix, re.IGNORECASE)
    return word and sum(a != b for a, b in zip(word[1].lower(), "continued", strict=True)) <= 1


def _markers(rows):
    for i, b in enumerate(rows):
        if b.kind not in ("table", "text", "normal", "heading", "caption") or not _OPENS.match(b.text):
            continue
        text = _text(b)
        m = _LABEL.match(text)
        if not m or _VERB.match(text[m.end() :]):
            continue
        key = m[1].replace(" ", "").casefold()
        suffix = text[m.end() :]
        if not suffix.strip(" .:") and i + 1 < len(rows):
            suffix = _text(rows[i + 1])
        yield i, key, bool(_resumes(suffix))


def _body(rows, index):
    """Locate the first table fragment. Never invent cells from flattened text."""
    if rows[index].kind == "table":
        return rows[index]
    selected = []
    for b in rows[index + 1 : index + 21]:
        if b.kind in ("image", "header", "footer"):
            continue
        t = _text(b)
        if _STOP.match(t) or _LABEL.match(t):
            break
        if b.kind == "table":
            return b
        if not t or _CONT.match(t):
            continue
        if selected and len(t) > 230 and len(re.findall(r"\d+", t)) < 4:
            break
        selected.append(b)
    if selected:
        # With an explicitly numbered continuation even a two-column textual
        # table can be represented by a pair of short labels and a long body.
        short = sum(len(b.text) <= 64 for b in selected)
        numeric = sum(len(re.findall(r"\d+", b.text[:300])) >= 2 for b in selected)
        if short >= 2 or numeric >= 2 or (numeric and short):
            return selected[0]
    # Some multi-column pages place the caption and tabular content inside
    # the same block. Do not promote a caption alone to a table.
    own = rows[index]
    if len(own.text) > 180 and (own.text.count("\n") >= 3 or len(re.findall(r"\d+", own.text[:512])) >= 5):
        return own
    return None


def _pairs(text):
    """Neighbouring words. Two tables on one subject share words, but few pairs."""
    words = _WORD.findall(_MARKUP.sub(" ", text).casefold())
    return set(pairwise(words)) or set(words)


def _part(rows, box, sample, end):
    """The block that shows the rows next to the page break: at the top (end 1) or bottom (end 3) of a part.

    It stands in their place or has their words. A block that only stands there
    counts little, because the box of flattened text can be too large.
    """
    pairs = _pairs(sample)
    size = max(1, (box[2] - box[0]) * (box[3] - box[1]))
    best, most = None, 0.25
    for b in rows:
        if b.kind not in ("table", "normal", "text") or not b.text:
            continue
        table = b.kind == "table"
        known = len(pairs & _pairs(b.text)) / max(1, len(pairs))
        share = near = 0
        if area := b.source.get("bbox_pt"):
            width = min(area[2], box[2]) - max(area[0], box[0])
            height = min(area[3], box[3]) - max(area[1], box[1])
            shared = max(0, width) * max(0, height)
            share = shared / size
            inside = shared / max(1, min(size, (area[2] - area[0]) * (area[3] - area[1])))
            if inside >= 0.5 and (table or known):
                near = 1.5 - 0.5 * min(1, abs(area[end] - box[end]) / max(1, box[3] - box[1]))
        score = known + near + (table and (near > 0 or known >= 0.5))
        score = score + min(share, known) if score else share
        if score > most:
            best, most = b, score
    return best


def _fragment(node):
    if node.kind != "table":
        node.attributes["table_fragment"] = True
        node.attributes["original_kind"] = node.kind
        node.kind = "table"


# The number of a table, in the languages that the reader of the pages knows.
_NUMBERED = re.compile(
    r"^\W{0,3}(?:(?:supplementary|supplemental|appendix|extended data)\s+)?"
    r"(?:(?:table|tab\.|tabelle|tableau|tabla|tabela|quadro|cuadro)"
    r"\s*(?:[a-z]{0,2}[.-]?\s?\d+(?:[.–-]\d+)*[a-z]?|[ivxl]+)\b|(?:[續续]\s*)?表\s*[a-z]?\d+(?:[.–-]\d+)*)",
    re.IGNORECASE,
)
# An entry in a list of tables: the title, dots or a tab, and a page number.
_LISTED = re.compile(r"(?:\t|(?:\.\s?){4,})\s*\d+\W*$")
_LONGEST = 600
# How far a caption can stand from its table, in points.
_APART = 80


def _caption(block):
    """Whether a block is the caption of a table: "Table 2" and its title, and no sentence such as
    "Table 2 shows"."""
    if block.kind not in ("text", "normal", "caption") or not block.text or len(block.text) > _LONGEST:
        return False
    label = _NUMBERED.match(block.text)
    if not label or _LISTED.search(block.text):
        return False
    rest = block.text[label.end() :]
    after = rest.lstrip()
    return not (
        rest[:1] in (" ", ",") and (after[:1] == "," or after[:1].islower()) or rest[:1] in (")", ";", "]")
    )


def near(upper, lower):
    """Whether what stands in the box `upper` can belong to what stands in `lower` below it: not far above it, and over
    a part of its width."""
    return min(upper[2], lower[2]) > max(upper[0], lower[0]) and lower[1] - upper[3] < _APART


def _next_to(rows, index, step):
    """The table that a caption can name, in one direction. Between them there can be only other tables
    and their captions, as where tables stand side by side."""
    box = rows[index].source.get("bbox_pt")
    for block in rows[index + 1 : index + 9] if step > 0 else reversed(rows[max(index - 8, 0) : index]):
        if block.kind == "table":
            area = block.source.get("bbox_pt")
            if not (box and area):
                return block
            if near(box, area) if step > 0 else near(area, box):
                return block
        elif not _caption(block):
            return None
    return None


def captions(graph):
    """Attach each numbered caption to the table directly below it, or directly above it in a document
    that prints most of its captions there. The tables of some captions are not found. What stands on their
    other side is another table, so all captions of a document go the same way."""
    pages = defaultdict(list)
    for block in graph.blocks:
        if block.source.get("page") and block.kind not in ("header", "footer"):
            pages[block.source["page"]].append(block)
    found = []
    for rows in pages.values():
        for i, block in enumerate(rows):
            if _caption(block):
                found.append((block, _next_to(rows, i, 1), _next_to(rows, i, -1)))
    sides = [(below is not None, above is not None) for _, below, above in found]
    above = sum(above for _, above in sides)
    up = above > 1 and 2 * above >= len(sides) and sides.count((False, True)) > sides.count((True, False))
    named = {e["source"] for e in graph.relations if e["type"] == "caption"}
    used = {e["target"] for e in graph.relations if e["type"] == "caption"}
    for block, *tables in found:
        table = tables[up]
        if table and table.id not in named and block.id not in used:
            graph.link(table.id, "caption", block.id)
            named.add(table.id)
            used.add(block.id)


def connect(graph, continuations, parts=()):
    """Attach a citable backward edge. No source text or primary location is replaced."""
    by_page = defaultdict(list)
    for b in graph.blocks:
        if p := b.source.get("page"):
            by_page[p].append(b)
    native = {entry["page"]: entry for entry in continuations}
    found = defaultdict(list)
    for entry in parts:
        found[entry["page"]].append(entry)
    prev = ()
    markers = []
    for page, rows in by_page.items():
        current = list(_markers(rows))
        if prev and prev[-1].source["page"] + 1 == page:
            linked = {}
            if page in native:
                prior = next((b for b in reversed(prev) if b.kind == "table"), None)
                head = next((b for b in rows if b.kind == "table"), None)
                if prior is not None and head is not None:
                    details = native[page]
                    header = {"header": head.text.partition("\n")[0], "header_page": details["header_page"]}
                    if details["inherited"]:
                        header["inherited"] = True
                        head.source["header_page"] = details["header_page"]
                    graph.link(head.id, "continues", prior.id, signal="ruled_columns", **header)
                    linked[head.id] = graph.relations[-1]
            for entry in found[page]:
                last = _part(prev, entry["previous_box"], entry["last_rows"], 3)
                first = _part(rows, entry["box"], entry["first_rows"], 1)
                if last is None or first is None:
                    continue
                if edge := linked.get(first.id):
                    # The borders already joined these two. The page tells the caption too.
                    if (edge["signal"], edge["target"]) == ("ruled_columns", last.id):
                        for key in ("evidence", "caption"):
                            if entry[key]:
                                edge.setdefault(key, entry[key])
                    continue
                _fragment(first)
                _fragment(last)
                keys = ("signal", "evidence", "caption", "header", "header_page", "inherited")
                graph.link(
                    first.id,
                    "continues",
                    last.id,
                    **{k: entry[k] for k in keys if entry[k] not in (None, False)},
                )
                linked[first.id] = graph.relations[-1]
            if not linked and current and markers and current[0][2] and current[0][1] == markers[-1][1]:
                first = _body(rows, current[0][0])
                last = _body(prev, markers[-1][0])
                if last and first:
                    _fragment(last)
                    _fragment(first)
                    graph.link(
                        first.id,
                        "continues",
                        last.id,
                        signal="numbered_caption",
                        caption=_text(prev[markers[-1][0]])[:120],
                    )
        prev = rows
        markers = current
