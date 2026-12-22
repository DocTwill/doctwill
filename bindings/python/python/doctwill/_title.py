"""The title of a document, on the first line of the index text of every passage that does not show it.

A person names a document by its title or topic. A passage from the middle of a report rarely repeats either,
so without them its vector cannot match a question that names the report. The title comes from the document
alone: the title that its file states, when the opening text bears it out, else the heading that opens it.
Where a letter, a report or minutes have neither, their title is typed on the first lines and formatted by hand.
Many programs write a default title (a template name, "untitled", a file name), and such a title is not in
the text. The packet text and its citations do not change.
"""

from __future__ import annotations

import re
import unicodedata

from ._native import _plain_scripts, _typed_title

# Words of a title, in any script: a run of two or more letters or digits.
_WORD = re.compile(r"[^\W_]{2,}")
# A Markdown link, of which the label stays. The label holds no bracket and the target at most one level of
# parentheses, so a bracket that opens no link is given up at the next bracket or parenthesis: a text of many
# brackets takes time in proportion to its length, where a label read up to any `]` took its square.
_LINK = re.compile(r"\[([^\[\]]*)\]\((?:[^()]|\([^()]*\))*\)")
_SIGNS = re.compile(r"^#{1,6} ", re.MULTILINE)
# Scripts that write words without spaces between them, by the start of their letters' Unicode names.
_UNSPACED = ("CJK", "HIRAGANA", "KATAKANA", "THAI", "LAO", "KHMER", "MYANMAR", "TIBETAN")
# The opening of a document: as many blocks as several pages hold.
_OPENING = 200
_LONGEST = 250
# Formats of word processors whose files often have no heading at all.
_TYPED = {"odt", "rtf"}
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


def title(doc, graph) -> str:
    """The document's title, or "" when it shows none."""
    opening = [b for b in graph.blocks[:_OPENING] if b.text and b.kind not in {"header", "footer", "notes"}]
    stated = _plain(str((doc.metadata.get("properties") or {}).get("title") or ""))
    words = set(_WORD.findall(stated.casefold()))
    if (
        stated
        and len(stated) <= _LONGEST
        and any(not w.isdigit() for w in words)
        and _borne_out(words, opening)
    ):
        return stated
    for b in opening:
        if b.kind in {"title", "heading"} and b.parent is None:
            text = _plain(b.text)
            return text if len(text) <= _LONGEST and _named(text) else ""
    return _typed(opening) if doc.metadata.get("format") in _TYPED else ""


def _typed(opening):
    """The short lines at the top of a document without a heading, up to the first text, table, list, label or
    heading of a part, which is often one word, such as "Contents"."""
    lines = []
    for b in opening:
        text = _plain(b.text)
        # The remark of a reader beside the title is no part of it.
        if not any(map(str.isalnum, text)) or _COMMENT.match(b.text.strip()):
            continue
        dated = _YEAR.search(text)
        entry = not dated and (_ENTRY.match(text) or lines and text[0].isdigit())
        part = lines and not _named(text) and not any(map(str.isdigit, text))
        if (
            b.kind != "text"
            or b.text.strip().count("\n") > 1
            or len(" ".join([*lines, text])) > _LETTERS
            or text.endswith(_ENDS)
            or entry
            or part
        ):
            break
        label = _LABEL.match(text) and not (not lines and _PARTS.match(text))
        # The date tells the minutes of one meeting from those of the next.
        if not label or lines and dated:
            lines.append(text)
        if label or len(lines) == _LINES:
            break
    text = " ".join(lines)
    return text if _named(text) else ""


def _borne_out(words, blocks):
    """Whether two thirds of the words stand in the text. No word holds a space, so each stands within one
    block, and most titles stand in the first ones."""
    left = words
    for b in blocks:
        text = _plain(b.text).casefold()
        left = [w for w in left if w not in text]
        if 3 * (len(words) - len(left)) >= 2 * len(words):
            return True
    return False


def shows(text, name):
    """Whether a text holds the title, also where a reader parted a wrapped title into a heading and the line
    below it, or into two headings of a path: its words in their order, whatever breaks or path marks stand
    between them."""
    # A passage has tags around raised figures, and its index text has them as people type them.
    if (typed := _typed_title(name, True)) != name:
        name, text = typed, _typed_title(text, True)
    name = _flat(name)
    # Most texts lack a word of the title. A word stands whole in the text, so that needs no other text.
    return max(name.split(" "), key=len) in text.casefold() and name in _flat(text)


def _flat(text):
    """The words of a text without the signs of its headings and the marks of their paths."""
    return " ".join(_SIGNS.sub("", text).replace("›", " ").split()).casefold()


def _plain(text):
    """Text without Markdown links, emphasis, heading marks and tags of raised figures, on one line."""
    return " ".join(_plain_scripts(_LINK.sub(r"\1", text)).replace("*", " ").replace("#", " ").split())


def _named(text):
    """Two words with letters, or four letters of a script that puts no spaces between words: one word, such
    as "Summary" or "Résumé", or an address names a part or a place and not the document."""
    if sum(any(c.isalpha() for c in w) for w in text.split()) >= 2:
        return True
    return any(_unspaced(c) for c in text) and sum(c.isalpha() for c in text) >= 4


def _unspaced(char):
    """A letter of a script whose words Unicode breaks without spaces (UAX #14: ideographs and kana, and
    the scripts of South East Asia)."""
    return unicodedata.name(char, "").startswith(_UNSPACED)


def lead(packet, name, measure, size):
    """The packet's index text with the title on its first line, or None where the index text shows the
    title already, is too short to carry it, or would exceed `size` with it."""
    from ._index import passage

    view = passage(packet)
    if shows(view, name) or len(view.encode()) < _SHARE * len(name.encode()):
        return None
    text = _typed_title(name, False) + "\n" + view
    return text if measure(text) <= size else None
