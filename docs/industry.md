# Retrieval from workbooks, drawings and structured documents

These features are in the local 0.2.0.dev1 preview. The published 0.1.0 packages predate them. See the [validation report](../benchmarks/domain/README.md) for measured coverage and errors.

## Choose the retrieval unit first

| Question | Start with | Keep in the evidence |
|---|---|---|
| Which lot was shipped from a plant? | A typed spreadsheet row, `pack_rows=False` | Sheet, order key, item, unit and quantity |
| Which value belongs to an irregular report line? | `sheet_mode="physical"` | Stored row, column letters and sheet, including blanks between regions |
| How does a workbook compute a value? | `include_workflows=True` and explicit relation traversal | Formula location, cached result, source cells and unresolved references |
| What does an article or patent claim specify? | A section-scoped text chunk | Title, number or claim ID where declared, original document and block source |
| What does this engineering callout refer to? | DXF insert or annotation | Layout, layer, entity handle, block and drawing units |

~~~python
from doctwill import read_layout

graph = read_layout("plant.xlsm", include_workflows=True, sheet_mode="tables")
chunks = graph.chunks(max_size=512, pack_rows=False)
for item in chunks:
    print(item.index, item.text, item.sources)

# After retrieval, pass the hit's index into the same list of chunks.
if chunks:
    evidence = graph.context(chunks, 0, max_size=1500, follow_links=2)
    print([c.text for c in evidence])
~~~

The default measure counts Unicode characters. For token budgets pass the same tokenizer length function as `measure` to both calls. Store the document digest, block IDs and source dictionaries with each chunk. Never join across tenants or file versions based on a shared name. The graph is local to one file. Following links uses a bounded breadth-first traversal, can cross sheets, and returns the original cited chunks. A reference into a grid selects intersecting rows where available. Large packed rows can include neighboring values. Use single-row chunks for cell lookups. Neighbor-only context remains the default.

### Excel and ERP

Install the Python utilities extra for the typed layout reader. Both XLSX and XLSM support the two views. Table mode infers headers and carries grouped labels on structured grids. Physical mode uses stored cell addresses from the native worksheet stream, with no assumption that a populated first row is a header. The first scan still inspects the workbook. Blank slots are implicit. Hidden rows, columns, sheets and values covered by merges are omitted. Physical rows can contain unrelated side-by-side regions. They are useful for finding a location, while financial or quantity checks still require the original cell and its formatting.

~~~python
import doctwill

doc = doctwill.load("plant.xlsm", include_formulas=True, include_workflows=True)
inventory = doc.metadata["workflows"]
print(inventory["vba"], inventory["partial"])
print(inventory["controls"], inventory["procedures"])
print(doc.warnings)
~~~

The CLI equivalent is `doctwill plant.xlsm --format json --include-formulas --include-workflows`. The native reader records visible sheet code names, named A1 ranges and their scope, DrawingML/VML macro bindings, procedure names, line ranges, candidate calls and literal Range/Cells references. It does not execute VBA, recalculate formulas, run legacy macro sheets, refresh external data, verify signatures or reconstruct Power Query or Power Pivot models. The static view is intentionally partial. It cannot establish the branch actually taken at runtime. A parsed project can still contain dynamic, indirect or ambiguous references. Some source projects are unreadable. A missing relationship for a hidden sheet may be excluded from a private in-memory copy with an incomplete warning. A missing visible sheet remains an error.

In the graph, inspect `depends_on`, `invokes`, `calls`, `read`, `write`, `reference` and `plots` links. Formula blocks separate cached outputs from dependencies. Check `dynamic_references` and `unresolved_references` on source row blocks. Named ranges resolve in the local sheet scope before workbook scope. No live Excel session is involved. Workflow inventory is opt-in because names and addresses can be sensitive. A workbook may contain hidden logic even when only visible cell values are indexed.

### Contracts, filings, research and engineering manuals

HTML and XHTML tables use the Rust grid renderer. The reader handles row groups, horizontal and vertical spans, nested tables and captions. A zero rowspan extends through its row group. Presentation wrappers keep their contents. Explicit multi-level column labels and continuing row labels can accompany range-addressed data. The reader does not run JavaScript or implement browser CSS layout. HTML mail bodies follow this path when the selected part is HTML.

XML supports section and claim boundaries, UBL-style line records with currency and unit attributes, table rows in HTML and CALS notation, and common superscript, subscript and fraction forms. External declarations are allowed without an entity resolver. Custom entity declarations remain disabled. This is a retrieval representation. It is not a legal interpretation, a taxonomy-aware XBRL processor, a full MathML renderer, or patent dependency analysis. Inline notation and whitespace can differ from the source. Use the original file for exact text and calculations.

### CAD

Text DXF supports TEXT, MTEXT, DIMENSION, TOLERANCE and INSERT/ATTRIB annotations. A block instance can keep its SKU and material together. Off or frozen layers and explicitly invisible attributes are skipped. Drawing units describe the document. A raw dimension value can differ from displayed text due to style, scale or an override. The reader keeps source handles and original layer and layout identities where present. It does not expand arbitrary block geometry, follow external references, calculate measurements, reproduce a drawing, or open binary DXF or DWG.
