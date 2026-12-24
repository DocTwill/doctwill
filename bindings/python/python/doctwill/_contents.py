"""A table of contents, a list of figures or tables and the index of a book are search units of their own.

Their lines name every topic of a document and tell nothing about any of them. A search that finds such a line has found
where to look, and in one unit with other text they hide that text. So a packet says which stretches of its text are
such a list, no unit holds one together with other text, and a unit of one says so: a search can rank it behind the
others, or before them where a question asks for a page. The passages stay as they are.

Prices, results and the rooms of a house end with a number too. So contents have to show one thing more than numbers that
hardly fall: a name above them, such as "Contents", titles that stand again in the document in the same order, or a length
at which no other list keeps its numbers in order. An index has the order of the alphabet, and several pages for some of
its words or a name.
"""

from __future__ import annotations

import re
from bisect import bisect_left
from collections import Counter
from dataclasses import dataclass, field
from itertools import pairwise

from ._native import _names_contents

# The blocks that can be a line of contents. A program can take the title of a figure in their list for its caption.
_LINES = frozenset({"text", "normal", "caption"})
# The same for lines with a tab: a reader can take one between two rules for a table of one row.
_ENTRIES = _LINES | {"table"}
# What can stand between two entries without a word of its own in the running text.
_BESIDE = frozenset({"image", "header", "footer", "notes"})
# Entries that make contents. Two lines with a number behind a tab are two lines.
_LEAST = 3
# Entries that need no name and no title that stands again if their numbers keep in order. A list of prices, of results
# or of sizes breaks that order long before.
_LONG = 20
# Entries that need no more than titles that stand again. The figures of a summary can rise by chance, and what they count
# have sections of their own behind it. In a shorter list the pages have to be right too.
_SURE = 8
# Words with pages that make an index. Fewer have an order by chance.
_WORDS = 12
# Lines in a row between two entries: the name of a part, or the first lines of a long title.
_GAP = 3
# The same between two words of an index, where one can have many lines of pages.
_WIDE = 8
# Characters of a line that can stand there.
_SHORT = 200
# Blocks above the first entry in which its name stands.
_ABOVE = 6
# One number in so many can be less than the one before it: a list of figures behind the contents begins again.
_FALLS = 4
# One title in so many has to stand again, and two at least. A file can hold a part of its book only.
_AGAIN = 4
# Letters of a title that tell it from others, and those that are compared.
_TOLD, _MOST = 4, 60
# One word of an index in so many has several pages.
_SEVERAL = 20

_PAGE = re.compile(
    r"(?:(?:[A-Za-z]{1,4}|\d{1,3})\s?[-–‐])?\d{1,4}(?:\s?[-–‐,+]\s?\d{1,4})*|[ivxlc]{1,7}|[IVXLC]{1,7}"
)
_PART = re.compile(r"\d+|[^\W\d_]+")
_ROMAN = {"i": 1, "v": 5, "x": 10, "l": 50, "c": 100}
# The number of a part before a title: `1.2`, `IV.`, `(a)`
_NUMBER = re.compile(r"\W*(?:\d+(?:[.\-]\d+)*|[ivxlcIVXLC]+(?=[.)\s])|[A-Za-z](?=[.)]))[.):]*\s+(?=\S)")
# The pages at the end of a line without a tab: `dams, 14, 31–33`, `Adams 12 f.`, `Smith 77n`
_LAST = re.compile(
    r"[,\s(](\d{1,4}n?(?:[-–]\d{1,4}n?)?(?:,\s\d{1,4}n?(?:[-–]\d{1,4}n?)?)*)(?:\s?ff?\.?)?\)?$"
)
_DIGIT = re.compile(r"\d")
# With what a line of an index can end, and as many characters can stand from its last digit on: `77n. ff.)**`
_ENDS = frozenset("0123456789nf.)*_")
_END = 12
# As many characters can hold the pages of one line.
_TAIL = 120
_YEAR = re.compile(r"(?<!\d)(?:1[4-9]|20)\d\d(?!\d)")
# The names of an index without their blanks and signs.
_INDEX = re.compile(
    "(?:subject|author|name|general|keyword|alphabetical)?index|indexof(?:names|authors)"
    "|(?:sach|namen|personen|orts|stichwort)?register|(?:sach|stichwort)verzeichnis"
    "|index(?:alphabétique|général|desnoms)|índice(?:alfabético|analítico|onomástico|remissivo)"
    "|indice(?:alfabetico|analitico|deinomi)|(?:trefwoorden|zaken|sak|person|stikords|stikkord)register"
    "|hakemisto|indeks|skorowidz|rejstřík|(?:tárgy|név)mutató"
    "|(?:предметный|именной|алфавитный)?указатель|показчик|ευρετήριο|dizin|索引|색인|찾아보기"
)


