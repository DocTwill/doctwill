# Changelog

## Unreleased

Passages change where a document has small tables or tables with merged cells: in PDF, Word, PowerPoint, OpenDocument, RTF, HTML and Markdown files. Rebuild an index that holds such files. The passages of XLSX and XLSM worksheets and the output of `load()` stay the same, but for the [paths of local files](#paths-of-local-files) that they name.

- **A small table shares its passage with the text beside it.** Before, each table ended a passage, so a hit on a table gave the model the table alone, and a hit on the lines above it, which say what it shows, gave those lines alone. Now a table smaller than a search unit takes the nearest paragraphs above and below it while all of it fits in one excerpt, and both are found. The packet keeps the kind, the cells and the headings of its table, and `evidence` says which block is the table.
- **A hit on a part of a short passage gives the whole passage,** where that fits in an excerpt.
- A heading of several lines stands once in a passage, and an empty table with merged cells is left out like any other empty table.
- **The title of a group of rows stands once.** In a table with merged cells, a passage, a search unit or an excerpt that begins inside a group repeats all titles of the group once, at its start and in their order. Inside, a title stands only where the table has it. This removes a known limit of 0.3.2, which wrote the titles before every row: on 4,990 public PDFs the passages of such tables are 8 % shorter, and a table with two titles above each group of short rows loses a third of its length.
- **The search text of these tables leaves out the addresses of the cells,** because no question asks for them: `Load R3C2=44` reads `Load 44`. Passages and excerpts keep them. In those PDFs, a word search for a title, the first cell of a row and the name of a column finds the row among the first five search units of its file for 96 % of 2,714 rows, up from 91 %.
- A row below long titles is no longer cut in two where it fits on one line, and a long value keeps the label of its row where the titles find no room.

### Paths of local files

- **What is written about macros, queries, connections and formulas names a local file without its folders,** because they often hold the name of a person: `opens file [folder]\prices.xlsx`, and `[folder]` alone where no file is named. In 0.3.2 only `File.Contents` and `Folder.Files` of Power Query leave them out, and every other path stands whole in the passages. The repair covers macros, Power Query, SQL text, connections, formulas, defined names, input rules, conditional formats, controls, the source ranges of charts, the overview of a workbook, Power BI models and the packets of `read_agent()`, also where constants, variables, parameters or the fields of a record hold the pieces of a path, and where the words about a formula or a macro take a path from a cell. [What counts as local, and what can remain](docs/industry.md#paths-of-local-files)
- An index that 0.3.2 or an older version made of such files still holds the paths. Rebuild it.
- What the cells, notes and text boxes of a sheet show stays as written. `include_macro_source=True` gives the source of macros as it is, and `load(include_formulas=True)` the formulas as they are stored.
- A file on a server has its name in the steps of a macro: `opens file [folder]\stock.xlsx`, where 0.3.2 says `opens a file`. `File.Contents` says `[folder]\prices.xlsx`, where 0.3.2 says `prices.xlsx`.
- In SQL text and in Power Query, the value of a field with a name such as `pw`, `pin` or `password` stays out: `WHERE pw='[withheld]'`. A warning says so.

### Memory

- **A process that reads many files of mixed formats holds about as much memory as with 0.3.1 again.** Over 1,760 public files, at the median, it holds 118 MiB in `load()` (204 with 0.3.2, 113 with 0.3.1) and 171 MiB in `ingest()` (253 with 0.3.2, 204 with 0.3.1). The allocator gives free memory back after a hundredth of a second, as before 0.3.2, and not after a tenth. That costs about 2.5 % of the processor time. `MIMALLOC_PURGE_DELAY=100` in the environment sets the tenth of a second of 0.3.2.

## 0.3.2 (22 December 2026)

PDF, Office, OpenDocument, RTF, web, mail and text files were read side by side with other readers on public files, and again with files made for the purpose. What DocTwill got wrong was traced to its cause and repaired by general rules, with tests. Passages change in three of four PDFs and in about three of ten other files, so rebuild an existing index.

### Hidden text

- **PDF leaves out what the page hides:** words in the colour of what lies under them, such as white on white, words under a painted shape, clipped words, words outside the page, smaller than a point, without opacity or not painted, and the same in form fields, notes and stamps. Words under or on a picture still count as shown. Annotations and fields in layers that are switched off stay out, also when the file sets that by reference or by a policy (`/OCMD`), and a damaged file is rebuilt from its latest revision only. `hidden_content` counts what was left out.
- **Text drawn in metafile pictures (EMF and WMF)** is read in DOC, PPT, ODT, ODP and RTF files too, as in DOCX and PPTX, and piece by piece: only what the crop, the clips, the shapes painted over it and its own colour surely leave visible. The rest stays out, and a warning counts it. A picture whose place, size or hidden flag cannot be read gives no text. WMF pictures without a file header whose vertical axis points up came out empty and are read now. In 0.3.1, DOC and PPT gave no text from metafile pictures.
- **Old Office files:** hidden shapes, groups and placeholders of PPT decks stay out one by one, so that a damaged shape no longer takes the text of its slide with it. A deck without text on its slides no longer gives the words of deleted slides. Hidden and deleted text of Word 2, 6, 95 and 97 files stays out, also in notes and text boxes.
- **Other formats:** Word notes and comments that no visible text refers to, text boxes that Word hides, and DOCX table rows, footnotes and endnotes that a tracked change deleted. Web pages and mails: what a style sheet hides, the preview line of a mail, collapsed rows and columns, styles hidden behind CSS comments, and SVG parts that are not drawn. Hidden paragraphs and characters of RTF, also through the style that they are based on. Hidden layers and styles of ODP master pages. The alt text of pictures marked decorative.

### PDF

- Tables: a table with upright rules only keeps its rows apart in most files that paint it row by row, and more values of a table without lines stay in their column, also where a row lacks one. Tagged tables keep their merged cells and every line of a cell, and a worksheet that Acrobat printed keeps its columns where each page repeats their names. A part of a table on a later page takes the header that the page repeats. The passages of a table carry its caption (those of its later pages often do not), the title of its group of rows and the last heading before it, where 0.3.1 could name an older one. The lines of squared paper are no table.
- Lists inside lists keep their levels, and numbered list labels and note labels no longer get a bullet. Pages turned on their side are read like any other.
- Words: a word stays whole where a letter of another font stands inside it, as in Czech, Slovak and Polish files (`označené`, not `ozna čené`). A word that is divided at the end of a line is whole again in bold text and in the cells of tables too. On 9,972 public PDFs all of this made 25,521 words whole that 0.3.1 split, split 922 others and joined 1,368 with their neighbours. Code listings keep their words whole, raised and lowered letters stay in their line, decimal separators stay with their digits, and fewer words are split or run together where letters are placed one by one or spread apart. Brackets, minus signs and other signs that a file sets in a font of their own beside a word stay.
- Reading order: two columns with full-width lines between them or under a title in several fonts, three and more columns that stand close together, cards side by side under their headings, rotated text, pages turned by 180 degrees, and tagged lines whose parts are stored out of order.
- Fonts that share a name keep their own widths, letters and weight, as in files where Word writes a font again for each section. False spaces in numbers and words go away, and such files give the same text in every run. A form that several pages show, such as a header or a stamp, takes letter spacing, scale, colour and clip from each page.
- Fonts: Chinese, Japanese and Korean text in fonts with GBK, Big5, Shift-JIS or EUC-KR and no Unicode map, fonts that are not embedded and give only glyph numbers, letters beyond ASCII in the 14 standard fonts, and Chinese and Japanese punctuation that stands alone.
- Arabic and Hebrew: text that the file marks as reversed, numbers with signs, right-to-left table cells, and Hebrew lines that Word writes in pieces, in which words could stand backwards or in the wrong order. A sign of Arabic, such as the ornate parentheses that some programs write for plain ones, no longer turns the words of another script around.
- Encrypted files that use different crypt filters for streams and for strings give their text, a stream with a broken checksum keeps all of its text, ASCII85 data that begins with `<~` is read, the text behind an inline picture whose data holds the letters `EI` is no longer lost, and a damaged file that is rebuilt takes the pages that are in use.
- A link marks only the words that it covers. A choice field gives the label of its value, and a field whose text repeats the page gives it once.

### Word (DOC, DOCX)

- **Footnotes and comments stand after the text that refers to them,** as Word shows them beside it, and endnotes at the end. Tables and lists inside a note stay in it, and a sign of a symbol font can be the mark of a note.
- A paragraph in the `Title` style is a heading, and captions in the `Caption` style go into the passages of the table beside them, in any language (in a DOC file only a caption above the table). A DOC file without outline levels gets headings by the look of its lines, but none from lines without letters or from a contents list.
- Lists: an item keeps its level when one list stands under another, a numbered heading after a list stays a heading, and legal numbers keep their leading zeros. A drop cap of a DOCX file is read with its word. Old form fields show their state: `☒`, `☐` or the chosen entry. Control characters no longer come out as text.
- DOC: the headers and footers that a section really shows, the authors of comments, inserted symbols, and the text of Word 6 and Word 95 files in other alphabets.
- DOCX: equations with their operators, fractions and roots; tabs set by position; emphasis inside a word; links in table cells and old horizontal merges of cells; text in drawing canvases; parts from other files (HTML, MHT, RTF, text, another DOCX); content bound to custom XML or to the document's properties; SmartArt in the order of its outline; and files with decimal or unusual measurements, which failed before. EQ and MACROBUTTON fields without a result give their text in DOC and DOCX.
- Templates and macro files (`.dot`, `.dotx`, `.dotm`, `.docm`) and Word 2003 XML documents, with their inserted text and comments, are read as Word files.

### PowerPoint (PPT, PPTX)

- **PPT decks have their bullets, numbers and list levels,** which were missing before. PPTX lists have the right number, letter and level.
- Signs of symbol fonts such as Symbol and Wingdings are read as the signs that they show: `5 μm`, not `5 mm`. The field for the slide number gives the number of its slide.
- Speaker notes keep their bullets and numbers, the lines of a SmartArt diagram stand below the ones that they belong to, and the texts of a group stay together. The passages of a slide table name its values by their columns, as in every other format.
- **The pictures of a PPT deck stand on their own slide,** where 0.3.1 put many on another slide or on the last one. Pictures of the masters come once for the deck, and those left over from an earlier save stay out.
- PPT: tables with merged cells, WordArt, PowerPoint 95 decks with their titles and notes, and the slides before a damaged end of the slide list.
- PPTX: equations, links on shapes and fields, content written for newer versions of PowerPoint, the preview pictures of embedded objects, and the titles of decks from ONLYOFFICE, whose empty placeholders no longer give their prompts.
- Templates, macro files and slide shows (`.pot`, `.potx`, `.potm`, `.pptm`, `.ppsx`, `.ppsm`) are read as PowerPoint files.

### Spreadsheets (XLSX, XLSM, XLS, ODS, CSV)

- Tables below each other are read apart in more cases: without a blank row where a title, or the same word or none at the left, marks the new names, and beside a longer table that fills the blank rows. Several tables in one CSV file keep their own names.
- The groups of a report keep the names of their columns when blank rows or titles part them. The new field `header_table` of a table says which table holds those names.
- Column names are found below the lines of a form, below sums and codes, some blank rows above their values, beside names merged over several rows, and in names such as `65+`. XLSX passages have the names of columns in plain type.
- Search units repeat long column names in a shorter form instead of leaving them out, and name the group that their rows belong to. A row too long for a unit is cut between its cells, and each part names its columns.
- Texts show under number formats whose part for texts says `General`, no row is lost where no-break spaces stand around its values, and spaces at the edges of text runs are kept.
- Excel comments without a drawing part and the threaded comments of Excel 365 are found: `ingest()` gives them as notes, and `load()` counts them in `hidden_content`, as it does ODS annotations.
- Excel templates and add-ins (`.xltx`, `.xltm`, `.xlam`) and workbooks with an unknown extension give passages in `ingest()` and `convert(to="chunks")`, which called them unsupported although `load()` read them. `read_workbook()` also opens `.xlt` and `.xla`.
- XLS: the cell formats of Excel 3 and 4 files, and the cells of a workbook without format records. Excel 2003 XML workbooks are read as sheets. A first line `sep=;` sets the separator of a CSV file and is not data.

### Macros and formulas

- **The words of a macro say what it tests, repeats and writes, in the order of the code,** and what it does with mails, charts, files, dialogs and errors. What has no words stands as the code writes it. A macro in several passages keeps its name, its trigger and the conditions around each part, and one of thousands of lines is split in seconds, not minutes.
- A search finds a macro by the words of its name, so that "import bank statement" finds `ImportBankStatement`, and by the cells whose formulas call it.
- `include_macro_source` in `load()`, `ingest()`, `convert()` and `convert_all()`, and `--include-macro-source` on the command line, add the source of each macro with its line numbers. It is off by default, because code can hold passwords and paths; a locked project and the code of a hidden sheet stay out, with a warning.
- New passages: Power Query queries and data connections, conditional formatting, form and ActiveX controls with the cells that they link, Ribbon buttons and the macros that they call, the titles and captions of UserForms, and every workbook, sheet and form event. The overview lists named values and formulas, and more Excel functions are told in words. The macros of old `.xls` workbooks are read.

### OpenDocument, RTF, web pages, mails and text

- **ODT and ODP have the numbers and bullets of their lists, the numbers of their headings, their footnote marks and the titles of their slides,** as LibreOffice shows them. ODT gives the headers and footers of the master page in use, links and formulas, ODP the headers, footers, dates and master texts of its slides. Flat OpenDocument files (`.fodt`, `.fods`, `.fodp`) are read like the packed ones.
- RTF lists keep their levels, WordArt, watermarks and the text around nested tables are read in their place, page numbers of headers and footers stay out, and files from macOS and AbiWord no longer give a false warning. An ODT or RTF text without a heading is named by its first lines in every passage.
- Web pages and mails: tables that only place the parts of a page are text, lists from Word, Outlook and Google Docs keep their levels, passages carry the title of the page, and image maps give their labels and links.
- Mails: a message without a body keeps its last header line; calendar invitations with the times of the event as dates, contact cards, enriched and rich text, text parts without a subtype, read receipts, and CSV, TSV and Markdown attachments.
- Markdown and plain text: tables, also drawn with signs, titles, underlined headings and front matter are found, and what repeats at the head and foot of printed text pages stays out. A line from the middle of a sentence, from a contents list or of a program no longer heads a passage.
- Text files with a UTF-32 byte order mark, Unicode escapes in JSON Lines and in the single-line texts of CAD drawings are read as the characters they stand for. An Office or OpenDocument package that is cut off inside its last entry keeps the parts that can be checked.

### Search and speed

- Search units name what a link says and no longer its address, and a long text is cut before a link, not inside it.
- **`ingest()` takes 9 to 31 % less time** on public Word, PowerPoint and Excel files of typical size, depending on the format, and a process that reads one of these formats needs 26 to 47 % less memory. `load()` takes 4 to 18 % less time, but 4 % more on DOC files. On 4,990 public PDFs `load()` takes 7 % less processor time.
- **A process that reads many files of mixed formats holds more memory than with 0.3.1:** at the median 489 MiB against 294 for `load()` and 575 against 423 for `ingest()`, over 2,000 public files. The allocator now keeps free memory for a tenth of a second, which saves about 3 % of the processor time. `MIMALLOC_PURGE_DELAY=10` in the environment sets the old hundredth of a second: `load()` then holds as much as 0.3.1 did, and `ingest()` less.
- Small ODT files take 16 % longer in `load()`, because their headers, footers and list labels are read now, and a process that reads the largest DOCX or XLSX files one after the other needs up to 20 % more memory.
- PDF pages with tens of thousands of small pictures, as design programs export them, take a fraction of the time and memory in `ingest()`.

### Compatibility

- **Rebuild your index.** Passages change in three of four PDFs and in about three of ten other files, and headings, notes and their order change in Word files. The search units of XLS and ODS files and of slide tables repeat more names of columns and groups, so an index of them grows, and workbooks with macros give more passages.
- A PDF no longer gives the hidden words named above. The text layer of a scan is still read where it is invisible. Where it is painted in white, a page needs at least 200 letters of it: a page with fewer is `needs_ocr`, and `hidden_content` counts them.
- A slide number is the place of the slide in the deck, also where the deck was cut out of a longer one and used to show the old number.
- A DOC, DOCX, PPT, PPTX, ODT, ODP or RTF file in which the text of a picture is left out, in whole or in part, is `partial`, with a warning. Code that treats `partial` as a failure should check the warning.
- More files are read as documents of their kind: Word 2003 XML and Excel 2003 XML files, and files named `.dot`, `.dotx`, `.dotm`, `.docm`, `.pot`, `.potx`, `.potm`, `.pptm`, `.ppsx`, `.ppsm`, `.ppa`, `.xltx`, `.xltm`, `.xlam`, `.xlt`, `.xla`, `.ott`, `.odm`, `.oth`, `.ots`, `.otp`, `.fodt`, `.fods` or `.fodp`. `Loader.batch()` and the command line, which go by names, passed over many of them in a folder and gave an error in an archive. `DocumentFormat` has a member for each.
- A table in the JSON output can have the field `header_table`. In Rust, `Table` has the new field `header_table`, which code that builds a `Table` must set to `None`, and `Options` has `include_macro_source`: a struct literal must add it or end with `..Default::default()`.

### Measured against 0.3.1

The same files and the same programs for both versions; what fell stands first. About half of the public files, and the score on olmOCR-bench, were also used during development.

**104,049 public files**

- **PowerPoint:** of the words that `load()` gives, 97.3 % stand in our reference, after 98.4 %. Nearly all of the difference comes from decks whose pictures hold text, such as the preview of an embedded worksheet: 0.3.2 reads it, 0.3.1 left it out with a warning, and the reference does not count words in pictures. `ingest()`: 96.5 % after 97.8 %. Of the visible words 99.7 % are found, after 99.8 %, mostly because equations are written with their signs now (`x_{n}`, `a/b`), and the reference takes the letters of such a part for one word.
- **Word:** 99.6 % after 99.7 % for `load()`, also from text in pictures, and 98.3 % after 99.0 % for `ingest()`, which repeats the titles of merged tables (see the known limits).
- **Words left out without a notice, per 1,000:** `load()` 0.36 after 0.22 in PowerPoint and 0.20 after 0.17 in Word, `ingest()` 3.4 after 3.1 and 0.53 after 0.49. Most of the added ones that we looked at are not missing: in PowerPoint they are signs of symbol fonts and raised or lowered letters, where 0.3.2 gives the sign that shows and the reference holds the letter that the file stores; in Word they are words that 0.3.2 parts at the end of a link.
- **Excel:** nothing moved in `load()`. Of the words of `ingest()` 90.6 % stand in the sheet, after 91.0 %, and with macros 84.0 % after 85.0 %, because the names of tables, groups and columns are said more often. These four were counted with the program of 0.3.1's numbers; by the corrected one, which the results page uses, 0.3.2 has 92.7 % and 84.2 %.
- **PDF:** 96.5 % of the visible words are found, after 96.6 %, and 104 files give none of them, after 103. The reference holds the halves of words that a line end divides, which 0.3.2 joins, and some words hidden under others, which it leaves out. What rose: of the words that `load()` gives, 98.0 % stand on the page, after 96.8 %, and of those of `ingest()` 97.1 % after 96.1 %, because what a page hides stays out.
- **Failed files, of 81,852 PDF and Office files:** `load()` fails on the same 49 as before, `ingest()` on 56 after 57.

**The benchmark's own files:** in Word, 97.3 % of the words that `load()` gives stand in the reference, after 97.9 %, nearly all of it from four of the 218 files. Plain text gives 97.3 % of the words, after 100 %, on eight files, because what repeats at the head and foot of printed pages stays out now.

**Page layout (olmOCR-bench, 1,403 PDF pages, without OCR):** 40.6 after 39.7. Tables 59.8 after 56.5, pages of several columns 67.6 after 64.0; no category fell.

**Right answers to questions, in %** (sets A to D, 2,455 questions, mean of PDF, Word, PowerPoint, Excel and Excel with macros). These four sets were known, and partly used, while the reader was being developed:

| 0.3.2 after 0.3.1 | A | B | C | D |
|---|---:|---:|---:|---:|
| `load()`, given the right file | 50.4 after 50.5 | 45.6 after 43.8 | 63.4 after 63.8 | 62.6 after 62.3 |
| `ingest()`, given the right file | 47.0 after 46.2 | 43.7 after 44.5 | 61.3 after 61.5 | 58.9 after 58.8 |
| `load()`, searching all files | 25.1 after 25.2 | 25.9 after 25.4 | 39.3 after 39.5 | 39.2 after 39.3 |
| `ingest()`, searching all files | 23.6 after 24.3 | 30.6 after 30.0 | 45.1 after 44.7 | 40.6 after 40.4 |

- Nothing moved clearly: 15 of the 16 moves are within the measuring error, and one of sixteen (`load()` in set B, given the right file, +1.7) can lie beyond it by chance. By format, one of eighty comparisons lies beyond it: `ingest()` on the workbooks with macros of set B, given the right file, 5.7 points lower.
- **Questions about macros and formulas rose clearly** (set D, 120 questions): `ingest()` answers 31.5 % of them given the right file, after 12.1 %, and 19.4 % searching all files, after 7.2 %. `load()` did not move. On the new blind set E the same values of `ingest()` are 24.0 % and 12.1 % of 117 questions.

### Known limits

- In a PDF, words under a picture and light text over a picture count as shown, because pictures are not looked at: a logo, stamp or photo laid over words does not take them out. Text that a page paints twice, as for a shadow, can come twice, and a brace that stands alone on a line of a code listing can be left out.
- Of 323 made-up files with hidden words, 36 still give one: 9 did so in 0.3.1, and 27 do so through drawings that are read for the first time. In 25 of these 27, LibreOffice shows the word on its page too.
- In XLSX and XLSM tables with long names, a word search over `records()` finds the right place among the first five for 77 % of the values, and did for 84 % before; over the search units it is 73 %, up from 53 %.
- The passages of macros and of Power Query queries can print the path of a local file, and such a path can hold a person's name. Look at them before you share an index.
- In a table with merged cells, the passages of `ingest()` say the title of a group of rows before every row of the group, not once. Such passages are up to twice as long, and a search result holds fewer rows. This concerns about one in twenty Word files and one in thirty PDFs.
- A table with upright rules only can still come with all its rows in one, mostly where the file paints it column by column.
- A slide whose stored bytes are damaged still costs the whole deck, and a sheet whose content is no XML the whole workbook. With other damage the rest of the file is read, with a warning.
- A deck that shows one large picture on hundreds of slides can end in a `LimitError` with `extract_images=True`.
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
