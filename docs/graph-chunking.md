# Graph-aided chunks

The Python API adds source-backed context to the same chunks a vector index can already consume. Use it when a value or a field name makes sense only in its original section, sheet, slide or drawing. The Rust loader still supplies the underlying document. This projection is available through `DocumentGraph` and `AgentDocument` in the Python package. Use the Python API for these graph options.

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

- A plain `chunks()` call yields `LayoutChunk` objects. With `graph_aided=True`, `GraphChunk` keeps the text, positions, index and block IDs. Its `index_text` can omit running headers or footers from heading paths and can use a field-and-value projection for JSON and JSON Lines. For standalone prose and tables, `doctwill.index_text()` strips layout marks. [Text to embed and text to cite](ingestion.md#text-to-embed-and-text-to-cite)
- `context_nodes` contains independently traceable context. Each full node has a source ID, kind, signal, title and location. A section title is a scope hint. A supporting page does not become a primary citation. `section_path` gives the IDs of shared section, sheet or grid ancestors.
- `outline()` gives source ranges with zero-based inclusive block positions and one-based physical page numbers when available. A document without anchors falls back to source groups. A physical locator is marked `source` and is never a generated heading.
- `index_titles=True` opts into a separate experimental index projection. It adds at most two short labels that fit with the entire original text. It never removes a value to fit a label. Evaluate this option against the target corpus before changing an index. [Measured regressions](../benchmarks/outline/README.md) include financial statements.
- With `pack_neighbors=True`, adjacent prose can join across pages, slides and sections in the same sheet, layout and layer. Code lines can join. Parts of the same table can join without repeating a header. A table smaller than a [search unit](ingestion.md#search-units) takes the text beside it into its passage, and `places` then gives the range of each block in the text. Rows, grids, sheets, formulas, records, procedures, controls, drawing elements and timed media statements remain separate. A separator consisting only of punctuation or drawing marks can be dropped. A sole line under its heading stays, as do separators in a document that consists of them. A joined passage cites its retained blocks in order.
- A counting callable can expose `measure.token_ends(text)` to supply character offsets of token boundaries for splitting long lines.
- `iter_contextual_records(graph, graph_aided=True)` exposes the same object in `record.chunk`. Neighbor windows respect the inferred section path. For a previously streamed iterator, construct the document graph first if this option is needed.

## How context is assigned

The [source outline](https://github.com/VectifyAI/PageIndex/blob/d6edcddf39900033d955002a8afb56d9347b58a3/pageindex/flash/outline/tree.py) informed this design. DocTwill keeps a flat sequence of passages and a parallel structure of locations. The application chooses how to search them.

| Input evidence | Context carried with a hit |
|---|---|
| Prose, Markdown, XML, Office documents and PDFs | Native headings, numbering and visual prominence where available. Only ancestors common to every block in the hit are inherited. |
| PDF tables over several pages | Caption and header of the table for the parts on later pages, with the page that prints them. |
| Tables, sheets and workbook workflows | Sheet, range, available field names, explicit dependency links, control targets and procedure calls. Workflow analysis requires `include_workflows=True`. Formulas and VBA remain static. |
| Slides, images and charts | Slide or page scope, source-backed captions and explicit series references where present. A picture on a PDF page has its page and its box, and a `caption` relation to its title, such as `Figure 3. The garden in May`, if one stands below, above or beside it. OCR is a separate loader option. |
| DXF and DWG | Placement, layout and layer locators where emitted. A placement stays distinct from its definition. |
| Flat records, OCR text and other inputs | Available source positions, record ranges or filename when no reliable relationship exists. |
| Archive members | Pass each extracted member through the reader separately so headings stay scoped to one source. |

Numbering rules cover selected English and Chinese conventions. Visual prominence depends on the extracted geometry. Repetition filters suppress some running titles. An entry of a contents list that ends in its page is no heading, and neither is a line of a text file that is only a part of a text wrapped at about 50 columns or more, such as `Section 4 of this book. Turn it` or a line in capitals within a list. Contents lists without pages, missing headings, multi-column layouts and captions can still lead to a wrong ancestor. Treat inferred relationships as hints and preserve the source. The projection cannot recover a table cell that the loader missed.

## Rules for connecting fields and tables

The native sheet reader expands shared Excel formulas at the correct relative location. The Python graph uses these expanded forms when a follower has no local expression. It also handles direct A1 references, single-column table references such as `Catalog[Price]`, current-row expressions such as `[@Quantity]` and a column in `#This Row`. A visible scalar target can carry its field name, source cell and value. Cached formula results are labeled. A range stays a range. Dynamic targets, hidden coordinates, unsupported selectors and external workbooks do not acquire invented local targets.

When a relation is implicit in a business key, declare the key and the specific destination fields. No join is inferred from repeated names alone.

~~~python
from doctwill import read_agent

book = read_agent("orders.xlsx")
stats = book.graph.link_records(
    "Orders", "Price list",
    keys={"Branch": "Plant", "SKU": "Item"},
    fields=["Cost"],
)
for packet in book.chunks(graph_aided=True, category="data"):
    if packet["data"].get("sheet") == "Orders":
        prices = [n for n in packet.get("context_nodes", []) if n["signal"] == "lookup"]
        print(packet["evidence"], prices)
~~~

`link_records` mutates the in-memory graph. Repeating the same mapping does not duplicate edges. Use table mode and pass `source_table` and `target_table` as A1 ranges if either sheet has several grids. A mapping can connect two different tables on one sheet. Matching is exact and case sensitive. Text IDs retain leading zeros and are distinct from numbers. Empty, computed or filled keys are skipped. The counts report linked, missing, ambiguous and invalid source rows. A linked row does not guarantee that a particular output cell has a value.

The graph exposes `depends_on` and `lookup` separately. The latter includes source key cells and target key cells. Hits that omit a required key column do not inherit that link. A wide row can repeat its first field as `data.identity` with its own evidence coordinate. The compact physical index text can omit this repetition. Use `packet.get("index_text", packet["text"])` to index and pass the cited packet to the reader.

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

The packet budget counts characters in compact JSON by default. A custom measure applies to both the text and the JSON. The text budget is at most one third of the packet budget. For 1,024 tokens of text allow at least 3,072 tokens for the packet and provide a token counter. Packet references resolve against `layout.nodes` in this envelope. IDs in `doc.graph` belong to the underlying graph.

The packet keeps primary citations first. Dense prose may split on source blocks. A wide row may split on cells, with each dependency kept with its own value. A title can be compacted to its ID, signal and label. If `index_text` is absent, use `text` or the `content` entry of `packet.layers` when present. An omission count or missing context calls for a larger packet or a lookup in the envelope. An oversized indivisible primary citation can still raise `ValueError`. Keep the document digest, chunking settings and source IDs with the index. Changing a budget can change the partitions.

## What remains to validate

1. Label cross-page table continuations, footnote references, period, currency and unit relationships independently. Measure coverage of **all** evidence pages and contradictory links under a fixed retrieval budget.
2. Test more issuers, languages and industries on a fresh split. Add relevance labels for spreadsheets, drawings, patents, legislation and multi-page specifications. Current label counts vary by format.
3. Check retrieval at multiple reading limits and report the cost of including context. Keep ranking outside the library.
