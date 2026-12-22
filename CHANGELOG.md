# Changelog

## 0.3.2 (22 December 2026)

Every format was read side by side with other readers on public files. Differences that came from DocTwill were traced to their cause and repaired by general rules, each with a test of its own.

### Hidden text

- **Text drawn in metafile pictures (EMF and WMF)** is read in DOC, PPT, ODT, ODP and RTF files too, as in DOCX and PPTX, but only where every rule that could hide it can be read: cropping, the size the picture is drawn at, clipping inside the picture, the colour below its words, and hidden shapes, groups, slides, layers, styles and paragraphs. Where one of them cannot be read, the picture gives no text, and the warning "The text of a picture is not read: parts of it may be hidden." says so. In 0.3.1, DOC and PPT gave no text from such pictures.
- **PDF hides more:** annotations and form fields in layers that are switched off, the hiding flags of annotations when the file gives them by reference, and layers that a policy switches (`/OCMD`). A damaged file is rebuilt from its latest revision only, so text that a later save replaced or removed no longer comes back.
- **What else stays out:** HTML columns hidden by `<col>` or `<colgroup>`, rows and blocks with `visibility: collapse`, styles hidden behind CSS comments, and SVG parts that are not drawn or that their attributes hide. RTF paragraphs and characters whose style is hidden, also through the style that it is based on, and hidden WordArt. DOCX table rows, footnotes and endnotes that a tracked change deleted. Hidden layers and styles of ODP master pages. The alt text of pictures marked decorative.

### PDF

- Encrypted files that use different crypt filters for streams and for strings, `/Identity` included, give their text.
- Damaged files: a stream with a broken checksum keeps all of its text, ASCII85 data that begins with `<~` is read, and a rebuilt file takes the catalog and pages that are in use.
- Fonts: Chinese, Japanese and Korean text in simple fonts that use GBK, Big5, Shift-JIS or EUC-KR without a Unicode map; fonts that are not embedded and give only glyph numbers; predefined CFF character sets; the widths of the 14 standard fonts for letters beyond ASCII; and the names of Type 3 fonts.
- Words and spaces: fewer words are split or run together where letters are placed one by one or spread by letter, word or horizontal scaling; decimal separators stay with their digits; code keeps its operators, dots and braces; bold and italic marks no longer wrap a lone punctuation mark.
- Fonts that share a name keep their own widths, letters and weight, as in files where Word writes a font again for each section. False spaces in numbers and words go away, and such files give the same text in every run.
- A form that several pages draw, such as a header or a stamp, takes letter spacing and scale from each page.
- Reading order: two columns with full-width lines between them, cards side by side under their headings, rotated text, pages turned by 180 degrees, superscripts, and tagged lines whose parts are stored out of order.
- Arabic and Hebrew: text that the file marks as reversed, numbers with signs, and right-to-left table cells.
- Numbered list labels and note labels no longer get a bullet. A link marks only the words that it covers. A choice field gives the label of its value, and a field whose text repeats the page gives it once.

### Word (DOC, DOCX)

- DOC: the headers and footers that a section really shows, first page and even pages as set; the authors of comments; and the text of Word 6 and Word 95 files in other single-byte alphabets.
- DOCX: equations with their operators, fractions, roots and brackets; tabs set by position; emphasis inside a word; links in table cells; text in drawing canvases; parts that a document takes from other files (HTML, MHT, RTF, text, another DOCX); old horizontal merges of table cells; content bound to custom XML or to the document's properties; SmartArt in the order of its outline; and files with decimal or unusual measurements, which failed before.
- Both: the text of EQ and MACROBUTTON fields that hold no result.
- Templates and macro files (`.dot`, `.dotx`, `.dotm`, `.docm`) and Word 2003 XML documents are read as Word files.

### PowerPoint (PPT, PPTX)

- PPT: tables with merged cells, WordArt text, PowerPoint 95 decks with their titles and notes, and the slides before a damaged end of the slide list.
- PPTX: equations; links on shapes and fields; tabs inside a line; content written for newer versions of PowerPoint, in slides and SmartArt; and the preview pictures of embedded objects.
- Templates, macro files and slide shows (`.pot`, `.potx`, `.potm`, `.pptm`, `.ppsx`, `.ppsm`) are read as PowerPoint files.

