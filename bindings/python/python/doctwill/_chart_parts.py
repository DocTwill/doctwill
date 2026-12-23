"""The passages of a chart that is too long for one: whole rows, each time below the names of their columns."""

from __future__ import annotations

import re

from ._line_budget import LineBudget

# The line below the names of the columns of a table in Markdown.
_RULE = re.compile(r"\|( --- \|)+")


def cut(text, heading, max_size, measure):
    """The parts of a chart, whose text is its caption, its tables and its notes. Each part begins with the heading,
    and with the caption where that takes no more than a quarter of it."""
    from .layout import _split

    lines = text.split("\n")
    tables = [n - 1 for n in range(1, len(lines)) if _RULE.fullmatch(lines[n])]
    above = [heading] if heading else []
    caption = lines[: tables[0]] if tables else lines
    if tables and measure("\n".join([*above, *caption])) <= max_size // 4:
        above += caption
    elif caption:
        yield from _split("\n".join(caption), "\n".join([*above, ""]), max_size, measure, sentences=True)
    budget, part, shown = LineBudget(measure, max_size), [], None
    for start, end in zip(tables, [*tables[1:], len(lines)], strict=True):
        names, rows = lines[start : start + 2], lines[start + 2 : end]
        if not rows or measure("\n".join([*above, *names])) > max_size // 2:
            names, rows = [], [*names, *rows]
        for row in rows:
            # A note behind the tables has no columns.
            named = names if row.startswith("|") else []
            extra = row if named is shown else "\n".join([*named, row])
            if part and budget.fits(part, extra):
                part.append(extra)
            else:
                if part:
                    yield "\n".join(part)
                budget.clear()
                part = ["\n".join([*above, *named, row])]
                if measure(part[0]) > max_size:
                    yield from _split(row, "\n".join([*above, *named, ""]), max_size, measure)
                    part = []
            shown = named
    if part:
        yield "\n".join(part)
