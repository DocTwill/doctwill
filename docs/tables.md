# Tables and retrieval

A table has a source, dimensions, row blocks and merge geometry. For programmatic use, request the unescaped display values at each occupied cell. This option is off by default to keep large ordinary conversions light. Markdown, including HTML for spans, remains the reading view.

~~~python
import json
from pathlib import Path
import doctwill

doc = doctwill.load("report.xlsx", include_table_cells=True)
Path("report.json").write_text(json.dumps(doc.to_dict(), ensure_ascii=False), encoding="utf-8")
for table in doc.tables:
    print(table["source"], table["range"])
    for cell in table["cells"]:
        print(cell["row"], cell["column"], cell["rowspan"], cell["colspan"], cell["text"])
~~~

The equivalent CLI command is `doctwill report.xlsx --include-table-cells -f json`.

## Interpreting coordinates

- `row` and `column` start at 1 in the rendered table. A cell at row 4 and column 3 with `rowspan=2` and `colspan=2` occupies rows 4–5 and columns 3–4. Its value appears once, at the top left. Covered positions and unmerged empty cells do not have their own records.
- A spreadsheet table's `range` gives its worksheet bounds. Hidden rows and columns can change rendered coordinates. For original XLSX addresses use `metadata["worksheet_merges"]` when available or `read_workbook`. Blank template merges outside populated tables remain in worksheet metadata. A merge with a hidden origin is excluded from this visible view.
- A nested Word table has `parent_cell` with a zero-based `table_index` in the same document and one-based parent coordinates. The child table is emitted after its parent. Preserve the link when exporting to another format.
- Cell text is the displayed string. Use `read_workbook` for stored numeric precision, formula annotations and typed rows. Untrusted workbook formulas are never evaluated.

## Chunking choices

Use `read_layout(path).chunks(max_size=256, measure=token_count)` for a layout graph with references. Supply a tokenizer callable to count tokens. The default unit is a Unicode character. `split_table_text` handles saved Markdown via the caller's prose splitter. For supported merged grids both produce table-local labels such as `R4C3:R5C4=Under renovation`. A long value repeats its range on each fragment. Preserve the source and table identity with the chunk. Identical coordinates can occur in multiple tables.

PowerPoint uses shape metadata. PDF and Word use recognized table blocks. For XLSX and XLSM in the development source, the default layout graph uses the rendered grid when mixed-axis merges match a typed table origin and there are no hidden rows or columns. The separate streaming spreadsheet iterator targets typed records and column labels. It does not reconstruct irregular header matrices. For exact geometry use the cell records.

The Markdown splitter accepts the native flat HTML table syntax and pipe grids. Foreign markup and impossible budgets use the caller's prose path or signal an error. Structural comments are preserved in the original Markdown. A standalone location comment is attached to its following chunk when space permits and omitted from retrieval when it would create a marker-only chunk.

## Reproduce the merge checks

With the Python test dependencies, tiktoken and the gpt-4o tokenizer data available, run the following from the repository root. Use an empty output folder to generate new files. Files are reused on later runs.

~~~sh
python benchmarks/merged_tables.py dist/merged --count 250 --tag mixed-results
python benchmarks/merged_tables.py dist/merged --covered --count 100 --tag covered-results
~~~

The first command renders each seed as XLSX, DOCX, PPTX and a ruled PDF. The second inserts interior and trailing rows and columns fully covered by spans in the Office formats. PDF has no recoverable coordinate for an axis with no visible separating line. The tests check independent tilings, complete span sets, exact anchor labels, HTML reconstruction, layout references and the saved-text path. They cover clean, machine-generated grids. Borderless tables, photographs, partially erased borders and handwritten forms require their own evidence.

With the frozen [real-world corpus](../benchmarks/realworld/README.md), run `python benchmarks/realworld/merges.py` to compare the structured output with Office XML. This check audits merge geometry. It does not check the interpretation of cell contents or execute OCR.

For cross-engine results on dense tables, see the [five-format comparison](../benchmarks/engines/merged/README.md). DocTwill 0.1.0 retains rendered HTML spans when converting these Office files and ruled PDFs. When the input itself is HTML, this version extracts the text and loses the cell grid.

The [development reader](industry.md) preserves HTML input tables and supports physical worksheet rows. See the [post-development replay](../benchmarks/domain/README.md#file-coverage) for results separate from the 0.1.0 release.