### Excel (XLSX, XLSM, XLS, CSV) and macros

- The passages of a macro say what it tests, repeats and writes, in the order of the code. A macro split into several passages keeps its name, its trigger and the conditions around each part, and a macro of thousands of lines is split in seconds, not minutes.
- `include_macro_source` in `load()`, `ingest()`, `convert()` and `convert_all()`, and `--include-macro-source` on the command line, add the source of each macro with its line numbers. It is off by default, because code can hold passwords and paths; a locked project and the code of a hidden sheet stay out, with a warning.
- New passages: Power Query queries and data connections, conditional formatting, form and ActiveX controls with the cells that they link, Ribbon buttons and the macros that they call, the titles and captions of UserForms, and every workbook, sheet and form event. The overview lists named values and formulas, and more Excel functions are told in words.
- The macros of old `.xls` workbooks are read.
- Templates and add-ins (`.xltx`, `.xltm`, `.xlam`) give passages in `ingest()` and chunks in `convert(to="chunks")`, which called them unsupported although `load()` read them. So does a workbook with an unknown extension. `read_workbook()` opens templates and add-ins, `.xlt` and `.xla` included.
- XLS: the cell formats of Excel 3 and 4 files; a workbook without format records shows its cells.
- XLSX: spaces at the edges of text runs are kept. Excel comments that have no drawing part, and the threaded comments of Excel 365, are found: `ingest()` gives them as notes, and `load()` leaves them out and counts them in `hidden_content`, as it does other notes. Excel 2003 XML workbooks are read as sheets.
- CSV: a first line `sep=;`, as Excel writes it, sets the separator and is not data.

### OpenDocument, RTF and others

- ODT: the headers and footers of the master page in use, links, and formulas. ODP: slide headers, footers and dates, the fixed text of master pages, and formulas. ODS: cell annotations are counted in `hidden_content` as notes. Flat OpenDocument files (`.fodt`, `.fods`, `.fodp`) are read like the packed ones.
- RTF: WordArt and watermark text, and the text of a cell around a nested table in its place.
- HTML: the labels and links of image maps.
- Email: calendar invitations, contact cards, enriched and rich text, text parts without a subtype, read receipts, and CSV, TSV and Markdown attachments. A message that ends after its headers keeps its last one.
- Text files with a UTF-32 byte order mark, Unicode escapes in JSON Lines, and Unicode escapes in the single-line texts of CAD drawings are read as the characters they stand for.
- An Office or OpenDocument package that is cut off inside its last entry keeps the parts that can be checked.

### Compatibility

- Passages change for workbooks with macros, formulas, named values, controls, queries or conditional formatting, and for files of the formats above that now give more or less text. Rebuild the passages of such files.
- A DOC, PPT, ODT, ODP or RTF file with a metafile picture whose text is withheld is `partial`, with one warning. Code that treats `partial` as a failure should check the warning.
- PDF: annotations and form fields in hidden layers no longer appear, and neither does text that a later revision replaced when a damaged file is rebuilt.
- `Loader.batch()` and `doctwill --format batch` read the files named `.xltx`, `.xltm`, `.xlam`, `.xlt`, `.xla`, `.ppa`, `.ott`, `.odm`, `.oth`, `.ots`, `.otp`, `.fodt`, `.fods` and `.fodp` in a folder or an archive, and `UnifiedDocumentLoader` reads them in a folder. Before, such files were passed over in a folder and gave an error in an archive. `DocumentFormat` has a member for each.
- Files named `.dot`, `.dotx`, `.dotm`, `.docm`, `.pot`, `.potx`, `.potm`, `.pptm`, `.ppsx`, `.ppsm`, `.fodt`, `.fods` or `.fodp`, and Word 2003 XML and Excel 2003 XML files, are now documents of their kind.
- Rust: `Options` has a new field, `include_macro_source`. Code that builds `Options` with a struct literal must add it, or end with `..Default::default()`.

### Known limits

- A PDF still gives text that a person does not see in four cases: white text on a white fill, text that a clipping path cuts away, the text of an annotation outside the visible page and the part of a line that begins outside it, and text of a tiny or zero size.
- PowerPoint 95 decks give no text from metafile pictures.

