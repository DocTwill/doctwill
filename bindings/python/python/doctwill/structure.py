"""Source-bound graph projection. No retrieval, inference, or network access."""

from __future__ import annotations

import itertools
import re
from collections import Counter
from dataclasses import replace

from ._index import FIGURES, heading_text
from ._merged import _first_row

# A heading must be a source block, never a generated summary or a data cell.
_SCOPE = re.compile(
    r"^(?:(?:chapter|part|appendix|annex|book|volume)\s+(?:[A-Z]|\d+|[IVXLCDM]+)\b|第[零〇一二三四五六七八九十百千兩0-9]+[編章篇]|[壹貳參肆伍陸柒捌玖拾佰]+\s*、)",
    re.IGNORECASE,
)
_SUB = re.compile(
    r"^(?:(?:section|article|claim|note|item)\s+\d+[A-Za-z]?\b|§+\s*\d|第[零〇一二三四五六七八九十百千兩0-9]+[節條項]|[一二三四五六七八九十百]+\s*、)",
    re.IGNORECASE,
)
_NUM = re.compile(r"^(\d{1,3}(?:\.\d{1,3}){1,4})[.、]?\s+\S")
# The first two letters of the words that these look for, in lower case.
_BEGINS = frozenset({"an", "ap", "ar", "bo", "ch", "cl", "it", "no", "pa", "se", "vo"})
_MARKUP = re.compile(r"(?:\*\*|__|^#{1,6}\s+)")
_DIGITS = re.compile(r"(\d+)")
# Leaders of a list of contents, and three numbers in a row.
_LISTED = re.compile(r"\.{3,}|…{2,}|(?:\d[,\d]*\s+){3}")
# An entry of a contents list ends in its page, which a tab or a row of signs sets off from the title.
_ENTRY = re.compile(r"\s*\S+\s+\S.*?(?:\t| {3}|(?:[.…·_]\s?){3})\s*(?:\d{1,4}|[ivxlc]{1,7})\W*$")
# These characters take the room of two letters, and a line can end between any two of them.
_WIDE = r"\u1100-\u115f\u2e80-\ua4cf\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe6f\uff00-\uff60"
# Few texts ask for these two, and a set of so many characters takes long to compile.
_ROOM = f"[{_WIDE}]"
_FIRST = rf"[^\s{_WIDE}]{{1,20}}|\S"
_STOPS = (".", "!", "?", ":", ";", "。", "！", "？", "：", "；")
# Room between or before words sets a mark at the right side of the page, or parts the columns of a table.
_GAP = re.compile(r"\S(?:\t| {3})|^(?:\t{3}| {24})")
# Signs of a program or a mark, which a title in capitals has not: `MIDDLEWARE = [`, `> [!NOTE]`
_SIGNS = re.compile(r"[_=\[\]{}<>$;\\`]")
# Wrapped lines are rarely shorter. In a list, or below a title, all lines can be.
_WRAPPED = 50
# No caption of a figure or a table has more characters.
_CAPTION = 4_000
_TEXT = {"normal", "text", "paragraph", "heading", "title", "section"}
_ANCHORS = {"heading", "sheet", "grid"}
_BOUND = {
    "row",
    "formula",
    "control",
    "procedure",
    "cad",
    "record",
    "code",
    "grid",
    "sheet",
    "notes",
    "header",
    "footer",
}


# The scope of a block that stands in none of these.
_NOWHERE = None, None, None, None


def _scope(b):
    s = b.source
    return s.get("sheet"), s.get("slide"), s.get("layout"), s.get("insert")


def _clean(text):
    if "**" in text or "__" in text or text.startswith("#"):
        text = _MARKUP.sub("", text)
    return " ".join(text.split())


def _height(b):
    box = b.source.get("bbox_pt")
    if box and len(box) == 4:
        return (box[3] - box[1]) / max(1, len(b.text.splitlines()))
    return 0


def _median(values):
    """The middle one of some numbers. The module `statistics` takes longer to load than a small file to read."""
    values = sorted(values)
    half = len(values) // 2
    return values[half] if len(values) % 2 else (values[half - 1] + values[half]) / 2


