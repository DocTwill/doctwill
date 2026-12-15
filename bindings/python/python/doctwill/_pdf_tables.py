"""Local evidence for adjacent PDF table parts. Never infer missing field values."""

from __future__ import annotations

import re
from collections import defaultdict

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


def _at_margin(rows, top, bottom):
    candidates = []
    for b in rows:
        box = b.source.get("bbox_pt")
        if b.kind not in ("normal", "table", "text") or not box:
            continue
        if box[3] < top - 4 or box[1] > bottom + 4:
            continue
        text = _text(b)
        if not text or _STOP.match(text) or _CONT.match(text) or _LABEL.match(text):
            continue
        candidates.append(b)
    return max(
        candidates, key=lambda b: (b.kind == "table", len(re.findall(r"\d+", b.text[:250]))), default=None
    )


def _fragment(node):
    if node.kind != "table":
        node.attributes["table_fragment"] = True
        node.attributes["original_kind"] = node.kind
        node.kind = "table"


def connect(graph, continuations, aligned=()):
    """Attach a citable backward edge. No source text or primary location is replaced."""
    by_page = defaultdict(list)
    for b in graph.blocks:
        if p := b.source.get("page"):
            by_page[p].append(b)
    native = {entry["page"]: entry for entry in continuations}
    margins = {entry["page"]: entry for entry in aligned}
    prev = ()
    markers = []
    for page, rows in by_page.items():
        current = list(_markers(rows))
        if prev and prev[-1].source["page"] + 1 == page:
            if page in native:
                prior = next((b for b in reversed(prev) if b.kind == "table"), None)
                head = next((b for b in rows if b.kind == "table"), None)
                if prior is not None and head is not None:
                    details = native[page]
                    if details["inherited"]:
                        head.source["header_page"] = details["header_page"]
                    graph.link(
                        head.id,
                        "continues",
                        prior.id,
                        signal="ruled_columns",
                        header=head.text.partition("\n")[0],
                    )
            elif current and markers and current[0][2] and current[0][1] == markers[-1][1]:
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
            elif page in margins:
                geom = margins[page]
                top = geom["start"]
                conflicting = any(
                    _STOP.match(_text(b)) or _LABEL.match(_text(b)) or b.kind == "heading"
                    for b in rows[:12]
                    if (b.source.get("bbox_pt") or (0, 0))[1] <= top
                )
                # A caption below the final rows usually closes that table.
                # A new caption, chapter or heading above the next grid also
                # outweighs coincidentally aligned columns.
                bottom_label = any(
                    (prev[i].source.get("bbox_pt") or (0, 0))[1] >= geom["prior_start"] for i, _, _ in markers
                )
                if not conflicting and not bottom_label:
                    last = _at_margin(prev, geom["prior_start"], float("inf"))
                    first = _at_margin(rows, top, geom["end"])
                    if last and first:
                        _fragment(last)
                        _fragment(first)
                        graph.link(first.id, "continues", last.id, signal="aligned_columns")
        prev = rows
        markers = current
