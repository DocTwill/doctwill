# Graph-aided chunks

This Python preview adds source-backed context to the same chunks a vector index can already consume. Use it when a value or a field name makes sense only in its original section, sheet, slide or drawing. The Rust loader still supplies the underlying document. This projection is available through `DocumentGraph` and `AgentDocument` in the Python package. It does not change the Rust or CLI chunk APIs.

## One chunk, two uses

~~~python
from doctwill import read_layout

graph = read_layout("manual.pdf")
sections = graph.outline()
chunks = graph.chunks(1200, graph_aided=True)
for hit in chunks:
    passage = hit.index_text
    evidence = {
        "text": hit.text,
        "locations": hit.sources,
        "blocks": hit.block_ids,
        "context_nodes": hit.context_nodes,
    }
~~~

The limit above is 1,200 characters. It can be changed per call. Compare [passage lengths and total reading budgets](../benchmarks/outline/sizes.md) before choosing a value. For a token budget, pass a length function such as `measure=lambda text: len(encoding.encode_ordinary(text))`. The calling application embeds the passage, stores the evidence and decides how to retrieve it. DocTwill performs no search, model request, graph traversal by an agent, or network inference in this step.

- A plain `chunks()` call still yields `LayoutChunk`. With `graph_aided=True`, each `GraphChunk` retains the same text, block IDs, positions and index. Its `index_text` is identical to `text` by default.
- `context_nodes` contains independently traceable context. Each full node has a source ID, kind, signal, title and location. A section title is a scope hint. A supporting page does not become a primary citation. `section_path` gives the IDs of shared section, sheet or grid ancestors.
- `outline()` gives source ranges with zero-based inclusive block positions and one-based physical page numbers when available. A document without anchors falls back to source groups. A physical locator is marked `source` and is never a generated heading.
- `index_titles=True` opts into a separate experimental index projection. It adds at most two short labels that fit with the entire original text. It never removes a value to fit a label. Evaluate this option against the target corpus before changing an index. [Measured regressions](../benchmarks/outline/README.md) include financial statements.
- `iter_contextual_records(graph, graph_aided=True)` exposes the same object in `record.chunk`. The existing request representation is unchanged. Neighbor windows respect the inferred section path. For a previously streamed iterator, construct the document graph first if this option is needed.

## How context is assigned

The design borrows the idea of a [source outline](https://github.com/VectifyAI/PageIndex/blob/d6edcddf39900033d955002a8afb56d9347b58a3/pageindex/flash/outline/tree.py) from PageIndex. DocTwill keeps a flat sequence of indexable passages and a parallel structure of locations. It implements no query-time tree search.

| Input evidence | Context carried with a hit |
|---|---|
| Prose, Markdown, XML, Office documents and PDFs | Native headings, numbering and visual prominence where available. Only ancestors common to every block in the hit are inherited. |
| Tables, sheets and workbook workflows | Sheet, range, available field names, explicit dependency links, control targets and procedure calls. Workflow analysis requires `include_workflows=True`. Formulas and VBA remain static. |
| Slides, images and charts | Slide or page scope, source-backed captions and explicit series references where present. OCR is a separate loader option. |
| DXF and DWG | Placement, layout and layer locators where emitted. A placement stays distinct from its definition. |
| Flat records, OCR text and other inputs | Available source positions, record ranges or filename when no reliable relationship exists. |
| Archive members | Pass each extracted member through the reader separately so headings stay scoped to one source. |

Numbering rules cover selected English and Chinese conventions. Visual prominence depends on the extracted geometry. Repetition filters suppress some running titles. Contents lists, missing headings, multi-column layouts and captions can still lead to a wrong ancestor. Treat inferred relationships as hints and preserve the source. The projection cannot recover a table cell that the loader missed.

## Optional caller-owned heading review

~~~python
options = graph.outline_candidates()
# Illustrative local selector. An external reviewer can return the same pairs.
choices = [
    {"id": opt["id"], "level": opt["level"]}
    for opt in options if opt["signal"] == "numbering"
]
reviewed = graph.outline(headings=choices)
hits = graph.chunks(1200, headings=choices)
~~~

Supplying `headings` replaces the local inferred selections. Existing native headings remain anchors. An empty list abstains from adding headings. Use the same list with the outline and all projections of the same graph. Only candidate IDs and integer levels from 1 through 6 are accepted. Unknown or duplicate IDs, extra fields, generated titles and supplied parents are rejected. Order comes from the source. Cache decisions by file digest and candidate sequence. Recompute them after any change to extraction or candidate order.

A caller may obtain pairs from a human, rules or a separate model service. Candidate titles can contain sensitive text. The application chooses what can leave its environment. The [Hydrogen comparison](../benchmarks/outline/adjudicate.py) lives in the benchmark only. The existing TypeSafe adapter does not implement this selection step.

## Bounded output for a downstream reader

~~~python
from doctwill import read_agent

doc = read_agent("receiving.xlsm", include_workflows=True, sheet_mode="physical")
layout = doc.to_dict(graph_aided=True)["layout"]
for packet in doc.chunks(graph_aided=True, max_text_size=512, max_size=4096):
    passage = packet.get("index_text", packet["text"])
    inspect_source = (
        bool(packet["limitations"])
        or bool(packet.get("context_omitted"))
        or not packet.get("context_nodes")
    )
~~~

The serialized packet budget includes compact UTF-8 JSON measured as a Python string by default. A custom measure applies to both the text and the JSON. The text budget is at most one third of the packet budget. For 1,024 tokens of text allow at least 3,072 tokens for the packet and provide a token counter. Packet references resolve against `layout.nodes` in this envelope. IDs in `doc.graph` belong to the underlying graph. For external review use `doc.graph.outline_candidates()` and pass its choices to both `to_dict` and `chunks`.

The packet keeps primary citations first. Dense prose may split on source blocks. A wide row may split on cells, with each dependency kept with its own value. A title can be compacted to its ID, signal and label. A missing `index_text` means use `text`. An omission count or missing context calls for a larger packet or a lookup in the envelope. An oversized indivisible primary citation can still raise `ValueError`. For stable index IDs use the layout chunks, since packet partitions depend on the size budget.

## What remains to validate

1. Label cross-page table continuations, footnote references, period, currency and unit relationships independently. Measure coverage of **all** evidence pages and contradictory links under a fixed retrieval budget.
2. Test more issuers, languages and industries on a fresh split. Add relevance labels for spreadsheets, drawings, patents, legislation and multi-page specifications. Current format checks establish preservation and API coverage.
3. Compare a second embedding model and a consumer's actual tokenizer on the same labeled tasks. Keep the model comparison outside the document library. Promote index changes only with paired gains on unseen sources and a clear account of regressions.
