# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Local retrieval preparation. Callers own access checks, inference and storage."""

from __future__ import annotations

from collections.abc import Callable, Iterator, Sequence
from dataclasses import dataclass, replace
from itertools import chain, islice
from pathlib import Path
from typing import TYPE_CHECKING

from doctwill.layout import Block, DocumentGraph, LayoutChunk, _split

if TYPE_CHECKING:
    # The reader of workbooks takes long to load, and the rows of other documents come here too.
    from doctwill.workbook import WorkbookLimits


def _label(text):
    return str(text).replace("|", "｜").replace("\r", " ").replace("\n", " ")


def _columns(sheet, table, hidden, hidden_cols, closed=frozenset()):
    """Recognize repeated leaf headings under multiple merged column bands.

    The typed reader deliberately treats a populated cell below a plain header
    as data. Only promote a second header in the layout view when independent
    merged bands share multiple distinct labels and numeric data follows.
    """
    cols = [(i, c) for i, c in enumerate(table.columns) if c.letter not in hidden_cols]
    rows = iter(table.iter_rows())
    if len(table.header_rows) != 1 or not sheet.merges or hidden_cols or table.row_count < 2:
        return cols, rows, table.header_rows
    from doctwill.workbook.package import range_position

    top = table.header_rows[0]
    spans = []
    for ref in sheet.merges:
        rect = range_position(ref)
        if rect and rect[0] == rect[2] == top and rect[1] < rect[3]:
            spans.append((rect[1], rect[3]))
    if len(spans) < 2:
        return cols, rows, table.header_rows
    sample = list(islice(rows, 2))
    if (
        len(sample) == 2
        and sample[0].number == top + 1
        and all(not r.hidden and r.number not in hidden for r in sample)
        and sample[0].number not in closed
    ):
        first, second = sample
        labels = [str(v).strip() if isinstance(v, str) else "" for v in first.values]
        by_index = {c.index: i for i, c in cols}
        bands = {}
        for start, stop in spans:
            if start not in by_index or stop not in by_index:
                continue
            a, b = by_index[start], by_index[stop] + 1
            keys = tuple(labels[a:b])
            if (
                all(keys)
                and len(set(keys)) >= 2
                and all(isinstance(v, (int, float)) for v in second.values[a:b])
            ):
                bands.setdefault(keys, []).append((a, b))
        if all(labels) and any(len(v) > 1 for v in bands.values()):
            heads = [c.name for _, c in cols]
            for sets in bands.values():
                for a, b in sets:
                    heads[a:b] = [heads[a]] * (b - a)
            names = [f"{name}/{leaf}" if name != leaf else name for name, leaf in zip(heads, labels)]
            if len(set(names)) == len(names):
                return (
                    [(i, replace(c, name=names[i])) for i, c in cols],
                    chain(sample[1:], rows),
                    (top, top + 1),
                )
    return cols, chain(sample, rows), table.header_rows


