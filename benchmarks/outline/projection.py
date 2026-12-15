"""Development-only ablations. Keep the early, rejected projections reproducible."""

import re

from doctwill.structure import _clean, sections
from doctwill.structure import project as with_outline


def project(graph, bookmarks, mode):
    result = with_outline(graph)
    return result, sections(result)


# Index projection only. No prices, clause numbers or identifiers are changed in the cited text.
_CELL_TAG = re.compile(r"(?<!\w)R[0-9]+C[0-9]+(?::R[0-9]+C[0-9]+)?=")
_DIVIDER = re.compile(r"(?m)^\s*\|?\s*:?-{2,}[: |\t-]*$")
_NUMBER = re.compile(r"(?<![\w.])\(?[$€¥£]?\s*[-+]?\d[\d,.]*%?\)?(?![\w.])")


def compact(text):
    """Drop formatting and repetitive numeric runs for matching. Never replace the evidence."""
    words = _DIVIDER.sub(" ", text)
    if "R" in words and "C" in words:
        words = _CELL_TAG.sub("", words)
    words = words.replace("**", "").replace("|", " ")
    numbers = _NUMBER.findall(words)
    if len(numbers) >= 8 and sum(len(s.strip()) for s in numbers) > len(words) * 0.12:

        def retain(m):
            literal = m.group().strip()
            if re.fullmatch("(?:19|20)[0-9]{2}", literal):
                return m.group()
            return " "

        stripped = _NUMBER.sub(retain, words)
        if sum(c.isalpha() for c in stripped) >= 18:
            words = stripped
    return " ".join(words.split()) or text


def early_prefix(chunk, budget, measure, strip):
    nodes = [n["title"] for n in chunk.context_nodes if n["kind"] == "heading" and n["signal"] != "source"]
    text = chunk.text
    body = compact(text) if strip else text
    labels = []
    for node in reversed(nodes):
        title = _clean(node)
        if (
            title
            and title.casefold() not in body.casefold()
            and title not in labels
            and measure(" › ".join([title, *labels])) <= budget // (4 if strip else 6)
        ):
            labels.insert(0, title)
    prefix = " › ".join(labels)
    joined = (prefix + "\n" if prefix else "") + body
    if measure(joined) <= budget:
        return joined
    if not prefix:
        return text
    # Both versions must fit the same index budget. Keep the unabridged original in chunk.text.
    lo, hi = 0, len(body)
    while lo < hi:
        n = (lo + hi + 1) // 2
        if measure(prefix + "\n" + body[:n]) <= budget:
            lo = n
        else:
            hi = n - 1
    return prefix + "\n" + body[:lo] if lo else text
