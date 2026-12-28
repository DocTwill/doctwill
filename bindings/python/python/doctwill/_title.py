"""The title of a document, on the first line of the index text of every passage that does not show it.

A person names a document by its title or topic. A passage from the middle of a report rarely repeats either,
so without them its vector cannot match a question that names the report. The title comes from the document
alone: the title that its file states, when the opening text bears it out, else the heading that opens it. On the
first page of a PDF the name of a journal or a firm can stand above the title, in smaller letters.
Where a letter, a report or minutes have neither, their title is typed on the first lines and formatted by hand.
Many programs write a default title (a template name, "untitled"), and such a title is not in the text. Others state
the name of the file, which serves where its words stand in the text. The packet text and its citations do not change.
"""

from __future__ import annotations

import re
import unicodedata
from functools import lru_cache

from ._index import passage
from ._native import _plain_scripts, _typed_scripts, _typed_title

# Words of a title, in any script: a run of two or more letters or digits.
_WORD = re.compile(r"[^\W_]{2,}")
# A Markdown link, of which the label stays. The label holds no bracket and the target at most one level of
# parentheses, so a bracket that opens no link is given up at the next bracket or parenthesis: a text of many
# brackets takes time in proportion to its length, where a label read up to any `]` took its square.
_LINK = re.compile(r"\[([^\[\]]*)\]\((?:[^()]|\([^()]*\))*\)")
# What is left of a link whose label has brackets of its own, such as `[[12]](https://...)`, without its label
_TARGET = re.compile(r"(?<=\])\((?:[^()]|\([^()]*\))*\)")
_SIGNS = re.compile(r"^#{1,6} ", re.MULTILINE)
# Scripts that write words without spaces between them, by the start of their letters' Unicode names.
_UNSPACED = ("CJK", "HIRAGANA", "KATAKANA", "THAI", "LAO", "KHMER", "MYANMAR", "TIBETAN")
# What a program adds to the name of a file that it prints: its own name in front, and the ending of the file.
_PROGRAM = re.compile(
    r"Microsoft (?:Office )?(?:Word|PowerPoint|Excel|Publisher|Visio|Outlook|Access|Project|OneNote|Works) - "
)
_ENDING = re.compile(
    r"(?<=\w)\.(?:do[ct][xm]?|rtf|od[tsp]|pdf|pp[ts]x?|xls[xmb]?|csv|txt|html?|ind[db]|qx[dp]|pmd|p65|fm|cdr|ai|eps|psd"
    r"|pub|wp[ds]|tex|dvi|ps|pages|numbers|key|vsdx?|dwg|dxf|jpe?g|png|tiff?)$",
    re.IGNORECASE,
)
# The opening of a document: as many blocks as several pages hold.
_OPENING = 200
_LONGEST = 250
_HEADS = {"title", "heading"}
# So many letters can stand above the title on the first page of a PDF, and two headings hold a title of so many.
_ABOVE = 800
_WHOLE = 160
# Formats whose files often have no heading at all.
_TYPED = {"odt", "rtf", "pdf"}
# The first lines hold a title, and often a second part or a date, in so many lines and letters. Text begins with a
# sentence, and a label such as `Date: 3 May` leads the particulars.
_LINES = 3
_LETTERS = 150
_ENDS = (".", ",", ";", ":", "!", "?", "。", "，", "；", "：", "！", "？")
_LABEL = re.compile(r"(?:\S+\s+){0,2}\S*[:：](?:\s|$)")
# A title and its second part: `Taking Part: England's survey of sport`, but not `File reference: V1.0 of 29 March`
_PARTS = re.compile(r"\S+\s+[^:：]*[:：]\s*(?:[^\s\d]+\s+){2}[^\s\d]")
# An entry of a list, or the number of the first part
_ENTRY = re.compile(r"(?:[-–•]|\(?(?:\d{1,3}(?:\.\d+)*|[A-Za-z]|[ivx]+)[.)])\s")
_YEAR = re.compile(r"(?<!\d)(?:19|20)\d\d(?!\d)")
_COMMENT = re.compile(r"\*\*Comment(?: \(.*?\))?:\*\*")
# A title takes at most this share of the text that an encoder averages, so that it cannot outweigh a
# short passage: a page footer under the title would otherwise match every question that names the document.
_SHARE = 4