def _tables(sheet, digest, unseen=frozenset()):
    """The typed tables of a sheet. `unseen` are cells that show nothing of what they hold."""
    from doctwill.workbook.package import cell_position

    hidden, hidden_cols = set(sheet.hidden_rows), set(sheet.hidden_columns)
    closed = {position[0] for ref in unseen if (position := cell_position(ref))}

    def entries(table, rows, cols, grid):
        summaries = set(table.summary_rows)
        for row in rows:
            if row.hidden or row.number in hidden:
                continue
            values, cells, addresses = [], [], []
            derived = []
            types = []
            for i, col in cols:
                original = table.columns[i].name
                addr = f"{col.letter}{row.number}"
                val = row.values[i]
                # A merged cell shows its text as long as a part of it shows, as this one does.
                if row.filled_from.get(original, addr) in unseen:
                    types.append("-")
                    values.append("")
                    continue
                types.append("s" if isinstance(val, str) else "n" if type(val) in (int, float) else "-")
                if val is None and original in row.uncached_formulas:
                    val = "[no cached result]"
                if original in row.filled_from or (isinstance(val, str) and _label(val) != val):
                    derived.append(addr)
                values.append(_label(val) if val is not None else "")
                if val is not None:
                    cells.append(f"{col.name}: {val}")
                    addresses.append(addr)
            if cells:
                loc = {
                    "sheet": sheet.name,
                    "range": f"{cols[0][1].letter}{row.number}:{cols[-1][1].letter}{row.number}",
                    "table": table.range,
                    "header_rows": grid.attributes["header_rows"],
                }
                yield (
                    Block(
                        f"{grid.id}:r{row.number}",
                        "row",
                        " | ".join(cells),
                        loc,
                        grid.id,
                        {
                            "values": values,
                            "row": row.number,
                            "key_types": "".join(types),
                            **({"derived": derived} if derived else {}),
                            **({"summary": True} if row.number in summaries else {}),
                        },
                    ),
                    addresses,
                )

    for table in sheet.tables:
        if hidden.intersection(table.header_rows):
            continue
        cols, rows, headers = _columns(sheet, table, hidden, hidden_cols, closed)
        if not cols:
            continue
        if unseen:
            cols = [
                (i, replace(c, name=f"column_{c.letter}"))
                if any(f"{c.letter}{row}" in unseen for row in headers)
                else (i, c)
                for i, c in cols
            ]
        titles = (t.text for t in table.title_rows if t.number not in hidden and t.number not in closed)
        title = "" if hidden_cols else " / ".join(titles)
        key = f"{digest}:s{sheet.index}:{table.range}"
        grid = Block(
            key,
            "grid",
            title,
            {"sheet": sheet.name, "range": table.range},
            None,
            {
                "columns": [_label(c.name) for _, c in cols],
                "letters": [c.letter for _, c in cols],
                "header_rows": list(headers),
                "row_count": table.row_count - (len(headers) - len(table.header_rows)),
            },
        )
        yield grid, entries(table, rows, cols, grid)


def _fragments(block, grid, budget, measure):
    """Split oversized records only at cell boundaries, or within one labelled value."""
    values = block.attributes["values"]
    letters = block.attributes.get("letters", grid.attributes["letters"])
    number = block.attributes["row"]
    names = (
        [f"{letter}{number}" for letter in letters]
        if grid.attributes.get("physical")
        else grid.attributes["columns"]
    )
    key = f"{names[0]}: {values[0]}" if values[0] else ""
    group = []
    active = []
    first_prefix = ""

    def make(text, columns, **metadata):
        address = f"{columns[0]}{number}:{columns[-1]}{number}"
        if key and letters[0] not in columns and first_prefix.endswith(f" · {key}\n"):
            metadata["identity_cell"] = f"{letters[0]}{number}"
        source = {**block.source, "range": address, "row": number, "columns": list(columns), **metadata}
        return LayoutChunk(text, [block.id], [source], block.parent, 0)

    for name, val, letter in zip(names, values, letters):
        if not val:
            continue
        addr = f"{letter}{number}"
        label = f"{name}: "
        identity = f"{grid.source['sheet']}!{addr}"
        prefixes = [f"{identity} · {key}\n", f"{identity}\n", f"{addr}\n"]
        if grid.text:
            prefixes.insert(0, f"{grid.text} · {identity} · {key}\n")
        if letter == letters[0]:
            prefixes = [f"{identity}\n", f"{addr}\n"]
        # Keep a compact record key on every split when it leaves useful space.
        prefix = next(
            (
                p
                for p in prefixes
                if measure(p + label + val[:1]) <= budget
                and (measure(p + label + val) <= budget or measure(p + label) <= budget * 0.75)
            ),
            None,
        )
        if prefix is None:
            prefix = next((p for p in prefixes if measure(p + label + val[:1]) <= budget), None)
        if prefix is None:
            raise ValueError(f"max_size cannot fit the source, column name and one character at {identity}")
        field = f"{name}: {val}"
        if group and measure(group[0] + " | " + field) <= budget:
            group[0] += " | " + field
            active.append(letter)
            continue
        if group:
            yield make(group[0], active)
            group.clear()
        first_prefix = prefix
        if measure(prefix + field) <= budget:
            group.append(prefix + field)
            active = [letter]
        else:
            fixed = prefix + label
            for part, fragment in enumerate(_split(val, fixed, budget, measure), 1):
                if not fragment.startswith(fixed):
                    raise ValueError(f"max_size cannot repeat the column name at {identity}")
                yield make(fragment, [letter], cell=addr, part=part)
    if group:
        yield make(group[0], active)


