"""Local evidence for adjacent PDF table parts. Never infer missing field values."""

from __future__ import annotations

import re
from collections import defaultdict
from itertools import pairwise

_LABEL = re.compile(
    r"^(?:\d{1,4}\s+)?(?:supplementary\s+)?(?:table|tab\.|表)\s*([a-z]?\s*\d+(?:[.-]\d+)*[a-z]?)\b",
    re.IGNORECASE,
)
_CONT = re.compile(r"^[\s.:–—-]*[（(]?\s*(?:cont(?:inued|inuation|['’]?d)?\b|續|続|续)", re.IGNORECASE)
_VERB = re.compile(
    r"^\s+(?:presents?|shows?|reports?|lists?|illustrates?|summarizes?|includes?|contains?|indicates?|is|was|provides?|displays?)\b",
    re.IGNORECASE,
)
_STRIP = re.compile(r"[\s*_#|]+")
_WORD = re.compile(r"[^\W_]+")
_MARKUP = re.compile(r"<[^>]{1,200}>")
_STOP = re.compile(
    r"^(?:figure|fig\.|section|chapter|part|appendix|第.+?[章節]|圖)\s*[A-Z]?\d", re.IGNORECASE
)


def _text(block):
    text = block.text[:384]
    if text.startswith("<table"):
        text = re.sub(r"<[^>]+>", " ", text)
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
        if b.kind not in ("table", "text", "normal", "heading", "caption"):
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
