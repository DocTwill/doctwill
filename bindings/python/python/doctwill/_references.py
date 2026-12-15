"""Resolve explicit references to unique local blocks without dereferencing any URLs."""

from __future__ import annotations

import re
from urllib.parse import unquote

# A fragment is useful only when attached to a real link. Ignore images, code
# and bare hashes. A partial match of a nested or qualified ID is unsafe.
_LINK = re.compile(
    r"(?<![!\\])\[[^\[\]\n]{0,512}\]\([ \t]*<?#([^\s<>\(\)]{1,512})>?"
    r'(?:[ \t]+(?:"[^"\n]{0,512}"|\'[^\'\n]{0,512}\'))?[ \t]*\)'
)
_EXPLICIT = re.compile(r"\s*\{#([^{}\s]{1,512})\}\s*$")
_NOTE = re.compile(r"(?<![!\\])\[\^([^\[\]\s]{1,128})\]")
_CODE = re.compile(r"`+[^\n`]*`+")
_NUMBER = re.compile(
    r"(?<![\w/@.])(?P<name>article|section|chapter|part|claim|annex|appendix)\s+"
    r"(?P<number>(?:\d{1,9}(?:[.\-]\d{1,9}){0,6}[a-z]?|[A-Z]))(?![\w(]|[.\-]\w)"
    r"|(?<![\w/@.])§\s*(?P<section>\d{1,9}(?:[.\-]\d{1,9}){0,6}[a-z]?)(?![\w(]|[.\-]\w)"
    r"|第[零〇一二三四五六七八九十百千兩0-9]{1,12}[章節條項](?!之[零〇一二三四五六七八九十百千兩0-9])",
    re.IGNORECASE,
)
_QUALIFIER = re.compile(r"\s+(?:of|under|in|from)\s+(?!(?:this|herein)\b)", re.IGNORECASE)


def _declare(destinations, key, target):
    # Do not assign duplicate headings to the first (or last) occurrence.
    if key:
        destinations[key] = None if key in destinations else target


def _slug(text):
    value = text.strip().removesuffix("#").rstrip()
    value = re.sub(r"[^\w\s-]", "", value.lower())
    return re.sub(r"\s+", "-", value)


def _number(match):
    if match["section"]:
        return ("section", match["section"].casefold())
    if match["name"]:
        return (match["name"].casefold(), match["number"].casefold())
    return match[0]


def _numbered(graph, blocks):
    destinations = {}
    for raw, b in zip(blocks, graph.blocks, strict=True):
        # A wrapped continuation may itself begin with "Section 3". Only
        # unindented clauses at a source line boundary declare a destination.
        if b.kind != "heading" or raw[-1][:1].isspace():
            continue
        marker = _NUMBER.match(b.text)
        if not marker:
            continue
        suffix = b.text[marker.end() :]
        if _QUALIFIER.match(b.text, marker.end()) or suffix.startswith((")", ",", ";")):
            continue
        if marker["number"] and marker["number"].isalpha() and not marker["number"].isupper():
            continue
        _declare(destinations, _number(marker), b)
    if not destinations:
        return
    for b in graph.blocks:
        if b.kind not in ("text", "heading", "normal") or b.attributes.get("numeric_field"):
            continue
        for m in _NUMBER.finditer(b.text):
            if m.start() == 0 and b.kind == "heading":
                continue
            if _QUALIFIER.match(b.text, m.end()):
                continue
            if (
                m[0].startswith("第")
                and b.text[max(0, m.start() - 4) : m.start()].endswith(("法", "條例", "規則", "辦法"))
                and not b.text[max(0, m.start() - 4) : m.start()].endswith(
                    ("本法", "本條例", "本規則", "本辦法")
                )
            ):
                continue
            yield b, destinations.get(_number(m)), m[0], m[0]


def _outside_code(pattern, text):
    for segment in _CODE.split(text):
        yield from pattern.finditer(segment)


def _fragments(graph, ids, links=None):
    for b in graph.blocks:
        if b.kind not in ("text", "heading", "normal") or "](" not in b.text:
            continue
        for m in _outside_code(_LINK, b.text):
            if links is not None and m[1] not in links:
                continue
            try:
                key = unquote(m[1], errors="strict")
            except UnicodeDecodeError:
                continue
            yield b, ids.get(key), key, m[0]


def _markdown(graph):
    ids = {}
    notes = {}
    for b in graph.blocks:
        if b.kind == "heading" and len(b.text) <= 4096:
            custom = _EXPLICIT.search(b.text)
            _declare(ids, custom[1] if custom else _slug(b.text), b)
        if b.kind == "text" and (note := _NOTE.match(b.text)) and b.text[note.end() :].startswith(":"):
            _declare(notes, note[1], b)
    if ids:
        yield from _fragments(graph, ids)
    if notes:
        for b in graph.blocks:
            if b.kind not in ("text", "heading"):
                continue
            for n in _outside_code(_NOTE, b.text):
                yield b, notes.get(n[1]), n[1], n[0]


def resolve(graph, blocks, metadata):
    """Native indexes precede coalescing of the rows of a table into one layout node."""
    fmt = metadata["format"]
    if fmt == "md":
        references = _markdown(graph)
    elif fmt == "txt":
        references = _numbered(graph, blocks)
    elif fmt in ("xml", "html"):
        if not metadata.get("internal_references") and not metadata.get("internal_anchors"):
            return
        indexed = {entry[0]: node for entry, node in zip(blocks, graph.blocks, strict=True)}
        if fmt == "xml":
            references = (
                (indexed.get(src), indexed.get(dst), key, label)
                for src, dst, key, label in metadata.get("internal_references", ())
            )
        else:
            markup = metadata.get("internal_anchors", {})
            ids = {k: indexed.get(i) for k, i in markup.get("ids", {}).items()}
            references = _fragments(graph, ids, set(markup.get("fragments", ())))
    else:
        return
    seen = set()
    for source, target, key, mention in references:
        if source is None or target is None or source.id == target.id or not mention:
            continue
        pair = (source.id, target.id, mention)
        if pair in seen:
            continue
        # Only the XML path can supply a label not verbatim in the block.
        if fmt == "xml" and (len(source.text) > 65536 or mention not in source.text):
            continue
        graph.link(source.id, "xref", target.id, reference=key, mention=mention)
        seen.add(pair)