def _row_chunks(grid, rows, budget, measure, pack_rows=True):
    heading = " › ".join(filter(None, (grid.source["sheet"], grid.text)))
    prefix = heading + "\n" + " | ".join(grid.attributes["columns"]) + "\n"
    compact = pack_rows and not grid.attributes.get("physical") and grid.attributes["row_count"] > 12
    lines, members = [], []

    def emit():
        return LayoutChunk(
            prefix + "\n".join(lines), [b.id for b in members], [b.source for b in members], grid.id, 0
        )

    for b in rows:
        line = " | ".join(b.attributes["values"])
        if lines and measure(prefix + "\n".join([*lines, line])) > budget:
            yield emit()
            lines.clear()
            members.clear()
        if compact and measure(prefix + line) <= budget:
            lines.append(line)
            members.append(b)
        elif measure(heading + "\n" + b.text) <= budget:
            yield LayoutChunk(heading + "\n" + b.text, [b.id], [b.source], grid.id, 0)
        else:
            yield from _fragments(b, grid, budget, measure)
    if lines:
        yield emit()


def iter_spreadsheet_chunks(
    path,
    max_size: int = 1200,
    *,
    measure: Callable[[str], int] = len,
    limits: WorkbookLimits | None = None,
    pack_rows: bool = True,
) -> Iterator[LayoutChunk]:
    """Stream visible tabular data after read_workbook's bounded structural scan.

    Never opens an image or evaluates a formula. Output retains source row ranges.
    Use read_layout for charts, pictures, formulas and their relationships.
    """
    if max_size < 1:
        raise ValueError("max_size must be positive")
    path = Path(path)
    from doctwill.layout import _digest
    from doctwill.workbook import read_workbook

    digest = _digest(path)
    index = 0
    with read_workbook(path, limits=limits) as book:
        unseen = book._unseen()
        for sheet in book.sheets:
            if sheet.state != "visible":
                continue
            gone = frozenset(unseen.get(sheet.name, ((),))[0])
            for grid, entries in _tables(sheet, digest, gone):
                for chunk in _row_chunks(grid, (b for b, _ in entries), max_size, measure, pack_rows):
                    chunk.index = index
                    index += 1
                    yield chunk


def build_context_requests(
    chunks: Sequence[str] | Sequence[LayoutChunk],
    window: int,
    *,
    target_lo: int = 0,
    target_hi: int | None = None,
    max_size: int | None = None,
    measure: Callable[[str], int] = len,
) -> list[dict[str, str]]:
    """Prepare one request per target, including surrounding evidence in source order.

    A string list represents one authorized document. With LayoutChunk inputs,
    scope neighbors to one parent, page, slide or table. Limits cover the joined
    document only. Callers own the separate target, prompt and response budget.
    """
    if window < 0 or (max_size is not None and max_size < 1):
        raise ValueError("Invalid context window or budget")
    n = len(chunks)
    hi = n if target_hi is None else min(n, target_hi)

    def text(i):
        c = chunks[i]
        return c if isinstance(c, str) else c.text

    def scope(i):
        c = chunks[i]
        if isinstance(c, str):
            return None
        if not c.sources or not c.block_ids:
            raise ValueError("A layout chunk must have a source and block identity")
        src = c.sources[0]
        return (
            c.block_ids[0].partition(":")[0],
            c.parent,
            getattr(c, "section_path", ()),
            src.get("sheet"),
            src.get("slide"),
            src.get("page", src.get("page_hint")),
            src.get("row"),
        )

    out = []
    for i in range(max(0, target_lo), hi):
        target = text(i)
        if max_size is not None and measure(target) > max_size:
            raise ValueError("Target chunk exceeds the context budget")
        left = right = i
        key = scope(i)
        for distance in range(1, min(n, window + 1)):
            if (
                left == i - distance + 1
                and left > 0
                and scope(left - 1) == key
                and (
                    max_size is None
                    or measure("\n".join(text(j) for j in range(left - 1, right + 1))) <= max_size
                )
            ):
                left -= 1
            if (
                right == i + distance - 1
                and right + 1 < n
                and scope(right + 1) == key
                and (
                    max_size is None
                    or measure("\n".join(text(j) for j in range(left, right + 2))) <= max_size
                )
            ):
                right += 1
            if left > i - distance and right < i + distance:
                break
        out.append({"document": "\n".join(text(j) for j in range(left, right + 1)), "chunk": target})
    return out


