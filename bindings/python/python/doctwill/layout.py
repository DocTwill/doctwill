# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Opt-in document structure for retrieval. No inference or file conversion by default."""

from __future__ import annotations

import re
from collections import deque
from collections.abc import Callable
from dataclasses import asdict, dataclass, field
from functools import lru_cache
from itertools import groupby
from pathlib import Path

from . import _chart_parts, _figures, _join, _pdf_tables, _records, _slide_blocks, _units, structure
from ._index import BOLD, LITERAL, path_line
from ._line_budget import LineBudget
from ._merged import chunk_html, pack
from ._native import UnsupportedFormatError, _cleared
from .layers import EmbeddingLayer, embedding_layers

# A Markdown or HTML table without any text: the second line of the first is a rule, not a row.
# Any other `<` than that of a tag or a comment is text.
_BLANK = re.compile(r"\|[| ]*(?:\n[| :-]+(?:\n[| ]*)*)?|(?:\s|<[a-z/!][^>]*>)*")
# What tells where a block stands: its page, slide or sheet and its part of a drawing.
_PLACE = ("page", "page_hint", "slide", "sheet", "layout", "layer", "insert")
# Blocks of these kinds are text and nothing else, wherever they stand.
_PROSE = frozenset({"text", "normal"})
_ROW = re.compile(r"\|")
# The types of the sources of blocks that a graph of a text has no short way for.
_ELSEWHERE = frozenset({"slide", "cad"})


@dataclass
class Block:
    id: str
    kind: str
    text: str
    source: dict
    parent: str | None = None
    attributes: dict = field(default_factory=dict)

    @property
    def line(self) -> str:
        """The text as a passage shows it: a heading has the signs of its level, as in the text of `load()`."""
        level = self.attributes.get("level")
        return f"{'#' * level} {self.text}" if level and self.text else self.text


@dataclass
class LayoutChunk:
    """A passage with its source blocks, locations, parent and zero-based index."""

    text: str
    block_ids: list[str]
    sources: list[dict]
    parent: str | None
    index: int
    # The first and last row of its table, counted from one.
    rows: tuple[int, int] | None = field(default=None, kw_only=True)
    # The columns that it shows of these rows, as first and last ones, where these are not all of them.
    columns: list[tuple[int, int]] | None = field(default=None, kw_only=True)
    # The row runs of each column group. Joining fragments must not turn
    # their union into a rectangle containing cells from other passages.
    _slices: dict[str, list[tuple]] | None = field(default=None, kw_only=True, repr=False)
    # Where each block stands in the text, [start, end), in a passage of a small table with the text beside it.
    places: dict[str, tuple[int, int]] | None = field(default=None, kw_only=True)
    # So many lines at its start are titles and labels, in a part of a row that is too long for one passage.
    _above: int | None = field(default=None, kw_only=True, repr=False)
    # The rows and columns of the further tables of a passage of several small ones, by their blocks.
    more: dict[str, tuple] | None = field(default=None, kw_only=True)
    # The stretches of the text that were read in a picture (`_figures`).
    figures: list[dict] | None = field(default=None, kw_only=True)

    @property
    def layers(self) -> list[EmbeddingLayer]:
        return embedding_layers(
            {
                "text": self.text,
                "index_text": getattr(self, "index_text", self.text),
                "evidence": [{**s, "id": key} for key, s in zip(self.block_ids, self.sources, strict=True)],
                "context_nodes": getattr(self, "context_nodes", []),
            }
        )


@dataclass
class GraphChunk(LayoutChunk):
    """Text for indexing and a separate, auditable path to the original evidence."""

    index_text: str
    context_nodes: list[dict]

    @property
    def section_path(self) -> tuple[str, ...]:
        """Return distinct heading, sheet and grid IDs from the inferred context."""
        return tuple(
            dict.fromkeys(
                n["id"]
                for n in self.context_nodes
                if n["kind"] in {"heading", "sheet", "grid"} and n["signal"] != "source"
            )
        )