@dataclass
class _Run:
    """Lines that end with the number of a page: the block, the title and the page of each."""

    places: list[int] = field(default_factory=list)
    titles: list[str] = field(default_factory=list)
    pages: list[str] = field(default_factory=list)
    # The lines between them that end with none.
    others: int = 0

    def cut(self, first, last):
        """The same without the entries before one and behind another."""
        part = slice(first, last + 1)
        return _Run(self.places[part], self.titles[part], self.pages[part], self.others)


def listed(blocks) -> set[str]:
    """The IDs of the blocks that are lines of contents or of an index."""
    out: set[str] = set()
    # Only a text with tabs can hold several entries. Most small files have fewer blocks than contents have lines.
    if len(blocks) < _LEAST and not any("\t" in b.text for b in blocks if b.text):
        return out
    entries, words = {}, {}
    # Nearly every block has neither a tab nor such an end.
    for i, text in [
        (i, text) for i, b in enumerate(blocks) if (text := b.text) and (text[-1] in _ENDS or "\t" in text)
    ]:
        kind = blocks[i].kind
        if kind not in _ENTRIES:
            continue
        if "\t" in text:
            if found := _entries(text):
                entries[i] = found
        elif (
            len(text) <= _SHORT
            and kind != "table"
            and (text[-1].isdecimal() or _DIGIT.search(text, len(text) - _END))
            and (found := _word(text))
        ):
            words[i] = [found]
    if sum(map(len, entries.values())) < _LEAST and len(words) < _LEAST:
        return out
    known = _Known(blocks)
    for tabs, lines in ((True, entries), (False, words)):
        last = None
        for run in _together(blocks, lines, _GAP):
            if (run := _contents(blocks, run, known, tabs, last)) is not None:
                last = run
                out.update(_whole(blocks, run, _names_contents))
    if entries:
        words = dict(sorted((entries | words).items()))
    if out:
        words = {i: found for i, found in words.items() if blocks[i].id not in out}
    if len(words) >= _WORDS:
        last = None
        for run in _together(blocks, words, _WIDE):
            goes_on = last is not None and run.places[0] - last <= _WORDS
            if (run := _index(blocks, run, goes_on)) is not None:
                last = run.places[-1]
                out.update(_whole(blocks, run, _names_index))
    return out


def _entries(text):
    """The title and the page of each entry in a text, if most of its lines are entries."""
    lines = [line for line in text.split("\n") if line.strip(" *_\t")]
    found = []
    for line in lines:
        title, _, page = line.strip(" *_\t").rpartition("\t")
        page = page.strip(" *_")
        if _PAGE.fullmatch(page) and any(map(str.isalpha, title)):
            found.append((" ".join(title.replace("*", "").split()), page))
    return found if 2 * len(found) >= len(lines) else []


def _word(text):
    """The title and the pages of a line without a tab that has a digit near its end."""
    # A plain last number after a space. After a comma it can be the last of several pages.
    if text[-1].isdecimal():
        title, _, page = text.lstrip(" *_").rpartition(" ")
        if title and len(page) <= 4 and page.isdecimal() and not title.endswith(","):
            return (title, page) if title[0].isalpha() or any(map(str.isalpha, title)) else None
    text = text.strip(" *_")
    found = _LAST.search(text, len(text) - _TAIL)
    if found and any(map(str.isalpha, title := text[: found.start()])):
        return title, found[1]


def _together(blocks, entries, gap):
    """The entries as runs: only a few short lines stand between two entries of one."""
    run = None
    for i, found in entries.items():
        if run is not None and i > run.places[-1] + 1:
            between = [b for b in blocks[run.places[-1] + 1 : i] if b.kind not in _BESIDE and b.text]
            if len(between) <= gap and all(
                len(b.text) <= _SHORT and (b.kind in _LINES or b.kind == "heading") for b in between
            ):
                run.others += len(between)
            else:
                yield run
                run = None
        if run is None:
            run = _Run()
        for title, page in found:
            run.places.append(i)
            run.titles.append(title)
            run.pages.append(page)
    if run is not None:
        yield run