def title(doc, graph, meta=None) -> str:
    """The document's title, or "" when it shows none. `meta` is the metadata of the document, where the caller has it:
    each look at it makes new objects."""
    meta = doc.metadata if meta is None else meta
    opening = [b for b in graph.blocks[:_OPENING] if b.text and b.kind not in {"header", "footer", "notes"}]
    stated = _plain(str((meta.get("properties") or {}).get("title") or ""))
    name = _unfiled(stated, opening)
    if _borne_out(stated, opening):
        return name
    form = meta.get("format")
    head = next((b for b in opening if b.kind in _HEADS and b.parent is None), None)
    if head is not None:
        text = _cover(opening, meta) if form == "pdf" else _plain(head.text)
        if form in {"pptx", "ppt", "odp"} and not _deck_subject(opening, head, text):
            return ""
        shown = text if len(text) <= _LONGEST and _named(text) else ""
    else:
        shown = _typed(opening) if form in _TYPED else ""
    # The heading of a text says more than the name of its file, which says more than nothing.
    return shown or (name if name != stated and _borne_out(name, opening) else "")


def _deck_subject(opening, head, text):
    """Use a cover heading only if the first slide has no agenda or body of its own."""
    if head.source.get("slide") != 1 or not text or text.endswith(_ENDS):
        return False
    if not any(b.source.get("slide", 0) > 1 for b in opening):
        return False
    if any(
        b is not head and b.source.get("slide") == 1 and b.kind in _HEADS | {"list", "table"} for b in opening
    ):
        return False
    words = text.split()
    if words[0].casefold().rstrip(":") in {"agenda", "contents", "outline", "schedule"}:
        return False
    # A short title-cased line can just be the presenter's name.
    if len(words) == 2 and all(w.istitle() and w.isalpha() for w in words):
        return False
    return not (_ENTRY.match(text) or _LABEL.match(text))


def _unfiled(name, blocks):
    """The name of a file without what programs add to it, with a space for each underscore. Where the text speaks of
    that program or of that file, they belong to the title."""

    def said(words):
        return any(words in b.text.casefold() for b in blocks)

    bare = name
    if (program := _PROGRAM.match(name)) and not said("microsoft"):
        bare = name[program.end() :]
    if _ENDING.search(bare) and not said(bare.split()[-1].casefold()):
        bare = _ENDING.sub("", bare)
    return name if bare == name else " ".join(bare.replace("_", " ").split())


def _cover(opening, meta):
    """Two adjacent cover headings can be a document title and a larger company name or slogan.
    Only choose between complete, unnumbered candidates before the first paragraph."""
    highest = _highest(opening)
    pair = opening[:2]
    if len(pair) < 2 or any(b.kind not in _HEADS or b.source.get("page") != 1 for b in pair):
        return highest
    names = [_plain(b.text) for b in pair]
    if highest not in names or not all(_named(s) and not _ENTRY.match(s) for s in names):
        return highest
    other = names[1] if names[0] == highest else names[0]
    if len(other) > _LONGEST or other.endswith(_ENDS):
        return highest
    # A named author can appear as a wordmark. A sole top-level bookmark on
    # the cover or the repeated document name in later headers is direct evidence.
    author = _plain(str((meta.get("properties") or {}).get("author") or "")).casefold()
    if author in {name.casefold() for name in names}:
        return other if highest.casefold() == author else highest
    bookmarks = {
        _plain(str(mark.get("title") or "")).casefold()
        for mark in (meta.get("bookmarks") or [])[:_OPENING]
        if mark.get("level") == 1 and mark.get("page") == 1
    }
    if len(bookmarks) == 1 and bookmarks.intersection(name.casefold() for name in names):
        return other if other.casefold() in bookmarks else highest
    headers = [
        (row["page"], _plain(str(row.get("text") or "")).casefold())
        for row in (meta.get("page_furniture") or [])[:_OPENING]
        if row.get("place") == "header" and row.get("page", 1) > 1
    ]

    def repeated(name):
        key = name.casefold()
        return len({page for page, words in headers if words == key}) >= 2

    high, low = repeated(highest), repeated(other)
    if high != low:
        return highest if high else other
    # A single edition year at one end of a descriptive title distinguishes
    # it from a nearby slogan. A calendar date or a chapter number does not.
    match = _YEAR.search(other)
    if match and (not match.start() or match.end() == len(other)) and not _YEAR.search(highest):
        words = (other[: match.start()] + other[match.end() :]).strip()
        if _named(words) and not any(map(str.isdigit, words)):
            return other
    return highest


def _highest(opening):
    """The heading of the highest level near the top of the first page, with those of its level that follow it: a
    wrapped title can be parted into two of them."""
    best, above = None, 0
    for at, b in enumerate(opening):
        if above > _ABOVE or (b.source.get("page") or 1) > 1:
            break
        level = b.attributes.get("level") or 1
        if (
            b.kind in _HEADS
            and b.parent is None
            and (best is None or level < best[0])
            and _named(_plain(b.text))
        ):
            best = level, at
        above += len(b.text)
    if best is None:
        return ""
    level, first = best
    text = _plain(opening[first].text)
    for b in opening[first + 1 :]:
        whole = f"{text} {_plain(b.text)}"
        same = b.kind in _HEADS and b.attributes.get("level") == level and (b.source.get("page") or 1) == 1
        if not same or len(whole) > _WHOLE:
            break
        text = whole
    return text


