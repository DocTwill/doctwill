# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Opt-in document structure for retrieval. No inference or file conversion by default."""

from __future__ import annotations

import hashlib
import re
from collections.abc import Callable
from dataclasses import asdict, dataclass, field
from pathlib import Path

from doctwill.core.base import UnsupportedFormatError

from ._merged import chunk_html, pack
from .layers import EmbeddingLayer, embedding_layers


@dataclass
class Block:
    id: str
    kind: str
    text: str
    source: dict
    parent: str | None = None
    attributes: dict = field(default_factory=dict)


@dataclass
class LayoutChunk:
    text: str
    block_ids: list[str]
    sources: list[dict]
    parent: str | None
    index: int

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
        return tuple(
            dict.fromkeys(
                n["id"]
                for n in self.context_nodes
                if n["kind"] in {"heading", "sheet", "grid"} and n["signal"] != "source"
            )
        )


@dataclass
class DocumentGraph:
    filename: str
    digest: str
    blocks: list[Block] = field(default_factory=list)
    relations: list[dict] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    version: int = 1

    def add(self, kind, text, source, parent=None, **attrs):
        node = Block(f"{self.digest}:b{len(self.blocks) + 1}", kind, text, source, parent, attrs)
        self.blocks.append(node)
        return node.id

    def link(self, source, kind, target, **attributes):
        self.relations.append({"source": source, "type": kind, "target": target, **attributes})

    def to_dict(self):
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
        from .structure import project, sections

        return sections(project(self))

    def chunks(
        self,
        max_size: int = 1200,
        *,
        measure: Callable[[str], int] = len,
        pack_rows: bool = True,
        graph_aided: bool = False,
        index_titles: bool = False,
    ) -> list[LayoutChunk]:
        """Pack related siblings. Size includes the heading path and repeated table header.

        Supply a tokenizer's length function to bound tokens instead of characters.
        On long sheets pack adjacent rows with a shared header. Set pack_rows=False
        for individually indexed rows. IDs are local to a graph and content hash.
        Set graph_aided=True for separate index_text and context_nodes. Text and primary sources are unchanged.
        Use index_titles=True to prefix index_text with titles only where the whole body fits.
        """
        if max_size < 1:
            raise ValueError("max_size must be positive")
        lookup = {b.id: b for b in self.blocks}
        parents = set()
        for block in self.blocks:
            if not block.text or block.kind in {"footer", "header", "notes"}:
                continue
            ancestor = block.parent
            while ancestor and ancestor not in parents:
                parents.add(ancestor)
                ancestor = lookup[ancestor].parent
        captions = {r["source"]: lookup[r["target"]] for r in self.relations if r["type"] == "caption"}
        captions = {
            k: v
            for k, v in captions.items()
            if lookup[k].text and measure(v.text + "\n" + lookup[k].text[:1]) <= max_size
        }
        attached = {b.id for b in captions.values()}
        chunks = []
        lines, members = [], []
        previous = None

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
                    )
                )
            lines.clear()
            members.clear()

        from itertools import groupby

        from doctwill.contextual import _row_chunks

        def ordered():
            for grid_id, group in groupby(self.blocks, key=lambda b: b.parent if b.kind == "row" else None):
                if grid_id is None:
                    yield from group
                    continue
                flush()
                if "merged_html" in lookup[grid_id].attributes:
                    # The grid already emitted the original visible cells.
                    continue
                for chunk in _row_chunks(lookup[grid_id], group, max_size, measure, pack_rows):
                    chunk.index = len(chunks)
                    chunks.append(chunk)

        for b in ordered():
            if b.kind == "grid" and "merged_html" in b.attributes:
                flush()
                table = b.attributes["merged_html"]
                parts = chunk_html(table.splitlines(), b.source["sheet"], max_size, measure)
                if parts is None:
                    raise ValueError("Cannot fit merged worksheet cells in this chunk budget")
                for part in parts:
                    chunks.append(LayoutChunk(part, [b.id], [b.source], b.id, len(chunks)))
                continue
            if not b.text or b.id in attached or b.kind in {"notes", "header", "footer"}:
                continue
            if (
                b.kind in {"heading", "sheet", "grid"}
                and b.id in parents
                and measure(b.text + "\n ") <= max_size // 2
            ):
                continue
            key = (
                b.parent,
                b.source.get("page", b.source.get("page_hint")),
                b.source.get("slide"),
                b.source.get("sheet"),
                b.source.get("layout"),
                b.source.get("layer"),
                b.source.get("insert"),
                b.kind if b.kind in {"table", "chart", "image", "cad"} else None,
            )
            isolate = (
                b.kind in {"table", "control", "procedure", "record", "code", "formula"}
                or b.id in captions
                or (b.kind == "cad" and not b.source.get("insert"))
            )
            if key != previous or isolate:
                flush()
            previous = key
            path = []
            parent = b.parent
            visited = set()
            while parent:
                if parent in visited:
                    raise ValueError("Cycle in layout parents")
                visited.add(parent)
                node = lookup[parent]
                if node.text:
                    path.append(node.text)
                parent = node.parent
            heading = " › ".join(reversed(path))
            if heading and measure(heading + "\n") > max_size // 2:
                heading = next((v for v in path if v and measure(v + "\n") <= max_size // 2), "")
            if b.kind == "cad":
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
            if b.id in captions:
                caption = captions[b.id].text
                heading = "\n".join(filter(None, (heading, caption)))
                if measure(heading + "\n" + b.text[:1]) > max_size:
                    heading = caption
            text = b.text
            # Keep merged ranges whole even where they span many visual rows.
            rows = text.splitlines()
            if b.kind == "table":
                cells = b.attributes.get("cells")
                if cells:
                    try:
                        fragments = list(pack(cells, heading, max_size, measure))
                    except ValueError:
                        fragments = None
                else:
                    fragments = chunk_html(rows, heading, max_size, measure)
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
            # Split Markdown tables by complete rows and repeat their header.
            if b.kind == "table" and len(rows) > 2 and re.fullmatch(r"[ |:\-]+", rows[1]):
                heading = "\n".join(filter(None, [heading, *rows[:2]]))
                # A prose row can occupy nearly the entire budget. Repeating
                # that row as a header leaves only a handful of tokens per chunk.
                if measure(heading + "\n" + rows[2][:1]) <= max_size // 2:
                    units = rows[2:]
                else:
                    # The header itself is oversized. Retain every character.
                    heading = captions[b.id].text if b.id in captions else ""
                    units = [text]
            else:
                units = [text]
            for unit in units:
                if lines and measure("\n".join(lines + [unit])) > max_size:
                    flush()
                prefix = (
                    heading + "\n" if heading and measure(heading + "\n" + unit[:1]) <= max_size // 2 else ""
                )
                if not lines and measure(prefix + unit) > max_size:
                    for part in _split(unit, prefix, max_size, measure):
                        lines.append(part)
                        members.append(b)
                        flush()
                    continue
                if not lines and prefix:
                    lines.append(heading)
                lines.append(unit)
                if not members or members[-1] is not b:
                    members.append(b)
            if isolate:
                flush()
        flush()
        if graph_aided or index_titles:
            from .structure import enrich

            return enrich(self, chunks, max_size, measure, index_titles=index_titles)
        return chunks


def _split(text, prefix, budget, measure):
    """Cut only between Unicode characters, preferring a word boundary."""
    while text:
        low, high = 0, min(len(text), max(64, budget * 10))
        while low < high:
            mid = (low + high + 1) // 2
            if measure(prefix + text[:mid]) <= budget:
                low = mid
            else:
                high = mid - 1
        if not low:
            if prefix:
                prefix = ""
                continue
            raise ValueError("One character exceeds max_size")
        if low < len(text):
            at = max(text.rfind(c, low // 2, low) for c in (" ", "\n", "。"))
            if at >= 0 and measure(prefix + text[: at + 1]) <= budget:
                low = at + 1
        yield prefix + text[:low]
        text = text[low:]


def _digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for data in iter(lambda: stream.read(1024 * 1024), b""):
            h.update(data)
    return h.hexdigest()


def read_layout(
    path, *, ocr=None, include_notes=False, render_word=False, include_workflows=False, sheet_mode="tables"
) -> DocumentGraph:
    """Read ordered blocks, preserving source positions. Static workbook workflows are opt-in."""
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
    else:
        _native_graph(graph, path, ocr)
    return graph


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
    for i, kind, _, source, text in blocks:
        scope = tuple(source.get(k) for k in ("sheet", "page", "slide", "layout", "table_index"))
        pair = _NUMERIC_FIELD.fullmatch(text.strip()) if kind == "text" else None
        if scope != area or not pair:
            if len({label for _, label in run}) >= 3:
                matches.update(key for key, _ in run)
            run.clear()
        if pair:
            run.append((i, pair[1].casefold()))
        area = scope
    if len({label for _, label in run}) >= 3:
        matches.update(key for key, _ in run)
    return matches


def _native_graph(graph, path, ocr, native=None):
    from doctwill import Loader
    from doctwill import UnsupportedFormatError as NativeUnsupported

    try:
        doc = native if native is not None else Loader(ocr=ocr).load(path)
    except NativeUnsupported as exc:
        raise UnsupportedFormatError(f"No layout reader for {path.suffix}") from exc
    graph.warnings.extend(doc.warnings)
    meta = doc.metadata
    stack = []
    previous = None
    tables = doc.tables
    table_ids = []
    blocks = doc._compat_blocks()
    fields = _field_runs(blocks)
    for index, kind, level, source, text in blocks:
        attrs = {"numeric_field": True} if index in fields else {}
        if source["type"] == "cad" and kind != "table":
            kind = "cad"
            attrs["units"] = meta.get("cad_units", "")
        if (
            kind == "text"
            and index not in fields
            and len(text) <= 140
            and (marker := _SECTION.match(text.strip()))
        ):
            kind = "heading"
            unit = marker.group().lower()
            level = (
                1
                if unit.startswith(("chapter", "part", "annex", "appendix")) or unit.endswith(("章", "編"))
                else 2
            )
        if kind == "heading":
            text = text.lstrip("#").strip()
            while stack and stack[-1][0] >= level:
                stack.pop()
            attrs["boundary"] = True
        if kind == "table":
            n = len(table_ids)
            source["table_index"] = n
            attrs["range"] = tables[n]["range"]
            attrs["parent_cell"] = tables[n].get("parent_cell")
        bid = graph.add(kind, text, source, stack[-1][1] if stack else None, **attrs)
        if kind == "heading":
            stack.append((level, bid))
        if kind == "table":
            if previous and previous.kind == "caption":
                graph.link(bid, "caption", previous.id)
            box = attrs["parent_cell"]
            if box and box["table_index"] < len(table_ids):
                graph.link(bid, "inside", table_ids[box["table_index"]], row=box["row"], column=box["column"])
            table_ids.append(bid)
        previous = graph.blocks[-1]
    if meta["format"] in ("xml", "html", "md", "txt"):
        from ._references import resolve

        resolve(graph, blocks, meta)


def _parallel_sections(items):
    """Recover aligned text columns only with paired headings and a clear gutter.

    A grid of short labels and values must keep its row order. This linear pass
    also handles pages above the native geometric splitter's unit limit.
    """
    from itertools import groupby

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


def _pages(graph, path, ocr, native=None):
    from doctwill import Loader
    from doctwill.compat import UnifiedDocumentLoader, as_document

    pdf = path.suffix.lower() == ".pdf"
    if native is not None:
        doc = as_document(native)
    elif pdf and ocr is None:
        doc = as_document(Loader(image_references=True).load(path))
    else:
        doc = UnifiedDocumentLoader(ocr_provider=ocr).load(
            path, extract_images=True, ocr_images=ocr is not None
        )
    result = {"content": doc.json_content}
    stack = []
    last = None
    items = result["content"]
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
        if kind in {"title", "section"}:
            level = int(item.get("level") or (1 if kind == "title" else 2))
            while stack and stack[-1][0] >= level:
                stack.pop()
            kind = "heading"
        parent = stack[-1][1] if stack and kind not in {"header", "footer"} else None
        if pdf and kind == "normal" and len(stack) > 1 and loc.get("bbox_pt"):
            # A full-width paragraph below two columns closes the column heading.
            left, _, right, _ = loc["bbox_pt"]
            box = stack[-1][2]
            if box and left < box[0] - 20 and right > box[2]:
                stack.pop()
                parent = stack[-1][1]
        block = graph.add(kind, text, loc, parent)
        if kind == "heading":
            stack.append((level, block, loc.get("bbox_pt")))
        if last and last.source.get("page", last.source.get("page_hint")) == item["page"]:
            if kind == "caption" and last.kind in {"image", "table", "image_description"}:
                graph.link(last.id, "caption", block)
            elif last.kind == "caption" and kind in {"table", "image", "image_description"}:
                graph.link(block, "caption", last.id)
        last = graph.blocks[-1]
    if pdf:
        from ._pdf_tables import connect

        connect(
            graph,
            getattr(doc.metadata, "table_continuations", ()),
            getattr(doc.metadata, "aligned_table_margins", ()),
        )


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


def _slides(graph, path, ocr, include_notes):
    from pptx import Presentation
    from pptx.enum.shapes import MSO_SHAPE_TYPE

    def _pptx_hidden(shape):
        node = shape._element.find("./*/{http://schemas.openxmlformats.org/presentationml/2006/main}cNvPr")
        return node is not None and node.get("hidden") in ("1", "true")

    deck = Presentation(str(path) if isinstance(path, Path) else path)
    pending = []

    def visit(shapes, parent, groups=(), transform=(1, 1, 0, 0)):
        sx, sy, tx, ty = transform
        for shape in sorted(shapes, key=lambda s: (s.top or 0, s.left or 0)):
            if _pptx_hidden(shape):
                continue
            x, y = tx + (shape.left or 0) * sx, ty + (shape.top or 0) * sy
            w, h = (shape.width or 0) * sx, (shape.height or 0) * sy
            loc = {
                "slide": number,
                "shape": shape.shape_id,
                "groups": list(groups),
                "bbox_pt": [round(v / 12700, 3) for v in (x, y, x + w, y + h)],
            }
            if shape.rotation:
                graph.warnings.append(f"Unrotated bounds: slide {number}, shape {shape.shape_id}")
            if shape.shape_type == MSO_SHAPE_TYPE.GROUP:
                group = graph.add("group", "", loc, parent)
                ids[shape.shape_id] = group
                xf = shape._element.grpSpPr.xfrm
                child = transform
                if xf is not None and xf.chExt is not None and xf.chOff is not None:
                    a, b = w / (xf.chExt.cx or 1), h / (xf.chExt.cy or 1)
                    child = a, b, x - a * xf.chOff.x, y - b * xf.chOff.y
                visit(shape.shapes, group, groups + (shape.shape_id,), child)
                continue
            kind, text = "text", ""
            attrs = {}
            if shape.has_table:
                kind = "table"
                text = "\n".join(" | ".join(cell.text for cell in row.cells) for row in shape.table.rows)
                if any(cell.is_merge_origin for cell in shape.table.iter_cells()):
                    attrs["cells"] = [
                        (i, j, cell.span_height, cell.span_width, cell.text)
                        for i, row in enumerate(shape.table.rows, 1)
                        for j, cell in enumerate(row.cells, 1)
                        if not cell.is_spanned and (cell.text or cell.is_merge_origin)
                    ]
            elif shape.has_chart:
                chart = shape.chart
                title = chart.chart_title.text_frame.text if chart.has_title else ""
                parts = [title]
                try:
                    plots = list(chart.plots)
                    for plot in plots:
                        try:
                            labels = [c.label for c in plot.categories]
                        except (AttributeError, ValueError):
                            labels = []
                        for series in plot.series:
                            parts.append(str(series.name or ""))
                            parts.extend(
                                f"{labels[i] if i < len(labels) else i + 1}: {v}"
                                for i, v in enumerate(series.values)
                            )
                except (ValueError, NotImplementedError):
                    # A valid chart can have no python-pptx plot implementation
                    # (e.g. ofPieChart). Its embedded cache still contains labels
                    # and values. Match points by index, never positional zip.
                    parts = [title]
                    parts.extend(_cached_chart_series(chart._chartSpace))
                    graph.warnings.append(f"Read chart cache on slide {number}")
                kind, text = "chart", "\n".join(filter(None, parts))
            elif shape.shape_type == MSO_SHAPE_TYPE.PICTURE:
                kind = "image"
                if ocr is not None:
                    text = ocr.process_image(shape.image.blob).text
            elif shape.has_text_frame:
                text = shape.text.strip()
                if shape.shape_id in titles:
                    kind = "heading"
            elif shape.shape_type == MSO_SHAPE_TYPE.LINE:
                ends = [shape._element.xpath(f".//a:{name}Cxn") for name in ("st", "end")]
                if all(ends):
                    pending.append(tuple(int(end[0].get("id")) for end in ends))
                continue
            if text or kind == "image":
                ids[shape.shape_id] = graph.add(
                    kind, text, loc, None if kind == "heading" else parent, **attrs
                )
                if kind == "heading" and not groups:
                    parent = ids[shape.shape_id]

    for number, slide in enumerate(deck.slides, 1):
        ids = {}
        pending.clear()
        if slide._element.get("show") in ("0", "false"):
            continue
        titles = {
            s.shape_id
            for s in slide.shapes
            if s.has_text_frame
            and (s == slide.shapes.title or "title" in s.name.lower() and "subtitle" not in s.name.lower())
        }
        visit(slide.shapes, None)
        for a, b in pending:
            if a in ids and b in ids:
                graph.link(ids[a], "connected_to", ids[b])
        if include_notes:
            note = (
                slide.notes_slide.notes_text_frame.text
                if slide.has_notes_slide and slide.notes_slide.notes_text_frame
                else None
            )
            if note:
                graph.add("notes", note, {"slide": number})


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
    from openpyxl.formula import Tokenizer
    from openpyxl.formula.tokenizer import TokenizerError

    from doctwill import DocumentError, Loader
    from doctwill.contextual import _physical_tables, _tables
    from doctwill.workbook import read_workbook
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
            for grid, entries in read_grids(sheet, graph.digest):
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
                        if addr not in sheet.formulas:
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
                            try:
                                references[addr] = [
                                    t.value
                                    for t in Tokenizer(formula).items
                                    if t.type == "OPERAND" and t.subtype == "RANGE"
                                ]
                            except (TokenizerError, IndexError):
                                graph.warnings.append(f"Unparsed formula: {sheet.name}!{addr}")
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
                if picture.from_cell and hidden_cell(picture.from_cell):
                    continue
                graph.add(
                    "image",
                    picture.description or "",
                    {"sheet": sheet.name, "cell": picture.from_cell, "to_cell": picture.to_cell},
                    root,
                    is_fallback=picture.is_fallback,
                )
            for chart in sheet.charts:
                if chart.from_cell and hidden_cell(chart.from_cell):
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


def _cached_chart_series(root):
    def points(node):
        if node is None:
            return {}
        return {p.get("idx"): p.findtext("{*}v", default="") for p in node.iter("{*}pt")}

    for series in root.iter("{*}ser"):
        name = series.find("{*}tx")
        if name is not None:
            yield next((node.text for node in name.iter("{*}v") if node.text), "")
        labels = points(series.find("{*}cat")) or points(series.find("{*}xVal"))
        values = points(series.find("{*}val")) or points(series.find("{*}yVal"))
        for key, value in values.items():
            if value:
                yield f"{labels.get(key) or key}: {value}"
