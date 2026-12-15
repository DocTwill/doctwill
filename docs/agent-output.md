# Reading one piece of evidence at a time

The 0.2.0.dev3 preview supports two representations. A document envelope inventories the source. A chunk is a separately citable answer context. For example, a workbook may contain a stock count, its formula and a button that invokes a procedure. The three facts have different provenance and can be indexed separately.

See [graph-aided chunks](graph-chunking.md) to attach inherited section titles and explicit relationships, including the behavior when citations consume most of the packet budget.

~~~python
import json
from doctwill import read_agent

book = read_agent("receiving.xlsm", include_workflows=True, sheet_mode="physical")
inventory = book.to_dict()
for packet in book.chunks(category="data", max_text_size=256, max_size=4096):
    search_text = packet["text"]
    evidence = json.dumps(packet, ensure_ascii=False, separators=(",", ":"))
    # Store both together. Give the complete evidence to the answering agent.
~~~

For regular spreadsheets, the default `sheet_mode="tables"` infers headers. Use `physical` for irregular sheets where the row location matters more than inferred columns. Both read the cached values. Excel layout requires the Python utilities extra. For scans use `ocr="tesseract"` with local language data. Without OCR a raster-only input may have no searchable text.

## Document inventory

`doc.to_agent()` on a native document and `doctwill input.xlsm --format agent --include-workflows` emit `doctwill.agent.v1`. When constructing a native loader explicitly, request `include_table_cells=True` and `include_formulas=True` for full spreadsheet evidence. `read_agent(...).to_dict()` additionally includes a Python layout graph.

| Field | Interpretation |
|---|---|
| document, metadata | Filename, format, original SHA-256 digest, source counters and format-specific metadata |
| prose | Ordered items with source locations, levels and document-local block IDs |
| data | Tables, table rows, JSON or JSON Lines records and drawing annotations. Merged cells have a top-left anchor and spans. |
| program | Formula inventory, static workflow inventory and code blocks. Null inventories were unavailable or unrequested. No program was run. |
| drawing | CAD definitions, objects, styles, layers, layouts, diagnostics and placed occurrences. The native model can include invisible entities and unused definitions. |
| media | Image type, dimensions, hash and source without the embedded image bytes |
| relations | Native block-to-heading, row-to-table and nested-table links |
| quality | Warnings, partial status and inventory flags |
| layout | Graph nodes and edges, including calls, controls, formulas, chart series, captions and cell dependencies |

Scope all IDs to the original digest and reader options. Native block IDs start at b1, layout IDs at g1 and packet IDs at c1. Packet numbering also depends on the budget. The document's table IDs start at table:1. Nested native table indices and block intervals are zero-based. Row and column coordinates start at 1.

## A single chunk

Each `doctwill.chunk.v1` includes the source identity, category, kind, heading path, text, cited evidence and limitations. Select a category from `data`, `program`, `drawing`, `prose` and `media`, or omit it for the combined stream. Index the text for the question's subject. A data chunk still carries its own relevant calculation evidence when available.

- A record includes the sheet, fields, original addresses and displayed or stored values. In physical mode, cell addresses stay in the structured fields so they do not compete with the business terms during retrieval.
- A formula identifies the expression, cached result, input cells, input values and graph citations when resolved. The expression is static. Never infer a live result from a cache. Range references without individual values, dynamic addresses and unlinked inputs remain explicit.
- A control packet includes the procedure it invokes and the resolved static calls. Traversal stops at 16 nodes and marks remaining work as partial. A procedure name alone does not prove that a particular business action occurred.
- A CAD packet distinguishes geometry local to the definition from data transformed into drawing space. Follow occurrence parents to identify repeated instances. A radius under nonuniform scale can produce an ellipse. The raw radius is not a world-space measurement.
- An irregular table can refer to a parent cell and carry range-addressed evidence. Where possible, the cell records make the association explicit without relying on pipe-table whitespace.

`max_text_size` bounds the searchable text. `max_size` bounds the full compact JSON packet using `measure`, which defaults to character count. For a token budget pass a token counting callable. Wide records split with their row identity and corresponding formulas. If even an indivisible item cannot fit, the packet reports incomplete evidence, or the call raises when the citation and primary text cannot fit. Request a larger packet before answering. Check `limitations`, the relevant program's `partial` flag and the document warnings.

See [accuracy and independent checks](../benchmarks/accuracy/README.md) and [workbook and CAD details](industry.md).