def _contents(blocks, run, known, tabs, before):
    """The contents in a run, else None. `before` are the contents above it, which can go on in it."""
    if len(run.pages) < _LEAST:
        return None
    name = _named(blocks, run)
    if not tabs:
        # A number at the end of a line can also belong to its words. The contents begin below their name and end
        # before a year or a number that falls.
        first, last = 0, len(run.pages) - 1
        if name is not None:
            first = next((n for n, place in enumerate(run.places) if place > name), 0)
        while first < last and (
            (_is_year(run, last) and not _is_year(run, last - 1))
            or _value(run.pages[last]) < _value(run.pages[last - 1])
        ):
            last -= 1
        if first or last + 1 < len(run.pages):
            run = run.cut(first, last)
    count = len(run.pages)
    # A column of plain numbers needs neither Roman numerals nor the parts of page ranges.
    if not tabs and all(map(str.isdecimal, run.pages)):
        values = list(map(int, run.pages))
    else:
        values = [_value(page) for page in run.pages]
    falls = sum(b < a for a, b in pairwise(values))
    if count < _LEAST or falls * _FALLS > count:
        return None
    if falls * _LONG <= count and _long(run):
        return run
    if tabs:
        goes_on = (
            before and run.places[0] - before.places[-1] <= _WORDS and _value(before.pages[-1]) <= values[0]
        )
        return run if name is not None or goes_on or known.again(run, count < _SURE) else None
    if name is not None:
        return run if _own_words(run) and 2 * sum(_is_year(run, n) for n in range(count)) <= count else None
    sure = count >= _SURE and not falls and values[0] < values[-1] and _differ(run)
    return run if sure and known.again(run, False) else None


def _is_year(run, n):
    return _YEAR.fullmatch(run.pages[n]) is not None


def _long(run):
    """Whether so many entries keep in order that no other list does. The places and times of a race rise by little."""
    numbers = [int(page) for page in run.pages if page.isdigit()]
    return (
        len(run.pages) >= _LONG
        and 2 * len(numbers) >= len(run.pages)
        and not _YEAR.fullmatch(str(numbers[-1]))
        and 2 * numbers[-1] >= 3 * numbers[0]
        and _differ(run)
    )


def _differ(run):
    """Whether the titles have words of their own and the numbers do not just count, as those of lines do."""
    numbers = [int(page) for page in run.pages if page.isdigit()]
    return _own_words(run) and 2 * sum(b - a == 1 for a, b in pairwise(numbers)) <= len(run.pages)


def _own_words(run):
    """Whether most titles have words of their own. Sizes with their prices have the same."""
    return len(run.titles) <= 2 * len({_only_letters(title) for title in run.titles})


def _value(page):
    """A page in the order of a book: the roman numbers of its front, the others, then those of its annexes, `A-1`."""
    parts = _PART.findall(page)
    if not any(part.isdigit() for part in parts):
        digits = [_ROMAN[c] for c in page.lower()]
        return ((-1, sum(-a if a < b else a for a, b in pairwise([*digits, 0]))),)
    return tuple((0, int(part)) if part.isdigit() else (1, part.lower()) for part in parts)


def _named(blocks, run):
    """The place of the line that names contents above the first entry or in the run: a page can show it beside its
    entries, and the reader give it behind the first of them."""
    first = max(0, run.places[0] - _ABOVE)
    for place, b in enumerate(blocks[first : run.places[-1] + 2], first):
        if b.text and len(b.text) <= _SHORT and "\t" not in b.text and _names_contents(b.text):
            return place


def _letters(text):
    return "".join(filter(str.isalnum, text.casefold()))[:_MOST]


def _only_letters(text):
    return "".join(filter(str.isalpha, text.casefold()))[:_MOST]