def _typed(opening):
    """The short lines at the top of a document without a heading, up to the first text, table, list, label or
    heading of a part, which is often one word, such as "Contents"."""
    lines = []
    for b in opening:
        text = _plain(b.text)
        # The remark of a reader beside the title is no part of it.
        if not any(map(str.isalnum, text)) or _COMMENT.match(b.text.strip()):
            continue
        if (
            b.kind not in {"text", "normal"}
            or b.text.strip().count("\n") > 1
            or len(" ".join([*lines, text])) > _LETTERS
            or text.endswith(_ENDS)
        ):
            break
        dated = _YEAR.search(text)
        entry = not dated and (_ENTRY.match(text) or lines and text[0].isdigit())
        part = lines and not _named(text) and not any(map(str.isdigit, text))
        if entry or part:
            break
        label = _LABEL.match(text) and not (not lines and _PARTS.match(text))
        # The date tells the minutes of one meeting from those of the next.
        if not label or lines and dated:
            lines.append(text)
        if label or len(lines) == _LINES:
            break
    text = " ".join(lines)
    return text if _named(text) else ""


def _borne_out(name, blocks):
    """Whether two thirds of the words of a title stand in the text. No word holds a space, so each stands within one
    block, and most titles stand in the first ones."""
    left = words = set(_WORD.findall(name.casefold()))
    if len(name) > _LONGEST or all(w.isdigit() for w in words):
        return False
    for b in blocks:
        # Of all that a plain text lacks, only links and tags can stand within a word.
        text = (_plain(b.text) if "](" in b.text or "<su" in b.text else b.text).casefold()
        left = [w for w in left if w not in text]
        if 3 * (len(words) - len(left)) >= 2 * len(words):
            return True
    return False


def shows(text, name):
    """Whether a text holds the title, also where a reader parted a wrapped title into a heading and the line
    below it, or into two headings of a path: its words in their order, whatever breaks or path marks stand
    between them."""
    typed, line, words = _sought(name)
    # A passage has tags around raised figures, and its index text has them as people type them.
    # Without the marks of paths most texts are ASCII, whose letters are lowered at once.
    text = (_typed_title(text) if typed else text).replace("›", " ").casefold()
    # Most texts lack a word of the title. A word stands whole in the text, so that needs no other text. Most of the
    # others have the title on one line.
    for word in words:
        if word not in text:
            return False
    return line in text and not line.startswith("#") or line in _flat(text)


@lru_cache(8)
def _sought(name):
    """Whether a title has tags around raised figures, then its words as people type them: on one line, and each of
    them, the longest one first."""
    typed = _typed_title(name)
    line = _flat(typed)
    return typed != name, line, sorted(line.split(" "), key=len, reverse=True)


def _flat(text):
    """The words of a text without the signs of its headings and the marks of their paths."""
    return " ".join(_SIGNS.sub("", text).replace("›", " ").split()).casefold()


def _plain(text):
    """Text without Markdown links, emphasis, heading marks and tags of raised figures, on one line."""
    if "](" in text:
        text = _TARGET.sub("", _LINK.sub(r"\1", text))
    if "<su" in text:
        text = _plain_scripts(text)
    return " ".join(text.replace("*", " ").replace("#", " ").split())


def _named(text):
    """Two words with letters, or four letters of a script that puts no spaces between words: one word, such
    as "Summary" or "Résumé", or an address names a part or a place and not the document."""
    words = 0
    for word in text.split():
        words += word.isalpha() or any(map(str.isalpha, word))
        if words == 2:
            return True
    # No letter of ASCII is one of such a script.
    return not text.isascii() and any(map(_unspaced, text)) and sum(map(str.isalpha, text)) >= 4


def _unspaced(char):
    """A letter of a script whose words Unicode breaks without spaces (UAX #14: ideographs and kana, and
    the scripts of South East Asia)."""
    return unicodedata.name(char, "").startswith(_UNSPACED)


def lead(packet, name, measure, size):
    """The packet's index text with the title on its first line, or None where the index text shows the
    title already, is too short to carry it, or would exceed `size` with it."""
    view = passage(packet)
    if shows(view, name) or len(view.encode()) < _SHARE * len(name.encode()):
        return None
    text = _typed_scripts(name) + "\n" + view
    return text if measure(text) <= size else None
