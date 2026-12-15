"""Structured evidence for single-chunk readers. This module never calls a model."""

from __future__ import annotations

import json
import re
from collections import defaultdict
from pathlib import Path

from ._native import Loader
from .layers import ChunkPacket
from .layout import DocumentGraph, LayoutChunk, _native_graph, _pages, read_layout


def _encode(payload):
    return json.dumps(payload, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def _fits(payload, limit, measure):
    text = _encode(payload)
    if getattr(measure, "_byte_bound", False) and len(text.encode()) <= limit:
        return True
    return measure(text) <= limit


def _category(kind):
    if kind in {"procedure", "control", "formula", "code"}:
        return "program"
    if kind == "cad":
        return "drawing"
    if kind in {"grid", "row", "table", "record"}:
        return "data"
    if kind in {"image", "image_description", "chart", "ocr"}:
        return "media"
    return "prose"


class AgentDocument:
    """One parsed document, its source graph, and individually citable evidence packets."""

    def __init__(self, doc, graph):
        if graph.digest != doc.metadata["sha256"]:
            raise ValueError("Document changed during layout extraction")
        self.document = doc
        self.graph = graph
        self._nodes = {b.id: b for b in graph.blocks}
        self._ids = {b.id: f"g{i}" for i, b in enumerate(graph.blocks, 1)}
        self._links = defaultdict(list)
        self._cells = {}
        for edge in graph.relations:
            self._links[edge["source"]].append(edge)
        for b in graph.blocks:
            if b.kind != "row":
                continue
            grid = self._nodes[b.parent]
            for letter, value in zip(
                b.attributes.get("letters", grid.attributes["letters"]), b.attributes["values"], strict=True
            ):
                if value:
                    self._cells[b.source["sheet"].casefold(), f"{letter}{b.attributes['row']}"] = (b, value)
        self._tables = doc.tables
        self._meta = doc.metadata
        self._formulas = {
            (cell["sheet"].casefold(), cell["cell"]): cell for cell in self._meta.get("formulas", [])
        }
        self._cad = doc.cad
        self._entities = {}
        if self._cad:
            for wrapped in self._cad["native"]["entities"]:
                name, fields = next(iter(wrapped.items()))
                common = fields.get("common") if isinstance(fields, dict) else None
                if common and common.get("handle") is not None:
                    self._entities[format(common["handle"], "X")] = (name, fields)

    def to_dict(self, *, graph_aided=False):
        """The Rust envelope plus typed, explicitly linked layout nodes."""
        result = self.document.to_agent()
        result["layout"] = {
            "nodes": [
                {
                    "id": self._ids[b.id],
                    "kind": b.kind,
                    "source": b.source,
                    "parent": self._ids.get(b.parent),
                    "text": b.text,
                    "attributes": b.attributes,
                }
                for b in self.graph.blocks
            ],
            "relations": [
                {**edge, "source": self._ids[edge["source"]], "target": self._ids[edge["target"]]}
                for edge in self.graph.relations
            ],
            "warnings": self.graph.warnings,
        }
        if graph_aided:
            result["layout"]["outline"] = [
                {**n, "id": self._ids[n["id"]], "parent": self._ids.get(n["parent"])}
                for n in self.graph.outline()
            ]
        return result

    def _row(self, node, loc):
        grid = self._nodes[node.parent]
        letters = node.attributes.get("letters", grid.attributes["letters"])
        allowed = set(loc.get("columns", letters))
        fields = []
        for i, (col, v) in enumerate(zip(letters, node.attributes["values"], strict=True)):
            if not v or col not in allowed:
                continue
            address = col + str(node.attributes["row"])
            item = {"cell": address, "value": v}
            if not grid.attributes.get("physical"):
                item["field"] = grid.attributes["columns"][i]
            if address in node.attributes.get("formulas", {}):
                item["value_source"] = "cached" if v != "[no cached result]" else "missing"
            fields.append(item)
        return fields

    def _drawing(self, loc):
        if not self._cad or "element" not in loc:
            return None
        occurrences = self._cad["occurrences"]
        item = occurrences[loc["element"] - 1]
        chain = []
        owner = item["parent"]
        while owner is not None:
            parent = occurrences[owner - 1]
            chain.append(
                {k: parent[k] for k in ("id", "handle", "block", "array", "attributes", "transform")}
            )
            owner = parent["parent"]
        out = {
            "units": self._meta.get("cad_units") or "unspecified",
            "occurrence": item,
            "ancestors": list(reversed(chain)),
            "coordinates": "world fields are in layout space; transform maps definition to layout",
        }
        if "world" not in item and "transform" not in item and item["handle"] in self._entities:
            name, fields = self._entities[item["handle"]]
            out["definition"] = {"type": name, "local": {k: v for k, v in fields.items() if k != "common"}}
        return out

    def _dependencies(self, b, addr=None):
        refs = []
        for edge in self._links[b.id]:
            if edge["type"] not in ("depends_on", "read", "write", "reference", "plots"):
                continue
            if addr is not None and edge.get("cell") != addr:
                continue
            key = edge["sheet"].casefold(), edge["range"].replace("$", "").upper()
            ref = {
                "relation": edge["type"],
                "sheet": edge["sheet"],
                "range": edge["range"],
                "reference": edge["reference"],
            }
            target = self._cells.get(key)
            if target is not None:
                row, value = target
                ref.update(id=self._ids[row.id], value=value)
                if key in self._formulas:
                    ref["value_source"] = "cached"
            else:
                ref.update(id=self._ids[edge["target"]], value_source="range or unavailable")
            refs.append(ref)
        return refs

    def _program(self, b, addresses=None):
        if b.kind in ("control", "procedure"):
            todo = [b]
            seen = set()
            nodes = []
            while todo and len(nodes) < 16:
                node = todo.pop(0)
                if node.id in seen:
                    continue
                seen.add(node.id)
                edges = [e for e in self._links[node.id] if e["type"] in ("calls", "invokes")]
                nodes.append(
                    {
                        "id": self._ids[node.id],
                        "kind": node.kind,
                        "source": node.source,
                        "summary": node.text,
                        "references": self._dependencies(node),
                        "targets": [self._ids[e["target"]] for e in edges],
                        "unresolved": node.attributes.get("unresolved", 0)
                        or int(node.kind == "control" and not edges),
                    }
                )
                todo.extend(self._nodes[e["target"]] for e in edges)
            return {
                "mode": "static",
                "executed": False,
                "nodes": nodes,
                "partial": bool(todo) or any(n["unresolved"] for n in nodes),
            }
        if b.kind not in ("formula", "row"):
            return None
        row = b
        if b.kind == "formula":
            row = next(self._nodes[e["target"]] for e in self._links[b.id] if e["type"] == "result_of")
            addresses = {b.source["cell"]}
        cells = []
        for addr, expr in row.attributes.get("formulas", {}).items():
            if addresses is not None and addr not in addresses:
                continue
            key = row.source["sheet"].casefold(), addr
            item = self._formulas.get(key, {})
            inputs = self._dependencies(row, addr)
            dynamic = addr in row.attributes.get("dynamic_references", [])
            unresolved = [
                ref
                for ref in row.attributes.get("references", {}).get(addr, [])
                if not any(r["reference"] == ref for r in inputs)
            ]
            cells.append(
                {
                    "cell": addr,
                    "sheet": row.source["sheet"],
                    "expression": expr,
                    "cached": item.get("cached"),
                    "inputs": inputs,
                    "dynamic": dynamic,
                    "unresolved": unresolved,
                }
            )
        if not cells:
            return None
        return {
            "mode": "static",
            "executed": False,
            "formulas": cells,
            "partial": any(
                c["dynamic"]
                or c["unresolved"]
                or c["cached"] is None
                or any("value" not in ref for ref in c["inputs"])
                for c in cells
            ),
        }

    def _packet(self, chunk, number):
        b = self._nodes[chunk.block_ids[0]]
        path = []
        parent = b.parent
        while parent:
            n = self._nodes[parent]
            if n.text:
                path.append(n.text)
            parent = n.parent
        item = {
            "schema": "doctwill.chunk.v1",
            "id": f"c{number}",
            "document": {"name": self.graph.filename, "sha256": self.graph.digest},
            "category": _category(b.kind),
            "kind": b.kind,
            "context": path[::-1],
            "text": chunk.text,
            "evidence": [
                {"id": self._ids[key], **loc} for key, loc in zip(chunk.block_ids, chunk.sources, strict=True)
            ],
            "limitations": [],
        }
        if self._meta.get("incomplete"):
            item["limitations"].append("partial document")
        if b.kind == "row":
            cells = self._row(b, chunk.sources[0])
            item["data"] = {"sheet": b.source["sheet"], "cells": cells}
            if identity := chunk.sources[0].get("identity_cell"):
                keys = self._row(b, {"columns": [identity.rstrip("0123456789")]})
                if len(keys) == 1 and keys[0]["cell"] == identity:
                    item["data"]["identity"] = keys[0]
            scope = {c["cell"] for c in cells}
        else:
            scope = None
        program = self._program(b, scope)
        if program:
            item["program"] = program
            if program["partial"]:
                item["limitations"].append("unresolved or unavailable inputs; do not infer runtime results")
        if b.kind == "cad":
            drawing = self._drawing(chunk.sources[0])
            if drawing:
                item["drawing"] = drawing
                unique = dict.fromkeys(loc["element"] for loc in chunk.sources if "element" in loc)
                current = drawing["occurrence"]["id"]
                drawing["members"] = [self._cad["occurrences"][i - 1] for i in unique if i != current]
                if drawing["occurrence"].get("parent") is None and drawing["occurrence"].get("kind") in (
                    "MINSERT",
                    "INSERT",
                ):
                    drawing["scope"] = "single block placement"

        if b.kind in {"table", "grid"}:
            item["data"] = {
                "addresses": "one-based table-local coordinates",
                "parent_cell": b.attributes.get("parent_cell"),
            }
            table_index = b.source.get("table_index")
            if table_index is not None and table_index < len(self._tables):
                table = self._tables[table_index]
                data = item["data"]
                data.update(table=f"table:{table_index + 1}", shape=[table["rows"], table["columns"]])
                coords = {
                    (int(m[1]), int(m[2])) for m in re.finditer(r"R(\d+)C(\d+)(?::R\d+C\d+)?=", chunk.text)
                }
                if coords:
                    data["cells"] = [
                        cell for cell in (table.get("cells") or ()) if (cell["row"], cell["column"]) in coords
                    ]
                elif table.get("cells") and b.text in chunk.text:
                    data["cells"] = table["cells"]
                if parent := data["parent_cell"]:
                    owner = self._tables[parent["table_index"]]
                    data["parent_text"] = next(
                        (
                            c["text"]
                            for c in owner.get("cells") or []
                            if c["row"] == parent["row"] and c["column"] == parent["column"]
                        ),
                        None,
                    )
        if b.kind == "record":
            if not chunk.text.endswith(b.text):
                # The complete object can be huge and would assert fields outside this fragment.
                item["limitations"].append("partial record")
                return item
            try:
                item["data"] = json.loads(b.text.removeprefix("```json\n").removesuffix("\n```"))
            except ValueError:
                item["limitations"].append("unparsed record")
        return item

    def _fit(self, item, max_size, text_budget, measure, *, force_split=False, block_ids=()):
        if not force_split and _fits(item, max_size, measure):
            yield item
            return
        # A dense PDF can have dozens of small independently cited blocks in
        # 256 tokens. Partition only when the original text can be reconstructed
        # exactly. Keep each block with its location and repeat the shared heading.
        if len(block_ids) > 1 and item["category"] in {"prose", "drawing"}:
            blocks = [self._nodes[key] for key in block_ids]
            body = "\n".join(b.text for b in blocks)
            if item["text"].endswith(body) and all(_category(b.kind) == item["category"] for b in blocks):
                prefix = item["text"].removesuffix(body)
                mid = len(blocks) // 2
                parts = [slice(None, mid), slice(mid, None)]
                texts = [prefix + "\n".join(b.text for b in blocks[part]) for part in parts]
                if all(measure(text) <= text_budget for text in texts):
                    for number, part in enumerate(parts, 1):
                        segment = {
                            **item,
                            "id": f"{item['id']}.{number}",
                            "kind": blocks[part][0].kind,
                            "text": texts[number - 1],
                            "evidence": item["evidence"][part],
                            "limitations": list(item["limitations"]),
                        }
                        if item["category"] == "drawing":
                            # Recompute the placement and ancestors for this subset only.
                            section = blocks[part]
                            segment = self._packet(
                                LayoutChunk(
                                    texts[number - 1],
                                    list(block_ids[part]),
                                    [b.source for b in section],
                                    section[0].parent,
                                    0,
                                ),
                                0,
                            )
                            segment["id"] = f"{item['id']}.{number}"
                        yield from self._fit(
                            segment, max_size, text_budget, measure, block_ids=block_ids[part]
                        )
                    return
        # Keep each calculated value together with its own dependencies. Partition
        # wide rows by cell, retaining the identifier and the original row citation.
        cells = item.get("data", {}).get("cells", []) if item["kind"] == "row" else []
        if len(cells) > 1 and not item["evidence"][0].get("part"):
            pivot = (len(cells) + 1) // 2
            key = item["data"].get("identity", cells[0])
            for part, selected in enumerate((cells[:pivot], cells[pivot:]), 1):
                packet = {
                    **item,
                    "id": f"{item['id']}.{part}",
                    "data": {**item["data"], "cells": selected},
                    "limitations": list(item["limitations"]),
                }
                addresses = {c["cell"] for c in selected}
                ref = item["evidence"][0]
                packet["evidence"] = [
                    {
                        **ref,
                        "range": selected[0]["cell"] + ":" + selected[-1]["cell"],
                        "columns": [c["cell"].rstrip("0123456789") for c in selected],
                    }
                ]
                if key["cell"] not in addresses and len(key["value"]) <= 100:
                    packet["data"]["identity"] = key
                else:
                    packet["data"].pop("identity", None)

                def describe(cell):
                    return (cell["field"] + ": " if "field" in cell else "") + cell["value"]

                row = " | ".join(map(describe, selected))
                prefix = item["data"]["sheet"] + "\n"
                if (
                    "identity" in packet["data"]
                    and measure(prefix + describe(key) + " | " + row) <= text_budget
                ):
                    row = describe(key) + " | " + row
                packet["text"] = prefix + row
                if measure(packet["text"]) > text_budget:
                    packet["text"] = row
                if "program" in item:
                    formulas = [c for c in item["program"]["formulas"] if c["cell"] in addresses]
                    if formulas:
                        packet["program"] = {**item["program"], "formulas": formulas}
                    else:
                        packet.pop("program")
                yield from self._fit(packet, max_size, text_budget, measure)
            return
        item["limitations"].append("incomplete evidence: increase max_size before answering")
        for field in ("drawing", "context", "program", "data"):
            if _fits(item, max_size, measure):
                break
            item.pop(field, None)
        if not _fits(item, max_size, measure):
            raise ValueError("max_size cannot hold the text and its citations")
        yield item

    def chunks(
        self,
        max_size=4096,
        *,
        measure=len,
        category=None,
        max_text_size=None,
        graph_aided=False,
        index_titles=False,
    ):
        """Yield self-contained dictionaries. The budget includes the full compact JSON representation."""
        if category is not None and category not in {"data", "program", "drawing", "prose", "media"}:
            raise ValueError("Unknown agent category")
        if max_size < 3 or (max_text_size is not None and max_text_size < 1):
            raise ValueError("Invalid packet or text budget")
        text_budget = min(max_size // 3, max_text_size if max_text_size is not None else max_size // 3)
        for i, chunk in enumerate(
            self.graph.chunks(
                max_size=text_budget,
                measure=measure,
                pack_rows=False,
                graph_aided=graph_aided,
                index_titles=index_titles,
            ),
            1,
        ):
            if category and _category(self._nodes[chunk.block_ids[0]].kind) != category:
                continue
            item = self._packet(chunk, i)
            # A cell address is a citation, not a term describing the subject.
            # Keep it on the same packet without making every column a search term.
            if item["kind"] == "row" and "part" not in chunk.sources[0]:
                data = item["data"]
                cells = data["cells"]
                if cells and not any("field" in c for c in cells):
                    view = [data["identity"], *cells] if "identity" in data else cells
                    compact = data["sheet"] + "\n" + " | ".join(c["value"] for c in view)
                    if measure(compact) <= text_budget:
                        item["text"] = compact
            for packet in self._fit(item, max_size, text_budget, measure, block_ids=chunk.block_ids):
                if graph_aided or index_titles:
                    # An already-split row must never index a sibling column's value.
                    for ready in self._with_context(packet, chunk, max_size, text_budget, measure):
                        yield ChunkPacket(ready, text_budget)
                else:
                    yield ChunkPacket(packet, text_budget)

    def _with_context(self, packet, chunk, budget, text_budget, measure):
        """Include only grounded context that fits after preserving all primary evidence."""
        refs = [{**ref, "id": self._ids[ref["id"]]} for ref in chunk.context_nodes]
        if packet["category"] in {"prose", "drawing"} and len(packet["evidence"]) != len(chunk.block_ids):
            # A local cross-reference cannot follow a sibling into another packet.
            refs = [
                r
                for r in refs
                if r["signal"] != "xref" or (r.get("mention") and r["mention"] in packet["text"])
            ]
            # A physical fallback must refer to this segment's first block.
            first = packet["evidence"][0]
            refs = [
                {
                    **r,
                    "id": first["id"],
                    "kind": packet["kind"],
                    "source": {k: v for k, v in first.items() if k != "id"},
                }
                if r["signal"] == "source"
                else r
                for r in refs
            ]
        if packet["kind"] == "row":
            cells = {c["cell"] for c in packet.get("data", {}).get("cells", ())}
            refs = [
                r
                for r in refs
                if (not r.get("cell") or r["cell"] in cells) and set(r.get("key_cells", ())).issubset(cells)
            ]
        index = chunk.index_text if chunk.text == packet["text"] else packet["text"]
        # A repeated row identity is reader context. Keep the original compact
        # physical fields as search terms, without overweighting that identity
        # once for every fragment of a wide row.
        if (
            packet["kind"] == "row"
            and packet["evidence"][0].get("identity_cell")
            and not packet["evidence"][0].get("part")
        ):
            data = packet.get("data", {})
            values = data.get("cells", ())
            if values and all("field" not in c for c in values):
                passage = data["sheet"] + "\n" + " | ".join(c["value"] for c in values)
                if measure(passage) <= text_budget:
                    index = passage
        if packet["kind"] == "row":
            labels = [r["value"] for r in refs if r["signal"] == "row_label" and r.get("value")]
            if len(labels) == 1:
                linked = labels[0] + " · " + index
                if measure(linked) <= text_budget:
                    index = linked
        extra = {"context_nodes": refs, "index_text": index}
        if _fits({**packet, **extra}, budget, measure):
            yield {**packet, **extra}
            return
        # Do not sacrifice a primary cell or its formula for optional breadcrumbs.
        if _fits({**packet, "context_nodes": refs}, budget, measure):
            yield {**packet, "context_nodes": refs}
            return

        # Keep each cited value together with its address and key provenance.
        # Reserve space for the omission count before adding redundant labels.
        def priority(i):
            ref = refs[i]
            if "value" in ref and "source" in ref:
                return 0, -i
            if ref["signal"] in {"xref", "continues", "caption"}:
                return 1, -i
            return 2, -i

        chosen = {}
        for i in sorted(range(len(refs)), key=priority):
            ref = refs[i]
            options = [ref]
            if "value" in ref and "source" in ref:
                options.append({k: v for k, v in ref.items() if k not in ("kind", "title")})
            else:
                options.append({k: ref[k] for k in ("id", "title", "signal") if k in ref})
            for option in options:
                candidate = {**chosen, i: option}
                trial = {
                    **packet,
                    "context_nodes": [candidate[n] for n in sorted(candidate)],
                    "context_omitted": len(refs) - len(candidate),
                }
                if _fits(trial, budget, measure):
                    chosen = candidate
                    break
        compact = [chosen[n] for n in sorted(chosen)]
        # A workbook row with lots of formula edges can still be partitioned.
        # Split only when the complete primary record itself was not clipped.
        if (
            not compact
            and packet["kind"] == "row"
            and len(packet.get("data", {}).get("cells", ())) > 1
            and not packet["evidence"][0].get("part")
        ):
            for part in self._fit(packet, budget, text_budget, measure, force_split=True):
                yield from self._with_context(part, chunk, budget, text_budget, measure)
            return
        limited = {**packet, "context_nodes": compact, "context_omitted": len(refs) - len(compact)}
        if _fits(limited, budget, measure):
            yield limited
        elif _fits({**packet, "context_omitted": len(refs)}, budget, measure):
            yield {**packet, "context_omitted": len(refs)}
        else:
            # No extra space. A caller can detect the fallback from missing context_nodes.
            yield packet


def read_agent(path, *, include_workflows=False, sheet_mode="tables", ocr=None):
    """Read one source. OCR and static workbook workflow analysis require explicit opt-in."""
    path = Path(path)
    ext = path.suffix.lower()
    if sheet_mode != "tables" and ext not in {".xlsx", ".xlsm"}:
        raise ValueError("physical rows require XLSX or XLSM")
    doc = Loader(
        include_workflows=include_workflows,
        include_formulas=True,
        include_table_cells=True,
        image_references=ext == ".pdf",
        ocr=None if ext == ".pptx" else ocr,
    ).load(path)
    if ext in {".xlsx", ".xlsm"}:
        from .layout import _digest, _sheets

        graph = DocumentGraph(path.name, _digest(path))
        _sheets(graph, path, include_workflows, sheet_mode, native=doc)
    elif ext == ".pptx":
        graph = read_layout(path, include_workflows=include_workflows, sheet_mode=sheet_mode, ocr=ocr)
    else:
        graph = DocumentGraph(path.name, doc.metadata["sha256"])
        if ext in {".docx", ".pdf"}:
            _pages(graph, path, ocr, doc)
        else:
            _native_graph(graph, path, ocr, doc)
    return AgentDocument(doc, graph)