def begins(text):
    """Whether a text can begin as a numbered heading does, by its first two characters. Those beyond ASCII can."""
    first = text[:2]
    return not first.isascii() or first[:1].isdigit() or first.lower() in _BEGINS


def _numbering(text):
    if not begins(text):
        return None
    if _SCOPE.match(text):
        return 1
    if _SUB.match(text):
        return 2
    if m := _NUM.match(text):
        return min(6, 1 + m[1].count("."))
    return None


def _columns(text):
    return len(text.expandtabs()) + (0 if text.isascii() else len(re.findall(_ROOM, text)))


class Lines:
    """The lines of a text file as they stand below each other, from the kind, the source and the text of its blocks."""

    def __init__(self, blocks):
        self._blocks, self._joined = blocks, {}

    def joined(self, at):
        """How a line goes on with the lines around it. `True` is a part of a wrapped text: it ends, or the line above
        ends, where the next word had no room. `False` stands right below a line that ends no sentence."""
        if at not in self._joined:
            if not self._joined:
                # Few documents have a line that somebody asks about.
                self._blocks = list(self._blocks)
            self._read(at)
        return self._joined[at]

    def _number(self, at):
        kind, source, _ = self._blocks[at] if 0 <= at < len(self._blocks) else (None, None, None)
        return source["first"] if kind == "text" and source.get("type") == "lines" else None

    def _read(self, at):
        number = self._number(at)
        self._joined[at] = None
        if number is None:
            return
        first = last = at
        while self._number(first - 1) == number - (at - first) - 1:
            first -= 1
        while self._number(last + 1) == number + (last - at) + 1:
            last += 1
        texts = [self._blocks[place][2].rstrip() for place in range(first, last + 1)]
        columns = [_columns(text) for text in texts]
        room = max(_WRAPPED, *columns)
        self._joined.update(dict.fromkeys(range(first, last + 1)))
        for place, (above, text) in enumerate(itertools.pairwise(texts)):
            word = re.search(_FIRST, text)
            # A sentence ends there, or the line is drawn.
            if not word or above.endswith(_STOPS) or not any(map(str.isalnum, above)):
                continue
            full = columns[place] + 1 + _columns(word[0]) > room and not _GAP.search(above)
            self._joined[first + place + 1] = full
            if full:
                self._joined[first + place] = True


def is_entry(text):
    return bool(_ENTRY.match(text))