@dataclass
class ContextualRecord:
    """One retrieval unit and the request for an optional caller-owned contextualizer."""

    chunk: LayoutChunk
    document: str
    media: list[dict]

    def request(self) -> dict[str, str]:
        """Return the context document and target chunk as separate strings."""
        return {"document": self.document, "chunk": self.chunk.text}


def _visual_index(graph):
    """Return references only. No image bytes, credentials, or signed URLs."""
    from collections import defaultdict

    links = defaultdict(list)
    by_parent = defaultdict(list)
    for b in graph.blocks:
        if b.kind in {"image", "image_description", "chart"}:
            ref = {"block_id": b.id, "kind": b.kind, "source": b.source}
            links[b.id].append(ref)
            if b.parent and b.source.get("groups"):
                by_parent[b.parent].append(ref)
    for rel in graph.relations:
        if rel["type"] == "caption":
            links[rel["target"]].extend(links.get(rel["source"], ()))
        elif rel["type"] == "plots":
            by_parent[rel["target"]].extend(links.get(rel["source"], ()))
    return links, by_parent


def iter_contextual_records(
    source: DocumentGraph | Iterator[LayoutChunk],
    *,
    window: int = 1,
    chunk_size: int = 1200,
    context_size: int = 2400,
    measure: Callable[[str], int] = len,
    graph_aided: bool = False,
    index_titles: bool = False,
) -> Iterator[ContextualRecord]:
    """Emit request inputs and source references with bounded neighbor buffering.

    Supply one document per invocation. For large sheets pass the iterator from
    iter_spreadsheet_chunks. No media download or model call occurs here.
    """
    from collections import deque

    if window < 0 or context_size < 1 or chunk_size < 1:
        raise ValueError("Invalid window or size")
    if isinstance(source, DocumentGraph):
        stream = iter(
            source.chunks(
                chunk_size,
                measure=measure,
                graph_aided=graph_aided,
                index_titles=index_titles,
            )
        )
        links, groups = _visual_index(source)
    else:
        if graph_aided or index_titles:
            raise ValueError("Pass a DocumentGraph for graph-aided context")
        stream = iter(source)
        links, groups = {}, {}
    pending = deque(islice(stream, window + 1))
    before = deque(maxlen=window)
    while pending:
        current = pending[0]
        if measure(current.text) > chunk_size:
            raise ValueError("Source chunk exceeds chunk_size")
        batch = [*before, *pending]
        i = len(before)
        request = build_context_requests(
            batch, window, target_lo=i, target_hi=i + 1, max_size=context_size, measure=measure
        )[0]
        media = {r["block_id"]: r for r in groups.get(current.parent, ())}
        for block_id in current.block_ids:
            for ref in links.get(block_id, ()):
                media[ref["block_id"]] = ref
        yield ContextualRecord(current, request["document"], list(media.values()))
        before.append(pending.popleft())
        following = next(stream, None)
        if following is not None:
            pending.append(following)