## 0.3.1 (21 December 2026)

Repairs of what a trial of 0.3.0 with files of its own found, and of what a look at the public files that 0.3.0 read without giving a word showed.

### Fixed

- **Passages hold the words of the file.** `R&D` reached the model as `R&amp;D`, `< 5 mg` as `&lt; 5 mg`: passages and excerpts were cut from the rendered Markdown. Now only the Markdown output escapes. Spans, citations and index texts count the plain characters.
- **Rows, columns and sheets with an empty hidden flag are shown,** as Excel and LibreOffice show them. PHP_XLSXWriter 0.36 to 0.38 writes `hidden=""` on rows with a height or a style, and 0.3.0 read such workbooks as nearly empty. A flag that is neither true nor false still hides.
- **One damaged part costs itself, not the file.** A damaged style sheet, numbering, theme, slide layout or master, relationship part or document properties of a Word, PowerPoint, Excel or OpenDocument file no longer fails the file; a warning names the part. What a lost style or number format could hide is left out.
- **What slide layouts and masters hide stays hidden,** and so does the fixed text of layouts that only hidden slides use.
- **OCR with Tesseract measures the lines of a scan by their letters, not by specks.** On 1,720 made-up scans the share of words read rises from 88.4 to 89.9 %; on 326 degraded image scans in nine languages that a separate review made, from 79.6 to 85.0 %, against 87.1 % for Tesseract alone. Chinese, Japanese and Korean are enlarged as in 0.3.0.
- **PDF forms:** text in a form that a large page calls right after another operator, and in a form whose dictionary holds another `/Subtype` first (as Acrobat's Fill & Sign writes it), is read.
- **Macros:** `Columns(2)` is told as column B, not as row 2; `Sheets(2)` counts as unresolved, since a position is no name.
- **Messages:** a wrong path is named by every reader of a path, as `convert()` did. A folder given to the command line points to `--format batch`. A missing Tesseract is not called an invalid option. `rows(table=...)` with a name that selects no table lists the visible tables. A partial Power BI report names the visuals and definitions that were not read.
- A slide with no text whose background or layout shows a picture says "only pictures. OCR may be required." instead of "No text or picture".

### Added

- **The text of EMF and WMF pictures in DOCX and PPTX files,** as a reading of the picture, so that citations mark where it comes from. A picture that may hide part of its text gives none of it and says so: when it is cropped, drawn at no size, clips its drawing, or writes in the colour of a fill below. For now that withholds most metafile text; pictures in DOC, PPT, XLSX and XLSM are not read this way.
- **A workbook saved without calculated results** says how many formulas have none, and shows each formula beside its placeholder.

### Compatibility

- Passages and excerpts change wherever a file holds signs that Markdown escapes; the Markdown, text, HTML, XML and JSON outputs do not. Rebuild the passages of such files to get the repaired text.
- A Word or PowerPoint file with a metafile picture whose text is withheld is `partial`, with one warning, where 0.3.0 gave `ok` without reading that text; in DOC and PPT files, whose pictures are not read this way, every metafile picture that draws words is counted so. So is a file with a missing or damaged part that 0.3.0 did not name; the warning now names the part. Code that treats `partial` as a failure should check the warning.
- `convert_all()` gives a workbook with formulas without results as `partial`, as `ingest()` did. Messages say more, so code that matches their wording may need a change; Python errors for a missing path carry `errno` and `filename`.
- Some errors have another kind: in Rust a folder now gives `Error::Io` (`IsADirectory`) instead of `Error::Invalid`, and a wrong Power BI table name `Error::Option` instead of `Error::Invalid`; in Python, `rows()` of a Power BI file with several tables and no `table=` raises `DocumentError` (a `ValueError`).
- The document cache starts afresh.
- Rust: `Document` has a new field, `unescaped`, the text of escaped blocks without their escapes, for passages. Code that builds a `Document` with a struct literal must add `unescaped: Default::default()`.

### Known limits

- A damaged slide still costs the deck, and a damaged sheet often the workbook.
- Scans tilted by two degrees or more are read poorly by Tesseract; straighten them first.

## 0.3.0 (21 December 2026)

### Added

- **Power BI files:** reports (`.pbix`), templates (`.pbit`), projects (`.pbip`, with their report and model folders) and tabular models (`.bim`, TMDL). `load()`, `convert()`, `ingest()` and the command line read them like any other document. [Guide](docs/powerbi.md)
  - The report: its pages in order, the title, kind and fields of each visual, and the texts.
  - The model: tables, columns, descriptions, measures with their DAX formulas, relationships and source queries. For a `.pbix` they come out of the binary data model in the file.
  - The data: the stored rows of the visible columns of a `.pbix`. `load()` and `convert()` give them up to the limits of the loader, `ingest()` at most 1,000 rows of a table and none of a DAX calculated table, whose formula is a passage. Rows are read as saved, without the model's row-level or object-level security; a warning says so when the model declares it.
  - The numbers that a chart shows are computed by Power BI when the report is opened. They are not in the file, so the output says so and gives none.
  - Hidden pages, visuals, tables, columns and measures stay out and are counted. A visible formula, query or visual field can still name a hidden table or column. Recognized credentials are withheld. Nothing is evaluated, refreshed or opened.
- `Loader.rows(path, table="Sales")` and `doctwill report.pbix --format rows --table Sales` stream one table of a `.pbix` in full. A missing value is `None`, and `warnings` names what was left out. The stream has no total limit: with untrusted files, limit what you read.

### Compatibility

- All other formats give the same output as 0.2.2 (checked on the 1,593 development files of the benchmark). Files named `.pbip`, `.pbir`, `.bim` or `.tmdl`, which 0.2.2 read as JSON or text, are now Power BI documents.
- In a folder or ZIP, a Power BI project is one document. Its JSON and TMDL parts no longer appear as documents of their own.
- Rust: `Format` has six more variants, so an exhaustive `match` needs them.

### Known limits

- Rows of a table with more than one import partition, as incremental refresh makes them, are left out with a warning. DirectQuery tables and live connections hold no rows.
- Rows are read only when the model declares the storage version that Power BI Desktop writes (`BackupRestoreSyncVersion` 140), as all 21 public reports that we tried do. Another file keeps its pages and its model, and a warning says that the rows are missing.
- Power BI keeps one spelling for values that differ only in case, so a text can differ in case from its source.
- Paginated reports (`.rdl`) are not read as reports yet.

## 0.2.2 (20 December 2026)

### Fixed

- PDF: a ruled table no longer turns the columns of text beside it into a table, and its rows no longer appear a second time as plain text.
- PDF: records that share one ruled row, each with amounts of its own, can be read as one row per record. When the lines leave doubt, for example two amounts in a single column or a name that may go on in the next line, the row stays as in 0.2.1.
- PDF: a heading over several columns now reaches every search unit of its table, as in `Sales / 2025`, the heading with the column name below it. Later units held the values without their names. In Markdown the second header row of such a table is written with `<th>`; 0.2.1 wrote `<td>`.
- PDF: two parts of one table on a page are joined when the lower part starts with data in the same columns. 0.2.1 could take that row of data for the column names.
- PDF: in a tagged PDF, the end of a line is no longer separated from its start.
- PDF: more page numbers, and running heads and feet that are links, go to `metadata["page_furniture"]` when the page or the pages next to it show what they are. A value beside its label at the foot of a page, a total above the page number, a counting heading such as `Question 6` above its own text, and the only contact line of a letterhead stay in the text.
- `ingest()`: rows of a table that differ from other rows only in their amounts now have search units of their own, above all in CSV, XLS and ODS files. Before, they were dropped as repeats. When two short tables would get the same search text, each of their rows gets a unit with its amounts and column names. Passages and `records()` do not change.

### Compatibility

- Text, tables and passages of some PDFs change. Of 6,000 public PDFs, 437 read differently from 0.2.1. An AI model compared 100 of them, chosen by a fixed rule, with images of their pages: 91 were better, 1 was worse, 4 were equal and 4 were mixed. Rebuild an index to get these changes.
- Other formats give the same text, tables and passages as 0.2.1. Their search units change only where table rows differ in nothing but their amounts. Rebuild an index made from `packet.units` to get these changes.

### Known limits

- PDF: in a ruled table, a label that wraps onto a second line beside two amounts in each of two columns can still be read as two records.

### Documentation

- 0.2.1 also stopped text recovery on encrypted PDFs: the main reader alone reads them. The notes of 0.2.1 did not say so.

## 0.2.1 (19 December 2026)

### Fixed

- Text recovery no longer runs the process out of memory on a PDF whose object streams unpack to millions of objects. Complex pages of such a file are not read a second time, and a warning says so.
- `ingest()` keeps the running head of a PDF that says nothing else, also when its pages hold pictures. It called such a document empty.
- Several kinds of damaged or crafted PDF no longer stop the process during text recovery.

### Documentation

- The results page adds a third answer set, 994 questions on 395 new public files, the only blind one, and the answers with Gemini Embedding 2 beside the small local encoder. [Results](docs/results.md#answers-to-questions)
- The results page now says how often each answer set was read. The newly collected documents were read three times, files of them were opened after the first reading, and that first reading stands beside the last; 0.2.0 said that they were read once. No held-out benchmark file was opened for a repair, but their scores and those of the new documents helped choose the last work on PDF and PPTX. The totals of olmOCR-bench were measured during the work on the layout. [How often each set was read](docs/results.md#how-often-each-set-was-read)
- The migration guide has a section for users who come from 0.1.0 on PyPI.
- The trademark policy of `doctwill-pdf` links the upstream FORKS.md that it names.

## 0.2.0 (19 December 2026)

### Added

- `convert()` returns Markdown, plain text, HTML, XML, JSON or cited passages.
- `convert_all()` returns an ordered result for each file in a folder, ZIP, TAR or input list.
- `Loader.rows()` streams CSV and TSV rows from UTF-8 files.
- `Loader.records()` streams JSON Lines values with their source line numbers.
- `to_png()` returns a list of PNG byte strings for a supported picture or PDF without running OCR.
- `doctwill --to` selects a rendering format for a single document.
- OCR reads supported pictures at their places in documents, slides and workbooks.
- `video=` can turn embedded recordings into timed descriptions of speech, screen text and actions.
- Picture support includes multipage TIFF, HEIC, AVIF, JPEG 2000, JPEG XL and JPEG XR.
- DWG and DXF expose placed objects with their layout, layer and handle.
- Worksheet formula passages group copies of the same calculation and describe their visible inputs.
- Macro passages describe procedures and the controls that invoke them.
- The Python package includes typed workbook, layout and agent readers in one installation without extra Python packages.
- `DocumentFormat` covers every native format name and recognized filename extension.
- OCR and `to_png()` render supported SVG, EMF and WMF drawings, including EMZ, WMZ and SVGZ.

### Changed

- Rebuild stored indexes and refresh saved source citations. [Migration guide](docs/migration.md#changes-since-011)
- Review the fields and units your application embeds. [Installing and updating clients](docs/migration.md#installing-and-updating-clients)
- Check updated headings, table ranges, PDF box origins and the blocks of placed PDF graphics in saved output. [Migration guide](docs/migration.md#changes-since-011)
- PDF text leaves out page numbers, running heads and running feet that the file tags or its pages prove. Unless the file tags it, the first copy of a repeated line stays in the text. `metadata["page_furniture"]` lists every line that is left out. [What counts](docs/ingestion.md)
- Update per-file status and warning handling for partial reads. [Migration guide](docs/migration.md#changes-since-011)
- Review worker settings and package limits when upgrading batch jobs. [Migration guide](docs/migration.md#changes-since-011)
- `max_archive_bytes` defaults to 512 MiB instead of 256 MiB, so large workbooks of several hundred MiB unpacked read. The worst case of one file doubles; set it lower for untrusted uploads. The batch read-ahead stays at 256 MiB.
- Update custom OCR callbacks and references to OCR blocks. [Migration guide](docs/migration.md#changes-since-011)
- Allow the new workbook passage kinds in clients. [Workbook passages](docs/migration.md#workbook-passages)
- Update exhaustive matches and direct struct construction in Rust clients. [Rust callers](docs/migration.md#rust-callers)
- `ingest()` gives the speaker notes of PPTX, PPT and PPS slides as search units of their own. `read_layout(..., include_notes=True).chunks()` now gives each PPTX slide's notes after its text under `Notes`, where it left them out; their blocks' `source` gains `"type": "notes"`, and a line break within a paragraph of the notes starts a new line. [Migration guide](docs/migration.md#changes-since-011)

### Fixed

- `batch()`, `batch_files()`, `convert_all()`, `ingest()` and `doctwill -f batch` read a folder or a list of any size. `max_entries` still bounds the members of an archive.
- PDF text joins a word that the end of a line divides with a hyphen, unless the document shows that the hyphen belongs to the word.
- PDF Markdown writes one link for a phrase that the file links line by line.
- PDF text preserves word spacing in supported runs of individually positioned letters.
- PDF font mapping distinguishes character codes that have the same value but different lengths.
- PDF reading keeps consecutive glyphs in vertical captions together.
- Cross-page PDF table links keep the source page of each part.
- `ingest()` and `convert(to="chunks")` name the columns of a PDF table part that prints no header of its own with
  the header of the part that heads the table.
- A PDF table part that prints other column names in bold keeps them as its `header` instead of being marked
  `inherited` with the names of the part before.
- Word keeps automatic numbering for lists and headings.
- Word preserves the footnote and endnote marks that the document sets.
- Word reads section headers and footers at the corresponding section boundaries.
- PowerPoint keeps shapes in slide order.
- Presentation output counts hidden slides and speaker notes while omitting their text.
- Worksheet tables keep headers and cell positions through merges and blank rows.
- Charts that plot visible cells omit points from hidden rows and columns.
- Workbook ingestion reads each XML part using its own encoding.
- The typed workbook reader reads supported BIFF8 tables directly.
- Binary Word documents keep their list labels.
- OpenDocument tables preserve declared headers and repeated cells.
- CAD tables drawn with lines keep their source layout and layer.
- An HTML table cell with a zero row span extends through its row group.
- Malformed JSON Lines records remain as text while intact records stay structured.
- An unclosed CSV quote can leave the affected record and subsequent lines as source text.
- Damaged Office packages can retain verifiable parts and report the damage in a warning.
- A cut worksheet can retain complete cells from its last readable row.
- A cut Office or OpenDocument body can retain complete paragraphs, table rows or shapes.
- Damaged XML can return readable text with a warning at the first fault.
- PDF fonts can resolve inherited character-code maps.
- JPEG XL decoding uses a dedicated stack for deeply nested decoder data.
- Workbooks warn about incomplete worksheet XML or shared strings even when the ZIP directory is intact.
- Tagged PDF words stay together when an overlapping blank is marked as layout.
- HTML keeps the alternative text of an inline picture when OCR cannot read it.
- Drawings can render long plotted curves that run in one direction.
- PDF extraction can preserve the digits and separators of amounts and dates beside Hebrew or Arabic words.
- PDF extraction can read words in the correct order when a simple Arabic font supplies joined letter forms.
- PDF extraction can recover Arabic reading order when a LibreOffice substitute font draws joined letters in separate text segments.
- A missing percent or currency sign no longer reverses Hebrew words during PDF text recovery.
- PDF extraction preserves spaces beside right-to-left words and keeps Hebrew lines with punctuation in reading order.
- Text DXF can recover readable sections after damage to line endings or section markers and retain declared names from cut tables.
- PDF extraction keeps words together when a text adjustment only cancels negative character spacing.
- Email can retain files and attached messages from a body version whose text was skipped.
- OCR can read visible inline email pictures in an alternative HTML body.
- The XLS reader opens supported workbooks protected with Excel’s built-in default password.
- The XLSX and XLSM readers open Standard AES-128 workbooks protected with Excel’s built-in default password.
- Very long drawings can render at a reduced resolution.
- Metafile alpha blending uses the selected rectangle of the source picture.
- Justified PDF lines can recover narrow word spaces when repeated gaps and glyph positions support the breaks.
- PDF Markdown preserves measured word spaces between Hangul syllables.
- Repeated use of a PDF form preserves the replacement text and artifact marks at each placement.
- TIFF reads supported layouts with separate color planes and applies declared transparency once.
- Animated PNG with 16-bit samples uses its first animation frame when it can be decoded.
- Icon entries tied on pixel area and color depth use the first image in file order.
- Picture decoding accepts supported CMYK PAM files, bitmaps with a zero pixel-data offset, cropped HEIC views and EPS previews with carriage-return line endings.
- HTML keeps links, headings, lists and table structure around inline OCR readings.
- Built-in PDF font metrics help keep words together when standard fonts omit glyph widths.
- Saved MHTML uses picture locations in its MIME parts to resolve inline images and apply the HTML visibility rules.
- Damaged uncompressed SVG can return readable text with a warning. Ingestion reports `partial` even when a cut in the first tag leaves no text.
- HTML keeps each picture’s alternative text when repeated placeholders yield no OCR text.
- A PDF with invalid cross-reference stream field widths can rebuild its object index.
- Binary Word reads apply paragraph and character styles and text-piece properties when withholding hidden text, with a warning if hidden text may remain.
- OCR can retain PDF text and workbook cells when a page or picture cannot be drawn because of damage.
- Tagged PDF elements keep separate letters or words when each matches the replacement text it supplies.
- OpenDocument metadata flags embedded charts and documents that the reader leaves out.
- On untagged right-to-left PDF lines, separately drawn percent, currency, plus and minus signs can stay with the numbers they touch.
- JPEG XL rejects more than 500 supporting frames or patch work beyond a limit based on 64 image areas.
- PDF streams whose `/Filter` or `/DecodeParms` entry is an indirect reference are decoded.
- A PDF page that names a large colour profile or spot-colour function thousands of times no longer keeps text recovery busy for minutes.
- PDF extraction reads Arabic text of composite fonts in reading order when the joined letter forms show that it was drawn in visual order.
- A PDF vowel sign or other combining mark drawn on the blank between two words stays with the nearer letter.
- PDF annotation contents and form field values keep the stored order of their right-to-left text.
- TeX bitmap fonts in the T1 (Cork) or OT1 encoding give accented letters, ligatures, quotes and dashes when the glyph widths prove the encoding. Glyphs without a Unicode mapping are still left out with a warning.
- A PDF font whose CFF program names no glyphs, and whose dictionary has no encoding or Unicode map, reads its codes as ASCII when the glyph widths prove it.
- PDF words that a page places one by one with a text matrix keep the blank between them.
- PDF word gaps in a simple font that puts another character at code 32 are measured against the font's own space or a default space.
- Quotes and marks beside a PDF word gap no longer let a blank into scripts written without spaces, such as Chinese.
- PDF text inside a graphic marked `PlacedPDF` becomes a block of its own at the graphic's place, and text that the graphic's clip hides is left out.
- PowerPoint 97 to 2003 slides whose shapes only point to the outline give their text, also after an outline entry that holds no text.
- Word keeps the text boxes of list items and places them after the item.
- Word keeps the blank between an automatic list label and its text when the label's own text ends with it.
- RTF warns with the number of words left out when a damaged style sheet holds the text of the document.
- XLSX and XLSM text leaves out the notes and comments of cells and counts the shown cells that hold them under `notes` in `hidden_content`.

### Safety

- Input, archive, output, picture and cell limits bound their respective operations.
- Folder reads keep recognized drawings without a usable preview and report a warning when OCR and image extraction are off.
- A PDF that needs a nonempty password to open returns a document error.
- Workbook analysis inspects formulas and macros without executing them.
- Linked pictures and recordings stay unopened.
- Email withholds inline pictures referenced only in HTML content it identifies as hidden.
- Recording analysis checks the visible playback interval before sending media.
- PNG export reports an error if a PDF page exceeds the image drawing limit.
- PNG export rejects JPEGs with missing scan data.
- PNG export rejects a recovered PDF page when it is missing content used to draw the page.

### Speed

- Batch readers read ahead within a byte budget and deliver results in order.
- Eligible PDF pages are read in parallel and returned in page order.
- PDF rendering reuses decoded images across placements on a page.
- Wide PDF rows skip unnecessary glyph overlap checks.
- Repeated pictures can reuse an OCR reading within a document.
- Metafile rendering reuses the latest matching rectangular clip.
- Metafile rendering reuses font and glyph lookups for text drawn one character at a time.
- Workbooks unpack a shared picture part once, even when several cells or drawing anchors use it.
- CAD leader target searches count visits to nested block arrays within their work limit.
- PDF text recovery limits the work spent retrying malformed text, including unclosed strings in long arrays.