def _candidates(graph):
    """Detect source headings using text and geometry only."""
    heights = [
        _height(b) for b in graph.blocks if b.kind in _TEXT and len(b.text) > 45 and b.source.get("bbox_pt")
    ]
    body = _median(heights) if heights else 0
    seen = Counter()
    out = []
    lines = Lines((b.kind, b.source, b.text) for b in graph.blocks)
    for i, b in enumerate(graph.blocks):
        text = b.text
        if not text or len(text) > 192 or b.kind not in _TEXT:
            continue
        if (
            body <= 0
            and b.kind != "heading"
            and text[0].isalpha()
            and not begins(text)
            and not text.isupper()
            and "**" not in text
            and "__" not in text
        ):
            # Most lines are nothing of all that is asked below.
            continue
        if b.source.get("sheet") or b.source.get("slide") or b.attributes.get("numeric_field"):
            continue
        text = _clean(text)
        if not 2 <= len(text) <= 150:
            continue
        level = _numbering(text)
        bold = "**" in b.text and b.text.strip().startswith("**") and b.text.strip().endswith("**")
        capitals = text.isupper() and sum(v.isalpha() for v in text) >= 5
        large = body > 0 and _height(b) >= body * 1.25 and "\n" not in b.text
        if not (level or bold or capitals or large or b.kind == "heading"):
            continue
        if b.kind != "heading":
            part = lines.joined(i)
            # A line in capitals within other lines is one of a list or of a program.
            other = part is False or b.source.get("type") == "lines" and _SIGNS.search(text)
            if part or other and not level or is_entry(b.text):
                continue
        if not level and (
            len(text) > 112 or text.endswith((".", ",", "。", "；", ";")) or len(text.split()) > 14
        ):
            continue
        # The slowest questions come last, for the few lines that are left.
        if "|" in text or _LISTED.search(text) or not any(c.isalpha() for c in text):
            continue
        if b.kind == "heading":
            reason = "native"
        elif level:
            reason = "numbering"
        elif large:
            reason = "prominent"
        elif capitals:
            reason = "capitalized"
        else:
            reason = "emphasis"
        rec = {
            "id": b.id,
            "position": i,
            "page": b.source.get("page"),
            "title": text,
            "level": level or (2 if large or capitals else 3),
            "signal": reason,
        }
        seen[text.casefold()] += 1
        out.append(rec)
    if all(count <= 3 for count in seen.values()):
        return out
    pages = len({b.source.get("page") for b in graph.blocks})
    return [r for r in out if r["signal"] == "native" or seen[r["title"].casefold()] <= max(3, pages // 6)]


def project(graph):
    """Derive a separate tree strictly from the current document."""
    selected = {
        v["id"]: (v["level"], v["signal"])
        for v in _candidates(graph)
        if v["signal"] == "numbering"
        or (v["signal"] in ("capitalized", "prominent") and len(v["title"].split()) >= 2)
    }
    if not selected:
        return graph
    from .layout import Block

    new = []
    stack = []
    previous = None
    native = {}
    for b in graph.blocks:
        area = _scope(b)
        if area != previous:
            stack.clear()
            previous = area
        if b.kind in _BOUND or area != _NOWHERE:
            new.append(b)
            continue
        if b.kind == "heading":
            native[b.id] = min(6, 1 + native.get(b.parent, 0))
        if b.id in selected or b.kind == "heading":
            level, reason = selected.get(b.id, (native.get(b.id, 1), "native"))
            while stack and stack[-1][0] >= level:
                stack.pop()
            parent = stack[-1][1] if stack else None
            attributes = {
                **b.attributes,
                "outline_level": level,
                "outline_signal": reason,
                "boundary": True,
            }
            new.append(Block(b.id, "heading", b.text, b.source, parent, attributes))
            stack.append((level, b.id))
        elif stack and (b.parent is None or b.parent in native):
            new.append(Block(b.id, b.kind, b.text, b.source, stack[-1][1], b.attributes))
        else:
            new.append(b)
    return replace(graph, blocks=new, relations=list(graph.relations), warnings=list(graph.warnings))


def sections(graph):
    """Return inclusive subtree extents with links to immutable source blocks."""
    records = {}
    for i, b in enumerate(graph.blocks):
        if b.kind in _ANCHORS:
            records[b.id] = {
                "id": b.id,
                "title": _clean(b.text),
                "parent": b.parent,
                "kind": b.kind,
                "signal": b.attributes.get("outline_signal", "native"),
                "first_block": i,
                "last_block": i,
                "first_page": b.source.get("page"),
                "last_page": b.source.get("page"),
                "source": b.source,
            }
        # Fold the current leaf into every active ancestor. Individual data rows never
        # become document headings merely because they contain bold or capitalized text.
        key = b.parent
        child_position = i
        while key in records:
            owner = records[key]
            if owner["first_block"] >= child_position:
                raise ValueError("Invalid outline parent")
            child_position = owner["first_block"]
            owner["last_block"] = i
            if page := b.source.get("page"):
                owner["last_page"] = page
            key = owner["parent"]
    if records:
        return list(records.values())
    # Without an explicit hierarchy expose real source groups rather than invent headings.
    result = []
    previous = None
    for i, b in enumerate(graph.blocks):
        scope = (_scope(b), b.source.get("page"), b.source.get("page_hint"), b.source.get("layer"))
        if scope != previous:
            result.append(
                {
                    "id": b.id,
                    "kind": "scope",
                    "title": _scope_label(b.source) or graph.filename,
                    "signal": "source",
                    "parent": None,
                    "first_block": i,
                    "last_block": i,
                    "first_page": b.source.get("page"),
                    "last_page": b.source.get("page"),
                    "source": b.source,
                }
            )
            previous = scope
        else:
            result[-1]["last_block"] = i
    return result


def title_path(lookup, b):
    path = []
    visited = set()
    key = b.parent
    while key in lookup:
        if key in visited:
            raise ValueError("Cycle in section path")
        visited.add(key)
        node = lookup[key]
        if node.kind in _ANCHORS and node.text:
            path.append(node)
        key = node.parent
    return list(reversed(path))


def _compose(text, nodes, budget, measure):
    """Index at most two corroborated labels, never truncating or rewriting the body."""
    labels = []
    for node in reversed(nodes):
        title = _clean(node.text)
        if node.attributes.get("outline_signal") == "prominent" or not title or len(title) > 112:
            continue
        if title.casefold() in text.casefold() or title in labels:
            continue
        proposed = " › ".join([title, *labels]) + "\n" + text
        if measure(proposed) <= budget:
            labels.insert(0, title)
        if len(labels) == 2:
            break
    return " › ".join(labels) + "\n" + text if labels else text


def _column_names(node, lookup, back, known, inherited=frozenset()):
    """The line of column names of a Markdown table: the line above its rule line, in this part or in the part
    that it continues. A part in `inherited` has no names of its own, as its reader found: Markdown puts a row
    above every rule line, so that line is its first row, and its names are those of the part that it continues.
    `known` holds the answer of each part already read, for every part of the same table: a table over many pages
    reads each of its parts once."""
    chain, seen, found = [], set(), ""
    while node is not None and node.id not in seen:
        if node.id in known:
            found = known[node.id]
            break
        seen.add(node.id)
        chain.append(node.id)
        if node.id not in inherited and not node.attributes.get("unnamed"):
            found = rule_names(node.text or "")
            if found:
                break
        node = lookup.get(back.get(node.id))
    for key in chain:
        known[key] = found
    return found


def rule_names(text):
    """The line above the first rule line of a Markdown table in `text`, or ""."""
    return next(
        (
            above
            for above, line in itertools.pairwise(text.split("\n"))
            if above.startswith("|") and "|" in line and "-" in line and not line.strip(" |:-")
        ),
        "",
    )


def inherited_names(graph, lookup):
    """For each part of a table whose reader found no header of its own, the column names of the part that it
    continues, where those name as many columns as the part's own first row holds and that row is not the same
    names written again. Markdown and HTML both show the first row of every part as its header, so in such a part
    that row is data. A Markdown part gets the line of names, an HTML part the names of each of its columns."""
    inherited = _without_names(graph, lookup)
    if not inherited:
        return {}
    back = {e["source"]: e["target"] for e in graph.relations if e["type"] == "continues"}
    known, heads, found = {}, {}, {}
    for key in inherited:
        node, earlier = lookup.get(key), lookup.get(back.get(key))
        if node is None or earlier is None:
            continue
        lines = (node.text or "").split("\n")
        if len(lines) > 2 and lines[0].startswith("<table"):
            named = _header_of(earlier, lookup, back, heads, inherited)
            if named:
                labels, theirs, width = named
                ours, own_width = _first_row(lines[1])
                if own_width == width and ours != theirs:
                    found[key] = labels
        elif own := rule_names(node.text or ""):
            names = _column_names(earlier, lookup, back, known, inherited)
            theirs, ours = _cells(names), _cells(own)
            if names and len(theirs) == len(ours) and theirs != ours:
                found[key] = names
    return found


def _without_names(graph, lookup):
    """The parts that go on with a table of an earlier page and name no columns: the reader says so of a part that
    prints no header as the first one does, or no row of the part reads like names."""
    return {
        e["source"]
        for e in graph.relations
        if e["type"] == "continues"
        and (e.get("inherited") or e["source"] in lookup and lookup[e["source"]].attributes.get("unnamed"))
    }


def naming_tables(graph, lookup):
    """The same as `inherited_names` for the tables that the native code cuts: for each later part without names of its
    own, the ID of the part that names its columns."""
    later = _without_names(graph, lookup)
    if not later:
        return {}
    back = {e["source"]: e["target"] for e in graph.relations if e["type"] == "continues"}
    heads, found = {}, {}
    for key in later:
        table = graph._table(lookup[key]) if key in lookup else None
        if table is None:
            continue
        chain, at = {}, back.get(key)
        while at not in heads and at in lookup and at not in chain:
            chain[at] = None
            if at not in later:
                heads[at] = None if lookup[at].attributes.get("unnamed") else at
                break
            at = back.get(at)
        head = heads.get(at)
        heads.update(dict.fromkeys(chain, head))
        first = graph._table(lookup[head]) if head else None
        if not first or first["columns"] != table["columns"]:
            continue
        # The same names printed again are the header of this part.
        if not table["header_rows"] or table["headers"] != first["headers"]:
            found[key] = head
    return found


def _header_of(node, lookup, back, heads, inherited):
    """The header of a merged table, as `header()` reads it, from the part that heads the table: the first part
    back from `node` that is not itself without a header. `heads` holds the answer of each part already read, for
    every part of the same table: a table over many pages reads each of its parts once."""
    from ._merged import header

    chain, seen, found = [], set(), None
    while node is not None and node.id not in seen:
        if node.id in heads:
            found = heads[node.id]
            break
        seen.add(node.id)
        chain.append(node.id)
        if node.id not in inherited:
            found = None if node.attributes.get("unnamed") else header((node.text or "").split("\n"))
            break
        node = lookup.get(back.get(node.id))
    for key in chain:
        heads[key] = found
    return found


def _cells(row):
    """The cells of one Markdown row, without the spaces around them."""
    return [cell.strip() for cell in re.split(r"(?<!\\)\|", row.strip().strip("|"))]


def _link_index(graph, lookup):
    """Only explicit edges carry cross-section context. Never expand a whole sheet."""
    cells = {}
    if graph.relations and any(e["type"] in ("depends_on", "lookup") for e in graph.relations):
        from ._associations import visible_cells

        cells = visible_cells(graph, lookup)
    links = {}
    # The part of a table that each later part continues, back to the part that names its columns.
    back = {e["source"]: e["target"] for e in graph.relations if e["type"] == "continues"}
    inherited = _without_names(graph, lookup)
    known = {}
    for edge in graph.relations:
        key = edge["source"]
        if key not in lookup or edge["target"] not in lookup:
            continue
        node = lookup[edge["target"]]
        signal = edge["type"]
        ref = {"id": node.id, "kind": node.kind, "source": node.source, "signal": signal}
        if signal == "row_label":
            ref.update(
                title=f"{edge['sheet']}!{edge['address']}",
                value=edge["value"],
                source={"sheet": edge["sheet"], "cell": edge["address"]},
            )
        elif signal == "caption":
            # Each passage of a table has it. A file can call a whole chapter a title.
            ref["title"] = node.text[:_CAPTION]
        elif signal == "continues":
            names = [edge[k] for k in ("caption", "header") if edge.get(k)]
            ref["title"] = " · ".join(names) or f"Table on page {node.source['page']}"
            # The line that names the columns, so that the rows of the later part can repeat it.
            if columns := _column_names(node, lookup, back, known, inherited):
                ref["names"] = columns
        elif signal == "xref":
            # Linked headings are not ancestors of the referring passage.
            ref.update(
                kind="reference",
                target_kind=node.kind,
                reference=edge["reference"],
                mention=edge["mention"],
                title=_clean(node.text)[:256],
            )
        elif signal in {"depends_on", "lookup", "read", "write", "reference", "plots"}:
            if signal in {"depends_on", "lookup"}:
                scalar = cells.get((edge["sheet"].casefold(), edge["range"].replace("$", "").upper()))
                if scalar:
                    ref.update(scalar)
                if signal == "lookup":
                    ref["key_cells"] = edge["key_cells"]
                    ref["target_keys"] = edge["target_keys"]
                    ref["field"] = edge["field"]
            ref["title"] = "!".join(str(edge[k]) for k in ("sheet", "range") if edge.get(k))
            if edge.get("cell"):
                ref["cell"] = edge["cell"]
        elif signal in {"invokes", "calls"}:
            ref["title"] = ".".join(node.source[k] for k in ("module", "procedure") if node.source.get(k))
        elif signal == "inside":
            ref["title"] = f"R{edge['row']}C{edge['column']}"
        else:
            continue
        links.setdefault(key, []).append(ref)
    return links


def _ancestors(lookup, ids):
    """The texts of every heading above the given blocks."""
    out = set()
    for key in ids:
        parent, seen = lookup[key].parent, set()
        while parent in lookup and parent not in seen:
            seen.add(parent)
            if lookup[parent].text:
                out.add(lookup[parent].text)
            parent = lookup[parent].parent
    return out


def _scope_label(source):
    if source.get("sheet"):
        return "!".join(str(source[k]) for k in ("sheet", "range") if source.get(k))
    if source.get("layout"):
        return " › ".join(str(source[k]) for k in ("layout", "layer", "block") if source.get(k))
    for key in ("slide", "page", "page_hint", "row", "element", "first"):
        if source.get(key) is not None:
            return f"{key} {source[key]}"
    return ""


def _shape(text):
    """The words of a text around its numbers: a running header or footer has one shape on every page."""
    return tuple(_DIGITS.split(_clean(text))[::2])


def _furniture(graph):
    """Shapes of text that the pages carry, not the text: running headers and footers, whatever the reader
    called them. Such a text stands on three or more pages, the same on each or with only a page number that
    counts with the pages. Its pages follow one another, or every second one as left and right pages do, and
    on nearly all of them it frames the page: first, with the page's text below it, or last, with the text
    above it. Headings that repeat in a text do not: "Ingredients" under each recipe stands inside its page,
    "Outlook" in each of four regions of four pages comes every fourth page, and a heading is set with the
    text that follows it, so it seldom ends a page. A number that grows by one on every page may count parts
    that each fill a page, "Exercise 1" to "Exercise 5": such a text frames its pages as a header only if it
    also carries a number that stays the same, such as the total of pages, a volume or a year."""
    pages = {}
    for b in graph.blocks:
        if b.text and b.source.get("page") is not None:
            pages.setdefault(b.source["page"], []).append(b)
    if len(pages) < 3:
        return set()

    def parted(text):
        parts = _DIGITS.split(_clean(text))
        return tuple(parts[::2]), [int(n) for n in parts[1::2]]

    # Most texts stand between others of their page. They count only if the same words frame three pages,
    # so that the texts at the ends of the pages are taken first.
    known, framed, ends = {}, {}, {}
    for page, blocks in pages.items():
        count = len(blocks)
        first = next((i for i in range(count) if any(map(str.isalpha, blocks[i].text))), None)
        if first is None:
            continue
        last = next(i for i in reversed(range(count)) if any(map(str.isalpha, blocks[i].text)))
        head, foot = ends[page] = min(first + 1, last), max(first + 1, last)
        for b in itertools.chain(blocks[:head], blocks[foot:]):
            if len(b.text) <= 200:
                known[b.id] = found = parted(b.text)
                framed.setdefault(found[0], set()).add(page)
    framed = {shape for shape, on in framed.items() if len(on) > 2}
    if not framed:
        return set()
    starts = {shape[0][:1] for shape in framed}

    def may_be(text):
        # A blank or a mark can stand before the words. A shape that begins with a number has no words there.
        c = text[0]
        return c in starts or c in "*_#" or c.isspace() or ("" in starts and c.isdecimal())

    seen = {}
    for page, blocks in pages.items():
        head, foot = ends.get(page, (0, len(blocks)))
        for i, b in enumerate(blocks):
            found = known.get(b.id)
            if found is None and len(b.text) <= 200 and may_be(b.text):
                found = parted(b.text)
            if found and found[0] in framed:
                place = "head" if i < head else "foot" if i >= foot else ""
                seen.setdefault(found[0], {}).setdefault(page, (found[1], place))
    out = set()
    for shape, found in seen.items():
        if len(found) < 3:
            continue
        rows = sorted(found.items())
        steps = [b[0] - a[0] for a, b in itertools.pairwise(rows)]
        if 2 * sum(step <= 2 for step in steps) < len(steps):
            continue
        numbers = [n for _, (n, _) in rows]
        varying = [i for i in range(len(numbers[0])) if len({n[i] for n in numbers}) > 1]
        if len(varying) > 1 or (varying and len({n[varying[0]] - page for page, (n, _) in rows}) > 1):
            continue
        counted = varying and set(steps) == {1} and len(numbers[0]) == 1
        framing = {"foot"} if counted else {"head", "foot"}
        if 4 * sum(place in framing for _, (_, place) in rows) >= 3 * len(rows):
            out.add(shape)
    return out


def _without_furniture(text, ancestors, furniture):
    """The text with page furniture left out of its heading paths. A running header that a reader took for
    a heading would else stand in the index text of every passage below it. Furniture read as body text
    stays where it stands, once per page: its page number names the page. A passage with no word of its
    own, such as a page that holds only its header and its number, keeps its header: there is nothing for
    it to drown, and a number alone names nothing."""
    lines, changed = text.split("\n"), False
    for i, line in enumerate(lines):
        parts = heading_text(line).split(" › ")
        if not all(p in ancestors for p in parts):
            continue
        kept = [p for p in parts if _shape(p) not in furniture]
        if len(kept) < len(parts):
            lines[i], changed = " › ".join(kept) or None, True
    kept = "\n".join(line for line in lines if line is not None)
    return kept if changed and any(c.isalpha() for c in kept) else text


def enrich(graph, chunks, budget, measure, *, index_titles=False):
    """Join context using only graph evidence. Preserve the primary chunk and its citations."""
    from .layout import GraphChunk

    tree = project(graph)
    lookup = {b.id: b for b in tree.blocks}
    links = _link_index(graph, lookup)
    furniture = _furniture(graph)
    original = {b.id: b for b in graph.blocks} if furniture else {}
    paths, titles = {}, {}

    def path_to(b):
        """The headings above a block, the same for all blocks of a section."""
        if b.parent not in paths:
            paths[b.parent] = title_path(lookup, b)
        return paths[b.parent]

    result = []
    for c in chunks:
        above = path_to(lookup[c.block_ids[0]])
        nodes = above[:]
        # No conflicting title is propagated over a heading boundary inside an existing chunk.
        for key in c.block_ids[1:]:
            if not nodes:
                break
            other = path_to(lookup[key])
            if other is above:
                continue
            while nodes and (len(other) < len(nodes) or nodes[-1].id != other[len(nodes) - 1].id):
                nodes.pop()
        # A table or chart keeps all headings above it, and its own place, where the text beside it shares the passage.
        shown = (i for i, key in enumerate(c.block_ids) if lookup[key].kind in FIGURES)
        first = next(shown, 0) if c.places else 0
        path = path_to(lookup[c.block_ids[first]]) if c.places else nodes
        for n in path:
            if n.id not in titles:
                titles[n.id] = _clean(n.text)
        refs = [
            {
                "id": n.id,
                "kind": n.kind,
                "title": titles[n.id],
                "source": n.source,
                "signal": n.attributes.get("outline_signal", "native"),
            }
            for n in path
        ]
        # Keep sheet coordinates, slide numbers and physical CAD placements explicit.
        if c.parent in lookup and lookup[c.parent].kind == "grid" and not any(n.id == c.parent for n in path):
            grid = lookup[c.parent]
            refs.append(
                {
                    "id": grid.id,
                    "kind": "grid",
                    "title": _scope_label(grid.source),
                    "signal": "grid",
                    "source": dict(grid.source),
                }
            )
        seen = set()
        for key, loc in zip(c.block_ids, c.sources, strict=True):
            for ref in links.get(key, ()):
                if ref.get("mention") and ref["mention"] not in c.text:
                    continue
                coords = ref.get("key_cells") or ([ref["cell"]] if ref.get("cell") else [])
                if loc.get("columns") and any(
                    address.rstrip("0123456789") not in loc["columns"] for address in coords
                ):
                    continue
                token = (
                    ref["id"],
                    ref["signal"],
                    ref.get("cell"),
                    ref.get("title"),
                    tuple(ref.get("key_cells", ())),
                )
                if token not in seen:
                    refs.append(ref)
                    seen.add(token)
        if not refs or c.sources[0].get("layout") or c.sources[0].get("slide"):
            refs.append(
                {
                    "id": c.block_ids[first],
                    "kind": lookup[c.block_ids[first]].kind,
                    "signal": "source",
                    "source": c.sources[first],
                    "title": _scope_label(c.sources[first]) or graph.filename,
                }
            )
        view = getattr(c, "index_text", None)
        if view is None:
            view = _compose(c.text, nodes, budget, measure) if index_titles else c.text
            if furniture:
                view = _without_furniture(view, _ancestors(original, c.block_ids), furniture)
        result.append(
            GraphChunk(
                c.text,
                c.block_ids,
                c.sources,
                c.parent,
                c.index,
                view,
                refs,
                rows=c.rows,
                columns=c.columns,
                _slices=c._slices,
                places=c.places,
                more=c.more,
                figures=c.figures,
            )
        )
    return result