def split_table_text(
    text: str, *, max_size: int, measure: Callable[[str], int], split_text: Callable[[str], list[str]]
) -> list[str]:
    """Split extracted Markdown without reopening a file or running a second OCR pass.

    Handle DocTwill pipe and merged HTML tables. Other spans go to the consumer's existing
    splitter. Markdown row numbers are relative to the table, never cell citations.
    """
    import re

    if max_size < 1:
        raise ValueError("max_size must be positive")
    from ._merged import STARTS, chunk_html, packed

    marker = re.compile(r"<!-- (?:page|slide|sheet) [0-9]+ -->")

    def linked_fields(pieces):
        """Keep a complete numeric field and its clause on one side of a split."""
        ready = iter(pieces)
        if not re.search(r"[日%％$€£¥]|[0-9]{7}|[0-9]{4}[-/]", text):
            yield from ready
            return
        # Only move the boundary, preserving the text and the order of
        # characters. Never splice across a physical marker or table row.
        field = re.compile(
            r"(?<![0-9])[0-9]{2,4}[\s*]{0,8}[年年][\s*]{0,8}(?:0?[1-9]|1[0-2])"
            r"[\s*]{0,8}月[\s*]{0,8}(?:0?[1-9]|[12][0-9]|3[01])[\s*]{0,8}日"
            r"|(?<![0-9])(?:19|20)[0-9]{2}[-/][01]?[0-9][-/][0-3]?[0-9](?![0-9])"
            r"|(?<![0-9.,+\-−])[+\-−]?[$€£¥][ \t]*[+\-−]?[0-9][0-9,]*(?:\.[0-9]+)?(?![0-9.,])"
            r"|(?<![0-9.,+\-−])[+\-−]?[0-9]+(?:\.[0-9]+)?[ \t]*[%％]"
            r"|(?<![0-9])[0-9]{7,32}(?![0-9])"
        )

        def fits(value):
            normalized = re.sub(r"\n\s+", "\n", value.strip())
            return measure(value) <= max_size and measure(normalized) <= max_size

        left = next(ready, None)
        if left is None:
            return
        for right in ready:
            if (
                re.search(r"[日%％0-9]", right[:48])
                and not marker.search(left[-48:])
                and "|" not in right
                and "|" not in left
                and not marker.match(right.strip())
            ):
                tail = left[-48:]
                for match in field.finditer(tail + right[:48]):
                    if not match.start() < len(tail) < match.end():
                        continue
                    # A consumer can strip whitespace, overlap chunks or
                    # add headings. Do not manufacture a number by stitching
                    # two independent values at such a boundary.
                    if not match[0].endswith("日") and (
                        match[0] not in text or (len(right) > 48 and match.end() == len(tail) + 48)
                    ):
                        continue
                    after = match.end() - len(tail)
                    before = len(left) - len(tail) + match.start()
                    if fits(left[:before]) and fits(left[before:] + right):
                        left, right = left[:before], left[before:] + right
                    else:
                        # If there is no room on the right, prefer to
                        # move the field and the rest of its clause together.
                        stop = re.search(r"[，；。！？\n]", right[after : after + 64])
                        end = after + stop.end() if stop else len(right)
                        if fits(left + right[:end]) and fits(right[end:]):
                            left, right = left + right[:end], right[end:]
                        elif fits(left + right[:after]) and fits(right[after:]):
                            left, right = left + right[:after], right[after:]
                    break
            if left.strip():
                yield left
            left = right
        if left.strip():
            yield left

    def finalized(pieces):
        # A whitespace cleanup between splitting and indexing can increase
        # a BPE token count. Check both forms, without changing stored text.
        pending = ""
        for piece in linked_fields(pieces):
            if marker.fullmatch(piece.strip()):
                pending = piece.strip()
                continue
            if pending and piece.strip():
                if not marker.match(piece.strip()) and measure(pending + "\n" + piece) <= max_size:
                    piece = pending + "\n" + piece
                pending = ""
            normalized = re.sub(r"\n\s+", "\n", piece.strip())
            if normalized != piece and measure(normalized) > max_size:
                for segment in _split(normalized, "", max_size, measure):
                    if segment.strip() and not marker.fullmatch(segment.strip()):
                        yield segment
            else:
                yield piece

    if "|" not in text and "<table" not in text:
        return list(finalized(split_text(text)))

    def cells(line):
        stripped = line.strip()
        if not stripped.startswith("|") or not stripped.endswith("|") or len(stripped) < 2:
            return []
        return [c.strip() for c in re.split(r"(?<!\\)\|", stripped[1:-1])]

    def wide_row(name, number, columns, values):
        # Keep adjacent labeled values together. One chunk per cell makes
        # the index proportional to the cell count on wide worksheets.
        row = f"row {number} / "
        if name and measure(name + "\n" + row) <= max_size // 4:
            row = name + "\n" + row
        fields = [
            (label or f"column {i}", value)
            for i, (label, value) in enumerate(zip(columns, values), 1)
            if value
        ]
        if not fields:
            yield from _split(" | ".join(values) or "|", row, max_size, measure)
            return
        if len(fields) > 1 and values[0]:
            keyed = f"{row}{columns[0] or 'ID'}: {values[0]} | "
            if measure(keyed) <= max_size // 2:
                row = keyed
                fields = fields[1:]
        pending = ""
        for label, value in fields:
            field = f"{label}: {value}"
            combined = pending + " | " + field if pending else row + field
            if measure(combined) <= max_size:
                pending = combined
                continue
            if pending:
                yield pending
                pending = ""
                if measure(row + field) <= max_size:
                    pending = row + field
                    continue
            tag = row + label + ": "
            for fragment in _split(value, tag, max_size, measure):
                if not fragment.startswith(tag):
                    raise ValueError("max_size cannot fit a Markdown column name and value")
                yield fragment
        if pending:
            yield pending

    def table_parts(name, header, body, columns):
        prefix = header + "\n"
        if name and measure(name + "\n" + prefix + body[0]) <= max_size:
            prefix = name + "\n" + prefix
        pieces = []
        for number, line in enumerate(body, 1):
            if pieces and measure(prefix + "\n".join([*pieces, line])) > max_size:
                yield prefix + "\n".join(pieces)
                pieces = []
            if measure(prefix + line) <= max_size:
                pieces.append(line)
                continue
            values = cells(line)
            if len(values) != len(columns):
                raise ValueError("Cannot safely label malformed oversized Markdown row")
            yield from wide_row(name, number, columns, values)
        if pieces:
            yield prefix + "\n".join(pieces)

    lines = text.splitlines(keepends=True)

    def table_at(i):
        """The names of the pipe table that begins in line `i`, and the line behind its rows. None if none does."""

        def ruled(i):
            rule = cells(lines[i]) if i < len(lines) else []
            return rule and all(re.fullmatch(r":?-{3,}:?", c) for c in rule)

        names = cells(lines[i])
        if not names or not ruled(i + 1) or len(cells(lines[i + 1])) != len(names):
            return None
        end = i + 2
        while end < len(lines) and len(cells(lines[end])) == len(names) and not ruled(end + 1):
            end += 1
        return names, end

    def titled(i, names, end):
        """The lines above the names of a worksheet's table come as a small table right above it. What each part of that
        table says of them, its first line, its names and the line behind it. None if this is no such table, or if
        they take much of a part."""
        if (len(names) > 1 and end > i + 2) or end + 1 >= len(lines) or lines[end].strip():
            return None
        below = table_at(end + 1)
        if not below or len(below[0]) < 2 or below[1] == end + 3:
            return None
        titles = "".join(lines[i:end]).strip() + "\n"
        said = f"{sheet}\n{titles}" if sheet else titles
        first = "".join(lines[end + 1 : end + 4])
        if measure(titles) > max_size // 4 or measure(f"{said}\n{first}") > max_size:
            return None
        return said, end + 1, *below

    result = []
    i = start = 0
    sheet = ""
    fence = None
    while i + 2 < len(lines):
        line = lines[i].strip()
        if line.startswith(("```", "~~~")):
            if not fence:
                fence = line[:3]
            elif line.startswith(fence):
                fence = None
            i += 1
            continue
        if fence:
            i += 1
            continue
        if marker.fullmatch(line):
            sheet = ""
        if line.lstrip("# ").startswith("Sheet: "):
            sheet = line.lstrip("# ")
        if line in STARTS:
            end = i + 1
            while end < len(lines) and lines[end].startswith("<tr>"):
                end += 1
            if end < len(lines) and lines[end].strip() == "</table>":
                chunks = chunk_html([s.strip() for s in lines[i : end + 1]], sheet, max_size, measure)
                if chunks:
                    leading = "".join(lines[start:i])
                    if leading.strip():
                        result.extend(split_text(leading))
                    result.extend(packed(chunks, sheet, max_size, measure))
                    start = i = end + 1
                    continue
        found = table_at(i)
        if not found:
            i += 1
            continue
        cols, j = found
        top, name = i, sheet
        if above := titled(i, cols, j):
            name, i, cols, j = above
        if j == i + 2:
            i += 1
            continue
        preceding = "".join(lines[start:top])
        if preceding.strip():
            result.extend(split_text(preceding))
        header = lines[i].strip() + "\n" + lines[i + 1].strip()
        # A single oversized column label must not force every other
        # table in the document through a prose-only fallback.
        try:
            parts = list(table_parts(name, header, [s.strip() for s in lines[i + 2 : j]], cols))
        except ValueError:
            parts = split_text("".join(lines[top:j]))
            if any(measure(part) > max_size for part in parts):
                raise
        result.extend(parts)
        start = i = j
    if start == 0:
        return list(finalized(split_text(text)))
    tail = "".join(lines[start:])
    if tail.strip():
        result.extend(split_text(tail))
    return list(finalized(result))


