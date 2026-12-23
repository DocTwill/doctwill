# Reading one piece of evidence at a time

A document envelope inventories the source. A chunk is a separately citable answer context. For example, a workbook may contain a stock count, its formula and a button that invokes a procedure. The three facts have different provenance and can be indexed separately.

See [graph-aided chunks](graph-chunking.md) to attach inherited section titles and explicit relationships, including the behavior when citations consume most of the packet budget.

~~~python
import json
from doctwill import read_agent

book = read_agent("receiving.xlsm", include_workflows=True, sheet_mode="physical")
inventory = book.to_dict()
for packet in book.chunks(category="data", max_text_size=256, max_size=4096):
    search_text = packet.get("index_text", packet["text"])
    evidence = json.dumps(packet, ensure_ascii=False, separators=(",", ":"))
    # Store both together. Give the complete evidence to the answering agent.
~~~

For regular spreadsheets, the default `sheet_mode="tables"` infers headers. Use `physical` for irregular sheets where the row location matters more than inferred columns. Both read the cached values. Physical rows require XLSX or XLSM. For scans use `ocr="tesseract"` with local language data. Without OCR a raster-only input may have no searchable text.

## Document inventory

`doc.to_agent()` on a native document and `doctwill input.xlsm --format agent --include-workflows` emit `doctwill.agent.v1`. When constructing a native loader explicitly, request `include_table_cells=True` and `include_formulas=True` for cells and formulas. Add `include_workflows=True` for the static workflow inventory. `read_agent(...).to_dict()` additionally includes a Python layout graph.

| Field | Interpretation |
|---|---|
| document, metadata | Filename, format, original SHA-256 digest, source counters and format-specific metadata |
| prose | Ordered items with source locations, levels and document-local block IDs. Their text has no Markdown escapes. |
| data | Tables, table rows, JSON or JSON Lines records and drawing annotations. Merged cells have a top-left anchor and spans. |
| program | Formula inventory, static workflow inventory and code blocks. Null inventories were unavailable or unrequested. No program was run. Formulas stand here and in `layout` as the file stores them, with the folders of local files. |
| drawing | CAD definitions, objects, styles, layers, layouts, diagnostics and placed occurrences. The native model can include invisible entities and unused definitions. |
| media | Image type, dimensions, hash and source without the embedded image bytes |
| relations | Native block-to-heading, row-to-table and nested-table links |
| quality | Warnings, partial status and inventory flags |
| layout | Graph nodes and edges, including calls, controls, formulas, chart series, captions and cell dependencies |

Scope all IDs to the original digest and reader options. In the agent inventory, native block IDs start at `b1`, layout IDs at `g1` and packet IDs at `c1`. The underlying `DocumentGraph` prefixes block IDs with the file digest. Packet numbering also depends on the budget. The document's table IDs start at table:1. Nested native table indices and block intervals are zero-based. Row and column coordinates start at 1.

## A single chunk

Each `doctwill.chunk.v1` includes the source identity, category, kind, heading path, text, cited evidence and limitations. Select a category from `data`, `program`, `drawing`, `prose` and `media`, or omit it for the combined stream. For search, use `index_text` when available. Quote `text` and keep the evidence with each hit. A data chunk still carries its own relevant calculation evidence when available.

- A record includes the sheet, fields, original addresses and displayed or stored values. In physical mode, cell addresses stay in the structured fields so they do not compete with the business terms during retrieval.
- A JSON record carries its parsed value in `data`. A passage of several whole records carries them as a list, in order. A piece of a record too large for one passage carries no `data` and the limitation `partial record`.
- A worksheet row can include `program.formulas`. Inspect `expression`, `cached`, `inputs`, `dynamic` and `unresolved`. A range can lack individual values. The stored result can be stale. In `program` and in the text about a formula, a macro or a control a local file is named [without its folders](industry.md#paths-of-local-files); `data` has the cells as the sheet shows them. Use [ingestion](ingestion.md#formulas-of-a-worksheet) for descriptions of grouped calculations in words.
- With `include_workflows=True`, the graph can also give separate formula, procedure and control packets. A control's `program.nodes` follows resolved calls up to 16 nodes. Unresolved targets and unfinished traversal set `program.partial`. No macro runs.
- A CAD packet distinguishes geometry local to the definition from data transformed into drawing space. Follow occurrence parents to identify repeated instances. A radius under nonuniform scale can produce an ellipse. The raw radius is not a world-space measurement.
- A passage of a table cites the rows that it shows: `row` and `last_row` in its evidence, and `rows` within the table. See [passages of a table](tables.md#passages-of-a-table).
- A small table can share its passage with the text beside it. The packet is then that of the table, and each entry of `evidence` has the `kind` of its block and its `span` in the text. Several small tables can share one too: `data` is that of the first, and `data.further` lists the same for the others. Packets with IDs such as `c4.1` replace it where their citations need more room than one packet has, one for each table and each text. A packet that shows what OCR read in a picture has [`figures`](ingestion.md#one-policy-per-index).
- An irregular table can refer to a parent cell and carry range-addressed evidence. Where possible, the cell records make the association explicit without relying on pipe-table whitespace.

`max_size` bounds the compact JSON packet. It defaults to 4,096 characters and must be a whole number of at least 12. The passage text can use up to one third of that budget. Set `max_text_size` to a whole number of at least 4 to request a smaller limit. Pass a counting function as `measure` to change the units for both limits.

Wide records can split with their row identity and associated formulas. Check `limitations`, the program’s `partial` flag and the document warnings. If a citation and its primary text cannot fit together, the call can raise `ValueError`. Retry with a larger budget.

See [accuracy and independent checks](../benchmarks/accuracy/README.md) and [workbook and CAD details](industry.md).
