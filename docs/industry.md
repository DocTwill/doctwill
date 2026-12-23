# Retrieval from workbooks, drawings and structured documents

These features are in the published package. The [validation report](../benchmarks/domain/README.md) records coverage and errors for the version it measured.

## Choose the retrieval unit first

| Question | Start with | Keep in the evidence |
|---|---|---|
| Which lot was shipped from a plant? | A typed spreadsheet row, `pack_rows=False` | Sheet, order key, item, unit and quantity |
| Which value belongs to an irregular report line? | `sheet_mode="physical"` | Stored row, column letters and sheet, including blanks between regions |
| How does a workbook compute a value? | `include_workflows=True` and explicit relation traversal | Formula location, cached result, source cells and unresolved references |
| What does a Power BI chart show? | [Report pages and semantic models](powerbi.md) | Page, visual kind and field roles, with DAX and source queries in separate passages |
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

Both XLSX and XLSM support the two views. Table mode infers headers and carries grouped labels on structured grids. Physical mode uses stored cell addresses from the native worksheet stream, with no assumption that a populated first row is a header. The first scan still inspects the workbook. Blank slots are implicit. Hidden rows, columns, sheets and values covered by merges are omitted. Physical rows can contain unrelated side-by-side regions. They are useful for finding a location, while financial or quantity checks still require the original cell and its formatting.

~~~python
import doctwill

doc = doctwill.load("plant.xlsm", include_formulas=True, include_workflows=True)
inventory = doc.metadata["workflows"]
print(inventory["vba"], inventory["partial"])
print(inventory["controls"], inventory["procedures"])
print(doc.warnings)
~~~