def render_fields(fields) -> str:
    """Render preselected (label, value) pairs for row retrieval. Keep zero and False."""
    return "\n".join(
        f"{_label(label)}: {_label(value)}"
        for label, value in fields
        if value is not None and str(value).strip()
    )


def iter_native_sections(document, *, presentation: bool = False):
    """Group the already parsed native text by its original page, slide or sheet.

    No re-opening, OCR or inference. Callers can fall back to raw lines when
    structured items are unavailable. Never include base64 image items.
    """
    from ._native import Document

    if isinstance(document, Document):
        from .compat import as_document

        presentation = presentation or document.metadata.get("format") in ("ppt", "pps", "pptx")
        document = as_document(document, plain=True)
    pages = {}
    for item in document.json_content or ():
        page, content = item.get("page"), item.get("content")
        kind = str(item.get("type", ""))
        if (
            isinstance(page, int)
            and page > 0
            and isinstance(content, str)
            and (kind.startswith("text") or kind == "table")
        ):
            pages.setdefault(page, []).append(content)
    sheets = document.metadata.sheet_names or []
    for page, parts in pages.items():
        text = "\n".join(parts).strip()
        if text:
            label = (
                f"sheet {sheets[page - 1]}"
                if page <= len(sheets)
                else f"{'slide' if presentation else 'page'} {page}"
            )
            yield label, text