class _Known:
    """The first lines of the blocks of a document, by their letters."""

    def __init__(self, blocks):
        self.blocks = blocks
        self.lines = None

    def again(self, run, short):
        """Whether titles of a run stand again outside of it, in the same order. Those of a `short` run also have to
        stand on pages at one distance from their numbers."""
        if self.lines is None:
            self.lines = sorted(
                (key, i)
                for i, b in enumerate(self.blocks)
                if b.text and (b.kind in _LINES or b.kind == "heading")
                for key in self._keys(b.text[:_SHORT].split("\n", 1)[0])
            )
        places, far = [], Counter()
        for title, page in zip(run.titles, run.pages, strict=True):
            found = [i for key in self._keys(title) for i in self._places(key, run)]
            if found:
                # The first one behind the run, or the last one before it.
                places.append(min((i for i in found if i > run.places[-1]), default=max(found)))
                source = self.blocks[places[-1]].source
                if short and page.isdigit() and (there := source.get("page") or source.get("page_hint")):
                    far[there - int(page)] += 1
        if short and 2 * max(far.values(), default=0) < max(3, len(places)):
            return False
        rising = sum(a <= b for a, b in pairwise(places))
        return len(places) >= max(2, len(run.titles) / _AGAIN) and _FALLS * (len(places) - 1 - rising) <= len(
            places
        )

    def _keys(self, line):
        """The letters of a line, and those behind the number of its part."""
        if "\t" in line.strip(" *_\t") and _entries(line):
            # An entry is no place of its title.
            return
        whole = _letters(line)
        if len(whole) >= _TOLD:
            yield whole
        if (number := _NUMBER.match(line)) and len(rest := _letters(line[number.end() :])) >= _TOLD:
            yield rest

    def _places(self, key, run):
        at = bisect_left(self.lines, (key,))
        for line, i in self.lines[at : at + _SHORT]:
            if not line.startswith(key):
                break
            if not run.places[0] <= i <= run.places[-1]:
                yield i


def _index(blocks, run, goes_on):
    """The index in a run, from the first to the last word in its order, else None."""
    count = len(run.pages)
    if count < _WORDS or run.others > 2 * count:
        return None
    if (
        not goes_on
        and not _has_name(blocks, run)
        and (all(map(str.isdecimal, run.pages)) or _SEVERAL * sum(map(_several, run.pages)) < count)
    ):
        return None
    if 3 * sum(_YEAR.search(title) is not None for title in run.titles) > count:
        # The works that a text cites stand in the same order, and end with their pages.
        return None
    rising = _rising([_only_letters(title) for title in run.titles])
    # In any order about twice the root of their number rise. Words below another one have an order of their own.
    if len(rising) ** 2 < 9 * count or 3 * len(rising) < count:
        return None
    return run.cut(rising[0], rising[-1])


def _names_index(line):
    letters = _only_letters(line)
    return bool(_INDEX.fullmatch(letters)) or (len(letters) == 1 and len(line) <= _TOLD + 1)


def _has_name(blocks, run):
    return any(
        b.text and len(b.text) <= _SHORT and _INDEX.fullmatch(_only_letters(b.text))
        for b in blocks[max(0, run.places[0] - _ABOVE) : run.places[0] + 1]
    )


def _several(pages):
    """Whether these are several pages of a book, and neither the day and the year of a date nor a telephone number."""
    numbers = [int(part) for part in _PART.findall(pages) if part.isdigit()]
    if len(numbers) < 2 or _YEAR.fullmatch(str(numbers[-1])):
        return False
    # `231–4` is the short form of `231–234`.
    return all(b - a <= _SHORT and (b > a or len(str(b)) < len(str(a))) for a, b in pairwise(numbers))


def _rising(values):
    """The places of the most values that rise one behind the other."""
    ends, last, before = [], [], []
    for n, value in enumerate(values):
        at = bisect_left(ends, value) if value else -1
        before.append(last[at - 1] if at > 0 else None)
        if at >= 0:
            ends[at : at + 1] = [value]
            last[at : at + 1] = [n]
    found = []
    n = last[-1] if last else None
    while n is not None:
        found.append(n)
        n = before[n]
    return found[::-1]


def _whole(blocks, run, names):
    """The IDs of the lines of a run, and of those right above it that name it, its column of pages or its first
    letter."""
    first = run.places[0]
    while (
        first
        and (above := blocks[first - 1]).kind in _LINES
        and len(above.text) <= _SHORT
        and names(above.text)
    ):
        first -= 1
    return [b.id for b in blocks[first : run.places[-1] + 1] if b.text and b.kind in _ENTRIES]


def stretches(packet, contents, texts) -> list[list[int]]:
    """Where the text of a packet is one of the lists, as [start, end) each: from the first to the last of its lines
    that no other text parts. `contents` are the citation IDs of such lines, `texts` maps those of all blocks to their
    text."""
    cited = [entry for entry in packet.get("evidence", ()) if texts.get(entry.get("id"))]
    own = [entry["id"] in contents for entry in cited]
    if all(own):
        return [[0, len(packet["text"])]] if own else []
    if not any(own) or any("span" not in entry for entry in cited):
        return []
    found = []
    for n, entry in enumerate(cited):
        if own[n]:
            if n and own[n - 1]:
                found[-1][1] = max(found[-1][1], entry["span"][1])
            else:
                found.append([*entry["span"]])
    return found