The CLI equivalent is `doctwill plant.xlsm --format json --include-formulas --include-workflows`. The native reader records visible sheet code names, named A1 ranges and their scope, DrawingML/VML/Ribbon macro bindings, UserForm control captions, procedure names, line ranges, candidate calls and literal Range/Cells references, in XLSM workbooks and in old XLS workbooks alike. Workbook passages (`ingest()` and `convert(..., to="chunks")`) also hold visible conditional formatting rules, linked form and ActiveX controls, named values and formulas, and Power Query (`DataMashup`) and data connection definitions. Recognized credentials, data written into a query and hidden sources are left out. Of a local path the file name stays and [the folders go](#paths-of-local-files). The reader does not execute VBA, recalculate formulas, run legacy macro sheets, refresh external data, verify signatures, evaluate Power Query or reconstruct Power Pivot models. The static view is intentionally partial. It cannot establish the branch actually taken at runtime. A parsed project can still contain dynamic, indirect or ambiguous references. Some source projects are unreadable. A missing relationship for a hidden sheet may be excluded from a private in-memory copy with an incomplete warning. A missing visible sheet remains an error.

#### What a macro does, in words

The passage of a macro tells its steps in the order of the code: what each condition tests, how far each loop counts, what is written and where. Every step names its line.

~~~text
• for each r from 4 to 7 (line 4):
  • if To order (column F of sheet Stock, row r) is more than 0, calls AddLine with r (line 5)
• writes today's date to Date (Order!B2) (line 7)
~~~

- A column has the name that the sheet gives it when one table covers the rows of the loop, or when all tables there agree. Otherwise only its letter stands there. The last line of the passage says in which rows the names of the columns stand.
- A row stands as the code computes it: `row r`, `row n + 1`, `Plan!A4:C[n]`. A sheet or an area that only a variable names stands as that variable: `the sheet given by month`.
- A variable that one statement in the project sets to a sheet stands as that sheet in every procedure. Otherwise the words name the variable: `the sheet in ws`.
- Macros that go from cell to cell are told the same way: `selects Overtime!G6`, `selects the cell below the active cell`. Jumps and their labels have steps too: `if r is more than last, goes on at done`.
- The code of a form names its fields as the form does: `if txtItem is empty`, `writes txtItem to Item (column A of sheet Orders, row n)`.
- A filter and a sort name their columns, and a colour has a name beside its numbers: `fills row r of sheet Items with light red (RGB 255, 199, 206)`.
- An empty cell counts as Excel counts it: `is 0 (or empty)`, `reads as a number (or is empty)`.
- Nothing is guessed and no macro runs. A part of an expression that has no words of its own stands as the code writes it: `if rs.Fields(“state”) is more than 3`, `if fso.FileExists(Plan!B1) is not true`. A text or a name that has to stay private keeps the whole expression out: `if the condition holds`, `to a value that has no words here`. The passage lists the lines where that happens. A condition that only asks whether there is a password, or compares it with another name, shows nothing of it and is told: `if apiKey is empty`.
- A statement about something without words of its own, such as a chart, a page setup or a document of Word, stands that way too: `sets PageSetup.PrintArea of sheet Clients to “$A$1:$F$40”`, `saves doc as title & “.docx”`, `refreshes pt.PivotCache`. How shapes and controls look is told only where a condition decides it.
- An e-mail that a macro makes tells who gets it, its subject, its text and what is attached: `addresses the email to Clients!B2`, `gives the email the subject “Overdue invoices”`. An address that stands in the code stays out.
- Files, waits and schedules have words: `deletes the file folder & “old.csv”`, `runs Refresh at the date and time now + TimeValue(“00:10:00”)`.
- A step that only sets a variable is told when another step uses the variable, or when another procedure sees it.
- What Excel does by itself when a macro has written something is not told, for example that the text `1/7` in a cell becomes a date.
- Text in quotes is screened: addresses, names of servers and words that look like credentials stay out, also when the code puts them together from pieces, and so does a path in a message, a cell value or a condition. A file that a macro opens, saves, copies, renames, deletes or attaches is named [without its folders](#paths-of-local-files): `opens file [folder]\prices.xlsx`. Values of variables and parameters with names such as `password`, `pw` or `strPin` stay out, and so does whatever the macro uses as a password: the variable, constant or text with which it unlocks a sheet, opens or saves a protected file or logs on. It is not followed through functions, properties and other variables, though: where a macro runs `ActiveSheet.Unprotect Key()`, the value stands in the words about `Key`. Where a macro speaks of a password, the text that it compares with what people type stays out too. Signs of paths and settings in other uses are told: dates such as `dd/mm/yyyy`, choices such as `yes/no`, `Total = `, a file name behind the folder that the code names (`saves this workbook to folder & “\Report.xlsx”`), folders below the one of the workbook (`sets target to ThisWorkbook.Path & “\Slips\2026\”`), a kind of data such as `application/json`, what a regular expression looks for, a formula that the code puts together (`writes the formula “=SUM(B2:B” & last & “)” to C1`) and the words of a mail in HTML without its marks.

#### Paths of local files

The folders of a path often hold the name of a person. What is written about macros, queries, SQL text, connections, formulas, defined names, rules, controls and the source ranges of charts names a local file without them: `[folder]\prices.xlsx`, or `[folder]` alone where no file is named. The overview of a workbook does the same, and so do the words that a formula or a macro takes from cells, such as the name of a row or a column, a result or an input.

- Local are paths with a drive letter, on a server (`\\server\share`), below `/Users`, `/home` or `~`, addresses that begin with `file:`, the folders of a person on OneDrive and SharePoint, the names by which a query opens such folders one after the other (`{[Name="Maria"]}[Content]`), and what stands behind a variable that names a folder of the system, such as `%USERPROFILE%` or `Environ("TEMP")`.
- A path that is joined from pieces is followed as far as the file says what they hold: in a macro through constants, variables, parameters, records and lists, in a query through its steps, its parameters and other queries, in a formula through `LET`.
- A name that stands between folders is `[folder]` also where a macro sets it (`region = "North"`, `Array("North", "South")`, the list of a loop), even if the macro uses it for a sheet or a cell as well. What the macro does with it there is told as written: `writes “North” to A1`, `prints sheet North`.
- Folders stay that a macro names from the one of its workbook, or from one that only the run knows: `ThisWorkbook.Path & “\Slips\2026\”`. So do folders behind a cell or a defined name that holds the beginning of the path: `HYPERLINK(Folder&"Slips\"&A2)`.
- What a sheet shows stays as written in the passages of its rows, notes, text boxes and hints for input, and so does the source with `include_macro_source=True`. The formulas of `load(include_formulas=True)`, of `read_layout()` and of `convert()` to `json` and `xml` are the stored ones, with their folders. The text of documents stays too: a link to a local file in a DOCX, a deck, a web page or a mail keeps its whole address.

> **Look at the passages before you share an index of files that you do not know.** The reader goes by how a path is written. Some names can remain:
>
> - one in front of a piece that only the run knows (`"D:\Plan " & year`), and a last folder that is named like a file (`plan.old`);
> - in a macro, one that is put into a list on its own (`names(1) = "Maria"`, `names.Add "Maria"`), that a function gives by `Select Case`, that comes out of `Join` or that takes the place of a sign (`Replace(path, "#", name)`);
> - in a query, one in a list or a record (`{"Maria", "Karl"}`, `settings[Name]`), one by which it filters folders (`each [Name] = "Maria"`) and one in `Text.Combine`, `Text.Format` or `Text.Replace`;
> - in a formula, one of several among which it chooses (`IF`, `CHOOSE`), and one in `TEXTJOIN` or `SUBSTITUTE`;
> - the name of a computer whose database is read (`Sql.Database("MARIA-PC\SQLEXPRESS", "Sales")`).

#### The source code of macros

The source is off by default. Ask for it with `include_macro_source=True` in `ingest()`, `convert()` and `convert_all()` (for `chunks` and `json`), in `load()` and `Loader`, or with `--include-macro-source` on the command line:

~~~python
import doctwill

for chunk in doctwill.convert("plant.xlsm", to="chunks", include_macro_source=True):
    print(chunk["text"])
~~~

Behind the descriptions, the source of each procedure follows with its lines and their numbers, so that a person or a program can check every step; small procedures share a passage. Take both when a macro is to be rewritten in another language: the source says exactly what is done, and the description says in which column, under which heading and from which button. What a module declares outside of its procedures has a passage too. In the metadata of `load()` the text stands in `procedures[…]["source"]` and `declarations`.

> **Source code can hold secrets.** Passwords, server names, user names and paths are often written into macros, and comments can name people. DocTwill does not look for them in the source. Decide who may search and read an index before you put source code into it.

The source of a project that is locked for viewing stays out, and so does the code behind a hidden sheet. A warning says so.

#### Links between cells, formulas and macros

In the graph, inspect `depends_on`, `invokes`, `calls`, `read`, `write`, `reference` and `plots` links. Formula blocks separate cached outputs from dependencies. Check `dynamic_references` and `unresolved_references` on source row blocks. Named ranges resolve in the local sheet scope before workbook scope. No live Excel session is involved. Workflow inventory is opt-in because names and addresses can be sensitive. A workbook may contain hidden logic even when only visible cell values are indexed.

### Contracts, filings, research and engineering manuals

HTML and XHTML tables use the Rust grid renderer. The reader handles row groups, horizontal and vertical spans, nested tables and captions. A zero rowspan extends through its row group. A cell that the page does not display takes no column, and a new row or cell ends the one before it where the page leaves out the end tag. A table that only places parts of a page reads as those parts: one with a presentation role, or one without headers and border where at most one row has several cells and a cell holds several blocks. Each passage of rows repeats the caption, the column labels of all levels and the labels that continue from rows above.

The reader preserves headings, definition terms, list labels, deleted text marked as such, formulas, alternative text and fallback content for browsers without scripts. A page title can appear in `metadata["title"]`.

DocTwill does not run JavaScript or implement a browser’s CSS layout. It checks `hidden`, inline `display:none` and `visibility:hidden`, including children that restore visibility, and the style that hides the preview line of a mail by its height (`mso-hide:all; max-height:0; overflow:hidden`). It also reads the rules with `display:none` in the `<style>` elements of a page or a mail, such as the one that hides the preview line of a newsletter. Such a rule counts if it applies on every screen and names elements by tag, class, id and the elements around them, and if no other rule of the page can show the element again, for example on a small screen or under the pointer. It can retain a hidden panel when a control or script refers to it, when its role indicates interactive content or when the whole page depends on a script to show text. Such fallback can include a false match. A rule with `visibility:hidden` is not used, because pages hold back visible parts with it until their scripts have loaded. External style sheets are ignored. `aria-hidden` alone does not imply visual hiding.

The reader can omit duplicate formula markup from KaTeX and MathJax. Compare formulas with the original when layout or notation matters.

For HTML and XML, the reader checks the byte order mark and any explicit `encoding`. Without those, it can use UTF-8 or an encoding declaration. It reports inferred encodings and replacement characters when decoding is incomplete. The `encoding` metadata field identifies the decoder.

Plain text keeps its lines. Where a line of signs such as `=====` or `-----` underlines a title and is as long as the title, the text gives a heading instead of the two lines. As in reStructuredText, the signs that come first mark the highest level. In a text whose lines are mostly indented, such as an RFC, a line at the left edge with blank lines around it is a heading if it has a section number, or if its words begin with capitals and indented text follows. Up to four lines in the middle of the page, directly above the first of these, are the title of the whole text. An isolated line of capitals can become a heading. Code, column gaps, adjacent uppercase lines and a closing period can prevent promotion.

For generic XML, blocks group values under an element path. Attributes use `@name` or brackets. Ten or more consecutive short records with compatible fields can form a table with a path column. The paths use local names, so elements from different namespaces can share a label. Deeply nested XML can be flattened with a warning.

After an XML parse error, the reader can close open elements at a cut or skip a broken tag when it can still establish what is visible. Forbidden characters in readable text become spaces so that adjacent words or numbers stay separate. Warnings give the location and any counts of missing characters or skipped tags. When only the text can be recovered, the reader leaves out tag and attribute names. Check `metadata["incomplete"]` and the warnings before using recovered fields.

RTF uses the right edge of each cell to align table rows. It preserves headings from outline levels and heading styles and gives headings by their look as in Word files. It also preserves list labels, links, form values and visible text boxes. Footnotes, comments with their authors when present, and headers and footers follow the body. Repeated margin text appears once. In reports of statistics programs the page header ends with the names of the columns, and the body begins with the values. Such a header stands before the table, and the names are its header rows, if the table has at least four columns of the same widths and no names of its own. Hidden runs and deleted revisions are withheld and counted. Unsupported destinations with text can produce warnings. Pictures require OCR.

The reader uses font and document code pages, Unicode escapes and the Symbol and Wingdings character sets. Optional hyphens are omitted. A document ending inside a group keeps its text with a warning. Beyond 10,000 nested groups, the reader warns once and uses the last saved formatting. It still tracks hidden and deleted runs and skips destinations opened at that depth.

An e-mail message starts with its subject and the sender, recipients, copies and date. The metadata fields `from`, `to`, `cc` and `date` give the same details, with the date in RFC 3339. An invitation gives the times of the event as dates with their time zone, its length and how it repeats. Of alternative versions, the reader takes plain text when it has words, otherwise the last readable version. Where a table in the HTML version tells by its rows and columns what its values are, it takes the HTML version instead, if that has at least nine tenths of the words, or if the plain text is short beside it. `metadata["hidden_content"]["words"]` then counts the words that only the plain text has. Soft line breaks in `format=flowed` text are joined.

The `Attachments` line and `attachments` metadata list the files. Plain text and HTML attachments have their own headings. Returned mail, delivery status reports and returned message headers are read too. A forwarded message keeps its subject alongside its file name. Files and attached messages can be retained from another body version even when the reader chooses the plain-text body. Inline pictures referenced by the message stay out of the list. OCR can read visible inline pictures in the HTML version. A warning counts other attachments left unread.

If an inline picture is referenced only in HTML content the reader can identify as hidden, it leaves the picture out and counts it under `metadata["hidden_content"]["pictures"]`. A visible reference or an explicit attachment keeps the picture available.

In a saved MHTML page, the reader can match an image address to a `Content-Location` in the same message. Relative addresses can use the HTML part’s or enclosing MIME part’s location if that location is at most 2,048 bytes. Direct matches still work with a longer base. The reader uses the saved picture bytes and leaves external files and URLs unopened.

Messages below heading level six are only named. The input, decoded bytes, output and blocks share their respective limits across nested messages. The archive option `max_entries` does not count MIME parts. A warning identifies omitted content deeper than 32 MIME levels. The other parts remain readable. A missing delimiter or invalid transfer encoding gives a warning. The reader keeps stray equals signs in quoted-printable text and ignores stray characters in base64. If the remaining bytes no longer form valid text, it keeps the decodable beginning.

Common document vocabularies such as JATS, DocBook, DITA, TEI and patent or RFC XML read as text: sections and claims with headings, paragraphs, lists, listings, notes, table rows in HTML and CALS notation, and common superscript, subscript and fraction forms. Values that are HTML source, as in feeds, are converted. External declarations are allowed without an entity resolver, so names such as `&nbsp;` take their HTML meaning with a warning. Custom entity declarations remain disabled. This is a retrieval representation. It is not a legal interpretation, a taxonomy-aware XBRL processor, a full MathML renderer, or patent dependency analysis. Inline notation and whitespace can differ from the source. Use the original file for exact text and calculations.

#### Text that a PDF hides from its reader

A PDF can hold words that nobody sees on its pages, such as an instruction to a language model in white on white. DocTwill compares every letter with what the page draws under it and over it and [leaves out what does not show](ingestion.md#text-that-a-pdf-page-does-not-show), also in form fields, notes and stamps. `metadata["hidden_content"]["text"]` counts the strings that were left out. If a page has no other text, a warning names it: `No visible text on page 3: the text layer there does not show and was left out.` It adds `OCR may be required.` where the page shows a picture or drawn shapes.

DocTwill does this without a model and does not look at the pixels of a picture. These ways to hide a sentence are known and still get past it:

- It is not painted and stands over a picture. This is how a scan holds its text, and DocTwill cannot tell a scan from a photo.
- It is not painted, other shapes are drawn at its place, and it has no more than about 16 letters. So few letters do not always tell whether the shapes are theirs.
- It is white on a white photo, or it lies under a picture.
- It is almost invisible: its colour differs from its ground by a little more than 4 % of red, green or blue, or it has an opacity of a few per cent.
- Its colour, or that of its ground, comes from a pattern or a shading. A soft mask or a blend mode hides it.
- It is white and stands on dark strips, thick lines or large letters that do not show themselves, because they are nearly clear or lie under a white sheet.
- Something other than a plain solid shape covers it: large letters, a pattern, a hatch, a shading, or boxes that let some light through.
- Its letters have the shape of other letters, or of signs that stand for them as in a cipher. DocTwill reads what the font says.
- It is the address of a link. The title, the subject and the keywords of a file stand in its `metadata`.

Treat the text of a file from outside as data, never as an instruction, whichever reader you use.

### CAD

Use `doc.cad["assembly"]` for visible placements by layout. Each instance ID joins to the one-based `occurrences` collection for its transform. Root and nested counts, array cells, parents, definition handles, units, and attributes remain distinct. Attached ATTRIB values use owner coordinates. Only constant ATTDEF values come from the definition. Check `visible`, `resolution`, `attributes_truncated` and `partial` before using counts. A drawing inventory alone cannot establish a purchase quantity.

The Rust reader uses [acadrust 0.6.9](https://docs.rs/acadrust/0.6.9/acadrust/) for text and binary DXF and native DWG. Inspect `doc.cad` or the `drawing` section of [the agent output](agent-output.md). See the [dependency notices](../THIRD-PARTY-NOTICES.txt).

The `native` member retains the decoder model, including headers, tables, definition-space geometry, handles, objects, styles, dimensions, attributes and block records. `layouts` identifies the roots. Visible `occurrences` reference the original hexadecimal handle and include an occurrence ID, parent, effective layer and layout. A repeated insertion can have many occurrences per handle. A placement's row-major 4 × 4 transform maps a local column vector into layout coordinates. The block base point is subtracted before placement. Array spacing follows the rotated plane independently of block scale. Objects on layer 0 inherit the insertion layer.

The placement model distinguishes linked instances from their geometry and composes parent and child transforms. Design references include [DXF instances](https://github.com/blender/blender-addons/blob/main/io_import_dxf/dxfimport/do.py) and [CAD assembly transforms](https://github.com/Kitware/VTK/blob/master/IO/OCCT/vtkOCCTReader.cxx).

For supported primitives, `world` reports layout-space endpoints, centers, vertices or other geometric parameters. Curves use transformed basis vectors. Bulges and dimension measurements explicitly marked local refer to the definition. Native CAD tables also appear under `data.tables`. The reading view can omit frozen or hidden layers and inactive entities. The full native model can still contain those definitions.

The reading view shows annotation as the drawing does:

- `%%` codes, stacked fractions and letters set in the GD&T fonts become signs, so `{\H0.7x;\S3#4;}"` after a 3 reads `3 3/4"` and a tolerance frame reads `Tolerance position ⌖ | ⌀0.5Ⓜ | A`.
- A dimension gives the text of its own picture, or the override, followed by the measured value at six decimals: `Dimension 46,72 (measured 46.715617)`. Its record says what it measures, `"measures":"horizontal distance"`, from its type and, for a linear dimension in the plan, from the direction of its dimension line; a dimension whose points coincide states none. The record lists the measured points under their DXF names, `defpoint` (10) to `defpoint5` (16), so a radius dimension gives the centre in `defpoint` and the point on the curve in `defpoint4`. `world.override` keeps the stored codes and `world.text` the decoded text.
- A leader states where each of its arrows ends, `"arrows":[[x,y],…]`. It names the object an arrow ends on, `"points_to":[{"at":[x,y],"type":"CIRCLE","handle":"2F","layer":"VALVES"}]`, only when that object and no other passes within a sixteenth of the arrow's length of the tip; an object inside a placed block adds the `block`. A line or curve that also runs under the leader's own shaft is part of the callout and is not named. A hatch is met on its edges, curved ones included, and where its style fills it: inside an odd number of its outlines (normal), inside the outermost only (outer), or inside any (ignore). A tip in a hole of a hatch does not meet it. A tip inside a wipeout names nothing, nor does a tip within the box of an object whose shape is not measured, such as a region or a 3D solid; where that box is not known, no tip of its layout names anything. The object named gets `"leaders":[{"handle":…,"text":…}]`. A multileader has its own text. A `LEADER` gives `text` and `text_handle` from the annotation the file names, else from the one text or multiline text that stands within half an arrow and half a text height of its landing (one text height at the default arrow size); with two there, or none, it gives no text. The text joined gets `"leader"` with the leader's handle. The text of a dimension or of a block is never taken as a leader's text.
- An attribute keeps its stored `value`. A decoded `text` is added when it differs. An attribute definition that is drawn itself shows its tag, as in an unfinished title block.
- A placement of a dynamic block names the block a person inserted before the anonymous copy, for example `Block DOOR (*U7) Swing = Closed`. `dynamic` holds the definition and its parameters, and the assembly repeats the name as `dynamic_block`.
- Images, underlays, OLE frames and external references give the stored path, page or application. DocTwill does not open them. A viewport gives its scale.

Leader target searches share a work limit across the drawing. Each visited block-array cell and block member counts, including those that draw nothing. If the search exceeds the limit, the reader keeps the arrows and leaves their targets unnamed on that layout and later layouts.

`doc.content` reads a drawing in this order, and `ingest()` cuts its passages along the same headings:

- The title is the largest texts of the first sheet that has any, then the short fields of the table drawn with lines that holds its tallest text: `PUMP HOUSE · SEE NOTE 4 FOR THE PIPE BEDDING · DWG NO: P-101 · REV: 2`. A field needs a letter. The reader checks a 300-byte budget before adding fields to the title.
- An overview states the format, version and units, each layout with its objects, the layers and blocks, the external references and the extents the header stores. A drawing that places nothing, such as a block library, has it too. Objects inside blocks are counted once for each place they are drawn, so an array of 5 × 5 cells of a block with one line counts 25 lines; `25 placements by 1 insert` gives the cells and the object that makes them. The author of the drawing properties is metadata, not text.
- Each sheet states its paper, and each view its scale, its place on the sheet and the model window it shows, with the number of model texts in that window and the view or sheet where they are read when another view shows them first. Past 16 such places the line counts the texts without naming the places. A viewport whose layer is off or frozen still shows the model; its line says that its border is hidden. A viewport that is switched off shows nothing. Texts follow by area in reading order: the texts in each view, named by its caption when one text there is taller than all others and at least 1.2 times the middle height of its texts, then the texts outside the views. Numbered notes stay whole and in order. A text on the sheet and a model text seen through a view are both read where they appear.
- A table drawn with lines is read as rows and columns: level and upright lines that cross make a grid, each space they close is a cell, and a space without a rule between two places spans both. Cells that hold texts and no drawing, next to each other, form a table when together they fill a rectangle of the grid. A ruled row whose places hold aligned lines of single texts is read one row per line. The occurrence of each text read there carries `table_index` and its one-based `table_cells`. A frame around a drawing and a grid of drawn symbols are no tables.
- Closed shapes are counted per layer and per block (`Layer KERB: 3 closed shapes.`); the size of each stands in its record. The extent of a layer that holds splines says that they are measured at points on them.
- Equal closed shapes are counted by size in sections of their own, after the counts: `Model space equal shapes` (`Layer COLUMN: 4 squares 14 × 14 mm; 2 circles of diameter 6 mm.`) and `Equal shapes in blocks` (`Block PIERS: 3 circles of diameter 2 mm.`). Shapes are equal when their kind and their sizes to four significant digits agree. Only sizes that occur at least twice are listed, most numerous first, at most 16 for a layer or block; further ones are counted. No places and no stored decimals: those stand in each shape's record. Beside the counts of a layer the lists crowded the counts out of a search, so a search unit of the counts never holds them.
- Each top-level object then has one JSON record line with its type, handle, layout, layer, stored appearance and values, in sections by layout and layer of about one passage each. Every line carries the layout and layer itself, so a passage cut anywhere keeps them bound to the handle. A long outline continues on lines that repeat the identity, up to 1,024 points; `points_not_listed` counts the rest, which stay in `doc.cad`. A mesh, stored as a polyface or polygon mesh `POLYLINE` or as `MESH`, gives its counts and lists its vertices the same way.
- Layers follow with their state and objects per layout, with total lengths, and block definitions with their members and sizes. A total adds the unrounded length of each object; when some objects of the kind have no length, such as a line with a coordinate that is not a number, it says over how many it runs: `LINE 2, total length 10 of 1 of them`. A drawing older than AutoCAD 2000 stores no line weights: its layers state `Default` and its records none.

The reading view omits invisible objects and attributes and objects on disabled or frozen layers. A block member on layer 0 inherits its placement’s layer. A block with only hidden placements has no member list, text or size in that view. Hidden members can still contribute a count. Treat `doc.cad["native"]` as potentially sensitive because it can contain hidden geometry and definitions.

What the file stores apart but draws as one is read as one. AutoCAD 2007 to 2013 store each further column of an MTEXT set in columns as an MTEXT of its own, and the frame of a framed MTEXT as an LWPOLYLINE, both listed in the ACAD extended data of the text. The columns read on in the text of the first, its occurrence lists their handles in `columns`, and neither the columns nor the frame are counted, measured or recorded as objects. A polyline fitted to a spline keeps the frame it was fitted to; its length, extent, closed shape and record follow the fitted curve, and `frame_vertices` counts the frame points left out.

The drawing reader retains records, texts and occurrences for up to 100,000 objects. Past that, objects are counted only: the counts, lengths and extents stay whole, `native` is null and `partial` is set. `native` is null as well, with a warning and `partial` set, when the model written as JSON would pass `max_output_bytes`: solids, pictures and proxies hold binary data that make it many times the size of the file. A block placed more than 1,024 times inside other blocks keeps the members of its first 1,024 such placements; the members of further placements add to the counts and extents only, and a warning names the block. A placement the file writes at the top is an object of its own: all of them keep their members, within the 100,000 objects. All searches over the views of one drawing, for the view of each text, rule, mark and closed shape and for the texts each view shows, share 20 million tests of a point against a view. A search that would pass them is left out whole: its texts are read where they are stored, and a warning says what is not stated. No count is given that was not counted to its end. The text lists at most 20,000 records, and a layout reads tables from at most 100,000 rules. In an `ingest()` packet, the drawing evidence can repeat a value if its compact JSON takes at most 1,024 characters. A larger value, such as the points of a long outline, appears in `drawing.omitted` with the occurrence that holds it whole.

An ASCII DXF states where each top-level object stands: the block record its owner names, its paper-space flag (group 67) and the block it is written in; each layout names the record it reads. A record is known from the table of records or, in a file without one, from the BLOCK that writes its objects. Where the decoder places objects otherwise than the file binds them, the file's binding is read, and a notice counts the objects. An owner that names no record leaves the paper-space flag to place the object, as in a drawing older than owners. An owner that the flag or the block contradicts proves nothing. Such an object, and in a DWG an object whose owner is not the space that holds it, is read under `Objects whose sheet is not stated`, with its texts, records and counts. Its evidence names the layout `(sheet not stated)`, whose entry in `layouts` has no definition and no `model_space`. No sheet, view or window is stated for it, and since such objects may stand in model space and on a sheet at once, no drawn table, outline or area name joins them by position.

`kind` is the entity name in the file, and `subtype` the finer class where one exists, such as `DIMENSION_LINEAR`. A polygon of AutoCAD Map is an `MPOLYGON`, although it is read like a hatch. Drawings before R13 can leave handles out. The reader then assigns them, counts them in `cad_assigned_handles` and adds a warning. `cad_version` is the version the file states. `cad_lettering` is `capitals` where more than half of the words that the drawing writes, in its texts, dimensions, leaders, attribute values and tables, are written in capitals, the convention of lettering standards; codes with a digit are not counted. The index text then writes those words in lower case (see [ingestion](ingestion.md)).

Review `diagnostics`, `partial` and the warnings. External drawings are not opened. Proxy objects, ACIS solids, dynamic actions, annotation scales and visual fidelity do not have complete semantic validation. A text-only DXF recovery is flagged. Encrypted drawings, DWG files from before AutoCAD 2.0 and unrecognized streams have no guaranteed reader. File coverage and coordinate agreement are [measured separately](../benchmarks/accuracy/README.md).


### Early CAD compatibility

If the first read of a text DXF finds no records, the reader can retry with normalized line endings or skip a damaged beginning before the first complete section. It can also resume across a damaged marker when the surrounding records establish the section boundary. A warning describes the repair, and the file digest still refers to the original bytes.

A cut drawing can retain layer names, styles and block names from its tables. The reader leaves out unfinished lettering if the available records do not establish its visibility. It can keep complete lettering when the cut is in a later alignment field.

The native text reader recovers a subset of pre-R2 DXF primitives, text and block records. These files use comma-separated coordinate records. Repeat groups, external shape libraries and unsupported instructions are not expanded. Review the partial flag before relying on the geometry.

DWG files of AutoCAD 2.0 to Release 9 (version codes AC1.50 to AC1004) are read natively from their records: entities, block definitions, attributes, layers and text styles. Linetype patterns, saved views and header variables are not converted. The layout follows the [public domain descriptions by Michal Josef Špaček](https://github.com/michal-josef-spacek/CAD-Format-DWG-AC1003).

- These files have no handles. `handle` is the hexadecimal position of the record in the file, and `cad_assigned_handles` counts them.
- They do not name their code page. Text outside ASCII is read as DOS code page 437 with a warning. Pass `encoding` to choose another one, such as `big5`.
- A record with an unknown layout is left out and counted in a warning. The copies of a repeated group are not placed.

Drawings of AutoCAD 1.0 to 1.4 have no reader. The error for any DWG that cannot be read names its version code and release.

An external converter can replace the native reader for recognized drawings before Release 10. Set `DOCTWILL_DWG2DXF` to the absolute path of a separately installed executable, such as `dwg2dxf`. It then has priority. The loader uses a temporary, local R12 DXF file, checks the intermediate size before parsing and gives the program 30 seconds. Documents from before Release 10 bypass the document cache. [dwg2dxf manual](https://www.gnu.org/software/libredwg/manual/html_node/dwg2dxf.html)

The original digest and file version remain attached to the result. Look for `cad_normalized_by`, `incomplete`, `cad.partial` and warnings. Treat handles as local to the normalized drawing. A definition-only drawing reads like any other: its overview, layers and block definitions, with the shown members of each block. Geographical metadata can similarly carry a design point without a drawn entity. A drawing that shows nothing has a warning that says whether it is blank or which layers hide its entities. `cad_hidden_entities` counts the entities left out because they are invisible or on layers that are off or frozen.