def _physical_tables(sheet, digest, unseen=frozenset()):
    """Index the sparse rows of a form without assuming any header, table, or data types."""
    from ._columns import get_column_letter
    from .workbook.package import range_position

    if sheet._physical is None or sheet.state != "visible":
        return
    hidden_cols = set(sheet.hidden_columns)
    hidden_rows = set(sheet.hidden_rows)
    merges = iter(sorted(area for ref in sheet.merges if (area := range_position(ref))))
    upcoming = next(merges, None)
    active = []
    grid = Block(
        f"{digest}:s{sheet.index}:physical",
        "grid",
        "",
        {"sheet": sheet.name, "range": "A1"},
        None,
        {"physical": True, "columns": [], "letters": [], "header_rows": [], "row_count": 0},
    )

    def entries():
        nonlocal upcoming, active
        right = 1
        for number, hidden, cols, values, uncached in sheet._physical():
            if hidden or number in hidden_rows:
                continue
            active = [rect for rect in active if rect[2] >= number]
            while upcoming and upcoming[0] <= number:
                if upcoming[2] >= number:
                    active.append(upcoming)
                upcoming = next(merges, None)
            active.sort(key=lambda a: a[1])
            letters, display = [], []
            pos = 0
            for col, value in zip(cols, values, strict=True):
                letter = get_column_letter(col)
                if letter in hidden_cols:
                    continue
                while pos < len(active) and active[pos][3] < col:
                    pos += 1
                if pos < len(active) and active[pos][1] <= col and (number, col) != active[pos][:2]:
                    continue
                if value is None and col in (uncached or {}):
                    value = "[no cached result]"
                if value is None or value == "" or f"{letter}{number}" in unseen:
                    continue
                letters.append(letter)
                display.append(_label(value))
                right = max(right, col)
            if not letters:
                continue
            addresses = [f"{letter}{number}" for letter in letters]
            loc = {"sheet": sheet.name, "range": f"{addresses[0]}:{addresses[-1]}", "row": number}
            body = " | ".join(f"{a}={v}" for a, v in zip(addresses, display, strict=True))
            grid.source["range"] = f"A1:{get_column_letter(right)}{number}"
            grid.attributes["row_count"] += 1
            yield (
                Block(
                    f"{grid.id}:r{number}",
                    "row",
                    body,
                    loc,
                    grid.id,
                    {"values": display, "letters": letters, "row": number},
                ),
                addresses,
            )

    yield grid, entries()
