# Ingestion for a vector index

`doctwill.convert(path, to="chunks")` gives each passage as a plain dictionary. Embed each `embed[i]["text"]` and keep its `layer`. Show `text` to the model and cite it with `cite`. These examples run with `pip install doctwill` and need no Python extras.

~~~python
import doctwill

for item in doctwill.convert_all("incoming", to="chunks"):
    if item.status != "ok":
        print(item.path, item.status, item.warnings)
    for chunk in item.output or []:
        for entry in chunk["embed"]:
            print(chunk["id"], entry["layer"], entry["text"][:60])  # give this to the encoder
        print(chunk["cite"], chunk["text"][:60])  # give this to the model
~~~

`convert` and `ingest` use the same passage and [search unit](#search-units) rules. Set `size` on `convert` or `chunk_size` on `ingest`. The default `embed` entries carry the same texts and spans as `packet.units`. The dictionary in `chunk["packet"]` contains the evidence fields. See [conversion](convert.md) for output options and warnings.

## Advanced: evidence packets with `ingest`

~~~python
from doctwill import ingest

for doc in ingest("incoming"):
    if doc.status != "ok":
        print(doc.path, doc.status, doc.warnings)
    for passage, packet in doc.records():
        print(doc.sha256, packet["id"], passage[:80])
~~~

For one vector per packet, embed the passage from `records()`. For more specific hits, use [search units](#search-units). Persist the packet, member path, status and warnings with the hit. Preserve the outer source identifier, access controls and a version of your indexing policy separately. A packet ID is local to its document and chunking policy. Two files can have the same bytes under different paths and permissions.

The input can be a path, bytes, a binary file, a directory, a ZIP, TAR, TGZ or TAR.GZ archive, or an iterable of individual inputs. A single document is read on the caller. Collections yield in input order. By default they use four native readers, or one when you supply a recognizer object or video callback. Archive members stay in memory and nested archives are never expanded. Use the lower-level row reader for streaming exports of very large tables.

For macro workbooks, `include_macro_source=True` adds the VBA source of each macro behind its description. It is off by default because [source code can hold secrets](industry.md#the-source-code-of-macros).

`math="latex"` writes the [formulas of a PDF](formulas.md) as LaTeX in the passages, where the reader is sure of them.

`limits` changes the [reading limits](loaders.md#loader-options) by their names, for example `limits={"max_blocks": 3_000_000}`.

`extract_images=True` gives [the pictures of each document](ocr.md#pictures-without-ocr) in `doc.images`, for a reader of your own. A passage names those that stand in it in `packet["images"]`. `readings={id: text}` puts what you have read in them into the passages.

`workers` accepts 1 through 64. Use one for an OCR callback that requires serial access. `max_batch_bytes` defaults to 256 MiB for active inputs and queued results including workbook packets. Python builds layouts and evidence in delivery order. See [batch memory and closing](loaders.md#reading-many-files) for what can exceed this budget and how to stop early.

## Text to embed and text to cite

`records()` yields pairs of index text and evidence packet. The first string corresponds to the `content` layer. Use `packet["text"]` for quotations and numeric lookups. Index text can omit table rules, empty cells, heading signs, emphasis marks and plain amounts. It writes raised and lowered text as people type it: `m2`, `CO2`, and `10^3` or `1,234^2` behind a number. It can also add a title, heading or field label to make a passage easier to find.

For a worksheet, `packet.model_text` adds the cell coordinates and short external destinations that fit after the cited text. They take up to a quarter of the token budget. URLs with login information, control characters or more than 2,048 characters stay out of this view. This keeps the values, offsets and search units unchanged. Check `packet["links"]` for complete linked cells or resolve each zero-based `packet["link_refs"]` entry in `doc.metadata["links"]`. If even the references exceed the packet budget, look them up by packet ID in `doc.metadata["packet_link_refs"]`. Addresses are data from the source file. DocTwill never opens them.

`packet["text"]` and every excerpt hold the words of the file: `<Company>` and `a*b*c`, not `\<Company>` and `a\*b\*c`. Only the Markdown output has escapes. Marks that carry meaning stay, such as heading signs, emphasis, links and the bars between table cells. The line above a text gives the whole path of its heading with the signs of the last one, such as `## Yards › Depots`. In a table row, `<br>` is a line break inside a cell, and a bar inside a cell is written `\|` so that the row keeps its columns. A star that touches a mark of emphasis keeps its backslash as well. Passages from a Markdown or text file are the author’s own lines, but a title of a text file has heading signs, and a [table drawn with signs](tables.md) has the bars of Markdown. A long table of such a file gives several passages, and each repeats the names of its columns. Spans count characters of this text.

~~~python
from doctwill import index_text

table = "| Part | Load | Price |\n| --- | ---: | ---: |\n| A-12/3 | **-5 kN** | 1,200.50 |"
assert index_text(table) == "Part  Load  Price\nA-12/3  -5 kN"
command = "cat a.log | sort | uniq -c"
assert index_text(command) == command
~~~

- Plain amounts in table cells can be omitted from search text, including their signs, currencies and percentages. Years, dates, codes, measurements and whole numbers at the start of a row normally remain. An order or part number in another position can look like an amount.
- When two short tables in a document would have the same index text despite different amounts, `packet.units` can give each row its own vector input with the amounts and column names. This requires regular rows with a header and a single source block. If the extra index text across all such tables would exceed the larger of 4,096 tokens and the document’s original search index, all of them keep their compact form. The whole-passage index from `records()` stays unchanged.
- In a long table, groups of rows that would share one index text can keep their displayed amounts so each group has a searchable span. Identical copies can still share a single search result.
- For a keyword search over numbers and codes, use `packet["text"]`.
- Quote and verify answers against the passage and its source.
- Code and program expressions keep their original syntax. When a packet does not identify its kind, the index avoids treating arbitrary text as table markup.
- Link labels and picture descriptions remain searchable, and so does the title of a link where it says more than the label. The address goes, also one on the same site such as `/news` or `../index.html`. It stays when it is the only label, and so does the target of a link inside the file (`#part`). Fenced code retains its original links. The passage itself keeps every address, and it is cut before a link and not inside it, unless the link takes most of a passage.
- A repeated line at a page edge can be a running header or footer. The index can drop it from the heading path while the passage preserves it. This requires a pattern on at least three pages. Section numbers and repeating text within a page can still be headings.
- JSON uses paths and indented `key: value` lines for search. JSON Lines records omit the path. Whole records also have parsed data. A fragment that does not represent a complete record can lack it.
- The packet can carry `index_text` when there is room. Use `records()` for the index view even when that field is absent.
- Each entry of `Document.passages()` has both texts too. There the index text also starts with the heading path if that fits within the same limit. Call `index_text()` for prose and tables from any other source.
- The index can add the document title when it is supported by the opening text, absent from the passage and short enough to fit. A heading can supply the title when metadata cannot. A title that is the name of a file is given without its ending and without the name of the program that printed it, such as `Microsoft Word - `. In an ODT or RTF file without a heading, up to three short lines at the top supply it, as in `Pump Forum` above `Minutes of 26 January 2022`. A sentence, a table, a list or a label such as `Location:` ends them, but a line such as `Meeting date: 3 May 2023` still belongs to them. Look for `packet["document"]["title"]`.
- When `metadata["cad_lettering"]` is `capitals`, the index lowercases uppercase words from the drawing, including annotations and table text. Codes containing digits, single letters, mixed-case words and generated headings keep their spelling. Evidence text retains the original case.
- A change of index text changes the vectors. Embed an existing index again instead of mixing both.
- Compare passage and index text on representative searches before choosing a view.

## Search units

A packet can have several search units. Each unit supplies up to `doctwill.layers.UNIT` (384) ordinary o200k tokens of index text, an excerpt for the model and citations into the packet. The signs of headings (`##`) stand in the excerpt and not in the index text. They are not counted, so that an excerpt made of headings alone can hold more tokens.

~~~python
from doctwill import ingest

for doc in ingest("incoming"):
    for packet in doc.chunks:
        for unit in packet.units:
            # Store the packet ID, span and excerpt with the vector for unit["text"].
            start, end = unit["span"]
            print(packet["id"], unit["id"], start, end, unit["source_ids"], unit["text"][:60])
            # A hit gives the model unit["excerpt"]: the names above its stretch, then the stretch, which holds
            # the unit's span and the lines around it. Cite the excerpt by unit["excerpt_source_ids"].
            given_start, given_end = unit["excerpt_span"]
            assert unit["excerpt"][unit["lead"] :] == packet["text"][given_start:given_end]
~~~

When several hits on one packet overlap, merge the excerpts before passing them to the model. This example expects hits from one document. Group hits by document first when searching across documents, since packet IDs such as `c1` are local to a document.

~~~python
def handed(hits):
    """Join overlapping excerpts of one document, preserving the first hit order per packet."""
    found = {}
    for packet, unit in hits:
        found.setdefault(packet["id"], (packet, []))[1].append(unit)
    texts = []
    for packet, units in found.values():
        joined = []
        for unit in sorted(units, key=lambda u: u["excerpt_span"]):
            start, end = unit["excerpt_span"]
            if joined and start <= joined[-1][1]:
                joined[-1][1] = max(joined[-1][1], end)
                joined[-1][3] += unit["excerpt_source_ids"]
            else:
                joined.append([start, end, unit["excerpt"][: unit["lead"]], list(unit["excerpt_source_ids"])])
        order = [e["id"] for e in packet.get("evidence", ())]
        for a, b, names, cited in joined:
            texts.append((names + packet["text"][a:b], [key for key in order if key in cited]))
    return texts
~~~

- Embed `unit["text"]`. Its `span` gives the matching portion of `packet["text"]` as zero-based character offsets, end excluded. `source_ids` cites the supporting blocks.
- For a model, use `excerpt`. It can include surrounding lines from the packet, up to about one unit of context, and it is the whole passage where that fits. `lead` counts the characters added at the front, such as a heading or column names. The rest is the slice given by `excerpt_span`. Cite `excerpt_source_ids` because the wider slice can touch additional blocks.
- To give the model more, take more hits, not longer ones: five excerpts instead of three.
- A small table and the short text beside it are one unit where an excerpt holds both, and so are several small tables of one passage, so that the second hit tells something new. The slides of a deck stay units apart, and so does a part that fills half a unit by itself. Two units of a short passage can then have the same excerpt. Take the next hit in place of an excerpt that the model has already.
- If the reader can place every cited block in the passage, `evidence` includes spans. Otherwise a unit can cite all the packet’s blocks. The added names do not have their own offsets in the original file.
- When two excerpts of one packet overlap or touch, join their slices by `excerpt_span`. The example accepts hits from a single document. For several documents, group by source identity, digest and packet ID first.
- A unit stays on one slide, and the speaker notes of a slide are a unit apart. In a longer passage a table and the text beside it are units apart too, unless the text has only a few words. On other inputs, a unit can span pages. Breaks favor complete blocks, rows or lines. No unit ends with the title of what follows it, not even one that the file does not mark as a heading: a short line in bold, or one that ends with a colon. Longer lines can split: a paragraph where a sentence ends, if one ends in the second half of the unit, and a row of a table between its cells; each part of a row has the names of its own columns and the cells at the left that say which row it is. Repeated context uses up to 192 tokens, favoring column names over headings and headings over the document title. Column names that need more room are shortened: `…` stands for the words that a name shares with the one before it, or for the end of a long name. Where a table has too many columns even for that, each of its rows is cut like a long one. A unit that starts inside a group of table rows repeats the title above the group, or the label that only its first row has, or all of that row where the others have values below none of its cells, as answers have below their question. A group that fits into a unit starts a new one, where the unit before it is at least half full.
- `packet["contents"]` gives the stretches of the passage's `text` that are a table of contents, a list of figures or tables or the index of a book, as `[start, end)` each. Where such a list fills a unit, it stands in units apart from the text around it, and these units have `contents` set to `True`. Other units have no such key. A shorter list, or the last few lines of a long one, stay in the unit of the text beside them. A list names every topic and says nothing about any of them, so a search for a topic can find it before the section itself. Rank these units last, or leave them out with `[u for u in packet.units if not u.get("contents")]`, unless a question asks where something stands. A name above the entries tells such a list, such as "Contents" or "Index" in many languages, or titles that stand again further down in the same order, or twenty entries whose pages keep their order. Prices and results are not taken for one. Nor is a short list of contents without a name whose titles stand nowhere else, or one that the file holds as a table.
- For a short passage the unit is usually its `content` layer. Longer passages use `detail` layers. `layered_records()` supplies those layers without the excerpt fields. Persist `packet.units` as well if you need the exact excerpts later.

## One policy per index

- The default `chunk_size` is 4,096 ordinary o200k tokens counted locally. Use an integer of at least 4. A smaller value raises `ValueError`. Leave room for any prefixes your application adds. Other tokenizers can disagree.
- `ocr` and `video` default to `None`. Enable [OCR](ocr.md) or [recording analysis](video.md) independently. Hosted providers receive selected media. Ingestion itself creates no embeddings, performs no search and executes no workbook code.

Short neighboring passages can join across pages, slides or sections while they fit. Each slide begins with its title, also where the slide before has the same one, and an empty line stands between two slides. A title goes with the text or the table that it announces, so a passage begins with it and does not end with it. Timed statements stay separate. Consecutive JSON records can share a passage. A large value can split across passages. Preserve the paths and source ranges when storing the pieces.

A table or chart smaller than one search unit shares its passage with the text beside it, which often says what it shows, for which time and in which unit. It takes whole paragraphs, the nearest ones above and below it in turn, while the passage fits in one search unit. An empty line ends the rows, as in Markdown. Text of another section or slide joins only when all of it fits. A few words that are left between two tables join the table below them, whatever its size. The packet keeps the `kind`, `data` and heading path of its table or chart. Each entry of its `evidence` also has the `kind` of its block, so `kind` and `span` together tell where that stands in the text. The rows of an XLSX or XLSM worksheet keep passages of their own.

Small tables that follow each other share one passage too, each with its text and below its heading, while all of them fit in one search unit. They are one unit, so that one hit gives what a page shows side by side. The packet is that of the first table, and `packet["data"]["further"]` lists the same data for each of the others: its number, rows and cells. Tables on different slides or sheets stay apart. So do tables with the same heading, names and labels, which only their amounts tell apart: the search finds each of these by itself.

A chart that is too long for one passage is cut between its rows, and each part repeats the heading and the names of the columns.

What [OCR](ocr.md) reads in one picture of a document stays together: its title, text and tables, the links of a diagram and its last lines stand in one passage, in this order, with the caption that the document gives the picture. Where all of it does not fit below the text above it, it begins a new passage. A figure that is longer than a passage is cut only between its paragraphs and rows. Each part begins with the caption and the title, says which part it is in a line such as `Part 2 of 5 of the same picture`, and repeats the names of the columns above its rows. The search units of a figure have its title too.

`packet["figures"]` lists the pictures that a passage shows. `reading` is the number of the picture in `result.readings`, which holds all that was read there and is never cut. `span` is the stretch of `text` that comes from it, as `[start, end)`. `title` is its title, or else the caption, and `part` and `parts` say which part of a longer figure it is. A figure can hold several tables: `data` is that of the first, and `data["further"]` lists the same for the others. A page that OCR reads as a whole, and a file that is a picture, are cut like any other text.

The evidence packet uses a separate budget of `max(4096, 8 * chunk_size)` ordinary o200k tokens for text and metadata. With the default passage size, that is 32,768 tokens. This budget excludes the separate embedding layers and assembled excerpts. Check the available room in your model before sending full packets.

## Multiple vector inputs per chunk

~~~python
from doctwill import ingest

for document in ingest("incoming"):
    for record in document.layered_records():
        parent = (record["path"], record["document_sha256"], record["chunk_id"])
        evidence = record["packet"]
        for layer in record["layers"]:
            vector_key = (*parent, layer["id"])
            print(vector_key, layer["kind"], layer["text"][:80])
~~~

Each `doctwill.layers.v1` record holds **one** unchanged `doctwill.chunk.v1` packet and its candidate vector inputs. Index only the selected strings. Keep the original packet in storage once. Add your own tenant, outer container, document identity and ingestion-policy version to the parent key. Keep access checks at the parent and vector level. The parent ID depends on the file and the chunking policy. Layer IDs are unique within one parent.

| Kind | Index text | When available |
|---|---|---|
| `content` | Index text of the whole passage, as yielded by `records()` | Every nonempty chunk |
| `scope` | Source heading path, sheet and row identity, field names or drawing scope | Grounded labels that fit |
| `detail` | The [search units](#search-units) of the passage, each with its `span` and its own `source_ids` | Long passages, multiple slides or tables that need their values to tell them apart |
| `relation` | Explicit references and their cited destinations, including already-resolved values | Relationships surviving the packet's scope and budget checks |

The primary text retains the configured limit. A `detail` layer holds at most `doctwill.layers.UNIT` tokens. A `scope` or `relation` view is bounded by the smaller of 256 ordinary o200k tokens and the ingestion limit. Blank and whitespace-equivalent duplicate views within a packet are skipped. A standalone fragment can have only one view. The optional projections do not consume the compact JSON packet's evidence budget. `source_ids` identify supporting blocks within the same document. A `content` or `detail` layer also has a `span`: the character offsets [start, end) of the stretch of `packet["text"]` that it stands for.

For existing code, read `packet.layers` from an ingestion or agent packet, `chunk.layers` from a Python layout chunk, or call `doctwill.embedding_layers(packet)` on a persisted dictionary or a native span/passage dictionary. A persisted packet cannot restore a nondefault auxiliary budget. Use `layered_records()` to persist the exact projections. Both iterables carry the same evidence packets.

For a first vector index embed `packet.units`: the `detail` layers of a passage that has units, or else its `content` layer. Retain one result per parent before taking top k. More layers can change rankings and storage requirements. The [Voyage study](../benchmarks/chunking/multivector/README.md) reports gains and regressions. Your application supplies embeddings, ranking and the retrieval store. No vector model, model service or additional tuning parameter is required by DocTwill.

## Worksheets

`ingest()` packs the rows of an XLSX or XLSM table into passages of up to `chunk_size` tokens. The same holds for their [templates and add-ins](convert.md#what-goes-in).

~~~text
Orders!A4:E5 › Orders of the northern plant
Article | Supplier | Price | Discount | Ordered
Valve type 0 | Maker 0 | 1,000.00 | 12.5% | 2023-03-15
Valve type 1 | Maker 1 | 1,000.25 | 12.5% | 2023-03-16
~~~

- The first line identifies the sheet, the range and available titles. Column headings follow when present. Tables combined in one packet can share a sheet name.
- The title above the first table of a sheet is the title of the sheet. Passages from the tables further down say it too, before the title of the table, as in `Orders!A80:E96 › Orders of the northern plant › Spare parts`, until a title comes that is not in smaller type. Tables that share a packet say it once. Where a search unit has no room for all titles, the outer ones go first.
- A cell of `packet["data"]["cells"]` has a `cell` address and a stored `value`. It can have a display string in `shown` and a column name in `field`. An unnamed column has no `field`.
- A row packet can carry the `expression` and `range` of a copied formula in `program.formulas`. Look for `value_source="cached"` on cells with stored results.
- Rows below a gap that have no header of their own carry the names of the nearest header above, as in [load()](tables.md#interpreting-coordinates). The `header_rows` of the evidence then lie above its `range`.
- A merged label or amount stands on every row that it covers, and `packet["data"]["merged"]` lists the merged areas, such as `A3:A6`. A value that is merged over several columns stands again below each further name, as in `Monday | closed | closed | 12`, an amount with an arrow before it, `7,250 | ←7,250`. It stands once where repeating it says nothing more: the label of a row, a text over 80 bytes, one alone in its row over half of the columns, one that takes up the whole row beside its label, and below a second column of the same name. The other cells then hold an arrow alone: `←` says that the cell at the left reaches here, and `↑` that the one above does, as in `All yards | ← | ← | 81`. An empty cell is one without a text. The index text has none of these arrows and says a merged text once. A table with more than 24 columns has none of them either. The group above a column is part of the column's name. In a table with headers and more than 24 columns each value carries its column name, as in `Price: 1,000.00`, and empty cells are left out. A name longer than 200 bytes, or 120 beside a value, ends with `…`. Where another column begins with the same words, the name keeps its start and the part that tells it apart, with `…` between them. A row or a text that is longer than a passage goes on in the next one.
- A row keeps its empty cells up to the last value, as in `63-01 | received | | 948`, so that the same place is the same column in each row. It does so where names stand above and where at least half of the cells of a table without names are filled. A form leaves its empty cells out.
- A single label can be repeated above later rows when formatting, indentation or a merged heading supports that interpretation.
- Rows without a value in the first column go with the last row that has one, as answers with their question. A passage without room for all of them ends before that row, if what moves is at most a quarter of a passage. A longer group is cut, and the part that follows names what it goes on with: the whole row above answers, as in `Test!A158:C313 › 27. | Which rope holds the boat?`, and its label above other rows. Search units do the same.
- Small tables on one sheet can share a passage. Each keeps its cells, names and citation.
- `index_text` holds titles, column names, row labels and words, without the cells that hold nothing but an amount. Many amounts drown the words that a question has in common with a passage. They stay in `text`. Years, dates and numbers with a unit stay in both, as in the tables of other files.
- Worksheet search units can split a long run of rows even when few words remain after amounts are removed. Use `packet.units` to get each unit’s sheet and column context and the span it covers.
- Worksheet units can cover up to 752 tokens of displayed rows. Wide rows can split between columns. A long value can split into several pieces. Retain the row identity and column names with each hit.
- Very long column names can form their own units in the first passage. Later units repeat them in a shorter form. Where a table has too many columns for that, each value has its own column name beside it instead, and `index_text` ends with the names of the columns whose amounts it leaves out, as far as there is room, each word once: `Shelf 1 | 2 | 3`. Otherwise identical units can include cell ranges to distinguish them.
- Worksheet [text boxes and captions](tables.md#text-boxes-and-controls-of-a-worksheet) can share a passage. These passages can include picture descriptions. An object that starts a macro can be grouped with that macro. A source without a known cell can cite the sheet.
- The overview of the workbook names a sheet without a value or a text box. Without an overview such a sheet gives a passage with its name.

For XLSX and XLSM, review `partial` results for missing cached values, unavailable workflow information or unreadable parts. A workbook can still have warnings when its status is `ok`.

### Formulas of a worksheet

**A cached result can be out of date.** DocTwill reads what the workbook stored. It never recalculates formulas or runs macros. In XLSX, XLSM and XLS files, look for packets with category `program` and kind `formula`.

~~~python
from doctwill import ingest

for document in ingest("plant.xlsm"):
    for packet in document.chunks:
        if packet["kind"] == "formula":
            print(packet["text"], packet["evidence"], packet["limitations"])
            for formula in packet.get("program", {}).get("formulas", []):
                print(formula["sheet"], formula["cell"], formula.get("cached"))
~~~

On this order sheet the same calculation fills three rows. The passage describes it once and shows the first and last expressions.

~~~text
Order › Formulas
Total (D2:D4: Nut, Bolt, Café) = Quantity (column B) × Unit price (column C)
D2: =B2*C2 → 4.00, from B2 = 2, C2 = 2
D4: =B4*C4 → 8.00
~~~

- Shared formulas shift relative references for each cell. A missing template produces a warning. An array or spill has one formula with its result range.
- In `program.formulas`, `sheet` and `cell` identify the first formula. Here `range` is `D2:D4`, `expression` is `=B2*C2`, `cached` is `"4"` and `shown` is `"4.00"`. The `words` field uses labels from the worksheet.
- A cell without a certain name comes with the text that a reader sees next to it: `C2:C11 (below “Speed”)`, `E2 (right of “All steps”)`. That only says where the cell is.
- A defined name that stands for no cells comes with what it stands for: `Fixed_Cap (5000)`, `Supplier (“Nordwind Traders”)`, `Total_Claims (=SUM(Claims!$B$2:$B$6))`. The overview of the workbook lists such names, also where the workbook has a single sheet.
- The `inputs` describe the first cell's dependencies. A visible defined name can resolve to a sheet and range. A long value, or one that names a local file, can have a `preview`. A hidden name or sheet can leave a `reference` marked `hidden` without the source value.
- Check `program.partial` and `limitations` for missing inputs or shortened explanations. If a formula spans several packets, look in the first part for structured details. Match the parts by `evidence`. Above 100,000 formula groups or the `max_output_bytes` budget for descriptions, ingestion reports how many groups it omitted.

### What a workbook is made of, its notes and its rules for input

| Category | Kind | What to look for |
| --- | --- | --- |
| `prose` | `workbook` | An optional opening overview of visible sheets, named cells, dependencies, controls and macro triggers. |
| `prose` | `note` | Notes or comments with visible cell addresses in `evidence`. Before each stands what names its cell: its own words, or its row and its column. Names in the comment text remain. In XLS files the author stands beside the cell, `Price (B2, Ann)`, unless the comment begins with that name. In XLSX and XLSM files the separate author list is omitted. |
| `prose` | `rule` | Data validation, enabled messages and whether Excel blocks an invalid entry. Evidence cites a cell or range. Hidden dependencies can limit the description. |
| `program` | `procedure` | Macro descriptions with `module`, `procedure` and source `lines` in the evidence. A resolved button can appear here with its procedure. A function that formulas call names their cells: `Starts when Excel calculates Flow at 20 degrees (D2:D5) on sheet Pump test`. |
| `program` | `control` | A control whose target could not be resolved. Evidence gives the `sheet`, `control` label and `cell` when known. |

For procedures and controls, inspect `program.nodes` for source locations, summaries, references and call targets. A node can have an `unresolved` count even when the document status is `ok`. Find referenced cell values in the row packets. The [agent API](agent-output.md#a-single-chunk) can also return resolved controls separately.

## Route by outcome

| Status | Meaning | Suggested handling |
|---|---|---|
| `ok` | Searchable content is available. Review any notices. | Index the passage and store its evidence |
| `partial` | A warning or incomplete relationship affects the result. It may have no packets. Worksheets, CSV files and texts that end at a [limit](loaders.md#loader-options) are partial too. | Preserve the warning and inspect any affected packets before relying on them |
| `needs_ocr` | No usable transcription is available | Queue for approved OCR if needed |
| `empty` | No searchable primary content | Keep the receipt, skip embedding |
| `unsupported` | No supported reader was identified | Route to a different loader |
| `limit` or `failed` | An extraction limit or read error stopped this input | Inspect the warning and keep the original |

When `ingest()` recovers verifiable parts of a damaged [Office or OpenDocument package](loaders.md#limits-for-office-and-opendocument-packages), the status is `partial`. The warning identifies the damaged ZIP directory or the affected part. A cut worksheet can retain complete cells from its last readable row. A slide or document body whose checksum is wrong is read up to the first fault in its markup, and the warning names it: check such words against the original.

For damaged XML, check the document status and warnings even when no passages were returned. Recovered text can give `partial`, a file with no visible text can give `empty`, and an unrecoverable parse error gives `failed`. A damaged SVG that is flagged `incomplete_svg` gives `partial` even when no text survives. In a cut DOCX document, PPTX slide or OpenDocument body, the reader can keep complete paragraphs, rows or shapes when it can verify their structure and visibility.

Use `packet["category"]` to distinguish data, prose, program, drawing and media. A formula with an unavailable cached result cannot supply a computed answer. Inspect `limitations`, `context_omitted` and `context_nodes` before making claims. A reported reference follows a supported rule. Ambiguous links, unknown business joins, visual-only information and some proprietary CAD semantics may be missing even from an `ok` document.

For exact, application-declared cross-table keys use the [graph API](graph-chunking.md). For raw workbook sheets, CAD assembly trees or the unchunked native representation use the [structured output](agent-output.md). See the [paired benchmark](../benchmarks/extraction/README.md) before changing an index-wide policy.

### Files without text

When text is missing, inspect the warnings, status and any `hidden_content` counts. A document can be blank, show only pictures or contain only withheld material.

- Pages and slides that only show pictures or drawn shapes are listed by number with `OCR may be required.` OCR stays off until you ask for it.
- A PDF page can hold text and show none of it, such as white words on white paper. The words are left out, and a warning names the pages: `No visible text on pages 2-13: the text layer there does not show and was left out.`
- An image-only HTML or RTF file can give `No text in the document: only pictures. OCR may be required.` and a `needs_ocr` result. An email with a picture-only body can still yield subject and address text with a `partial` result.
- In a PPTX, PPT, PPS or ODP deck `load()` and Markdown output write `<!-- picture -->` at the place of a picture that is not read, so that a reader knows of it. A picture gets this sign if it takes at least 3 % of the slide and does not come back on half of the slides, as a logo does. A description that somebody wrote for a picture of any size stands inside its sign: `<!-- picture: Plan of the pump hall -->`. In an ODP file this is its title and its description. So does the kind of an object that is embedded in a PPT or PPS slide: `<!-- picture: Embedded Microsoft Excel worksheet -->`. Passages and search units have the description as text and no bare sign. Instead `ingest()` gives the notice `Pictures on slides 2-3, 5 were not read. OCR may be required.`, and the status stays as it is. Pictures of layouts and masters, and drawings (EMF, WMF) that give their own words, get no sign.
- An RTF file whose damaged style sheet holds the text of the document leaves that text out and warns with the number of words.
- A PDF page that draws nothing can have the route `blank` in `page_routes`. Ordinary page OCR skips it. Forcing OCR or selecting every page can include it.
- Hidden slides are omitted, and speaker notes are left out of the text. The passages of `ingest()` and `convert(..., to="chunks")` of a PPTX, PPT or PPS deck give the notes of each shown slide after its own text, below a line `Notes`, as a search unit of their own. They keep the bullets, numbers and signs that the page of notes shows. Their evidence has the type `notes` and the slide number. ODP passages leave notes out. Their counts are described below.
- The shapes of a PPTX, PPT, PPS or ODP slide come in the order in which the file lists them, which is the order that PowerPoint's screen reader uses. This order stands unless the places of two shapes contradict it, because the later one stands above the earlier one in its column or left of it in its row. Then the shapes are read by their places: the title first, columns one after the other, a heading or caption with what it belongs to, and each group as one shape whose members are read in the same way. A slide on which most letters are Arabic, Hebrew or of another script that runs from the right to the left, or stand in the upright lines of Chinese and Japanese, is read from its right side. Where only a mark of the paragraphs (`rtl`) says so and not their letters, the order of the file stands. A slide with very many shapes keeps the order of the file. The names of the sections that group slides in PowerPoint are left out, because no slide shows them.
- The title of a PPTX, PPT, PPS or ODP slide is a heading of level 2. It is the text of the slide's placeholder for a title. Where none has words, it is the text that looks like the title: its letters are the largest of the slide, or bold where the others as large are not, it has at most 25 words in five rows, and it begins in the upper half of the slide. No other text stands above it, unless its letters are one and a half times as large as all others. A text that is alone on its slide has at most twelve words and letters larger than 18 points. Texts that look alike, such as the heads of two columns, are no titles, and neither is a text of an ODP slide under a picture. Where the first lines of a box stand out from the lines below them, because they are larger, or bold where the others are not, these alone are the title, also in a placeholder, and the rest is text below it. A line behind a line break within a paragraph counts like one of its own, unless it goes on with the title, because it begins with a small letter, or because the line above ends with a small word such as "of" and the letters do not change there. In a placeholder for text one or two large lines can be the title if no mark of a list shows before them, two of them only where no other text stands above.
- Short lines within a PPTX, PPT or PPS slide that stand out from the text below them are headings, as on a poster: of level 3, or of level 2 on a slide without a title. Each is at least 15 % larger than its text, or bold and no smaller where the text is not bold. It has at most twelve words, and its text has at least twice as many. Several of them look alike. Two are enough where they and the text below them hold half of the words of the slide, with ten words or more below most of them. Three are enough with five words below most of them, or with half of the words of the slide. The text boxes of the slide hold forty words or more beside the title; words in tables do not count. The first slide of a deck with more than three slides needs 120, because a title page has the names of people above their offices. A heading comes right above its text, or above the first of two texts that stand side by side below it. A line that looks like the others can also be the heading of a table or a picture, but lines that stand only above tables are none. Where a row of headings stands above several rows of boxes, each is followed by the boxes of its column. Points of a list, captions, addresses and names above mere numbers are no headings, and neither is a line where the places do not tell what it names, such as one of two above the same text.
- The text of a SmartArt diagram on a PPTX slide is a nested list if some of its points belong to others. Each point stands below the one that it belongs to. A diagram of equal points gives a paragraph for each.
- The foot, the date and the number of a PPTX, PPT, PPS or ODP slide come behind the other text of the slide. `load()` and `convert()` to text give them on every slide that shows them. The passages and search units of `ingest()` keep the first copy of a foot or date and leave out its later copies, and a number that only says which slide of the deck this is, because the source of each passage names the slide. `metadata["page_furniture"]` of the loaded document lists what they leave out: the number of the `slide`, the `place`, the `text`, and its blocks from `start_block` up to `end_block`. A number that differs from the place of its slide stays in the passages, because people cite the slide by it.
- A field for the number of its slide gives that number, counted from the number that the deck sets for its first slide. The text of a layout or master comes once for the whole deck, so the number stays `‹#›` there. PPT and PPS files store no text for a date field, so such a field gives none.
- Words of a PPTX slide that nobody sees are left out and counted under `hidden_content`: what stands wholly beside the slide, and texts, tables, charts and embedded objects wholly under an opaque picture or filled box. Text that stands wholly beside the slides is left out of their layouts and masters too, where templates keep instructions, and out of the slides and masters of PPT and PPS files. What an animation names stays, because it can come to show. A title that does not show stays if no other title and no other words stand in its place, because people name a slide that way. A PPT or PPS file sets the foot and the date for all its slides at once. A slide shows them only if its master has a place for them, and a title slide not if the deck leaves them off there. Otherwise they are left out too and counted as `text`.
- A table of a slide without a word in any cell is left out. It is a drawing or an empty form.
- For DOCX and DOC, headers and footers that apply to a section are read once at its start or end. The source gives the section number. Repeated content and standalone page numbers can be omitted. Continuous sections have no reliable printed page boundary.
- For PDFs, the reader lists running heads, running feet and page numbers removed from the text in `metadata["page_furniture"]`. Each entry gives the `page`, the `place` (`header` or `footer`) and the `text`. The file can mark these lines as pagination. Where a file marks most lines in the middle of a page so, the marks are not used. Those that only one page has stay in the text all the same, because programs also tag the letterhead of a letter or the date of a form, and in a file of one page all lines but the page number stay. Otherwise the reader checks short lines that space sets apart from the text in the top or bottom 12 % of the page, and in the top or bottom 20 % those that many of the pages around have too. A line can be a page number, end with the number of its page or repeat what one of the two preceding pages says in the same place, apart from a page number that counts on. A line whose number goes neither with the pages nor stays for the pages of a part is a label and stays, such as `Standing Rule 9` or the number of a figure. On a page that says little else, a line with a number, such as `Ticket No. 7`, stays until a page of text has shown it as a running line. What such a line says stays in the text once: the first copy leaves only when other lines of its page, the text of the two pages before or an earlier running line have its words, as a title page has those of a running head. The page number beside words that stay leaves all the same. A head or a foot can have up to eight lines, all but the first two of them only when many of the pages around repeat them. A line larger than the text must stand on two of three pages of the document, and on three at least. A line stays when as many of the pages around have text of their own at its height as repeat it, because two pages can also begin with the same words by chance. The first row of a table that goes on from page to page stays when a drawn line between its columns runs from it into the next rows. Rows of a table that hold only such lines leave with them, except for the names of its columns. A year alone at the edge of a page stays unless it counts on. Neither small type nor a leading number is enough to remove a line. A letterhead, the bank details of an invoice, a note, an item of a list, a numbered heading and a caption stay in the text. The reader can recognize a separate page number by a word such as `Page`, a decimal page label in the file or matching numbers on adjacent pages. When a value beside its label at the foot counts on, the reader keeps the first label and value together. When a page prints its own number at the foot, the reader keeps headings such as `Question 6` and `Question 7` above their own text even when they count on from page to page. It also keeps a one-off total just above that footer, even if the total equals the page number. If a drawing carries text that the reader inserts as a separate block, the reader skips these extra checks on that page so the drawing’s text keeps its place. The reader follows the orientation shown by the viewer. Pages read by OCR and pages shown on their side keep their margin text. A document whose only text is in its margins keeps it too.
- In a plain text file with form feeds, such as an RFC, a line at the top or the bottom of a page is left out if an empty line sets it apart and it repeats what one of the two preceding pages has in that place, apart from a page number that counts on. This takes at least three pages. The first copy stays, unless it is only a page number. `metadata["page_furniture"]` lists these lines as for a PDF.
- For PDF, a word that the end of a line divides with a hyphen is joined, also in the cells of a table and where its second part begins the next column or page: `decompo-` and `sition` give `decomposition`. The hyphen stays when the file writes the word, or another form of it, with the hyphen inside a line, at least as often as in one piece, and when the next word joins two words that share their end, as `and` in `long- and short-term`. When the file has the word in neither form, it stays in compounds with `self-`, `non-`, `-based` or `-term` and the like. Otherwise the reader weighs how the file divides its words and whether both parts stand there as words of their own. A capital letter after the hyphen and a web or mail address keep it too.
- A list inside a list is indented in the text of a PDF. The place where the text of each item starts on the page gives the level. A further line that starts at the same place belongs to the item, also in large type as on a slide. A bullet of a symbol font, `•`, `➢` and similar signs mark an item where a line begins with them, and the text gives each of them as `- `. A sign for which the file has no letter marks an item when three or more lines of the page begin with it. A dash, a star or a letter `o` in a font of its own marks an item when a line near it begins with the same sign at the same place, or when it stands inside an item. A line in bold type with a number or a letter is a heading: items below it that are not bold are not indented. On the pages in `metadata["reflowed_pages"]` each item has a line of its own, often without the indentation.
- A phrase that a PDF links line by line is one Markdown link. Where two link areas cover a line, the one that covers more of it gives the address.
- Word tables that are nested more than 32 levels deep are read as paragraphs of the cell around them, so their text is kept.
- In a DOCX, DOC, RTF or ODT file, a paragraph in the style `Title` is a heading of level 1, unless more than four of them stand in a row. One in the style `Subtitle` is a heading if it looks like one.
- In Word, RTF and ODT files, lines that no heading style names can also be headings: a short line that stands apart by its size, bold, capitals, colour or place and has text below, if the lines of its look do so through the document, and lines with numbers of several levels such as `3.5.2`, or with the name and number of a part alone such as `Article 5`. Titles of tables and pictures, names with their values, signatures, points of a list and lines of a table of contents stay text. A paragraph in a heading style stays text if it has more than 40 words, or more than 16 and the end of a sentence.
- A drop cap of a DOCX file is read with its word: `Once`, not `O` and `nce`.
- In a DOCX or DOC file, a paragraph in the style `Caption` that stands next to a table (in a DOC file only above it) goes into the passages of that table, in any language.
- Word text follows the accepted-revisions view where supported. Deleted and hidden text is left out. A paragraph whose mark is deleted, or hidden with nothing else that shows, runs into the next paragraph, so a list item that Word does not show takes no line and no number.
- In a DOCX or DOC file a footnote or a comment follows the paragraph, the list item or the table that refers to it, as Word shows it beside that text. A caption stays next to its table. Endnotes stand at the end, where Word prints them. Notes and comments on deleted text are left out with it.
- OpenDocument files store how the labels of lists and headings look, not the labels themselves. The reader counts them as LibreOffice does and writes `- ` for every bullet, with four spaces for each level. An entry in a table cell has its label too. Text in a symbol font such as Wingdings gives the signs that it shows: `☑`, not a code that only the font can draw.
- Word footnotes and endnotes use Markdown labels such as `[^1]`. Formats, starts, restarts and custom marks can change the label. A repeated mark receives a suffix such as `[^1-2]`. Page boundaries depend on breaks recorded in the document. In DOC files the numbers run through the whole document, and a custom mark is read as well. Notes in OpenDocument texts have the mark that the file shows for them; their text follows the paragraph, list or table that names them.
- The form fields of PDF files and the old ones of DOC and DOCX files show their state: `☒` for a box that is ticked, `☐` for one that is not, and the chosen entry of a list. A form thus tells “no” from a question that has no box. Both signs are plain characters in Markdown as well, where a task list `- [x]` could stand neither in a table nor inside a line.
- What a field of a PDF shows is read in the line of its label, as the page paints it: `$ 1,250.50` for a stored `1250.5`. A box has the state that the page shows for it, which can differ from the value of its field. Fields that a viewer hides stay out, and so does a value of which the look of its field shows nothing. Those that hold a value or a tick are counted in `metadata["hidden_content"]`.
- A form can have no fields and only draw its boxes. A square beside a word of a PDF page, or one in a grid of equal squares, is read as `☐`, and as `☒` where a cross, a tick or an X stands in it, be it a letter, some lines or a picture. Squares that are there for another reason stay out, such as the cells for the letters of a name, the keys of a legend and the parts of a plan. A sign like `□` or `❑` in the text stays as it is, unless something is drawn over it. In lines from right to left, as in Arabic and Hebrew, only the boxes that are fields are read.
- What somebody typed onto a page of a PDF, and a stamp, is read as it looks too. If its look only draws the words, as lines or as a picture, the text stored with the note takes their place. Text of a typed note that nobody can see stays out and is counted there as well.

`metadata["properties"]` holds the title, subject, author, keywords, description, category and dates that a PDF, Office, OpenDocument or DWG file states about itself, a web page in its head, or a Markdown file in the lines between `---` at its start. A scan or a template can have a title and no other text. The values are copied as stored and are not part of the content. Check them before you use them as facts, because many programs write a default title.

`metadata["block_shapes"]` is available for PPTX when the reader can identify at least one shape. Entry `i` gives the PowerPoint drawing ID of `doc.blocks[i]`, or `null` if the shape is unknown. Look up the ID on the slide named by the block’s source. IDs can repeat on other slides. Several paragraphs in a text box, rows of a table or labels in a SmartArt frame can share an ID. A passage can also include the shape’s `bbox_pt` and its enclosing groups. Text shared by the whole deck has no slide rectangle.

`metadata["attachments"]` lists the names of the files embedded in a PDF, such as the data of an electronic invoice. Their content is not read.

`metadata["embedded_packages_omitted"]` is `true` when a PDF, an Office or an OpenDocument file holds other files, such as a workbook or an OpenDocument chart. Their content is not read. `embedded_package_count` and `embedded_package_types` tell how many there are of which type, and a warning names them. The warning leaves out the workbook of a chart whose values stand in the text.

Four more entries of `metadata` list what a file refers to, each item with its place:

| Entry | Files | Fields of an item |
| --- | --- | --- |
| `links` | PDF, DOCX, PPTX, XLSX, XLSM, XLS, ODS | `address`, `text`, and `page`, `element`, `slide`, or `sheet` and `cell` |
| `bookmarks` | PDF | `title`, `level`, `page` |
| `form_fields` | PDF | `page`, `name`, and `value`: the answer that the page shows, or `null` |
| `pictures` | DOCX, PPTX, XLSX, XLSM | `name` of the picture file, and `element`, `slide`, or `sheet` and `cell` |

Pages, slides and levels count from one. `load()`, `ingest()` and JSON have the same lists. A passage of a workbook also has the `links` of its own cells, or `link_refs`, their places in the list counted from zero. Addresses of local files, jumps within the file, hidden parts and the answers of password fields stay out. An empty list is left out. Where a reading limit cuts a list, `references_truncated` is `true`, for the links of a workbook `links_truncated`.

`metadata["hidden_content"]` counts what an Office, OpenDocument or PDF file or a web page hides and the text therefore leaves out, such as `{"sheets": 1, "rows": 12, "columns": 2, "cells": 3}`, and in a file of any format the signs that no viewer shows. It holds counts only and is absent when nothing is hidden. In Office, OpenDocument and PDF files the count itself adds no warning. An HTML or XHTML page, an HTML mail body or an HTML value in XML can report `Left out 3 hidden parts of the page that nothing on it shows.` In `convert()` this is a `DocumentWarning`. For a file with visible text and only that note, `convert_all()` gives `ok` on text outputs and `ingest()` can give `partial`. Hidden content counts include:

- `sheets`: hidden worksheets, also those that only a program can show again (XLSX, XLSM, XLS, ODS).
- `rows` and `columns`: hidden or filtered rows and hidden columns of a shown worksheet, or of a table in an OpenDocument text, that hold a value. A column without a width counts as hidden in a workbook of Excel, also where the usual width of the sheet is zero and the file says nothing else about the column, and in XLSX and XLSM also a row without a height. A hidden row or column that is empty hides nothing and is not counted.
- `cells`: values that their number format hides, such as `;;;` or a format whose section for zero is empty, values that a merged cell covers (XLSX, XLSM, XLS, ODS), and what the cells of a protected sheet hide in whole (ODS).
- `formulas`: formulas that a protected sheet keeps out of the formula bar. Their results are read. They are counted where formulas are asked for, as `ingest()` does (XLSX, XLSM, XLS).
- `slides` counts hidden slides in PPTX, PPT, PPS and ODP files.
- `notes` counts slides with nonblank speaker notes in these formats, including hidden slides. The count appears in `load().metadata["hidden_content"]`, in the metadata of `convert(..., to="json")`, in the document fields of converted and ingested chunks, and in `IngestedDocument.hidden_content` even when there are no chunks. Speaker notes stay out of the text, and the count stays where the passages of a deck give them. In XLS, XLSX and XLSM files, `load()` counts the cells of shown sheets that hold a note or a comment under `notes`, also in hidden rows and columns, and its text leaves them out. The passages of `ingest()` and the chunks of `convert()` hold the notes of shown cells, so they count only those of hidden rows and columns. A hidden sheet counts as a whole under `sheets`. In DOCX and DOC files `notes` counts the footnotes and endnotes that Word does not show, because nothing in the document refers to them any more or only hidden text does.
- `comments` counts the comments of slides in PPTX and ODP files, replies included, also on hidden slides. They stay out of the text and the index, and their count appears in the same places. A comment without words is not counted, and a comments part that several slides name counts once. The comments of PPT slides are not read and not counted. In DOCX and DOC files `comments` counts those that nothing refers to and those on hidden text; the others are part of the text.
- `shapes` counts hidden slide shapes in PPTX, PPT, PPS and ODP, hidden text boxes in DOCX and DOC, and hidden text boxes, shapes with text and controls in XLS, XLSX and XLSM. A hidden group counts once. A hidden picture can contribute to `pictures`. In a PPTX file the shapes beside a slide and those under a picture or box count as well, each by itself. In PPT and PPS only shapes with words count, hidden ones and those beside a slide, and a shape whose flags are damaged is left out with a warning, because it may be hidden.
- `pictures` counts hidden pictures when their placements are inspected. An object anchored to cells that move and resize with it can disappear if all the rows or all the columns it covers are hidden. A shape in a group uses the outer group’s anchor. Counts depend on format and whether OCR or picture export requested the drawings.
- `tables`: tables of a text that their style hides (ODT), and tables of a web page that hide themselves.
- `text` counts withheld text, including hidden or deleted RTF runs, hidden Word text, letters of a DOCX file that have the colour of what lies under them, white letters on the paper of a DOC file, and hidden OpenDocument paragraphs, spans, fields and sections. A hidden paragraph or section counts once. In a PDF it counts the strings of a page that nobody sees on it, in whole or in part, as [below](#text-that-a-pdf-page-does-not-show), and the fields of a form that hold a value or a tick and do not show it.
- `characters` counts signs of a text that no viewer shows and that do nothing where they stand, in files of all formats. Unicode has a second copy of the letters of ASCII that is never visible (U+E0020 to U+E007E), so a file can hold a sentence that a language model reads and a person does not. These signs are left out. So are signs that choose the form of the character before them (U+FE00 to U+FE0F, U+E0100 to U+E01EF) if that character has no forms or its form is chosen already, U+206A to U+206F, U+FFF9 to U+FFFB, and joiners and other signs without a width from the fourth in a row on. Signs with work to do stay: flags, emoji, joiners inside words, soft hyphens, marks for the direction of a line and one form of an ideograph. Outside of JSON the text to search for leaves this last one out as well, because nobody types it. [`read_workbook()`, `Loader.rows()` and `Loader.records()`](loaders.md) give the values of a file as they are, with all such signs.
- `words` counts the different words that only the plain text of an e-mail message has, where the HTML version is read because of [its table](industry.md).
- On a web page each element that hides itself, or that a style sheet in the page hides, and that nothing on the page shows counts once, as what it is: `tables`, `rows` (a row or a row group), `cells`, `pictures` (a picture, or an element that holds pictures and no words) or `text` (any other element with words). An element without words or pictures is not counted. The rule and its reason are in [Retrieval from workbooks, drawings and structured documents](industry.md).

For DOC, the reader checks paragraph and character styles and properties stored on pieces of text. This includes files of Word 6 and Word 95. In files of Word 2, it checks the formatting of the characters but not their styles. It counts withheld runs under `hidden_content["text"]`, including in table cells, headers, notes and text boxes. It warns that hidden text may remain if damaged formatting stops the check, a visible copy uses the same underlying text, or the reader cannot write its filtered copy of the document. A text box also stays out when Word hides its shape, the group around it or the text that it is anchored to. It counts under `hidden_content["shapes"]`. When the reader cannot tell whether Word shows a text box, it leaves the box out with a warning and sets `incomplete`.

In DOCX files, the reader also leaves out letters that have the colour of what lies under them, such as white words on white paper. They count under `hidden_content["text"]`. What lies under them is the shading of the letters, of their paragraph or of their cell, else the paper. White words are read wherever the file does not prove that nobody sees them. Examples are a text box, a cell without a fill of its own, an item of a list in a file with shaded paragraphs, a picture or shape behind the text, a floating object in a header or footer, a page colour, and letters with an outline or a shadow.

In DOC files of Word 97 and later, the reader leaves out white letters that stand on the white paper, and counts them in the same way. It reads them where they, their paragraph or a style of theirs has a fill or an effect, in tables, text boxes, frames and comments, and in the whole file when something stands behind the text. Letters in the colour of a fill, such as black on black, are read.

Excel can hide objects with `showObjects="none"` or the binary `HideObj` record. In placeholder mode, pictures and embedded charts are withheld. The binary XLS reader also withholds drawing text in that mode. Chart sheets remain separate.

The visible workbook view omits hidden sheets, rows, columns and values hidden by a cell's own format. DocTwill does not evaluate conditional formatting, so a value hidden only by a conditional rule remains visible. A visible formula can still name a hidden cell, and its cached result can depend on one. A visible shape or chart can show a copy of a value. `read_workbook()` deliberately retains hidden data with visibility flags. Review it before disclosure.

A hidden sheet, slide, row, column or section generally contributes a single count covering its children. Notes on hidden slides also count under `notes`. A picture in hidden text can count under both `pictures` and `text`. RTF combines deleted and hidden runs in its text count.

### Text that a PDF page does not show

The reader follows the drawing of each page and leaves out text that is

- in the colour of what lies under it, such as white on white paper. White letters on a dark bar show, so the colour alone decides nothing. White letters with a drawn outline show too.
- covered by a shape that is painted later, such as a black bar over a name.
- cut off by a clipping path or by the visible area of the page (`CropBox`). A word at the edge is read if most of it shows, and otherwise left out as a whole.
- smaller than one point, without any opacity, or not painted at all. Text that is not painted stays where it can be the text layer of a scan: over a picture, or behind letters that are drawn as lines. The picture must be what a reader sees at the place of the letter, with no box, sheet or note over it, and it must have at least four pixels in the height of the font. For letters that are drawn as lines, a shape is asked for at the place of each letter: one that can be seen and is about as large as the letter. The shapes must also be the letters of the text: the same letter has the same shape where it comes again, and another letter has another one. So the line of a chart, a row of boxes, a barcode or another sentence that is drawn there does not bring the text out. Only about 16 letters or fewer can be too few to tell, and are read then.
- written in a font that draws nothing for it: the letter has no shape, or is not in the font, or its shape is only a speck. The same holds for a shape that is too small for what the font says it means, such as a dot that stands for a sentence.
- written where no viewer looks for commands: in a comment, before a word that is no operator, behind a string without an end, or in the data of a picture.
- a replacement text (`/ActualText`) that says something else than the glyphs it stands for, or more. One that mends them is read in their place: up to three letters for a glyph, as for a ligature, and a longer text that has nearly all the letters that are drawn there.

Some programs draw each piece of a line as a picture behind a mask in the shape of its letters, and put the words unpainted below it. Such a line is read if its mask agrees with the words in place, length and number of letters. If a page has other lines of this kind as well, a warning names it and the status is `partial`: `Words drawn as pictures on page 3 were not read. OCR may be required.` Where pictures are read by OCR, handed out or counted, all these lines stay pictures, so that no word comes twice.

Form fields, notes, stamps and shapes that were laid over the page count as part of its drawing. The value of a field is left out if its appearance shows another text or nothing at all. A value whose letters are drawn as lines is read. Text under a black box that somebody only drew over it is left out too. Highlights, comment icons and links hide nothing. Text on a layer that is off is left out as well, but not counted.

What the drawing alone does not tell counts as shown. Light text over a photo is read even where the photo is as light as the text, and so is text under a picture, as in a scan that lies over its words. Text that is not painted is read over any picture with so many pixels, whatever the picture shows, and behind drawn signs of which each one stands for the same letter, as in a cipher. A letter whose shape is that of another letter is read as the font says. If a drawing is too large to follow to its end, text that may be hidden is left out, and the warning `Page 3: the drawing is too large to tell which text shows.` says so. A page that cannot be written again without its hidden text is not read, also with a warning.

### Worksheets that are damaged in places

A damaged cell or merge in XLSX or XLSM can be skipped with a warning while other cells are read. Inspect `metadata["incomplete"]`, the warnings and the ingestion status. Incorrect sheet dimensions can be recovered from the cell addresses.

A worksheet or shared-string table can end early even when the ZIP directory is intact. The reader keeps complete data it can verify and warns with the affected sheet and part. Check the document’s `partial` status even if individual packets have no `partial document` limitation. The [typed workbook](loaders.md#limits-for-office-and-opendocument-packages) reports the damage in `Workbook.incomplete` and `Workbook.warnings`.

Invalid visibility flags are treated conservatively. For example, an unrecognized worksheet state can cause the sheet to be withheld. Warnings identify uncertain sheets, slide content or rows and columns when possible.

A damaged XLS record can leave a cell, row, column or sheet unread. A short cell value warns once per affected visible sheet. A broken drawing link can cost a shape’s text while the rest of the sheet survives. Files from before Excel 5 lack the cell-to-format mapping used by this reader, so a sheet with a potentially hiding format can lose all its cells.

If the reader cannot determine which rows or columns are hidden, it suppresses affected data and warns. A fixed-size object on an XLSX or XLSM sheet may still be visible. Typed layout and row readers can reject a sheet whose visibility cannot be established.

### Parts that would take too much memory

For XML parts loaded into a tree, the reader permits the larger of 4 MiB and 100 times the stored size. Trees are capped at 4,000,000 nodes. The [package and input limits](loaders.md#limits-for-office-and-opendocument-packages) also apply.

- A part that only adds to the text is left out with a warning that names the bound, such as `xl/charts/chart1.xml skipped: exceeded xml_part_bytes (6246600)`. This covers charts and their text boxes, automatic numbers and list styles, the shape order of a slide, common styles, pictures in cells, text boxes and controls of worksheets, names, and document properties. The rest of the document is read.
- The body of an ODS file ends at a row, and a warning names the first missing one: `Left out the rows of sheet Deliveries from row 249994 on: xml_nodes (4000000) is reached.` There is room for about 250,000 rows of five columns. The sheets behind that row still get a part of it.
- Another required XML tree, such as the body of an ODT or ODP file or the workbook index, can cause a `LimitError` for `xml_part_bytes` or `xml_nodes`.
- A slide or a Word body beyond the bounds goes to the shared Office reader as the file stores it. That reader refuses a part of more than 64 MiB that deflates more than 1,000 times, and the refusal still applies.

### Reading table evidence

The PDF loader checks whether repeated aligned text positions support the original drawing order when the current layout has separated table rows. It also takes the drawing order where the layout puts the rest of a sentence somewhere else on the page, if the same tables and list items come out. A recovered sequence is useful for reading, but it does not guarantee cell coordinates or a reconstructed grid. For numerical answers, keep the source page with the passage.

A blank column can separate row labels from calculations. When grouping worksheet regions, the reader considers aligned rows and formula references. Use explicit addresses for calculations that depend on a particular cell.

The [retrieval study](../benchmarks/chunking/rag/README.md) compares embedding views. Preserve the parent text and citations for display.
