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
- A spreadsheet table's `range` gives its worksheet bounds. Hidden rows and columns can change rendered coordinates. For original XLSX addresses use `metadata["worksheet_merges"]` when available or `read_workbook`. Blank template merges outside populated tables remain in worksheet metadata. A merge that begins in a hidden row or column begins in this visible view where it begins to show, and so does its text, as on the screen. A merge that is hidden as a whole is excluded.
- A worksheet table ends at a blank row or an empty column, except where the cells show that it goes on. Empty rows and columns inside a table stay, so that positions lead to the cell. Tables beside each other keep their own first and last row. Rows and columns that nobody sees end no table: hidden ones, with data or without, and empty ones that are thinner than 6 points (8 pixels) together, which look like a line. They have no place in the table, except for a thin column that shows. Behind them another table begins only where names of its own stand above its values, or where the names of the table above come again. A line of words, such as a note, stays apart. Cells with spaces only, and formulas that return an empty text, count as empty.
- After one blank row a table goes on when the rows below fit its columns and bring no header of their own. They can begin with the title of a group, such as `Income` or `A. | Income`, that stands above the labels or reaches over the whole table. A title above the values names them and begins a new table. A header keeps its rows this way. Two blank rows end a table, unless nothing but the names of its columns stands above them.
- A table also ends without a blank row where the names of another one follow its values and a title stands above them, or the first column has the same name as before or none; or where the same names come again below another title or with another name at the left. Without any of these the rows stay in the table above. The names are words above several columns that have held only numbers so far. The titles right above them go along. A row with words in place of its values, such as `Ulm | n/a | closed`, and a header that every printed page repeats begin no table.
- Where a longer table stands beside short ones below each other, as on a dashboard, no row between the short ones is blank over the whole sheet. A new table then begins where names stand above numbers or dates again. Rows without such names stay with the table above them.
- Rows without a header of their own that stand further down can still go on with the columns of a header above, as the groups of a report do. They have its names where the nearest header above names each of their columns of values and the same kind of values stands below it. `header_table` then gives the position of the table with that header in `tables`.
- In Markdown and HTML tables the signs `&` and `<` stand bare, as in `R&D` and `p < 0.05`, unless a parser would take them for a reference or a tag: `&amp;copy` and `&lt;b>` keep the text `&copy` and `<b>`. An HTML parser gives the text of each cell back. A script that only cuts out everything between `<` and `>` can cut text as well.
- A cell with a hyperlink gives the text that it shows, in `load()` as in `ingest()`, and not the address. `read_workbook("report.xlsx").sheets[i].links` has the addresses of a worksheet by cell or range. `read_workbook` reads no ODS files.
- The headers and footers that a worksheet prints on each page are left out.
- After up to six empty columns a table goes on when a single column fills the same rows, or when values follow that only the labels on the left name. Columns with labels or numbers of their own start a table beside it.
- `headers` names the columns and `header_rows` gives the rows with these names, counted from 1. Titles, notes and pairs such as `Unit: t` above them are not names. Neither are sums, codes or the numbers of the columns, which can take up to three rows above the names. This needs at least three columns of numbers; numbers that count up over five or more columns are taken for a row of names. Where the names take several rows, they are joined from the outside in: `2024 / Net`, or `Weight / kg` with a row of units. Years, dates and counted hours are names when they stand above numbers. The rows are found by what the cells show, unless the file itself declares them, as HTML, Word and ODT can. `header_rows` is empty where no row of the table names the columns, for example in a list of labels and values whose labels end with a colon or have numbers beside them, or in minutes and glossaries, where at least half of the first row are whole sentences. A text that also fills a quarter or more of the cells below it in its column, two of them at least, is a value there, also with other numbers in it: a box to tick, the colon between a label and its text, the same unit in each row, `Room 12` below `Room 11`. A row with more of these than of names above numbers is a row of the table. It still names the columns where more than half of its texts stand out from those below them, as in a long table whose rows all end with `Edit`: such a text is shorter or longer than each of them, or does not come again where most of them do. Merged cells tell more. Where the name at the left is merged down beside a group of columns, the names end with its last row, also if the file declares fewer rows or if that row holds numbers: `Loss at a distance of | 2 | 4 | 8`. A row in which the label of the rows below begins, merged down at the left, names no columns unless others of its texts stand above numbers. In a form, where most rows are cut in other places than the first one, nothing names the columns. `headers` then repeats the first row with several cells, unless the names come from a table above (see `header_table`). In a table with merged cells, which `load()` writes as HTML, the rows of `header_rows` have `<th>` cells, and so have titles over the whole width right above them. All other cells are `<td>`, unless the file itself calls them a header. A PDF table without any names keeps `<th>` in its first row.
- An XLS worksheet follows the same rules, with the number formats, fonts and hidden rows and columns of its records. Numbers and dates in files from before Excel 5 show without their format. A short cell record produces a warning naming its sheet. The other values remain available.
- A cut XLSX or XLSM worksheet can retain complete cells, even in its last readable row. [Package recovery](ingestion.md#route-by-outcome) gives `ingest()` a `partial` status and a warning naming the damaged directory or part. With `read_workbook()`, check `Workbook.incomplete` and `Workbook.warnings`.
- Rows and cells that an XLSX or XLSM file does not state in their order go to their places. If it states a cell twice, the last one counts, and a warning tells how many were ignored. Such a sheet can have up to 1,048,576 cells. If it does not fit into `max_archive_bytes`, all its rows are left out. `read_workbook` and `read_layout` refuse a file with such rows.
- An ODS sheet follows the same rules. A cell divided into a table of its own stays one cell, with a line for each of its rows.
- A CSV or TSV file is one table. After an empty line another one begins only if the rows below repeat the names of the columns above, or if they start with other names above two or more columns of numbers. Below a title, or in a table of another width, one such column is enough. A title above such names stays with them. The first line of the file always belongs to its first table. `metadata["row_count"]` counts the rows of all tables.
- A Markdown file keeps its tables as the author wrote them, with or without bars at the ends of a row.
- In a plain text file, a table that is drawn with signs becomes a table: in a frame such as `+---+---+`, also of the signs that consoles use, between lines such as `====  ====`, above and below `---+---`, or below names that are underlined column by column, such as `----  ----`. Every line has to keep to the columns. A drawing with cells that take several columns or rows stays text, and so do columns that only blanks part. A cell that goes on in the lines below is one cell.
- ODT and ODP tables have spans, repeated rows and columns, and the header rows that the file declares. Hidden rows, columns, sections and slides do not show.
- A table in a cell of another table has `parent_cell` with a zero-based `table_index` in the same document and one-based parent coordinates. The child table is emitted after its parent. Preserve the link when exporting to another format. Its passages say where it stands: `North › Bergen › Trade` for the labels at the left in the same row and the name of the column. A name is given where the outer table has at least three; an outer table with a single row only lays out the page and gives nothing.
- `text` is the displayed string. A cell of a worksheet or a chart also has a `value` where the file stores a number, a date or a time that the text writes another way: `0.125` for `12.5%`, `1234.5678` for `1,234.57`, `2022-11-03` for `03/11/2022`. It is a string of plain digits or in ISO 8601 order, with up to fifteen digits as in Excel's formula bar. A value that its format hides or replaces by words has none. Neither the reading text nor the index text contains it. Use `read_workbook` for the full stored precision, formula annotations and typed rows. Untrusted workbook formulas are never evaluated.
- Dates show in the format of their cell. The names of months and weekdays come in English, and years in the common era, whatever the language of the format. Where the file does not prove how a date looks, it shows in ISO 8601 order, as in `2024-01-15`: under the short date of Excel, which follows the country of the reader, and under a format with an era or with letters that are no code, such as `TT.MM.JJJJ`.
- A negative number that only colour marks on the sheet keeps its minus, because colour does not reach the text. A format whose negative section marks the sign itself, with a minus, brackets or other words or symbols than the section of positive numbers (`100.00 Cr`, `▼5.0%`), shows as written.

For XLSX and XLSM, [worksheet formula packets](ingestion.md#formulas-of-a-worksheet) explain calculations. Row packets keep the visible values, including cached results. A cached result can be missing or out of date.

## Charts

A chart in XLSX, XLSM, PPTX or DOCX becomes a table of the values that the file stores for it, with a row for each category and a column for each series. Series with other categories, or drawn along another axis, get a table of their own. Scatter and bubble charts whose series have their own x values get a row for each point instead.

- A value has the text that its number format in the chart gives, such as `12.3%` or `1,250`. Without a format it has at most fifteen digits, as in Office. All values of a series stay plain numbers where the format would move one of them by more than a hundredth of the largest one, as `0%` does with shares of a few percent. The cells of the table keep the stored number as their `value` where the text writes it another way. A column such as `Margin (label)` follows when the chart prints something else at its points, for example a typed remark or another number format. Dates on a category axis use the format of the axis. Full dates replace it when it would merge points.
- A series without a name is called `Series1`, `Series2` and so on by its place in the file, and points without categories are numbered from 1. The title of an axis names the column of its labels. A title of more than 255 characters stands in the text above the table instead.
- A worksheet chart follows the cells and text boxes of its sheet under a heading with its title. The next line names the drawing, its cells, its alternative text, the value axes and the source ranges. Visible chartsheets follow the worksheets and count as sheets. In documents and presentations, a caption and the table stand where the chart is drawn.
- Above 1,000 chart rows the reader drops categories without values first. If more than 1,000 rows remain, the table keeps the first and last 500 and indicates the gap. For more worksheet chart data, use `read_workbook`.
- `metadata["charts"]` lists the kind, title and source of every chart, the positions of its tables in `tables`, and its series with ranges and point counts. Of another workbook that a range names, [the folders stay out](industry.md#paths-of-local-files). A chart that the file draws several times is listed each time, with its series only the first time.
- Nothing is recalculated, and linked workbooks are never opened. Charts on hidden sheets and slides or in hidden frames, filtered series and percentages that Office computes while drawing are left out.
- When a chart plots only visible cells (`plotVisOnly`), the reader excludes points on hidden or filtered rows and hidden columns. A series with no visible points drops out. Turning the setting off keeps hidden points. When the setting is absent, the default is visible cells only, with an exception for Office 2007.
- This check needs a source range with a matching point count. It also works with supported embedded workbooks, including XLS and XLSB. Named sources, external links, missing workbooks and newer chart types such as waterfall or treemap can leave cached points in place. When a required embedded workbook or sheet is present but unreadable, the reader withholds the affected points and warns.
- A damaged chart part is reported in the warnings. A workbook then leaves the chart out, and documents and presentations keep a plain list of its values.

## Text boxes and controls of a worksheet

Text in objects above the cells of an XLS, XLSX or XLSM worksheet belongs to that sheet. It follows the tables of the sheet as paragraphs, from top to bottom, and the source of each paragraph is the cell under the upper left corner of its object.

- Read are text boxes and other shapes with text, also in groups, and the captions of buttons, check boxes, option buttons, group boxes and labels, including form controls and, for XLSX and XLSM, ActiveX controls. A text that comes from a cell reads as the file stores it, also when that cell is hidden, because the sheet shows it.
- Not read are what a person typed or chose in an ActiveX box or list, the caption of an ActiveX control that is not part of Microsoft Forms and does not name it in the file, slicers, SmartArt, and the bullets and automatic numbers of paragraphs.
- What the author hid stays out, by [the rules for pictures](ingestion.md#route-by-outcome): the object itself, its group, or all rows or all columns under an object that moves and sizes with its cells. A workbook can also hide all its objects at once.
- In Excel 97–2003 XLS files the reader uses stored drawing text and captions, WordArt and author descriptions. A distinct description precedes the caption with the label `Alt text:`. A group shares its outer anchor. A box in a chart uses the chart’s cell or, on a separate chart sheet, the sheet name. Password fields stay hidden. A damaged drawing can cost its own text and a warning.
- Notes and comments of cells are read separately. In XLS files `load()` and `ingest()` give those of visible cells. In XLSX and XLSM files `ingest()` gives them and `load()` only counts them, and in ODS files both only count them, in `metadata["hidden_content"]`.
- For XLSX and XLSM, use `load(path, include_workflows=True)` to inspect macro bindings in `metadata["workflows"]["controls"]`. In `ingest()`, a resolved button can appear in its procedure's passage.
- A part that cannot be read costs its texts and a warning, and the rest of the workbook is read.

`load()`, `convert()` and `ingest()` read visible object text. The worksheet graphs of `read_layout()` and `read_agent()` can include macro-bound controls with `include_workflows=True`. Use the document text for other captions.

## Passages of a table

`Document.passages()` fills each passage with whole rows and repeats what a reader of that passage alone would miss. `ingest()` and `read_agent()` do the same in every format except XLSX and XLSM, which have readers of their own. `read_layout()` also has its own readers for PPTX, DOCX and PDF:

- what stands above the table: its caption, a title in a small table directly above it, or the place in a drawing. In `ingest()` each part of a large table without a caption has the short line right above it too, such as `**Valves in 2019**`,
- the names of the columns, in one line with ` | ` between them, as in `Region | 2024 / Net`, also where only a table further up on the sheet, or the part of the table on an earlier page of a PDF, has them,
- the title of the rows, a cell as wide as the table such as `| Northern depots |`, and all titles where up to three follow each other,
- the last row above that holds nothing but a label, such as `| Europe |`, and the last label at the left for rows that leave it out. In a table that has such titles, an empty cell behind the label tells the two apart: `| Europe |  |`. A row of numbers without a label is a sum and gets none,
- the whole last row with a label at the left, instead of the label alone, for rows that have a value where this row has none, as answers below their question: `| 2. | Who counts the ropes? |`. It takes at most a quarter of the passage.

A passage does not end with a title or a label whose rows come in the next one, and a row goes with the rows below it that leave out its label. Where these have no room left, the next passage begins with it, if what moves there is at most a quarter of a passage. A longer group is cut, and what names its rows is repeated.

Where nothing names the columns, no row is repeated as if it did. A packet tells the rows with the names in `data.header_rows`. The list is empty where the table has none, and `data.header_table` then gives the table that names its columns, if there is one: `table:1` is the first of `load().tables`. A table that a PDF page shows only in its text is no entry there. Its packet has `data.header_rows` too, counted in the lines of the table without the rule. The text of a page does not tell how many columns a name reaches over. In such a table a name stands above others only where it can belong to no other column, as `2024` in `2024 / Net | 2024 / Gross | 2023 / Net | 2023 / Gross`. Otherwise its row is a line of its own above the names.

The names take at most half of a passage. The columns of a wider table go into several passages, each with the first columns that tell the rows apart: the key and its name, and more where rows are still the same without them. A row has no line where those columns are empty, or where all of its cells there go on from the row above. In `ingest()` the names also take at most half of a search unit, which has 384 tokens. A passage of a very wide table gives its columns in groups there: the same rows once for each group, one group below the other with an empty line between them, each below its own names and behind the columns that tell the rows apart. A row that has no room in a passage below the titles and the names is written as `name: value` lines below the titles and its label. In a table without names it is cut, and each part has the titles above it. No passage shows the names of the columns alone. The text of a merged cell is in each of its rows and columns, as in `| Rod | sold out | sold out | 0.3 |`, and once in the index text. An amount that is merged over several columns is one amount and must not look like several: behind the first of its columns an arrow stands before it, as in `| Slab | 0.5 | ←0.5 | 0.3 |`. A column in which no text begins is left out. Some merged texts stand once: one of more than 120 characters, one that is alone in its row, and every text over several columns in a table that would more than double by repeating them, such as a form drawn on a fine grid. The other places of such a cell hold an arrow alone: `←` says that the cell at the left reaches here, and `↑` that the one above does, as in `| Checked by Berg | ← | ← |`. An empty cell there is one without a text. Where a passage repeats a label at the left or a whole row above its rows, one arrow at the end stands for all of them. The index text has none of these arrows. A row that is as wide as the table, `| Northern depots |`, needs none, and a table in which every row has the same number of cells, with only their borders at other places, has none. The first row of a passage shows the start of a long text from above. A title, a label or a name of more than 120 characters is shortened where a passage repeats it. `block_ids` name the rows that a passage shows. The lines that it only repeats are not among them.

For a table in the native reader, a packet of `ingest()` can begin with a sheet name or heading. Its evidence uses `row` and `last_row` for the source range and `data.rows` for the range within the table. When space permits, a complete table or one with merged cells can also carry `data.cells`. A passage that shows only some columns of a wide table carries the cells of these columns. [XLSX and XLSM passages](ingestion.md#worksheets) cite worksheet ranges and cell addresses directly.

## Chunking choices

Use `read_layout(path).chunks(max_size=256, measure=token_count)` for a layout graph with references. Supply a tokenizer callable to count tokens. The default unit is a Unicode character. `split_table_text` handles saved Markdown via the caller's prose splitter. For merged grids it produces table-local labels such as `R4C3:R5C4=Under renovation`, and so does the layout graph of a Word, PDF or XLSX file. Below rows of `<th>` cells each value has the names of its columns before it: `Sales / 2024 R3C3=101`. `index_text()` leaves them out, because no question asks for them: `Load R3C2=44` reads `Load 44` there. The passages of `ingest()` have no such labels. There `data.rows` and `data.cells` tell the place of a value. A long value repeats its range on each fragment. A cell as wide as the table is the title of the rows below it. A passage, a search unit or an excerpt that begins below such titles repeats them once, at its start and with their addresses, as in `R18C1:R18C5=Northern depots`. Inside, a title stands only where the table has it. Preserve the source and table identity with the chunk. Identical coordinates can occur in multiple tables.

A numbered caption of a PDF table, such as `Table 3. Stocks in tonnes`, stands above each passage of the table on its page and in each of its search units there; the passages of later pages often lack it. The reader takes it from directly above the table, or from directly below in a document that prints most of its captions there.

PowerPoint uses shape metadata. PDF and Word use recognized table blocks. For XLSX and XLSM, the default layout graph uses the rendered grid when mixed-axis merges match a typed table origin and there are no hidden rows or columns. The separate streaming spreadsheet iterator targets typed records and column labels. It does not reconstruct irregular header matrices. For exact geometry use the cell records.

The Markdown splitter accepts the native flat HTML table syntax and pipe grids. Foreign markup and impossible budgets use the caller's prose path or signal an error. A line break in a cell of such an HTML table is `<br>` and a space, so that words stay apart when a reader only drops the tags. Structural comments are preserved in the original Markdown. A standalone location comment is attached to its following chunk when space permits and omitted from retrieval when it would create a marker-only chunk.

## Tables on one PDF page

When several names and their amounts line up inside one ruled row, `load()` can give each record its own row. Where a table has upright lines, a frame and a line below its header, but none between its rows, the order in which the page paints the texts tells the rows, and a text that wraps stays in its cell. Painted one column at a time, at least six names below each other in the first column do.
It can join adjacent parts of a table when the lower part starts with data in the same columns.
For grouped headings, `load()` marks the column names below the group as `<th>` cells and `ingest()` repeats both names in later search units.

In a table without lines, a row that lacks a value has an empty cell in that column, and the header belongs to its rows also where it has no name for the first column. A row that the page paints in two passes, its values first and then the name before them, stays one row. Digits and signs that the file sets more than the size of their font apart are cells of their own: `00040091` over eight columns is eight values. Letters are cells from two sizes on, because a heading can be spaced as widely as that, and a Chinese, Japanese or Korean label that is spread over the width of its cell stays one word: `現金股利`. Where a producer paints several values of a row at once, with blanks between them, each value stands in the column that the other rows show. Words that have no more than one blank between them in every row are one column: `Group 1`, `Group 2` and `Group 3` below each other are three labels, not a column of words and a column of numbers. Lines of text, such as those of an address, are no table where their blanks stand below each other.

In a tagged PDF the tags give the rows and cells of a table:

- A cell with `/RowSpan` or `/ColSpan` takes these rows and columns, and the table is HTML like every other table with merged cells. Spans that do not agree with the rows are ignored. Where a writer leaves empty cells out of the tags, the place of the others on the page tells their columns.
- Columns without any text are left out when the whole table stands on one page.
- A table of one column is a frame around text. Its text reads as paragraphs, and a table inside the frame is a table of its own.

A title that a page prints in the first rows of a table, right above the names of its columns, stands above the table as its caption. The table then begins with the names. In a table with merged cells, titles over the whole width stay in the table, and the names below them are `<th>` cells too, as in every other format. Each passage and search unit of such a table has both, the title and the names.

A page that is stored turned, with `/Rotate` for the viewer, is read like any other. Words that run up or down the page do not form rows and columns with the others, unless lines around them draw the cells.

## Tables over several PDF pages

Each page of a PDF keeps its own table with its own row numbers. When a table goes on over a page break, `read_layout` adds a `continues` relation from the first block of the later part to the last block of the earlier part. With `graph_aided=True`, a passage of the later part carries the caption and the header of the table in `context_nodes`, next to the block and page they come from. Nothing is copied into the text. Where the earlier part has a Markdown header, the context node also carries `names`, its line of column names as the text writes it; the [search units](ingestion.md#search-units) of rows that name no columns of their own repeat that line.

~~~python
import doctwill

doc = doctwill.load("report.pdf")
for part in doc.metadata.get("table_parts", []):
    print(part["previous"], part["page"], part["signal"], part["caption"], part["header"])
~~~

| `signal` | What the two pages show |
|---|---|
| `numbered_caption` | The same table number, with "continued" on the later page. |
| `continued_notice` | "Continued" without a number, with agreeing columns, borders or header. |
| `split_frame` | Cells that the file draws at full height on both pages and that the page edge cuts. |
| `tagged_table` | One table element of a tagged PDF that holds the rows on both sides of the break. |
| `repeated_header` | The header again above rows with the same columns, and no new title. |
| `aligned_columns` | At least three equal columns that run to the end of one page and from the top of the next, no new title, and cells that do not read like running text. |

- Every entry has at least two independent reasons, listed in `evidence`. A new number or a new title between the rows prevents a link. A missing link is possible where none of these reasons is visible, and where long names beside numbers look like running text. A link too many is possible where another table with the same columns begins on the next page without a title, or where an index goes on; such a table keeps its own header only where it prints it in bold.
- "Table" and "continued" are known in English, German, French, Spanish, Portuguese, Chinese and Japanese. In other languages the rows themselves have to show that a table goes on, and an unknown notice above a repeated header counts as a new title.
- `header` gives the names of the columns and `header_page` the page that prints them. `inherited` is true when that is an earlier page than the part itself. All three are empty when nothing sets the first row of the table apart from the others, such as bold type, a line below it, words above numbers, or the same row again on the next page. A later part that prints other names in bold above rows that are not keeps them as its own `header`, as where a new table with the same columns begins on the next page without a title.
- A part marked `inherited` prints no bold names of its own, so its first row counts as data, which the Markdown of `load()` shows in the place of a header. The passages of `ingest()`, `convert(to="chunks")`, `read_layout()` and `read_agent()` name the columns of such a part with the header of the part that heads the table, the nearest part before it with a header of its own, also the cells of a merged table, and count all its rows as data, when both parts have as many columns. They do the same for a later part without this mark in which no row reads like names. These passages do not quote the part's block as it stands, so their `evidence` carries no spans. A new table that the reader links by mistake (see above) and whose names are not bold takes the earlier names in the same way, and its own names stand as its first row of data.
- The tags of a table hold its header once. When a later page prints it again, the part on that page begins with it, so it names its columns itself.
- `previous_box` and `box` give the place of both parts in points from the top left corner of their pages. `last_rows` and `first_rows` quote the rows next to the break, with `|` between cells and `/` between lines.
- The `continues` relation repeats `signal`, `evidence`, `caption`, `header`, `header_page` and, where true, `inherited`.
- Ruled grids with equal borders are also listed in `table_continuations`. The later grid takes over the header there, and its relation has the signal `ruled_columns`.
- A relation without `evidence` comes from these grids alone, or from the same number and "continued" in the text of both pages.

## Captions in PDF files

The caption of a numbered table or figure is one block, also where a change of the font inside a line, a second column or a table beside it divides the text of the page. `block_boxes` holds the box of its printed lines, and `reflowed_pages` lists each page whose text was rearranged for this.

- The reader reorders caption fragments only when it can identify the words and preserve link targets. Deliberate breaks, such as a number, title and period on separate lines, can remain.
- A word that the end of a line divides is joined in captions as in the rest of the text of a PDF (see [ingestion](ingestion.md)): the hyphen stays in `web-servers` when the file writes `web-server` inside a line, and in `left- and right-hand`; it goes in `accord-ing`.

## Reproduce the merge checks

From the repository root, run these commands with the Python test dependencies, tiktoken and the gpt-4o tokenizer data available. Use an empty output folder to generate new files. Files are reused on later runs.

~~~sh
python benchmarks/merged_tables.py dist/merged --count 250 --tag mixed-results
python benchmarks/merged_tables.py dist/merged --covered --count 100 --tag covered-results
~~~

The first command renders each seed as XLSX, DOCX, PPTX and a ruled PDF. The second inserts interior and trailing rows and columns fully covered by spans in the Office formats. PDF has no recoverable coordinate for an axis with no visible separating line. The tests check independent tilings, complete span sets, exact anchor labels, HTML reconstruction, layout references and the saved-text path. They cover clean, machine-generated grids. Borderless tables, photographs, partially erased borders and handwritten forms require their own evidence.

Set `CORPUS` to a directory with a manifest and a `files/` subdirectory, as described in the real-world benchmark. Run `python benchmarks/realworld/merges.py` to compare merge geometry with the Office XML. The script writes an `office-<version>.json` report under that directory. [Real-world benchmark](../benchmarks/realworld/README.md)

See the [dense table study](../benchmarks/engines/merged/README.md) and [file coverage](../benchmarks/domain/README.md#file-coverage) for the tested formats and limitations.