@dataclass
class DocumentGraph:
    """Ordered blocks, source locations, relations and warnings for a single file."""

    filename: str
    digest: str
    blocks: list[Block] = field(default_factory=list)
    relations: list[dict] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    version: int = 1
    # No fields: the native document, which cuts its own tables, and the ID of each of its blocks here. For PDF and
    # Word also the block of each ID.
    _native = None
    _ids = None
    _numbers = None
    # The size and the rows of names of each table of the native document, and by ID those of the tables that a PDF
    # page shows only in its text.
    _tables = ()
    _shown = {}  # noqa: RUF012
    # By the ID of a table, the short line between its title and itself.
    _lines = {}  # noqa: RUF012
    # The heading lines in its passages that have the signs of their level.
    _headings = frozenset()
    # The readings of the pictures inside the document, by their number.
    _figures = frozenset()

    def __getstate__(self):
        """The native document stays in its process. Without it, tables are cut like their text."""
        own = ("_native", "_tables", "_shown", "_lines", "_headings")
        return {k: v for k, v in vars(self).items() if k not in own}

    def _table(self, block):
        """The size and the rows of names of a table that the native code cuts, else None."""
        index = block.source.get("table_index")
        if index is None:
            return self._shown.get(block.id)
        return self._tables[index] if self._native is not None and index < len(self._tables) else None

    def _sized(self):
        """The same for each block that has one, by its ID, and the IDs of those without text in any cell. Such a table
        has no passage either."""
        found, blank = {}, set()
        shown, tables = self._shown, self._tables if self._native is not None else ()
        if not shown and not tables:
            return found, blank
        numbered = [(block, block.source.get("table_index")) for block in self.blocks]
        for block, index in numbered if shown else [pair for pair in numbered if pair[1] is not None]:
            if index is None:
                table = shown.get(block.id)
            else:
                table = tables[index] if index < len(tables) else None
            if table is not None:
                found[block.id] = table
                if _BLANK.fullmatch(block.text):
                    blank.add(block.id)
        return found, blank

    def add(self, kind, text, source, parent=None, **attrs):
        """Add a text of a second look at the file, which still has the signs that no viewer shows."""
        if text and not text.isascii():
            text = _cleared(text)
        return self._keep(kind, text, source, parent, attrs)

    def _keep(self, kind, text, source, parent, attrs):
        """Add a text of the native document, which has lost these signs."""
        node = Block(f"{self.digest}:b{len(self.blocks) + 1}", kind, text, source, parent, attrs)
        self.blocks.append(node)
        return node.id

    def link(self, source, kind, target, **attributes):
        self.relations.append({"source": source, "type": kind, "target": target, **attributes})

    def to_dict(self):
        """Return a dictionary of the graph and its document identity."""
        return asdict(self)

    def context(
        self,
        chunks: list[LayoutChunk],
        index: int,
        max_size: int,
        *,
        measure: Callable[[str], int] = len,
        follow_links: int = 0,
    ) -> list[LayoutChunk]:
        """Return the hit and adjacent evidence in source order, within the same parent area.

        For sections on a Word/PDF page, include sibling subsections under the same
        heading. Other formats keep their group/table boundary. Keep original citations.
        With follow_links > 0, expand along explicit graph relations instead of neighbors.
        """
        hit = chunks[index]
        if hit.index != index or measure(hit.text) > max_size:
            raise ValueError("Expected a valid hit within the requested budget")
        lookup = {b.id: b for b in self.blocks}

        def area(c):
            source = c.sources[0]
            parent = lookup.get(c.parent)
            key = c.parent
            if (
                parent
                and parent.kind == "heading"
                and parent.parent
                and not parent.attributes.get("boundary")
            ):
                key = parent.parent
            return (
                key,
                getattr(c, "section_path", ()),
                source.get("slide"),
                source.get("layout"),
                source.get("layer"),
                source.get("insert"),
                source.get("procedure"),
                source.get("control"),
                source.get("table_index"),
                source.get("sheet"),
                source.get("page", source.get("page_hint")),
            )

        if any(i not in lookup for i in hit.block_ids):
            raise ValueError("Chunk belongs to another document")
        if follow_links:
            from ._workflows import follow

            if follow_links < 0:
                raise ValueError("follow_links must be nonnegative")
            return follow(self, chunks, index, max_size, measure, follow_links)
        if not hit.parent:
            return [hit]
        found = [hit]
        for j in (index - 1, index + 1):
            if (
                0 <= j < len(chunks)
                and all(b in lookup for b in chunks[j].block_ids)
                and area(chunks[j]) == area(hit)
            ):
                candidate = sorted(found + [chunks[j]], key=lambda c: c.index)
                if measure("\n\n".join(c.text for c in candidate)) <= max_size:
                    found = candidate
        return found

    def link_records(self, source, target, *, keys, fields, source_table=None, target_table=None):
        """Link visible rows in two tables using exact user-declared keys. Returns counts per source row."""
        from ._associations import link_records

        return link_records(
            self,
            source,
            target,
            keys=keys,
            fields=fields,
            source_table=source_table,
            target_table=target_table,
        )

    def outline(self):
        """Return the document's inferred hierarchy with source positions and subtree extents."""
        return structure.sections(structure.project(self))

    def chunks(
        self,
        max_size: int = 1200,
        *,
        measure: Callable[[str], int] = len,
        pack_rows: bool = True,
        graph_aided: bool = False,
        index_titles: bool = False,
        pack_neighbors: bool = False,
        _kinds: frozenset[str] | None = None,
    ) -> list[LayoutChunk]:
        """Pack related siblings. Size includes the heading path and repeated table header.

        Supply a tokenizer's length function to bound tokens instead of characters.
        On long sheets pack adjacent rows with a shared header. Set pack_rows=False
        for individually indexed rows. Set pack_neighbors=True to also join neighbouring
        sections, pages, code lines and parts of one table within a page area while they
        fit; rows, records, formulas, procedures, controls and drawings stay alone.
        IDs are local to a graph and content hash.
        Set graph_aided=True for separate index_text and context_nodes. Text and primary sources are unchanged.
        Use index_titles=True to prefix index_text with titles only where the whole body fits.
        """
        if max_size < 1:
            raise ValueError("max_size must be positive")
        lookup = {b.id: b for b in self.blocks}
        tables, blank = self._sized()
        parents = set()
        for block in self.blocks:
            ancestor = block.parent
            if not ancestor or ancestor in parents:
                continue
            if not block.text or block.kind in {"footer", "header", "notes"} or block.id in blank:
                continue
            while ancestor and ancestor not in parents:
                parents.add(ancestor)
                ancestor = lookup[ancestor].parent
        captions = {r["source"]: lookup[r["target"]] for r in self.relations if r["type"] == "caption"}
        # A table without text, such as the frame of a picture, has no passage, so its title stays in the text.
        captions = {
            k: v
            for k, v in captions.items()
            if lookup[k].text and k not in blank and measure(v.text + "\n" + lookup[k].text[:1]) <= max_size
        }
        figures = _figures.of(self, captions, blank) if self._figures else {}
        if figures:
            within = {b.id for figure in figures.values() for b in figure.blocks}
            captions = {k: v for k, v in captions.items() if k not in within}
        attached = {b.id for b in captions.values()}
        # A table that the native code cuts shows the lines below its title, too.
        cut = {k for k in self._lines if k in captions and tables.get(k)}
        under = {k: [lookup[line] for line in self._lines[k]] for k in cut if not _kinds or "table" in _kinds}
        attached.update(b.id for between in under.values() for b in between)
        if pack_neighbors:
            titles = self._titles(captions, attached, blank, getattr(measure, "_counter", None))
            if figures:
                titles = {k: v for k, v in titles.items() if k not in within and v.id not in within}
            captions.update(titles)
            attached.update(b.id for b in titles.values())
        for key, figure in figures.items():
            attached.update(b.id for b in (*figure.above, *figure.blocks, *figure.below) if b.id != key)
        # The native code puts the titles of a table above its rows. It knows them by the number of their block.
        numbers = self._numbers
        if numbers is None and captions and self._ids:
            numbers = {key: number for number, key in self._ids.items()}
        cuts = self._native is not None and self._numbers is not None
        inherited = {} if cuts else structure.inherited_names(self, lookup)
        naming = structure.naming_tables(self, lookup) if cuts else {}
        kinds = {b.kind for b in self.blocks}
        # Headings the drawing reader made for a sheet or a group of its objects.
        sections = {
            b.parent
            for b in (self.blocks if "cad" in kinds else ())
            if b.kind == "cad" and b.parent and lookup[b.parent].kind == "heading"
        }
        chunks = []
        self._headings = self._headings or set()
        lines, members = [], []
        budget = LineBudget(measure, max_size)
        # The rows of a Markdown table that lines hold, counted from one: its header is row 1.
        table_rows = []
        # What the last block shares with others in its passage, and its parent and place if it is prose.
        previous = placed = None

        def flush():
            if lines:
                sources = members + [captions[m.id] for m in members if m.id in captions]
                chunks.append(
                    LayoutChunk(
                        "\n".join(lines),
                        [m.id for m in sources],
                        [m.source for m in sources],
                        members[0].parent,
                        len(chunks),
                        rows=(table_rows[0], table_rows[-1]) if table_rows else None,
                    )
                )
            lines.clear()
            budget.clear()
            members.clear()
            table_rows.clear()

        def ordered():
            for grid_id, group in groupby(self.blocks, key=lambda b: b.parent if b.kind == "row" else None):
                if grid_id is None:
                    yield from group
                    continue
                flush()
                if _kinds and "row" not in _kinds:
                    continue
                if "merged_html" in lookup[grid_id].attributes:
                    # The grid already emitted the original visible cells.
                    continue
                from doctwill.contextual import _row_chunks

                for chunk in _row_chunks(lookup[grid_id], group, max_size, measure, pack_rows):
                    chunk.index = len(chunks)
                    chunks.append(chunk)

        # The heading path of each parent, as far as it fits: the blocks of a section share it.
        paths = {}

        def path_of(parent):
            path = []
            visited = set()
            while parent:
                if parent in visited:
                    raise ValueError("Cycle in layout parents")
                visited.add(parent)
                node = lookup[parent]
                if node.text:
                    path.append(node)
                parent = node.parent
            if not path:
                return ""
            # The line has the signs of the nearest heading.
            signs = path[0].line.removesuffix(path[0].text)
            heading = signs + path_line(node.text for node in reversed(path))
            if measure(heading + "\n") > max_size // 2:
                heading = next((v.line for v in path if measure(v.line + "\n") <= max_size // 2), "")
            if signs:
                self._headings.add(heading.split("\n", 1)[0])
            return heading

        # JSON records gather here. With pack_neighbors, neighbours of one array or stream share a passage
        # while its text and its index text fit one search unit, so that the passage is found whole and
        # given whole. Records are counted in tokens line by line: a caller's measure may count the bytes
        # of a short text instead, an upper bound that would keep every small record alone. The counts of
        # the lines belong to this document: ingest() hands down its own measure of lines, and without one
        # a new one serves this call.
        records = []
        by_line = getattr(measure, "lines", None)

        def flush_records():
            nonlocal by_line
            if pack_neighbors and by_line is None:
                from .ingestion import _Tokens

                by_line = _Tokens()
            if not records:
                return
            room, counted = (min(max_size, _units.UNIT), by_line) if pack_neighbors else (max_size, measure)
            for text, refs, view in _records.passages(records, room, room, counted, pack_neighbors):
                parts = [text] if measure(text) <= max_size else list(_split(text, "", max_size, measure))
                for part in parts:
                    chunk = LayoutChunk(
                        part, [r.id for r in refs], [r.source for r in refs], refs[0].parent, len(chunks)
                    )
                    if view is not None and part == text:
                        chunk.index_text = view
                    chunks.append(chunk)
            records.clear()

        for b in ordered() if "row" in kinds else self.blocks:
            if _kinds and b.kind not in _kinds:
                continue
            place = (b.parent, tuple(map(b.source.get, _PLACE))) if b.kind in _PROSE else None
            if (
                lines
                and place is not None
                and placed == place
                and b.text
                and b.id not in attached
                and b.id not in captions
                and "level" not in b.attributes
                and not (sections or records or figures)
                and budget.fits(lines, b.text)
            ):
                # Most blocks are text that goes on where the passage stands.
                lines.append(b.text)
                members.append(b)
                continue
            # Ingestion includes the whole binding on the procedure itself. Keep
            # the separate control node for callers traversing the layout graph.
            if _kinds and "procedure" in _kinds:
                if b.kind == "control" and b.attributes.get("described"):
                    continue
                if b.kind == "procedure" and b.attributes.get("empty"):
                    continue
            found = _records.record(b) if b.kind == "record" else None
            if records and not (found and _records.siblings(records[-1][0], b)):
                flush_records()
            if found:
                flush()
                records.append((b, found))
                continue
            if b.kind == "grid" and "merged_html" in b.attributes:
                flush()
                table = b.attributes["merged_html"]
                parts = chunk_html(table.splitlines(), b.source["sheet"], max_size, measure)
                if parts is None:
                    raise ValueError("Cannot fit merged worksheet cells in this chunk budget")
                for part in parts:
                    chunks.append(LayoutChunk(part, [b.id], [b.source], b.id, len(chunks)))
                continue
            # A graph holds speaker notes only when asked to; they follow their slide's own text. A header or
            # footer is read once, where its section begins or ends, and goes into the passage there.
            if not b.text or b.id in attached:
                continue
            if figures and b.id in figures:
                flush()
                previous = placed = None
                if b.parent not in paths:
                    paths[b.parent] = path_of(b.parent)

                def cut(table, size):
                    native = self._native is not None and tables.get(table.id)
                    # A table in the header of a page has that for its kind.
                    rows = table.kind == "table" or native and table.kind in {"header", "footer"}
                    if not rows or not (native or all(map(_ROW.match, table.text.split("\n")))):
                        return None
                    return self._cut_table(table, "", lookup, size, measure, None, None, numbers)

                for part in _figures.passages(figures[b.id], paths[b.parent], max_size, measure, cut):
                    part.index = len(chunks)
                    chunks.append(part)
                continue
            if (
                b.kind in {"heading", "sheet", "grid"}
                and b.id in parents
                and measure(b.line + "\n ") <= max_size // 2
            ):
                continue
            # The drawing reader puts objects under the heading of their sheet or record group;
            # its own summary lines there stay apart from the objects.
            section = b.parent in sections and b.kind in {"cad", "text"}
            source = b.source.get
            key = (
                (b.parent, b.kind)
                if section
                else (
                    b.parent,
                    source("page", source("page_hint")),
                    source("slide"),
                    source("sheet"),
                    source("layout"),
                    source("layer"),
                    source("insert"),
                    b.kind if b.kind in {"table", "chart", "image", "cad", "notes", "note"} else None,
                )
            )
            # A callable macro gets a passage of its own. Small internal helpers
            # may share one within their module, keeping each block's line range.
            helper = b.kind == "procedure" and b.attributes.get("helper")
            if helper:
                key = ("procedure", b.source["module"])
            isolate = (
                (b.kind in {"table", "control", "procedure", "record", "code", "formula"} and not helper)
                or b.kind in {"video", "audio", "media"}
                or b.id in captions
                or (b.kind == "cad" and not source("insert") and not section)
            )
            if (
                key != previous
                or isolate
                or (helper and lines and by_line and by_line("\n".join([*lines, b.text])) > _units.UNIT)
            ):
                flush()
            previous, placed = key, place
            heading = paths.get(b.parent)
            if heading is None:
                heading = paths[b.parent] = path_of(b.parent)
            if tables.get(b.id) and (b.kind == "table" or b.id in captions):
                title = [t for t in (captions.get(b.id), *under.get(b.id, ())) if t]
                names = naming.get(b.id)
                parts = self._cut_table(b, heading, lookup, max_size, measure, title, names, numbers)
                # What the first part shows from above the table needs no passage of its own.
                shown = parts[0].block_ids[1:] if parts else []
                while chunks and set(chunks[-1].block_ids) <= set(shown):
                    chunks.pop()
                parts[:0] = [
                    LayoutChunk(text, [t.id], [t.source], b.parent, 0)
                    for t in title
                    if t.id not in shown
                    for text in _split(t.text, "", max_size, measure)
                ]
                for part in parts:
                    part.index = len(chunks)
                    chunks.append(part)
                continue
            if b.kind == "cad" and not section:
                heading = " › ".join(
                    dict.fromkeys(
                        str(x)
                        for x in (
                            b.source.get("layout"),
                            b.source.get("layer"),
                            b.source.get("block"),
                            b.attributes.get("units"),
                        )
                        if x
                    )
                )
            if b.kind == "notes":
                # Speaker notes follow the text of their slide, under a label that says what they are.
                heading = "Notes"
            if b.kind == "note":
                # The notes of a sheet share a passage, as those of later workbooks do.
                heading = f"{b.source['sheet']} › Notes"
            if b.id in captions:
                caption = captions[b.id].text
                heading = "\n".join(filter(None, (heading, caption)))
                if measure(heading + "\n" + b.text[:1]) > max_size:
                    heading = caption
            text = b.text
            if "level" in b.attributes and text != b.line:
                text = b.line
                self._headings.add(text.split("\n", 1)[0])
            if b.kind == "chart" and measure(f"{heading}\n{text}") > max_size:
                flush()
                for part in _chart_parts.cut(text, heading, max_size, measure):
                    chunks.append(LayoutChunk(part, [b.id], [b.source], b.parent, len(chunks)))
                continue
            # Keep merged ranges whole even where they span many visual rows.
            rows = text.splitlines() if b.kind == "table" else ()
            if b.kind == "table":
                cells = b.attributes.get("cells")
                if cells:
                    try:
                        fragments = list(pack(cells, heading, max_size, measure))
                    except ValueError:
                        fragments = None
                else:
                    names = inherited.get(b.id)
                    labels = names if isinstance(names, dict) else {} if b.attributes.get("unnamed") else None
                    fragments = chunk_html(rows, heading, max_size, measure, labels)
                if fragments:
                    refs = [b] + ([captions[b.id]] if b.id in captions else [])
                    for fragment in fragments:
                        chunks.append(
                            LayoutChunk(
                                fragment,
                                [v.id for v in refs],
                                [v.source for v in refs],
                                b.parent,
                                len(chunks),
                            )
                        )
                    continue
            # The table of a page header stands among the lines of its passage.
            among = b.kind in {"header", "footer"} and b.id in tables
            # Split Markdown tables by complete rows and repeat their header. A part of a table over pages that
            # has no header of its own repeats the names of the part that it continues: Markdown puts a row above
            # every rule line, and in such a part that row is its first row. So it is where nothing names the
            # columns, and then nothing is repeated.
            first_row = None
            names = inherited.get(b.id) if b.kind == "table" else None
            names = names if isinstance(names, str) else None
            if b.kind == "table" and len(rows) > (1 if names else 2) and re.fullmatch(r"[ |:\-]+", rows[1]):
                named = names or not b.attributes.get("unnamed")
                heading = "\n".join(filter(None, [heading, *([names or rows[0], rows[1]] if named else [])]))
                # A prose row can occupy nearly the entire budget. Repeating
                # that row as a header leaves only a handful of tokens per chunk.
                if not named:
                    units = ["\n".join(rows[:2]), *rows[2:]]
                    first_row = 1
                elif measure(heading + "\n" + rows[-1][:1]) <= max_size // 2:
                    units = [rows[0], *rows[2:]] if names else rows[2:]
                    first_row = 1 if names else 2
                else:
                    # The header itself is oversized. Retain every character.
                    heading = captions[b.id].text if b.id in captions else ""
                    units = [text]
            elif among:
                units = [part.text for part in self._cut_table(b, "", lookup, max_size, measure)]
                if units and lines and tables.get(members[-1].id):
                    # An empty line ends the table above.
                    units[0] = "\n" + units[0]
            else:
                units = [text]
            # A note can have several lines, so an empty one parts it from the note before it.
            noted = b.kind == "note"
            for number, unit in enumerate(units, first_row or 0):
                if lines and noted:
                    unit = "\n" + unit
                if lines and not budget.fits(lines, unit):
                    flush()
                    unit = unit.removeprefix("\n") if noted or among else unit
                # The heading of a passage stands above its first unit.
                prefix = ""
                if not lines and heading and measure(heading + "\n" + unit[:1]) <= max_size // 2:
                    prefix = heading + "\n"
                if not lines and measure(prefix + unit) > max_size:
                    split_body, split_prefix = unit, prefix
                    if b.kind == "procedure" and unit.startswith("Macro "):
                        body_lines = unit.split("\n")
                        kept = [body_lines[0]]
                        consumed = 1
                        while consumed < len(body_lines):
                            nxt = body_lines[consumed]
                            if nxt.startswith(("Starts ", "Called by ")) or nxt.endswith(
                                ("that changed", "were selected", "were double-clicked", "were right-clicked")
                            ):
                                kept.append(nxt)
                                consumed += 1
                            else:
                                break
                        preamble = "\n".join(kept)
                        rest = "\n".join(body_lines[consumed:])
                        if rest and measure(prefix + preamble + "\n" + rest[:1]) <= max_size // 4:
                            split_body, split_prefix = rest, prefix + preamble + "\n"
                    prose = b.kind not in LITERAL
                    for part in _split(split_body, split_prefix, max_size, measure, sentences=prose):
                        lines.append(part)
                        members.append(b)
                        if first_row:
                            table_rows.append(number)
                        flush()
                    continue
                if prefix:
                    lines.append(heading)
                lines.append(unit)
                if first_row:
                    table_rows.append(number)
                if not members or members[-1] is not b:
                    members.append(b)
            if isolate:
                flush()
        flush_records()
        flush()
        if pack_neighbors:
            chunks = _join.join(self, chunks, max_size, measure)
        if _kinds and "procedure" in _kinds:
            from ._workflows import macro_index

            macro_index(chunks, lookup, measure, max_size)
        if graph_aided or index_titles:
            return structure.enrich(self, chunks, max_size, measure, index_titles=index_titles)
        return chunks

    def _titles(self, captions, attached, blank, counter=None):
        """The short line right above each large table that has no caption, in its section and on its page or slide. It
        says what the table shows, so each part of the table repeats it as a caption. A small table takes the text
        beside it as a whole (`_beside`). The text of a note belongs to the text above it. `blank` holds the IDs of the
        tables without text, and `counter` counts the tokens of this document."""
        found, before = {}, None
        if not [b for b in self.blocks if b.kind == "table" and b.id not in captions]:
            return found

        def shorter(text, most):
            if len(text) > _units._WIDEST * most:
                return False
            if len(text.encode()) < most:
                return True
            return counter.fits(text, most - 1) if counter else _units.count_tokens(text) < most

        def above(line, table):
            boxes = line.get("bbox_pt"), table.get("bbox_pt")
            return not all(boxes) or (boxes[0][1] <= boxes[1][1] and _pdf_tables.near(*boxes))

        for b in self.blocks:
            if not b.text or b.kind in {"footer", "header", "notes"} or b.id in blank:
                continue
            if (
                b.kind == "table"
                and b.id not in captions
                and before is not None
                and before.kind in {"normal", "text"}
                and before.id not in attached
                and before.parent == b.parent
                and all(before.source.get(key) == b.source.get(key) for key in _PLACE)
                and above(before.source, b.source)
                and "\n" not in before.text
                and not before.text.startswith("[^")
                and re.search(r"\w", before.text)
                and shorter(before.text, _units.FEW)
                and not shorter(b.text, _units.UNIT - _units.FEW)
            ):
                found[b.id] = before
            before = b
        return found

    def _cut_table(self, b, lead, lookup, max_size, measure, title=(), names=None, numbers=None):
        """Whole rows below the title, the column names and the labels that they need. The first chunk also
        cites what it shows from above the table, such as a caption or a title in a table of its own. `title`
        holds the blocks of the caption, and `names` is the ID of the part that names the columns of a later part.
        `numbers` has the number of each block in the native document. With None for `title`, the table has none."""
        count = None if getattr(measure, "_byte_bound", False) else measure
        native, index, ids = self._native, b.source.get("table_index"), self._ids
        numbers = self._numbers or numbers or {}
        beside = {
            "lines": True,
            "caption": [] if title is None else [numbers[t.id] for t in title if t.id in numbers] or None,
        }
        if self._numbers is not None:
            beside["names"] = names and self._table(lookup[names])["headers"]
        # A PDF grid in one block needs the same temporary row blocks as
        # an unregistered fragment. Keep its original table and block IDs.
        if index is None or native is None or self._tables[index].get("single_block_grid"):
            from ._native import _page_table

            # The caption is the first block of a document that holds nothing else but the table.
            native, index = _page_table(b.text, title[0].text if title else None), 0
            if title:
                ids, beside["caption"] = {0: title[0].id}, [0]
        counter, unit = getattr(measure, "_counter", None), getattr(measure, "_unit", 0)
        parts = native._table_passages(index, max_size, lead, count, counter, unit=unit, **beside)
        chunks = []
        for text, above, rows, places, columns, lines, runs in parts:
            refs = [lookup[ids[i]] for i in above if i in ids]
            source = {**b.source, **(dict(zip(("row", "last_row"), places, strict=True)) if places else {})}
            keys, sources = [b.id, *(r.id for r in refs)], [source, *(r.source for r in refs)]
            chunk = LayoutChunk(text, keys, sources, b.parent, 0, rows=rows, columns=columns, _above=lines)
            if columns is not None and rows:
                chunk._slices = {b.id: [(span, columns) for span in runs or [rows]]}
            chunks.append(chunk)
        return chunks


# A Markdown link. Its words can hold a picture, and its target one level of parentheses.
_LINK = re.compile(r"!?\[(?:[^\[\]\n]|\[[^\[\]\n]*\]\([^()\n]*\))*\]\((?:[^()\n]|\([^()\n]*\))*\)")
# The most characters of a link behind a cut: more than most programs allow a web address.
_LONGEST_LINK = 4096
# Raised or lowered text with the number or the letters before it, such as `10<sup>12</sup>` or `1,234<sup>2</sup>`
_SCRIPT = re.compile(r"(?:[^\W_]|(?<=\d)[.,](?=\d))*<(su[bp])>[^<\n]*</\1>")
_LONGEST_SCRIPT = 256
# LaTeX between dollar signs, as a PDF has it that was read with math="latex". An amount is none.
_FORMULA = re.compile(r"\$\$[^$]+\$\$|\$(?![\s$])[^$\n]*(?<!\s)\$(?!\d)")
_LONGEST_FORMULA = 4096


def _boundary(text, end, formulas=False):
    """Where to cut `text` so that at most `end` characters stand before the cut: behind the last word or line of a
    cell there, but before a link and not inside it. The cut stays in the second half, so a longer link is cut. An
    exponent stays with its number: `10<sup>1` says neither 10 nor 10¹²."""
    half = end // 2
    space = max(text.rfind(c, half, end) for c in (" ", "\n", "。"))
    line = text.rfind("<br>", half, end + 3)
    if line > 0:
        # The mark behind the last line can reach over the end.
        space = max(space, line + 3 if line + 4 <= end else line - 1)
    end = space + 1 if space >= 0 else end
    if text.find("](", half, end + _LONGEST_LINK) >= 0:
        for link in _LINK.finditer(text, half, end + _LONGEST_LINK):
            if link.start() >= end:
                break
            if link.end() > end and link.start():
                return link.start()
    if formulas:
        for formula in _FORMULA.finditer(text, 0, end + _LONGEST_FORMULA):
            if formula.start() >= end:
                break
            if formula.end() > end and formula.start():
                return formula.start()
    # Its tag can be cut in two as well.
    if text.find("<su", max(0, end - _LONGEST_SCRIPT), end + 2) >= 0:
        for script in _SCRIPT.finditer(text, max(0, end - _LONGEST_SCRIPT), end + _LONGEST_SCRIPT):
            if script.start() < end < script.end() and script.start():
                return script.start()
    return end


def _split(text, prefix, budget, measure, sentences=False):
    """Cut only between Unicode characters, preferring a word boundary, or with `sentences` the end of a sentence that
    stands in the second half of a part.

    A measure that tells where its tokens end (`measure.token_ends`) places each cut from them, and one exact
    measurement usually confirms it. Any other measure is searched by halving."""
    ends = getattr(measure, "token_ends", None)
    formulas = getattr(measure, "formulas", False)
    stops = ends(text) if ends else None
    room = budget - measure(prefix) if stops and prefix else budget
    done = 0
    while text:
        low = _by_tokens(text, prefix, budget, measure, stops, done, room) if stops else 0
        if not low:
            high = min(len(text), max(64, budget * 10))
            while low < high:
                mid = (low + high + 1) // 2
                if measure(prefix + text[:mid]) <= budget:
                    low = mid
                else:
                    high = mid - 1
            if not low:
                if prefix:
                    prefix, room = "", budget
                    continue
                raise ValueError("One character exceeds max_size")
            if low < len(text):
                at = _boundary(text, low, formulas)
                if measure(prefix + text[:at]) <= budget:
                    low = at
        if sentences and low < len(text):
            from ._units import sentence_end

            low = sentence_end(text, low // 2, low) or low
        yield prefix + text[:low]
        text = text[low:]
        done += low


def _by_tokens(text, prefix, budget, measure, stops, done, room):
    """Where to cut text, read from where the tokens of the whole text end, at a word boundary when one
    stands in the second half. Each try that is over steps back as many tokens. 0 when a few tries fail."""
    from bisect import bisect_right

    first = bisect_right(stops, done)
    at = first + room - 1
    for _ in range(4):
        if at < first:
            return 0
        end = len(text) if at >= len(stops) - 1 else min(len(text), stops[at] - done)
        if end < len(text):
            end = _boundary(text, end, getattr(measure, "formulas", False))
        over = measure(prefix + text[:end]) - budget
        if over <= 0:
            return end
        at = min(at, len(stops) - 1) - over
    return 0


def _digest(path):
    import hashlib

    h = hashlib.sha256()
    with path.open("rb") as stream:
        for data in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(data)
    return h.hexdigest()


def read_layout(
    path, *, ocr=None, include_notes=False, render_word=False, include_workflows=False, sheet_mode="tables"
) -> DocumentGraph:
    """Build a DocumentGraph from a local path. Use an accurate extension.

    For XLSX and XLSM, select inferred tables (default) or physical rows with
    sheet_mode. include_workflows opts into static workflow analysis. For PPTX,
    PPT and PPS use include_notes=True for speaker notes, and for XLS for the
    notes of cells. For DOCX use render_word=True to request page matching
    through LibreOffice. OCR is off by default.
    """
    path = Path(path)
    fmt = path.suffix.lower()

    if sheet_mode not in {"tables", "physical"}:
        raise ValueError("sheet_mode must be tables or physical")
    if sheet_mode == "physical" and fmt not in {".xlsm", ".xlsx"}:
        raise ValueError("physical rows require XLSX or XLSM")
    graph = DocumentGraph(path.name, _digest(path))
    if fmt in {".xlsx", ".xlsm"}:
        _sheets(graph, path, include_workflows, sheet_mode)
    elif fmt == ".pptx":
        _slides(graph, path, ocr, include_notes)
    elif fmt in {".docx", ".pdf"}:
        _pages(graph, path, ocr)
        if fmt == ".docx" and render_word:
            _word_pages(graph, path)
    elif include_notes and fmt in {".ppt", ".pps", ".xls"}:
        from ._native import Loader

        _native_graph(graph, path, ocr, *Loader(ocr=ocr)._noted(path.name, _held(path)))
    else:
        _native_graph(graph, path, ocr)
    return graph


def _held(path):
    """The bytes of a file. One more than the reader takes shows that a file is too large."""
    with path.open("rb") as stream:
        return stream.read((64 << 20) + 1)


_SECTION = re.compile(
    r"^(?:(?:article|section|chapter|part|appendix|claim|annex)\s+[A-Z0-9]+(?:[.-]\d+)*\b"
    r"|§{1,2}\s*\d+(?:[.-]\d+)*|第[一二三四五六七八九十百千零〇0-9]+[編章節條項])",
    re.IGNORECASE,
)


_NUMERIC_FIELD = re.compile(r"([^\W\d_][\w ./()-]{0,48}?)\s+[-+]?\d[\d,]*(?:\.\d+)?%?$")


def _field_runs(blocks):
    """Protect runs of distinct key/value pairs from prose heading heuristics."""
    matches = set()
    run = []
    area = None

    def close():
        if len({label for _, label in run}) >= 3:
            matches.update(key for key, _ in run)
        run.clear()

    for i, kind, _, source, text in blocks:
        pair = None
        # A field ends with its number, and few lines of prose do.
        if kind == "text" and text[-1:] != "." and not text[-1:].isalpha():
            text = text.strip()
            if text[-1:].isdecimal() or text.endswith((",", "%")):
                pair = _NUMERIC_FIELD.fullmatch(text)
        if not pair:
            if run:
                close()
            continue
        scope = tuple(source.get(k) for k in ("sheet", "page", "slide", "layout", "table_index"))
        if scope != area:
            close()
        run.append((i, pair[1].casefold()))
        area = scope
    close()
    return matches


def _native_graph(graph, path, ocr, native=None, notes=(), meta=None):
    if native is None:
        from doctwill import Loader

        try:
            if path.suffix.lower() in {".ods", ".xls"}:
                # As in passages, the links on the cells of a worksheet give their words alone.
                native, _ = Loader(ocr=ocr)._noted(path.name, _held(path), False)
            else:
                native = Loader(ocr=ocr).load(path)
        except UnsupportedFormatError as exc:
            raise UnsupportedFormatError(f"No layout reader for {path.suffix}") from exc
    doc = native
    graph.warnings.extend(doc.warnings)
    meta = doc.metadata if meta is None else meta
    stack = []
    graph._native, graph._ids, graph._tables = doc, {}, doc._table_layout()
    # A table is known by the block that it begins with.
    records = {table["start_block"]: n for n, table in enumerate(graph._tables)}
    table_ids = {}
    blocks = _slide_blocks.whole_charts(doc._compat_blocks(plain=True), meta)
    if away := _slide_blocks.aside(meta):
        blocks = [block for block in blocks if block[0] not in away]
    fields = _field_runs(blocks)
    lines = structure.Lines((kind, source, text) for _, kind, _, source, text in blocks)
    # Prose read from a picture keeps its earlier kind, and with it its category.
    read = {n for n, b in enumerate(doc.blocks) if b.get("reading") is not None} if "ocr" in meta else ()
    # The notes of cells follow the text of all sheets, each below the title of its own.
    noted, titles = [(*place, note) for place, note in notes if isinstance(place, tuple)], {}
    # The speaker notes of a slide, by its number, follow the text of the slide: before the next slide and before
    # the text of the masters, which stands after every slide.
    spoken = [] if noted else list(reversed(notes))
    # The title of a slide heads all of its text, also what stands before it, and nothing of the next slide.
    slide, untitled = None, []
    ids, nodes = graph._ids, graph.blocks
    for place, (index, kind, level, source, text) in enumerate(blocks):
        if (
            kind == "text"
            and slide is None
            and not (spoken or read or fields)
            and (len(text) > 140 or text[:1].isalpha() and not structure.begins(text))
            and source["type"] not in _ELSEWHERE
        ):
            # Most blocks of a text are nothing of all that is asked below.
            ids[index] = bid = f"{graph.digest}:b{len(nodes) + 1}"
            nodes.append(Block(bid, kind, text, source, stack[-1][1] if stack else None, {}))
            continue
        if source.get("slide") != slide:
            slide, untitled = source.get("slide"), []
            stack.clear()
        while spoken and (source["type"] == "document" or source.get("slide", 0) > spoken[-1][0]):
            number, note = spoken.pop()
            graph.add("notes", note, {"type": "notes", "slide": number})
        if kind == "text" and index in read:
            kind = "ocr"
        attrs = {"numeric_field": True} if index in fields else {}
        if source["type"] == "cad" and kind != "table":
            kind = "cad"
            attrs["units"] = meta.get("cad_units", "")
        if (
            kind == "text"
            and index not in fields
            and len(text) <= 140
            and (marker := _SECTION.match(text.strip()))
            and not lines.joined(place)
            and not structure.is_entry(text)
        ):
            kind = "heading"
            unit = marker.group().lower()
            level = (
                1
                if unit.startswith(("chapter", "part", "annex", "appendix")) or unit.endswith(("章", "編"))
                else 2
            )
        if kind == "heading":
            if text.startswith("#"):
                attrs["level"] = level
            text = text.lstrip("#").strip()
            while stack and stack[-1][0] >= level:
                stack.pop()
            attrs["boundary"] = True
        # A table without a record is read by its text.
        number = records.get(index) if kind == "table" else None
        if number is not None:
            table = graph._tables[number]
            source["table_index"] = number
            attrs["range"] = table["range"]
            attrs["parent_cell"] = table.get("parent_cell")
            if _unnamed(table):
                attrs["unnamed"] = True
        bid = graph._keep(kind, text, source, stack[-1][1] if stack else None, attrs)
        graph._ids[index] = bid
        if kind == "heading":
            stack.append((level, bid))
            titles.setdefault(source.get("sheet"), bid)
            for block in untitled:
                block.parent = bid
            untitled = []
        elif slide is not None and not stack:
            untitled.append(graph.blocks[-1])
        if kind == "table":
            if (box := attrs.get("parent_cell")) and (owner := table_ids.get(box["table_index"])):
                graph.link(bid, "inside", owner, row=box["row"], column=box["column"])
            table_ids[number] = bid
    for number, note in reversed(spoken):
        graph.add("notes", note, {"type": "notes", "slide": number})
    for sheet, cell, note in noted:
        graph.add("note", note, {"type": "sheet", "sheet": sheet, "cell": cell}, titles.get(sheet))
    _link_titles(graph, doc, graph._ids)
    if read:
        _figure_titles(graph, doc, graph._ids)
    if meta["format"] in ("xml", "html", "md", "txt"):
        from ._references import resolve

        resolve(graph, blocks, meta)


def _parallel_sections(items):
    """Recover aligned text columns only with paired headings and a clear gutter.

    A grid of short labels and values must keep its row order. This linear pass
    also handles pages above the native geometric splitter's unit limit.
    """
    ordered = []
    for _, page in groupby(items, key=lambda item: item["page"]):
        page = list(page)
        i = 0
        while i < len(page):
            first = page[i]
            ordered.append(first)
            i += 1
            if i == len(page) or first["type"] != "text:section" or not first.get("bbox"):
                continue
            second = page[i]
            if (
                second["type"] != first["type"]
                or second.get("level") != first.get("level")
                or not second.get("bbox")
            ):
                continue
            a, b = first["bbox"], second["bbox"]
            if abs(a[1] - b[1]) > 3 or b[0] - a[2] < 12:
                continue
            left, right = [], []
            j = i + 1
            while j < len(page):
                line = page[j]
                box = line.get("bbox")
                if not box or line["type"] != "text:normal":
                    break
                if box[2] <= b[0] - 6 and box[0] >= a[0] - 6:
                    left.append(line)
                elif box[0] >= b[0] - 6:
                    right.append(line)
                else:
                    break
                j += 1
            if all(
                len(side) >= 2 and sum(x["content"].count("\n") >= 2 for x in side) >= 2
                for side in (left, right)
            ):
                ordered.extend([*left, second, *right])
                i = j
    return ordered


# The blocks before a heading that can stand beside it. A page can have any number of them.
_BESIDE = 64


@dataclass
class _Heading:
    """A heading in force. In the right column of a page it does not head what stands below both columns."""

    level: int
    id: str
    page: int | None = None
    box: list | None = None
    # The right edge of the column on its left.
    column: float | None = None
    # A paragraph below both columns has ended it for the rest of its page.
    ended: bool = False

    def look(self, near):
        """Find text of more lines than the heading beside it. A title above the whole page has none, though
        the text below is wider than the title too."""
        left, top, _, bottom = self.box
        for _, t, right, b in near:
            if right <= left and t <= (top + bottom) / 2 <= b and b - t > 1.5 * (bottom - top):
                self.column = right

    def over(self, box):
        """Whether a paragraph below the heading stands below the column on its left too."""
        left, top, right, _ = box
        return self.column is not None and left < self.column and right > self.box[2] and top >= self.box[3]


def _unnamed(table):
    """Whether nothing names the columns of a native table: its first row is data like all others, although
    Markdown shows it as a header."""
    return not table["header_rows"] and table["header_table"] is None and not table["repeats"]


def _pages(graph, path, ocr, native=None, meta=None):
    from doctwill import compat

    pdf = path.suffix.lower() == ".pdf"
    if native is not None:
        # As with a deck, a graph that was read by itself cuts the text of its tables.
        graph._native, graph._ids, graph._numbers, graph._shown = native, {}, {}, {}
    elif pdf and ocr is None:
        from doctwill import Loader

        native = Loader(image_references=True).load(path)
    else:
        loader = compat.UnifiedDocumentLoader(ocr_provider=ocr)
        native = loader.load(path, extract_images=True, ocr_images=ocr is not None).native
    meta = native.metadata if meta is None else meta
    ids = {}
    if not pdf and meta.get("incomplete"):
        graph.warnings.extend(native.warnings)
    graph._tables = tables = native._table_layout()
    stack = []
    last = None
    # The places of the last texts of a PDF page.
    place, near = None, deque(maxlen=_BESIDE)
    items = compat.items_of(native, meta, tables)
    if pdf:
        items = _parallel_sections(items)
    for item in items:
        kind = item.get("region") or item["type"].removeprefix("text:")
        text = item["content"] if kind != "image" else ""
        loc = dict(item.get("source", {}))
        loc["page" if pdf else "page_hint"] = item["page"]
        if item.get("bbox"):
            loc["bbox_pt"] = item["bbox"]
        if item.get("marker"):
            text = f"{item['marker']} {text}"
        if stack and stack[-1].ended and stack[-1].page != item["page"]:
            # The text of the column goes on.
            stack[-1].ended = False
        if kind in {"title", "section"}:
            level = int(item.get("level") or (1 if kind == "title" else 2))
            while stack and (stack[-1].level >= level or stack[-1].ended):
                stack.pop()
            kind = "heading"
        box = loc.get("bbox_pt") if pdf else None
        if box and place != item["page"]:
            place = item["page"]
            near.clear()
        if kind == "normal" and box and len(stack) > 1 and stack[-1].page == place and stack[-1].over(box):
            stack[-1].ended = True
        # A Word header or footer stands in the flow of its section, under the heading in force
        # there; it is never a heading itself.
        above = stack[-2:-1] if stack and stack[-1].ended else stack[-1:]
        table = tables[loc["table_index"]] if "table_index" in loc else None
        # A table that was read from a picture keeps the header that its reader wrote.
        shown = (
            pdf and kind == "table" and table is None and graph._numbers is not None and "reading" not in loc
        )
        if shown and all(line.startswith("|") for line in text.split("\n")):
            from ._native import _page_table

            table = next(iter(_page_table(text)._table_layout()), None)
        attrs = {"unnamed": True} if table and _unnamed(table) else {}
        if kind == "heading":
            attrs["level"] = level
        block = graph._keep(kind, text, loc, above[0].id if above else None, attrs)
        if table and "table_index" not in loc:
            graph._shown[block] = table
        if graph._numbers is not None:
            graph._ids[item["block"]], graph._numbers[block] = block, item["block"]
        ids[item["block"]] = block
        if kind == "heading":
            stack.append(_Heading(level, block, item["page"], box))
            if box:
                stack[-1].look(near)
        if box and kind != "image":
            near.append(box)
        if pdf and last and last.source.get("page") == item["page"]:
            if kind == "caption" and last.kind in {"table", "image_description"}:
                graph.link(last.id, "caption", block)
            elif last.kind == "caption" and kind in {"table", "image_description"}:
                # A title that stood in this table is not that of the table above it.
                own = graph.relations and box and box == last.source.get("bbox_pt")
                if own and [graph.relations[-1][k] for k in ("type", "target")] == ["caption", last.id]:
                    graph.relations.pop()
                graph.link(block, "caption", last.id)
        last = graph.blocks[-1]
    if pdf:
        from ._pdf_tables import captions, connect

        # The pictures come behind the text of their page, so what stands beside them there says nothing.
        for picture, title in native._picture_titles():
            if picture in ids and title in ids:
                graph.link(ids[picture], "caption", ids[title])
        captions(graph)
        connect(
            graph,
            meta.get("table_continuations", ()),
            meta.get("table_parts", ()),
        )
    else:
        _link_titles(graph, native, ids)
    if "ocr" in meta:
        _figure_titles(graph, native, ids)


def _figure_titles(graph, native, ids):
    """Give each table that was read from a figure the title above it in that figure, unless the document has a
    title for it. The title is no heading, so nothing else would name the rows of a table that is cut.
    A page that was read as a whole, or a file that is a picture, is no figure."""
    graph._figures = frozenset(n for n, r in enumerate(native.readings) if r["object"] == "picture")
    named = {edge["source"] for edge in graph.relations if edge["type"] == "caption"}
    lookup = {block.id: block for block in graph.blocks}
    title = figure = None
    for number, block in enumerate(native.blocks):
        if (reading := block.get("reading")) != figure:
            title, figure = None, reading
        node = lookup.get(ids.get(number))
        if node is None or reading is None:
            continue
        if node.kind == "table":
            if title and node.id not in named:
                graph.link(node.id, "caption", title)
        elif BOLD.fullmatch(node.text):
            title = node.id


def _link_titles(graph, native, ids):
    """Give each table and picture its title. Which one that is, above it or below, the reader tells from all
    titles of the document."""
    graph._lines = {}
    for shown, title, between in native._titles():
        if shown in ids and title in ids:
            graph.link(ids[shown], "caption", ids[title])
            if between := [ids[line] for line in between if line in ids]:
                graph._lines[ids[shown]] = between


def _word_pages(graph, path):
    """Use only unambiguous rendered matches. Never present a page hint as a citation."""
    import tempfile

    from doctwill import load
    from doctwill.utils.libreoffice import convert_office_to

    def compact(s):
        return "".join(s.split()).casefold()

    with tempfile.TemporaryDirectory() as directory:
        pdf = convert_office_to(path.resolve(), "pdf", directory)
        doc = load(pdf)
        pages = [""] * doc.metadata["page_count"]
        data = doc.content.encode()
        for block in doc.blocks:
            page = block["source"].get("page")
            if page:
                pages[page - 1] += compact(data[block["start"] : block["end"]].decode())
    for b in graph.blocks:
        needle = compact(b.text)
        if len(needle) >= 6:
            matches = [i for i, page in enumerate(pages, 1) if needle in page]
            if len(matches) == 1:
                b.source["page"] = matches[0]
                b.source["pagination"] = "libreoffice"


def _slides(graph, path, ocr, include_notes, native=None, notes=(), meta=None):
    from ._deck import Presentation
    from ._native import Loader
    from ._slide_blocks import by_slide, group_labels, label
    from .workbook.package import flagged, truth

    def held():
        return _held(path) if isinstance(path, Path) else path.getvalue()

    numbers = {}
    if native is not None:
        # The passages of a deck name the values of a table as those of the other formats do. A graph that
        # was read by itself keeps the plain rows of its blocks.
        graph._native, graph._ids, graph._tables = native, numbers, native._table_layout()
    else:
        loader = Loader(include_table_cells=True)
        if include_notes:
            native, notes = loader._noted(graph.filename, held())
        elif isinstance(path, Path):
            native = loader.load(path)
        else:
            native = loader.load_bytes(graph.filename, held())
    meta = native.metadata if meta is None else meta
    if meta.get("package_recovered"):
        from ._native import _DeckArchive, _recover_package

        graph.warnings.extend(native.warnings)
        if not isinstance(path, _DeckArchive):
            import hashlib
            import io

            data = held()
            if hashlib.sha256(data).hexdigest() == graph.digest:
                result = _recover_package(data, "slides.pptx", 256 << 20)
                if result is None:
                    raise ValueError("The damaged presentation could not be read again")
                path = io.BytesIO(result[0])
            elif isinstance(path, Path):
                raise ValueError("Presentation changed during extraction")
    readings = by_slide(native, meta)
    spoken = dict(notes) if include_notes else {}
    deck = Presentation(str(path) if isinstance(path, Path) else path)
    pending = []

    def visit(shapes, parent, groups=(), transform=(1, 1, 0, 0)):
        sx, sy, tx, ty = transform
        for shape in shapes:
            if flagged(shape.hidden):
                continue
            left, top, width, height = shape.bounds()
            x, y = tx + left * sx, ty + top * sy
            w, h = width * sx, height * sy
            loc = {
                "slide": number,
                "shape": shape.shape_id,
                "groups": list(groups),
                "bbox_pt": [round(v / 12700, 3) for v in (x, y, x + w, y + h)],
            }
            if shape.rotation:
                graph.warnings.append(f"Unrotated bounds: slide {number}, shape {shape.shape_id}")
            if shape.is_group:
                group = graph.add("group", "", loc, parent)
                outer[group] = outer[parent] if parent else graph.blocks[-1]
                ids[shape.shape_id] = group
                child = transform
                if (frame := shape.child_frame) is not None:
                    off_x, off_y, ext_x, ext_y = frame
                    a, b = w / (ext_x or 1), h / (ext_y or 1)
                    child = a, b, x - a * off_x, y - b * off_y
                visit(shape.shapes, group, groups + (shape.shape_id,), child)
                continue
            # cNvPr ids are slide-local. Repeated ids make the place ambiguous.
            if parent and shape.has_text_frame:
                group_text[shape.shape_id] = label(shape.text)
            picture = shape.is_picture
            if picture and shape.description:
                description = label(shape.description)
                if parent:
                    group_text[shape.shape_id] = description
                pictures[description] = pictures.get(description, 0) + 1
            positions[shape.shape_id] = (loc, parent) if shape.shape_id not in positions else None
            if picture:
                text = ocr.process_image(shape.image.blob).text if ocr is not None else ""
                ids[shape.shape_id] = graph.add("image", text, loc, parent)
            elif shape.is_line and (ends := shape.ends) is not None:
                pending.append(ends)

    def write(blocks, positions=None):
        heading = None
        labels = group_labels(blocks) if positions and group_text else {}
        for block in blocks:
            source = block.source
            parent = heading
            if positions is not None and (place := positions.get(block.shape)):
                loc, group = place
                source = {**source, **loc}
                # Group membership is a physical citation. Keep the logical
                # heading of paragraphs and repeated labels. A complete,
                # distinct group label still heads its own part of the drawing.
                if group and (
                    block.kind in ("chart", "table")
                    or block.shape in labels
                    and group_text.get(block.shape) == labels[block.shape]
                    and pictures.get(labels[block.shape], 0) < 2
                ):
                    parent = group
                    # The title of the slide heads its drawings too.
                    if outer[group].parent is None:
                        outer[group].parent = heading
            if block.kind == "heading":
                parent = None
            attrs = block.attributes
            if graph._native is not None and block.table is not None:
                source = {**source, "table_index": block.table}
                if _unnamed(graph._tables[block.table]):
                    attrs = {**attrs, "unnamed": True}
            bid = graph.add(block.kind, block.text, source, parent, **attrs)
            numbers[block.index] = bid
            if "shape" in source:
                ids[source["shape"]] = bid
            if block.kind == "heading":
                heading = bid

    for number, slide in enumerate(deck.slides, 1):
        ids = {}
        pending.clear()
        shows = truth(slide.show)
        if not shows:
            if shows is None:
                graph.warnings.append(f"Left out slide {number}: it does not say clearly whether it shows.")
            continue
        blocks = readings.pop(number, ())
        positions = {}
        group_text = {}
        pictures = {}
        outer = {}
        visit(slide.shapes, None)
        write(blocks, positions)
        for a, b in pending:
            if a in ids and b in ids:
                graph.link(ids[a], "connected_to", ids[b])
        if note := spoken.get(number):
            graph.add("notes", note, {"type": "notes", "slide": number})
    # Fixed text from a layout or master belongs to the document. A slide
    # without a readable shape tree still has its native slide citation.
    for blocks in readings.values():
        write(blocks)
    _link_titles(graph, native, numbers)


def _merged_worksheets(path, native=None):
    """Map visible two-axis grids to the native renderer, without materializing cell dictionaries."""
    from doctwill import Loader

    doc = native if native is not None else Loader().load(path)
    raw = doc.content.encode()
    blocks = doc.blocks
    for table in doc.tables:
        spans = table["merges"]
        if not any(m["rowspan"] > 1 for m in spans) or not any(m["colspan"] > 1 for m in spans):
            continue
        start = blocks[table["start_block"]]["start"]
        end = blocks[table["end_block"] - 1]["end"]
        yield table["source"]["sheet"], table["range"], raw[start:end].decode()


def _sheets(graph, path, include_workflows, sheet_mode, native=None):
    from doctwill import DocumentError, Loader
    from doctwill.contextual import _physical_tables, _tables
    from doctwill.workbook import read_workbook
    from doctwill.workbook._formula import references as formula_references
    from doctwill.workbook.package import range_position

    def load_inventory():
        nonlocal native
        if native is None:
            native = Loader(include_formulas=True, include_workflows=include_workflows).load(path)
        if native.metadata["sha256"] != graph.digest:
            raise ValueError("Workbook changed during extraction")
        return native

    expanded = None
    merged = None
    definitions = []
    visibility = {}
    with read_workbook(path, filename=graph.filename, include_formulas=True) as book:
        graph.warnings.extend(book.warnings)
        # The native reader counts the cells that do not show what they hold. Only where there are any,
        # or where it left out what it could not read, it has to name them. When it cannot, nothing is
        # read: the typed cells would tell them.
        counted = {} if native is None else native.metadata.get("hidden_content", {})
        ask = native is None or {"cells", "formulas"} & counted.keys() or native.metadata.get("incomplete")
        unseen = book._unseen() if ask else {}
        for sheet in book.sheets:
            if sheet.state != "visible":
                continue
            hidden, hidden_cols = set(sheet.hidden_rows), set(sheet.hidden_columns)
            definitions.extend((sheet.name, *d) for d in sheet._table_definitions)
            from doctwill.workbook.package import cell_position

            if hidden or hidden_cols:
                visibility[sheet.name.casefold()] = (
                    sorted(hidden),
                    sorted(cell_position(c + "1")[1] for c in hidden_cols),
                )

            def hidden_cell(ref, hidden=hidden, hidden_cols=hidden_cols):
                pos = cell_position(ref)
                return bool(pos and (pos[0] in hidden or ref.rstrip("0123456789") in hidden_cols))

            root = graph.add("sheet", sheet.name, {"sheet": sheet.name}, sheet_kind=sheet.kind)
            # A matrix can contain several unrelated merged headers. In this
            # case typed header inference can hide genuine values. Keep the
            # typed rows and formula links, but chunk its original anchors.
            candidates = {}
            if sheet_mode == "tables" and sheet.merges and not hidden and not hidden_cols:
                spans = [p for ref in sheet.merges if (p := range_position(ref))]
                if any(p[0] != p[2] for p in spans) and any(p[1] != p[3] for p in spans):
                    if merged is None:
                        try:
                            merged = list(_merged_worksheets(path, native))
                        except DocumentError:
                            graph.warnings.append("Native table geometry unavailable. Using typed rows.")
                            merged = []
                    for name, ref, text in merged:
                        if name == sheet.name:
                            candidates[ref.split(":")[0]] = (ref, text)
            for table in sheet.tables if sheet_mode == "tables" else ():
                if hidden.intersection(table.header_rows):
                    graph.warnings.append(f"Skipped hidden header: {sheet.name}!{table.range}")
            read_grids = _physical_tables if sheet_mode == "physical" else _tables
            gone, secret = map(frozenset, unseen.get(sheet.name, ((), ())))
            for grid, entries in read_grids(sheet, graph.digest, gone):
                origin = grid.source["range"].split(":")[0]
                if origin in candidates:
                    ref, text = candidates[origin]
                    box = range_position(ref)
                    typed = range_position(grid.source["range"])
                    if box and typed and box[2] >= typed[2] and box[3] >= typed[3]:
                        grid.attributes["merged_html"] = text
                        grid.source["range"] = ref
                grid.parent = root
                graph.blocks.append(grid)
                for row, addresses in entries:
                    formulas, references = {}, {}
                    for addr in addresses:
                        if addr not in sheet.formulas or addr in secret:
                            continue
                        formula = sheet.formulas[addr]
                        # A shared formula follower stores only a group number. The
                        # native reader expands it relative to the anchor cell.
                        if formula is None:
                            if expanded is None:
                                try:
                                    items = load_inventory().metadata.get("formulas", ())
                                except DocumentError:
                                    graph.warnings.append(
                                        "Shared formulas unavailable. Using cached cells only."
                                    )
                                    items = ()
                                expanded = {
                                    (item["sheet"], item["cell"]): item["formula"]
                                    for item in items
                                    if item.get("formula") not in (None, "", "=")
                                }
                            formula = expanded.get((sheet.name, addr))
                        formulas[addr] = formula
                        if formula:
                            operands = formula_references(formula)
                            if operands is None:
                                graph.warnings.append(f"Unparsed formula: {sheet.name}!{addr}")
                            else:
                                references[addr] = operands
                    row.attributes.update(formulas=formulas, references=references)
                    dynamic = [
                        cell
                        for cell, f in formulas.items()
                        if f and re.search(r"\b(?:INDIRECT|OFFSET)\s*\(", f, re.IGNORECASE)
                    ]
                    if dynamic:
                        row.attributes["dynamic_references"] = dynamic
                    graph.blocks.append(row)
            for picture in sheet.images:
                if picture.hidden or picture.from_cell and hidden_cell(picture.from_cell):
                    continue
                graph.add(
                    "image",
                    picture.description or "",
                    {"sheet": sheet.name, "cell": picture.from_cell, "to_cell": picture.to_cell},
                    root,
                    is_fallback=picture.is_fallback,
                )
            for chart in sheet.charts:
                if chart.hidden or chart.from_cell and hidden_cell(chart.from_cell):
                    continue
                graph.add(
                    "chart",
                    chart.title or "",
                    {"sheet": sheet.name, "cell": chart.from_cell, "to_cell": chart.to_cell},
                    root,
                    series=[
                        {"categories": s.categories_range, "values": s.values_range} for s in chart.series
                    ],
                    cached_counts=[
                        {
                            "category_levels": [len(level) for level in s.category_levels],
                            "values": sum(v is not None for v in s.values),
                        }
                        for s in chart.series
                    ],
                )

    from ._workflows import add_workflows, resolve_links

    inventory = {}
    if include_workflows:
        doc = load_inventory()
        graph.warnings.extend(doc.warnings)
        inventory = doc.metadata["workflows"]
        add_workflows(graph, inventory)
    if native is not None and sheet_mode == "tables":
        from ._workflows import link_row_labels

        link_row_labels(graph, native.metadata.get("linked_row_spacers", ()))
    resolve_links(graph, inventory, definitions, visibility)
    if include_workflows:
        from ._workflows import formula_evidence

        formula_evidence(graph)
    # The typed cells are those of the file, with the signs that no viewer shows. One look
    # at the texts of many blocks says for most of them that there is nothing to clear.
    for start in range(0, len(graph.blocks), 1000):
        blocks = graph.blocks[start : start + 1000]
        texts = "\n".join(block.text for block in blocks)
        clean = texts.isascii() or _cleared(texts) == texts
        for block in blocks:
            text = block.text if clean else _without_signs(block.text)
            # The values of a row are parts of its text.
            values = "values" if text == block.text else None
            block.text, block.source = text, _without_signs(block.source)
            for key, value in block.attributes.items():
                if key != values and not _is_plain(value):
                    block.attributes[key] = _without_signs(value)
    graph.relations = _without_signs(graph.relations)
    graph.warnings = _without_signs(graph.warnings)


def _is_plain(value):
    """Whether there is no letter in it that is not in ASCII."""
    if type(value) is str:
        return value.isascii()
    if not value or isinstance(value, (int, float)):
        return True
    if type(value) is dict:
        return all(map(_is_plain, value)) and all(map(_is_plain, value.values()))
    return isinstance(value, (list, tuple)) and all(map(_is_plain, value))


# The name of a sheet stands in the source of each of its rows.
_cleared_name = lru_cache(maxsize=1024)(_cleared)


def _without_signs(value):
    """The same without the signs that no viewer shows, however deep they lie."""
    if _is_plain(value):
        return value
    if isinstance(value, str):
        return _cleared_name(value) if len(value) < 100 else _cleared(value)
    if isinstance(value, dict):
        return {_without_signs(key): _without_signs(item) for key, item in value.items()}
    if isinstance(value, list):
        return [_without_signs(item) for item in value]
    if type(value) is tuple:
        return tuple(_without_signs(item) for item in value)
    return value


def _cached_chart_series(root):
    # ElementTree does not take namespace wildcards in iter(); match local names.
    def under(node, name):
        return (n for n in node.iter() if isinstance(n.tag, str) and n.tag.rpartition("}")[2] == name)

    def points(node):
        if node is None:
            return {}
        return {p.get("idx"): p.findtext("{*}v", default="") for p in under(node, "pt")}

    for series in under(root, "ser"):
        name = series.find("{*}tx")
        if name is not None:
            yield next((node.text for node in under(name, "v") if node.text), "")
        labels = points(series.find("{*}cat")) or points(series.find("{*}xVal"))
        values = points(series.find("{*}val")) or points(series.find("{*}yVal"))
        for key, value in values.items():
            if value:
                yield f"{labels.get(key) or key}: {value}"
