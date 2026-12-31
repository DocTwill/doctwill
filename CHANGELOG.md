# Changelog

## Unreleased

## 0.7.1 (31 December 2026)

- **Excel.** Search text in XLSX and XLSM keeps dates displayed without separators, such as `20261231`. The cell format must include the year, month and day. [#526](https://github.com/DocTwill/doctwill/issues/526)
- **PowerPoint.** A blank table cell written as a self-closing XML element keeps the following values under the right headings. In older PPT and PPS files, table cells keep their own positions and list formatting when a slide label has the same text. [#525](https://github.com/DocTwill/doctwill/issues/525) · [#522](https://github.com/DocTwill/doctwill/pull/522)
- **PDF.** Rectangular grids written in a single Markdown block now appear in `load().tables` with their page, dimensions and headers. Use `include_table_cells=True` for cell values. Tables keep aligned measurements on separate rows under merged headings and preserve reading order across columns. [#88](https://github.com/DocTwill/doctwill/issues/88) · [#519](https://github.com/DocTwill/doctwill/issues/519)
- **CAD and code.** Search text keeps literal filenames that look like image references in drawings, code and JSON Lines records. [#522](https://github.com/DocTwill/doctwill/pull/522)
- **HTML.** OCR and image extraction now pick up embedded image buttons and video posters. Hidden images stay out of OCR. The reader skips the video and never downloads external images. [#50](https://github.com/DocTwill/doctwill/issues/50)
- **Email.** When a multipart message needs its HTML table, the reader can reuse the page it parsed to compare alternatives. [#57](https://github.com/DocTwill/doctwill/issues/57)

## 0.7.0 (28 December 2026)

DocTwill can now join a PDF paragraph across pages while retaining a source block for each page. It recognizes more lists, form controls and text decorations. Word and PowerPoint gain better section and table detection. PowerPoint notes and comments can be included in document text on request.

**Before updating an index**, read the [migration notes](docs/migration.md#changes-since-060). Passage boundaries, headings, search terms and source offsets can change. Rust callers should check explicit option initializers and exhaustive matches.

### Measurements and limits

- In a development sample of 420 PDFs, 88 documents changed in Markdown and 44 in passage text compared with the build immediately before the 30 reader fixes. Three had shorter passages. The only distinct word or number lost from those passages was a number now recorded in page furniture. Five other files had a larger word-count gap between document and passage text, with unchanged passage word counts and character inventories. This comparison measures extraction changes, not retrieval quality.
- Preparing pictures for a stand-in OCR reader on a generated Word file with 52 JPEGs reduced median elapsed time from 1.126 s to 0.474 s on a 12-core host. Peak memory rose from 367 to 474 MiB. A generated 28-page scanned PDF took 6.762 s before and 6.490 s after, with peaks of 337 and 361 MiB. Full PDF pages still render serially. No hosted model was used.
- The release workflow also checks OCR agent behavior on macOS and Windows with local test servers. The Linux PDF memory test now measures the reader process after startup.

### Reader changes

- Read PowerPoint rows with matching explicit tab stops as a table. [#26](https://github.com/DocTwill/doctwill/issues/26)
- Place extracted HTML picture references in their own table cells. [#150](https://github.com/DocTwill/doctwill/issues/150)
- Read inline HTML image data from lazy sources and single responsive candidates. [#50](https://github.com/DocTwill/doctwill/issues/50)
- Offer PowerPoint speaker notes and slide comments after visible slides on request. [#243](https://github.com/DocTwill/doctwill/issues/243)
- Separate recurring numbered bold section openings while retaining Word paragraph sources. [#175](https://github.com/DocTwill/doctwill/issues/175)
- Recover short bold section titles in Word web exports and Word 2003 XML. [#176](https://github.com/DocTwill/doctwill/issues/176)
- Infer unstyled Word section headings from ordered multilingual research sections. [#174](https://github.com/DocTwill/doctwill/issues/174)
- Keep unselected PDF radio pairs below an aligned question or prompt. [#80](https://github.com/DocTwill/doctwill/issues/80)
- Recognize consecutive numbered PDF section labels above full paragraphs. [#89](https://github.com/DocTwill/doctwill/issues/89)
- Preserve close-fitting PDF underlines in Markdown, HTML and XML. [#242](https://github.com/DocTwill/doctwill/issues/242)
- Mark PDF text runs crossed by a matching stroke or thin filled rectangle. [#144](https://github.com/DocTwill/doctwill/issues/144)
- Keep one copy of a recurring lone stamp at the bottom of PDF pages. [#100](https://github.com/DocTwill/doctwill/issues/100)
- Explain missing archive ends and damaged records before technical reader diagnostics. [#236](https://github.com/DocTwill/doctwill/issues/236)
- Report hidden XLSX row and column ranges and hidden sheet counts with location markers. [#209](https://github.com/DocTwill/doctwill/issues/209)
- Mark the parent cell of nested tables in Markdown and text on request. [#30](https://github.com/DocTwill/doctwill/issues/30)
- Read unobscured SVG text in Office pictures and withhold uncertain labels. [#155](https://github.com/DocTwill/doctwill/issues/155)
- Prepare embedded pictures concurrently with bounded read-ahead and preserve saved OCR answers. [#298](https://github.com/DocTwill/doctwill/issues/298)
- Place numbered PDF footnotes after the continued sentence and retain page references. [#103](https://github.com/DocTwill/doctwill/issues/103)
- Join continuing PDF paragraphs across page boundaries while keeping both page citations. [#112](https://github.com/DocTwill/doctwill/issues/112)
- Restore PDF list bullets from aligned runs of filled circles and squares. [#97](https://github.com/DocTwill/doctwill/issues/97)
- Distinguish form choices from PDF bullets using labeled writing lines. [#162](https://github.com/DocTwill/doctwill/issues/162)
- Give aligned lowercase PDF list items Markdown bullets while retaining their letters. [#41](https://github.com/DocTwill/doctwill/issues/41)
- Separate closely spaced chronological entries in PDF agendas. [#71](https://github.com/DocTwill/doctwill/issues/71)
- Separate compact volume and issue references in alphabetical PDF indexes. [#69](https://github.com/DocTwill/doctwill/issues/69)
- Recognize progressing page numbers in side margins without removing nearby list labels. [#101](https://github.com/DocTwill/doctwill/issues/101)
- Recognize small attached exponents positioned with CSS lengths. [#148](https://github.com/DocTwill/doctwill/issues/148)
- Keep agenda and name-only covers out of slide search prefixes. [#67](https://github.com/DocTwill/doctwill/issues/67)
- Normalize the micro sign in measured units for search while preserving Greek prose and code. [#149](https://github.com/DocTwill/doctwill/issues/149)
- Keep merged column group names in empty worksheets below short fields. [#47](https://github.com/DocTwill/doctwill/issues/47)
- Keep deeply nested OpenDocument text boxes within a 2 MiB debug stack. [#184](https://github.com/DocTwill/doctwill/issues/184)
- Preserve bold and italic spans in OpenDocument paragraphs and slide text, including inherited text styles. [#25](https://github.com/DocTwill/doctwill/issues/25)
- Keep PDF bookmarks aimed at a page inside a single-page branch, even when the root has as many children as pages. [#295](https://github.com/DocTwill/doctwill/issues/295)

## 0.6.0 (27 December 2026)

This release improves page citations in damaged PDFs, reading order in multi-column documents and the text recovered from Office files. Python can now build cited search chunks from a document loaded with `retain_input=True`. Worksheet passages can include link destinations in `model_text`.

**Check how your indexer handles partial files.** Of 29,944 PDFs in a comparison with 0.5.0, 3,170 changed from `ok` to `partial`. All returned chunks. Most warned of possible text drawn as outlines. [Migration notes](docs/migration.md#changes-since-050)

### Measurements and limits

- Across 103,831 files in ten formats, both versions had the same 48 load errors and 48 conversion errors. Search units changed in 6,077 files. On 77,021 files with word references, mean word F1 changed by less than 0.003 percentage points for both load and ingest.
- On a separate sample of 1,280 files, median paired CPU time increased 0.77% for load, 0.83% for ingest and 0.72% for conversion to chunks. Each file ran three times per build on the same CPU core with alternating order.
- In a separate test of the PDF recovery change against its immediate parent, 14,647 deliberately damaged copies took 6.56% less CPU time at the paired median. Six more returned a document. Two previously nonempty results became empty with warnings because the damaged page tree no longer identified the text reliably.

### Changes by issue

- Decode CCITT-compressed PDF scans with one lookup per symbol. When checking text beneath a high-resolution scan, convert only the sampled pixels to grayscale.
- Rebuild damaged PDF cross-references without copying the remaining file for every object. Parallel reads use the same page order even when a section declares the wrong number of pages. [#135](https://github.com/DocTwill/doctwill/issues/135)
- Read PDF amounts printed over a blank in their measured order and rejoin touching decimal parts without moving table cells or changing link destinations. [#185](https://github.com/DocTwill/doctwill/issues/185)
- Read both PDF columns around a central quotation, keeping the quotation separate and joining words divided beside it. [#153](https://github.com/DocTwill/doctwill/issues/153)
- Separate PDF amounts printed inside currency blanks at readout, without changing the layout of tables or the headings of other pages. [#346](https://github.com/DocTwill/doctwill/issues/346)
- PowerPoint drawings with embedded PDFs keep text across split rectangular clips and adjoining bands. A clipped symbol elsewhere in the drawing can also leave the text readable when every character has its own visible outline. [#233](https://github.com/DocTwill/doctwill/issues/233)
- PDF contents pages keep page numbers beside their titles when a chart, caption, paragraph or margin note interrupts the columns. The titles determine reading direction on bilingual pages. [#72](https://github.com/DocTwill/doctwill/issues/72)
- Keep author affiliations, short abstracts and the columns below them together on PDF title pages, with narrow side notes last. [#125](https://github.com/DocTwill/doctwill/issues/125)
- Workbook explanations group consecutive identical rows by their row numbers and identify rows missing the first value. Long lists of cell references use one enclosing range. Search passages stay unchanged. [#377](https://github.com/DocTwill/doctwill/issues/377)
- Keep PDF chart labels together beside prose and read wrapped flowchart captions one box at a time. [#108](https://github.com/DocTwill/doctwill/issues/108)
- Binary PowerPoint decks now include visible WordArt and text linked from a slide master’s outline once per deck. Hidden and unused masters and template placeholders stay out. [#158](https://github.com/DocTwill/doctwill/issues/158)
- Keep nearby headings and list items separate from small PDF tables with a border or horizontal rules. [#152](https://github.com/DocTwill/doctwill/issues/152)
- Older PowerPoint decks open faster when several master IDs point to one stored set of shapes. The reader checks that the references agree before reusing a master. [#28](https://github.com/DocTwill/doctwill/issues/28)
- Pair names with their amounts or wrapped explanations in side-by-side PDF records and command lists. [#118](https://github.com/DocTwill/doctwill/issues/118)
- PowerPoint and OpenDocument slides follow explicit arrow chains and keep paired captions with their tables. PowerPoint also hides words under opaque boxes in vector pictures and can use an embedded preview’s own description. [#27](https://github.com/DocTwill/doctwill/issues/27)
- Join words across printed booklet pages at the correct page number and keep uneven scan lines together at a page break. [#142](https://github.com/DocTwill/doctwill/issues/142)
- Keep independent PDF lists beneath their own headings and attach late row labels to totals with the same column spacing and row pitch. [#140](https://github.com/DocTwill/doctwill/issues/140)
- Keep short PDF quotations in line order when repeated wide spaces look like a column break. [#109](https://github.com/DocTwill/doctwill/issues/109)
- OpenDocument slides now support section headings. PowerPoint and OpenDocument use list placement and formatting together, with checks for typed list numbers, code, chart labels and names on acknowledgement slides. [#24](https://github.com/DocTwill/doctwill/issues/24)
- Transferred workbooks can recover their original line endings after a failed read. Excel 5–97 worksheet records can also survive a missing container directory. Warnings describe each repair. [#59](https://github.com/DocTwill/doctwill/issues/59)
- Word’s List Continue paragraphs stay under their item. HTML and email text set as blocks by an inline style or a matching style sheet keeps its line breaks. [#42](https://github.com/DocTwill/doctwill/issues/42)
- PDF checkboxes keep their option beside a wrapped question or a multiline label, including rotated pages and pairs labeled above or below. [#81](https://github.com/DocTwill/doctwill/issues/81)
- Word 2 and PowerPoint 95 can recover East Asian text when the file identifies its encoding. RTF now reads Korean Johab and Macintosh Arabic, Hebrew and Thai, with warnings for invalid bytes. [#31](https://github.com/DocTwill/doctwill/issues/31)
- HTML conversion of Markdown now renders simple tables and safe inline tags. Quoted lines and their lists share one block, and horizontal rules survive conversion from Markdown, web pages and Word. [#40](https://github.com/DocTwill/doctwill/issues/40)
- Read a tagged PDF leader represented by one dot as a tab, and keep the rows of a word table under the contents together. [#78](https://github.com/DocTwill/doctwill/issues/78)
- Keep each label with all lines of its value when two PDF forms stand side by side. [#110](https://github.com/DocTwill/doctwill/issues/110)
- PDF forms retain the state of drawn checkboxes at the right edge of resolved Hebrew, Arabic and Persian labels. [#79](https://github.com/DocTwill/doctwill/issues/79)
- Keep short PDF verses on separate lines and align agenda times with their complete topics. [#115](https://github.com/DocTwill/doctwill/issues/115)
- Keep PDF headings after leading blanks and recognize two short calls in large bold type without exposing layout controls. [#178](https://github.com/DocTwill/doctwill/issues/178)
- Use interrupted sentences to distinguish stacked PDF articles from two columns continuing around a gap. [#107](https://github.com/DocTwill/doctwill/issues/107)
- Merged HTML tables in Markdown now use `<a href="…">` for links. Update code that searches those rows for `[label](url)`. JSON Lines and CAD records have code fences outside the record offsets, and PDF listings use fences longer than any backticks in the code. [#39](https://github.com/DocTwill/doctwill/issues/39)
- Python callers can use `load(path, retain_input=True).search_chunks()` to build the search passages of `convert(path, to="chunks")` from saved bytes. The existing `chunks()` and `passages()` methods keep their text-only behavior. [#332](https://github.com/DocTwill/doctwill/issues/332)
- Word 6 and 95 can recover list labels in tables, page headers and footnotes, along with raised and lowered text and automatic footnote marks. RTF theme data stays out when a group loses its destination marker. [#60](https://github.com/DocTwill/doctwill/issues/60)
- PDF forms retain page-specific editable answers in the margins, keep late checkbox columns beside their questions and recognize shadow boxes in rows of options. [#83](https://github.com/DocTwill/doctwill/issues/83)
- PDF text keeps stacked fractions, their exponents and indexes together. Two smaller digits printed as a mixed number now stay separate from the whole number. [#122](https://github.com/DocTwill/doctwill/issues/122)
- Move a marked PDF footnote behind the paragraph when it interrupts a sentence at a column break. [#123](https://github.com/DocTwill/doctwill/issues/123)
- Keep continued PDF sentences together across hanging initials, raised references, equations and replacement text, and keep wrapped headings and index entries whole. [#114](https://github.com/DocTwill/doctwill/issues/114)
- PDFs using reflected outline fonts keep upright signs and raised digits. Even spacing between individual letters or digits in a line with printed blanks no longer splits words and phone numbers. [#141](https://github.com/DocTwill/doctwill/issues/141)
- PDF forms preserve leading zeros and read individually printed digits across a labeled strip of equal cells as one number. [#82](https://github.com/DocTwill/doctwill/issues/82)
- For a PDF clipping with an image over the original article, the reader can recover text outside the clip when both the block and the individual runs align with visible ink. Covered and empty lines stay out. [#20](https://github.com/DocTwill/doctwill/issues/20)
- PDF text hidden behind an opaque picture is left out when the picture shows no matching ink. The reader counts the hidden strings and preserves aligned scan text. [#19](https://github.com/DocTwill/doctwill/issues/19)
- The default PDF reader keeps aligned equations and simple displayed fractions together, and joins the pieces of a large bracket. [#105](https://github.com/DocTwill/doctwill/issues/105)
- Floating Word tables can take a caption after their anchor paragraph. An independent line below a measurement can now separate a caption from the next table. [#169](https://github.com/DocTwill/doctwill/issues/169)
- Keep titles drawn together before or after the paragraphs of a PDF page above their own stories, even across a wide gap. [#111](https://github.com/DocTwill/doctwill/issues/111)
- Respect word positions in Hebrew and Arabic scan layers, join narrow Arabic glyph pieces and recover named vowel marks from private character codes. [#128](https://github.com/DocTwill/doctwill/issues/128)
- Put short i after its full consonant cluster in visually ordered Hindi, Punjabi and Gujarati PDF text. Close measured padding before attached vowels. [#127](https://github.com/DocTwill/doctwill/issues/127)
- Keep the chart title in workbook search units when the list of series names would crowd it out. [#350](https://github.com/DocTwill/doctwill/issues/350)
- Chinese and Japanese PDFs separate stacked names and amounts in ruled cells, keep dates intact, close spaces in stretched headings and read vertical glyph columns from the right. [#131](https://github.com/DocTwill/doctwill/issues/131)
- PDFs can recover tilted year-and-value tables from a common slope and keep labels on proportional bars and connected map markers out of inferred tables. [#18](https://github.com/DocTwill/doctwill/issues/18)
- Side-by-side PDF profiles keep each person’s name above the matching story when a gap crosses both columns. [#95](https://github.com/DocTwill/doctwill/issues/95)
- Short side-by-side PDF sections keep each title with the text beneath it even when the titles were drawn together or last. [#113](https://github.com/DocTwill/doctwill/issues/113)
- Later table passages can repeat both leading labels when missing labels sit beside consecutive years or numbered series. Totals and broken sequences stop the carryover. [#68](https://github.com/DocTwill/doctwill/issues/68)
- Table passages keep the outer section across matching numbered subheadings and retain parent labels for repeating rows confirmed by their subtotals. [#33](https://github.com/DocTwill/doctwill/issues/33)
- Recover complete PDF page dictionaries from a damaged compressed index, warn when recovery is partial and preserve password checks on a cut trailer. [#77](https://github.com/DocTwill/doctwill/issues/77)
- Omit repeating labels at a fixed position on PowerPoint notes pages while preserving the speaker’s notes, including repeated body paragraphs. [#339](https://github.com/DocTwill/doctwill/issues/339)
- Show assignments to indexed VBA values declared outside the module. Count ambiguous statements among the unresolved lines. [#338](https://github.com/DocTwill/doctwill/issues/338)
- Read light labels on solid EMF+ backgrounds in dual drawings when both descriptions place the text there. Clipped and covered words still stay out. [#156](https://github.com/DocTwill/doctwill/issues/156)
- Report substitute font encodings on every PDF page that displays the same reusable form, respecting each page’s crop. [#344](https://github.com/DocTwill/doctwill/issues/344)
- Keep the measured positions of linked PDF words when a preceding accent joins its letter. [#106](https://github.com/DocTwill/doctwill/issues/106)
- Read mathabx brackets, primes and operators in ordinary PDF text using the same glyph names as the LaTeX reader. [#154](https://github.com/DocTwill/doctwill/issues/154)
- Read more accented letters in TeX PDFs when the bitmap matches the plain letter and the mark above it, or a separate accent can be verified in a known font. [#75](https://github.com/DocTwill/doctwill/issues/75)
- Forms retain numbered captions, repeated markers and empty fields as rows. Later passages repeat the actual column names. [#32](https://github.com/DocTwill/doctwill/issues/32)
- Later passages of plain all-text tables can show the first row as a possible header when two or more distinct field labels support it. The first row stays in the data. [#29](https://github.com/DocTwill/doctwill/issues/29)
- XLS and ODS passages keep an approval with its signer or date as a single source entry when it stands above the sheet title. [#164](https://github.com/DocTwill/doctwill/issues/164)
- Workbook tables can recover column names above a separate title even with one complete record. XLSX and XLSM passages also recognize matching sparse continuations across sections. [#166](https://github.com/DocTwill/doctwill/issues/166)
- The PDF reader keeps raised cents and confirmed axis values plain, and recognizes a lone raised number in a scan when its note is present. [#126](https://github.com/DocTwill/doctwill/issues/126)
- A single short PDF note with a raised number at the margin can start its own paragraph even at normal line spacing. [#124](https://github.com/DocTwill/doctwill/issues/124)
- PDF printouts keep two-part names separated by a single typewriter space together, and aligned time intervals and large poster labels stay in their rows. [#143](https://github.com/DocTwill/doctwill/issues/143)
- PDF tables keep numbered captions with their own rows, lift centered titles from full-width header strips and retain column names above dotted leaders. [#138](https://github.com/DocTwill/doctwill/issues/138)
- PDF tables can use individually aligned column names to separate crowded values even when most rows leave those columns empty. [#136](https://github.com/DocTwill/doctwill/issues/136)
- PDF forms keep aligned names and street addresses on separate lines and associate a centered date with its full two-line label. [#139](https://github.com/DocTwill/doctwill/issues/139)
- A centered PDF form title above the first fields now appears before them, even if the form printed its title last. [#151](https://github.com/DocTwill/doctwill/issues/151)
- When a PDF page has columns below a full-width table, the introduction above the table now reads first even if the table was printed earlier. [#87](https://github.com/DocTwill/doctwill/issues/87)
- PDF tables keep aligned first and last records even when the producer printed those rows out of order with the surrounding prose. [#16](https://github.com/DocTwill/doctwill/issues/16)
- Word 6 and 95 can omit white text on known white paper. Word 97 uses explicit cell fills, and DOCX keeps first- and last-row styles from masking unrelated white-on-white text. Hidden content counts include these omissions. [#168](https://github.com/DocTwill/doctwill/issues/168)
- PDFs keep centered titles above dated tables and read alternating speakers with full sentences as dialogue. [#86](https://github.com/DocTwill/doctwill/issues/86)
- PDF lists in Hebrew, Arabic and Persian keep consecutive right-aligned items on separate lines, with their original letters and digits. [#98](https://github.com/DocTwill/doctwill/issues/98)
- A two-column table of descriptions stays separate from a wider PDF table below it when the spacing and date headers show the break. [#85](https://github.com/DocTwill/doctwill/issues/85)
- On PDF covers with two opening headings, `ingest()` checks the author, bookmarks, running headers and edition year before choosing the larger heading as the document title. [#90](https://github.com/DocTwill/doctwill/issues/90)
- Workbook formulas, Power Query and macro summaries now trace folder names through choices, text functions, record fields, list entries and fixed cell references. Sheet names used in folder paths remain visible as sheet names. [#36](https://github.com/DocTwill/doctwill/issues/36)
- PDF contents entries can use a short row of dots, an underline or a separate-sheet label. The reader inserts a tab when neighboring entries confirm the pattern. [#70](https://github.com/DocTwill/doctwill/issues/70)
- Side-by-side PDF tables with separate row spacing keep their own dates or repeated measure names even when the headings share one line. [#117](https://github.com/DocTwill/doctwill/issues/117)
- Word and PowerPoint skip fully transparent pictures, and PowerPoint skips pictures behind an opaque image. OpenDocument text and slides honor image opacity, and slides also check later solid rectangles. [#52](https://github.com/DocTwill/doctwill/issues/52)
- PDFs keep the last digits of grouped amounts and tracked numbers together. A tightly set hyphen in a four-digit range stays with both endpoints. [#145](https://github.com/DocTwill/doctwill/issues/145)
- The PDF reader warns about likely words drawn as outlines beside native text. With picture OCR enabled, it sends the cropped regions through the usual image reader. [#48](https://github.com/DocTwill/doctwill/issues/48)
- PDF list numbers and letters printed separately from the items move beside their text when the sequence and the positions agree. [#94](https://github.com/DocTwill/doctwill/issues/94)
- Macro summaries retain labeled page, room and year references near PIN, descriptive document names and camel-case Boolean flags. Actual credential uses remain withheld. [#35](https://github.com/DocTwill/doctwill/issues/35)
- Power BI keeps HTML around simple `pw` declarations in DAX literals. Short dimensions and browser width properties stay visible. Quoted values and possible passcodes stay withheld. [#188](https://github.com/DocTwill/doctwill/issues/188)
- Word 97 paragraphs with thousands of formatting changes can keep their emphasis across links and tracked deletions. Large sets of simple hyperlinks regain their destinations when the visible results match unambiguously. [#171](https://github.com/DocTwill/doctwill/issues/171)
- PDF financial rows printed as one run now separate labels from aligned amounts after dotted leaders, including among ordinarily printed rows. [#84](https://github.com/DocTwill/doctwill/issues/84)
- Bold titles level with each other over two PDF columns stay above their own paragraphs, even at the size of the body text. [#92](https://github.com/DocTwill/doctwill/issues/92)
- Single-line steps in PDF manuals follow their numbers across rows when each line matches the order and position printed on the page. [#160](https://github.com/DocTwill/doctwill/issues/160)
- Repeated link labels in a PDF table with merged rows retain their individual destinations when the printed column and every row match. [#102](https://github.com/DocTwill/doctwill/issues/102)
- PDF rendering for OCR and PNG export spends less time on small overprinted shapes and text. It skips unchanged pixels and keeps the original ink blending. [#179](https://github.com/DocTwill/doctwill/issues/179)
- Read formulas and their saved results from Excel 2 sheets, report undecodable expressions and tell callers when a view omits a visible formula. [#376](https://github.com/DocTwill/doctwill/issues/376)
- Word keeps page numbers out of the outline, marks missing page fields in numbered labels and opens Word 2003 XML text frames. Office omits short image-search placeholders while retaining descriptive captions. [#172](https://github.com/DocTwill/doctwill/issues/172)
- PDF row labels printed between two columns of figures keep their values even when a title and paragraphs precede the table. [#161](https://github.com/DocTwill/doctwill/issues/161)
- PDF tables whose columns are printed in alternating passes now keep each aligned record in one row. [#121](https://github.com/DocTwill/doctwill/issues/121)
- When several letters share an opening paragraph, the PDF reader keeps it in each letter if it follows the spacing, type and margins of the individual text. [#183](https://github.com/DocTwill/doctwill/issues/183)
- Automatic PDF OCR checks the text over each picture separately. Figures beside native text on a full-page background can now be read without rereading the scan. [#49](https://github.com/DocTwill/doctwill/issues/49)
- A final row below an incomplete PDF grid stays in the table when its values, spacing and column edges match the preceding rows. [#120](https://github.com/DocTwill/doctwill/issues/120)
- EMF and WMF drawings in Office files keep minus signs and Greek letters written in Symbol. Glyph indices and unknown symbol encodings still trigger a warning. [#146](https://github.com/DocTwill/doctwill/issues/146)
- When an embedded EMF or WMF reaches the drawing work limit during OCR, the reader keeps the warning and recovers the visible text records without sending an image. [#53](https://github.com/DocTwill/doctwill/issues/53)
- PDF tables can take column names from just above the frame, including centered group headings supported by repeated labels or extended dividers. [#14](https://github.com/DocTwill/doctwill/issues/14)
- Hand-formatted subheadings stay under their numbered sections even when they use larger type or capitals. Numbered provisions retain their division, and Roman numeral sequences can continue past XLIX. [#173](https://github.com/DocTwill/doctwill/issues/173)
- PDF page titles that count up alongside the pages stay with their text when their type or the end of the page shows an independent section. [#99](https://github.com/DocTwill/doctwill/issues/99)
- The PDF reader joins complete grids of matching image tiles before OCR and image extraction. It keeps the original pixel order, clips and page rotation. [#51](https://github.com/DocTwill/doctwill/issues/51)
- PDF tables keep a tightly wrapped label or column name together and separate aligned records whose numeric columns use dashes for different missing values. [#137](https://github.com/DocTwill/doctwill/issues/137)
- Worksheet passages now offer `packet.model_text` and optional `model_text` in converted chunks. Short external destinations follow the cited values within the token budget. Search text and offsets stay unchanged. [#294](https://github.com/DocTwill/doctwill/issues/294)
- PDF timetables painted by column keep each line of times in its own row and give a centered label the full set of rows it covers. [#119](https://github.com/DocTwill/doctwill/issues/119)
- Short PDF replacement text gives way to the printed letters when a longer replacement on the page proves the same encoding error. [#21](https://github.com/DocTwill/doctwill/issues/21)
- A PDF chapter and its first subsection keep their own headings when the number changes font mid-line or the second title uses slightly smaller bold letters. [#91](https://github.com/DocTwill/doctwill/issues/91)
- DOCX text now follows Word’s bold and italic switches across paragraph and character styles. Direct formatting still takes precedence. [#170](https://github.com/DocTwill/doctwill/issues/170)
- PDF headings over repeated groups of closely spaced columns now include the last column when the gaps between groups show where each heading ends. [#45](https://github.com/DocTwill/doctwill/issues/45)
- Short PDF headings stay separate, including in Chinese and Japanese. A heading can still continue across lines after a comma or into a lowercase word. [#180](https://github.com/DocTwill/doctwill/issues/180)
- PDF tables separate closely spaced counts from shares and prices when both values line up down the column. Their shared heading still covers both columns. [#15](https://github.com/DocTwill/doctwill/issues/15)
- Word, RTF and OpenDocument readers keep signatures and contents entries with dot leaders as text, preserving the headings of the sections that follow. [#177](https://github.com/DocTwill/doctwill/issues/177)
- PDF headings such as `1.Design` and `1.2.Results` keep the same levels as headings with a space after the number. [#93](https://github.com/DocTwill/doctwill/issues/93)
- When an unreadable PDF page uses a Type 3 font without a Unicode map, the OCR warning explains why the drawings did not yield letters. [#205](https://github.com/DocTwill/doctwill/issues/205)
- On PDF pages with many distinct glyphs, the reader keeps the text after the font check reaches its limit and warns which page it could only check in part. [#23](https://github.com/DocTwill/doctwill/issues/23)

## 0.5.0 (25 December 2026)

New is a short reading of one file for one reader: `doctwill plant.xlsm --explain` gives each passage once, with its place in front, and the formulas and macros of a workbook in words. Every other output says how many formulas and macros it leaves out. Old Excel workbooks (`.xls`) give their formulas now, and the metadata lists links, bookmarks, form fields and the names of pictures. The text of `load()` hardly moves: of 52,303 public Word, PowerPoint and Excel files 35 have another one, and none of them lost a word. **Passages and search units of workbooks change in most files, so please rebuild an index that holds workbooks.**

### What you have to do

- **Rebuild your index** if it holds workbooks. On public files the passages or search units change in three of four Excel files with macros, in one of four without, and in old `.xls` files with formulas; in Word, PowerPoint and PDF files in 3 of 100 or fewer.
- **`load()`, `load_bytes()` and `convert()` give a `DocumentWarning` for a workbook whose formulas or macros the output leaves out,** where `load()` gave no Python warning before. A program that turns warnings into errors (`python -W error`) stops there. `warnings.filterwarnings("ignore", category=doctwill.DocumentWarning)` switches it off, and `--quiet` does so on the command line. `doc.warnings`, the status and every output stay as they are.
- **More files have an entry in `doc.warnings`:** one that names embedded files which are not read, in 6 of 100 PowerPoint files, 3 of 100 Word files and Excel files with macros, and fewer than 1 of 100 other workbooks and PDFs. The status of `ingest()` does not change by it.
- **JSON grows** by the new entries of the metadata and, for `.xls`, by the formulas: over all files of a mixed collection by 2 % for PDF, 3 % for DOCX, 4 % for PPTX and 7 % for `.xls`. A single `.xls` file with many formulas can take 2.6 times the room.
- **Rust:** `TableStyle` has the new variant `CompactHtml`, so an exhaustive `match` needs it.

### One file for one reader

- **`doctwill FILE --explain`** (also `-t explain`, and `convert(path, to="explain")` in Python) writes each passage once, with its source on the line above: `plant.xlsm, Costs, A1:F20`, `report.pdf, pages 3-4`, `deck.pptx, slide 2, notes`. No macro runs, and no VBA source is shown. The Rust program and the Python command write the same bytes. On 8,690 public files of all formats the citations never made the text more than 1.3 times as long. Of the words in their passages 22 are missing, in 6 files, and the codes that stand beside the words in the notes of drawings. Of 1,471 passages of PDFs each stood on the page that its citation names. The text of a file can hold lines that look like a citation. [Command line](docs/convert.md#command-line)
- **A note says what an output leaves out:** `This output omits 2 macros and formulas in 4 cells. Use --explain for a short account.` It stands on standard error, never in the output. On 500 public workbooks its counts were those of two other programs, except where a protected sheet hides its formulas from everybody; these are not counted.
- **The short account of a macro says how much more it does:** `This procedure writes 1 to Plan!A1. It also writes to 2 more cells and has 4 other steps.` A step that only happens in some cases says `if this branch is taken`, where 0.4.1 could state it as certain. The account of a button that starts another procedure carries the count.

### Excel

- **Old workbooks (`.xls`) give their formulas:** in JSON and XML, and in the passages and `--explain` in words, as XLSX files do. Beside LibreOffice, 81,160 formula cells of 68 public workbooks had no wrong formula. A formula that cannot be decoded or has no stored result is counted in a warning, and the file is then `partial`.
- **A long heading over all columns of a wide table stands once in a row:** `Maximum rated load in tonnes 10 m: 93 | … 11 m: 94 | … 12 m: 95`, where each value repeated the whole heading. The passages of one public workbook with such sheets went from 220,000 words to 82,000.
- **Each table of a repeated card has the title of its own card,** and a label merged down the left edge stands with every table that it spans. In 52 public workbooks 2,417 tables gained a title this way; each is the nearest title above its table.
- A table that goes on below a gap or in a second block has the names of the first one (74 names in 11 of 15,000 workbooks).
- **`table_style="compact_html"`** leaves out the end tags of cells in merged tables. In 1,201 public files every cell and span is the same, and the Markdown is 24 % shorter for XLSX, 15 % for XLSM and 1 to 4 % for the others.

### PowerPoint

- **Text boxes and tables on a notes page are read** with the speaker notes of their slide. 34 of 9,755 public decks gain words by it. About half of these words are a line that stands on every notes page of its deck, see the last section.
- **Two tables side by side keep their own captions.** In 12 public decks a caption moved to its table.
- **A picture that lies wholly under an opaque shape** has no sign in the text and is neither exported nor sent to OCR. That holds for 23 public decks.

### PDF

- **Empty tables are gone:** some PDFs have tags for a table that no page prints, which gave grids of thousands of empty cells. The words around them stay as they were. 166 of 30,000 public PDFs became shorter by it, and none of them lost a word.
- **Lines whose letters are pictures are read where the words stand below them.** Word 365 and other programs draw such a line behind a mask in the shape of its letters. 0.4.1 left all of these words out. If a page has other lines whose mask does not agree with the words, a warning says so and the status is `partial`. With OCR on, the page goes to OCR as before. 17 of 30,000 public PDFs are of this kind; they gain 11,000 words, in one file 2,200 where there were 25.
- Two amounts that stand in the blanks behind a currency sign are two numbers and no longer one, `99,999,999` twice where `99,999,99999,999,999` stood. One of the 30,000 PDFs has this case.

### Word, web pages and other formats

- Of 20,000 public DOCX files none has another text or another passage; search units change in 547, because rows under a merged cell stay together.
- **HTML:** the caption of a figure stands in the passage of its table or picture. A Markdown table keeps the caption below its grid.
- **DOC and RTF:** the numbers of a list go on in the right order behind a step that is hidden.
- **DOCX:** a field with a link inside keeps its visible words. A table style that colours a cell no longer hides a list or a paragraph that it does not cover. None of our public files has these three cases; made-up files show them.
- **Power BI:** DAX and M formulas keep their indentation behind an empty line.

### Metadata

- **`metadata["links"]`, `["bookmarks"]`, `["form_fields"]` and `["pictures"]`** list what a file refers to, with the page, slide, element or cell: links of PDF, DOCX, PPTX, XLSX, XLSM, XLS and ODS files, bookmarks and visible form fields of PDFs, and the names of picture files in Office files. Addresses of local files, jumps within the file, hidden parts and answers to password fields stay out. A passage of a workbook has the links of its own cells. [Metadata](docs/ingestion.md)
- **Files inside a file are named:** `embedded_package_count` and `embedded_package_types` in PDF, Office and OpenDocument files. They are still not read. The workbook behind a chart counts there and gives no warning once the values of the chart are read.

### Search and passages

- **Every row of a workbook passage is found by a search.** Where several tables stood below one long title, rows at the end of a search unit could be cut off, although the unit named their place. Of 3,400 made-up workbooks of this kind none loses a row now; with 0.4.1 it was 541 of 3,392.
- **Rows that share a merged cell at the left stay together in a search unit,** in every format with tables. A large group no longer ends in the middle of a unit that also holds the beginning of the next one.
- **A unit of a wide table has the names of its row and its columns,** also where the table is cut into groups of columns.

### Python

- **A program that ends while another thread still reads a file ends quietly.** With 0.4.1 the whole process was aborted: 100 of 100 such ends in a test with three reading threads, and none now.

### Speed and memory

- **As quick as before, with two exceptions.** Over 104,386 public files on 32 equal machines, each reading with both versions in turn, `ingest()` takes 1.00 of the time of 0.4.0 and `load()` 1.01. It takes longer where more is read: `ingest()` of old workbooks (`.xls`) 17 %, because their formulas are read and explained now, and `load()` of XLSM files 6 %, 6.7 ms where it was 5.7 for the middle file. `ingest()` of XLSM files is 2 % quicker. (Until the morning of 25 December this section said that `ingest()` takes 8 % less time. That was counted over 746 files on a busy server and does not hold for all files.)
- **`ingest()` of XLSX files needs less memory:** 398 MiB for the middle file, where it was 447. The other formats and `load()` stay about the same.
- The Python package is 0.2 MB larger, the Rust program 5 MB, by the list of words with which `--explain` counts. `import doctwill` takes as long as before.

### The benchmark

DocTwill 0.5.0 went through the whole benchmark again, and the other readers keep their numbers ([rule 29](benchmarks/claims/CONDITIONS-050.md)). 0.4.1 reads files as 0.4.0 does and was not measured. Over all 3,625 questions the accuracy is that of 0.4.0: `ingest()` 87.2 % searching all files and 88.4 % in the right file, `load()` 84.2 and 86.3 %. No set of questions is blind for 0.5.0: all six were public before it was finished. Every number stands on the [results page](docs/results.md); only here does 0.5.0 stand beside 0.4.0, and what fell stands first.

**Worse, with `ingest()`:**

- **Set F, the newest questions:** 87.7 % after 88.4 searching all files, 87.5 after 88.3 in the right file. In the right file five answers were lost and none won, all five on Excel files.
- **Formulas and macros, searching all files:** 58.2 % after 59.5. The gap to the plain text of Tika with macros on, +7.6 points after +8.9, is no longer clear with each of the three graders. In the right file the accuracy is 62.0 % as before.
- **Excel with macros:** 80.2 % after 80.5 searching all files, 85.1 after 85.2 in the right file. There we no longer say that it is ahead of Xberg: it has 10.8 points more, but set F alone does not show that with two of the three graders.
- **PowerPoint:** 92.0 % after 92.4 searching all files, 92.5 after 92.7 in the right file. Searching all files Tika has the highest accuracy now, 92.1 %.
- **Excel in the right file:** 87.6 % after 87.7, and 85.9 after 86.3 for old `.xls` files. That is one answer fewer each.
- **Questions that the file does not answer:** it says so for 97.1 % of 341 after 97.9, searching all files.
- **Search:** text of the right file reaches the model for 97.1 % of the questions after 97.2. The two that lack it now ask about workbooks with macros, where every row of a wide sheet begins with the names of its label columns.
- **Precision of the words:** PowerPoint 98.0 % after 98.1, because the text on notes pages is not on the slide. On PDF, with `load()` too, on Excel and on Excel with macros it fell by 0.04 points or less.
- **Merged cells, F1:** Excel with macros 77.90 % after 77.96, Excel 82.61 after 82.64.
- **Time on `.xls` files:** 1.17 times as long, because their formulas are read and explained now. Tika's plain text is quicker there, which it was not before.

**Better, with `ingest()`:**

- **Questions about merged cells:** 83.3 % after 80.0 searching all files and 84.4 after 81.1 in the right file, three more of 90 each time. It is ahead of Xberg there now, both ways.
- **Word:** 95.9 % after 95.4 searching all files, 94.9 after 94.7 in the right file. Excel searching all files 86.4 after 86.3, PDF in the right file 81.7 after 81.6.
- **Words left out without a notice, per 1,000:** PowerPoint 0.36 after 0.37, and 0.43 after 0.45 with `load()`.

**How much of this is chance:** 60 right answers of `ingest()` became wrong and 57 wrong ones right; no answer of `load()` changed sides. When 2,000 stored requests were asked once more, unchanged, the share of right answers moved by −0.1 points (−0.7 to +0.5).

**As before:** the recall of the words in every format, the 39 of 81,852 files that fail, and the three public PDF benchmarks: olmOCR-bench 41.3, opendataloader-bench 0.884 and ParseBench 2 52.8. The results page also keeps the times and the memory of 0.4.0, because one control of the new run missed its limit; how long 0.5.0 takes beside 0.4.0 stands above, under "Speed and memory".

### Worse than in 0.4.1, and known limits

- **Search texts of workbooks are longer:** XLSX by 3 %, XLSM and XLS by 1 %, because each part of a wide table names its rows and columns. No file of our collections grew to twice its size, and the other formats moved by 0.4 % or less.
- In one of 15,000 workbooks 18 pieces of a wide table no longer repeat its title.
- A text box that stands on every notes page of a deck is read as a note of each slide ([#339](https://github.com/DocTwill/doctwill/issues/339)).
- The account of a macro leaves out assignments to an array that its module does not declare, as before ([#338](https://github.com/DocTwill/doctwill/issues/338)). Cells of a what-if table in `.xls` files are not among the formulas.
- In one of 30,000 public PDFs, the one with the parted amounts, seven pages lose the marks of their tables ([#346](https://github.com/DocTwill/doctwill/issues/346)). In ten others one paragraph is parted or joined, or a line gains or loses its mark as a heading. Every word is there.
- The count of further steps takes room in the account of a macro: 9 of 100 accounts with such a count end their last step with `…` where it was whole.

## 0.4.1 (24 December 2026)

New are the command `doctwill` in the Python package and OCR by a hosted model without any other package. What DocTwill reads from a file without OCR is the same as in 0.4.0, so **your index stays as it is**. If you have given settings of LangChain to DocTwill, read [the third part](#settings-of-langchain).

### The command

- **`pip install doctwill` brings the command `doctwill`,** and `uvx doctwill report.pdf` runs it without an installation. It has every option of the Rust program with the same output, and beside them what the Python calls can do: chunks and passages as JSON Lines, folders and archives into files, pictures written out and their texts brought back, and OCR by a model with `--ocr openai`, `anthropic`, `gemini` or `openai-compatible`. [Command line](docs/convert.md#command-line)
- **The Rust program sends pictures to a model, too,** with the same options, and has `--context-pages`, `--estimate-ocr`, `--cache-ttl` and `--quiet`. A key comes from the environment and never stands in the command line, and one line says before the first request how many pictures of which file go where.
- When a reader closes the pipe, as in `doctwill report.pdf -f json | head`, the Rust program ends without an error. Signs that move the cursor of a terminal are shown as numbers in its messages: names in an archive come from strangers.

### OCR by a model

- **OpenAI, Anthropic, Gemini and servers with the API of OpenAI need nothing but `pip install doctwill`.** The requests are made in Rust now, and LangChain and the packages of the makers are gone. The extras `openai`, `anthropic` and `gemini` are empty names, so that old install lines work. `vertex-gemini` and `vertex-anthropic` install `google-auth` alone, for the sign-in at Google.
- **`OCR(..., before_send=function)`** hears before the pictures of a file leave your machine: the file, how many they are, the provider, the host and the model. An exception that the function raises ends the read, and nothing is sent.
- **Nothing goes to LangSmith.** Where `LANGSMITH_TRACING` was set, and only there, 0.4.0 sent a copy of every picture and answer to that service.
- **A read ends with one sentence when every other picture would meet the same:** a wrong key, now for Gemini as well, a model that is unknown or cannot see, a wrong address, and a machine without a network, where a folder of scans tried again for each file. An account without quota ends it at the first answer; 0.4.0 asked eight times.
- **What a service withholds is told as a refusal.** Most of the reasons that Gemini gives, a blocked request and the filter of OpenAI's Responses were taken for a picture without words. An answer that Claude broke off because its context was full is told as cut; its beginning came out as the text.
- **Claude may answer as long as its model can,** 128,000 tokens from version 4.6 on, unless you set `max_tokens`. 0.4.0 stopped Opus 5.6 and Sonnet 5.6 at 4,096, too few for a dense page.
- **A server on your machine or in a private network needs no `api_key`,** and none is sent. `api_key` can be a function that gives the key.
- The `reason` in `readings` is a sentence, `api.openai.com answered 500 (internal server error)`, where it was `the OCR provider raised InternalServerError`.
- **Less time and memory of our own:** the first picture is on its way 0.05 s after the start of Python, where it took 1.19 s; 200 pictures sent by the agent need 96 MB of memory instead of 185; and a Word file with 200 photos takes 3.5 s instead of 7.7 (64 ARM cores, a server on the same machine that answers at once). How long a model thinks does not change.
- **Rust:** `doctwill::HostedOcr` does the same behind the feature `hosted-ocr`. Without the feature the crate has no network code.

### Settings of LangChain

- **LangChain is not installed any more.** A program that imports `langchain_openai`, `langchain_anthropic` or `langchain_google_genai` itself has to install it itself.
- **A chat model of your own goes on working:** `OCRAgent(chat_model, model_id="...")`, with the package that it comes from.
- **What LangChain used for itself is refused with one sentence before anything is sent:** `callbacks`, `tags`, `metadata`, `verbose`, `cache`, `rate_limiter`, `name`, `profile`, `output_version`, `disabled_params`, `vertexai` and some more. Give them to a chat model of your own.
- **A client of your own is refused as well:** `http_client`, `client_options`, `transport` and others. A proxy comes from `HTTPS_PROXY`, also in the place of `openai_proxy` and `anthropic_proxy`, an authority for certificates from `SSL_CERT_FILE`. `base_url`, `timeout`, `max_retries` and `default_headers` stay.
- **`streaming`, `stream_usage` and what belongs to them are refused.** An answer comes in one piece.
- **`user_profile_id` of Anthropic** is a field of the request now that you write yourself, with `default_headers`.
- **Errors have classes of their own:** `recognize()` raises an `OCRRequestError` of `doctwill.ocr` with the status under `status_code`, where it raised those of `openai`, `anthropic` or `google.genai`. The names in `doctwill.ocr.errors` tell what happened, such as `NoConnection`, `TooManyRequests` and `ServerError`.
- **Certificates are checked against the authorities of the system,** no longer against those of `certifi`. A container without any needs the package `ca-certificates`. Proxies that speak SOCKS are not supported.
- **Gemini:** `default_headers` and `media_resolution` reach the service, which 0.4.0 dropped without a word, and `api_version` is a setting. `max_retries` counts the repeats, as with the others; it counted all requests.
- **Servers with the API of OpenAI** get settings that DocTwill does not know, such as `top_k`, in the request.
- **Vertex AI:** `vertex-gemini` without a location asks `global`, where 0.4.0 sent the request to an address without a path. `vertex-anthropic` takes a `temperature`.
- **A server that sends its callers on to another address is not followed,** because the pictures and the key would go along. The sentence names the address.

## 0.4.0 (23 December 2026)

New are headings within slides, formulas of PDFs as LaTeX for those who ask, workbooks of Gnumeric, SYLK and DIF, the lists and tables of Word 6 and 95, and OCR that reads the pictures of a file at the same time. PDFs give more of their tables, forms, columns and titles as the page shows them. Some repairs concern text that nobody should see, so **please update, and rebuild an existing index**.

### What you have to do

- **Rebuild your index.** Passages and search units change in PDFs, slide decks, workbooks, Word, RTF and ODT files, in web pages and mails with raised or hidden text, in files read with OCR, and in every file that holds `²`, `₂`, `㎡` or `℃`. Indexes of workbooks with macros and of Power BI files that an earlier version made may hold a password.
- **PPT:** titles of slides are `##` now, as in PPTX and ODP files. Code that looks for a single `#` has to change.
- **Cells with a link** in XLSX, XLSM, XLS and ODS files read `[Bolt](https://example.org/bolt)` in the text of `load()` and `convert()`, where they read `Bolt`. The cells in `tables`, the passages and the words for search stay plain, and a cell that holds nothing but an amount gets no address.
- **OCR with a hosted provider** sends up to 16 pictures at the same time, where 0.3.3 waited for each answer. If your account allows only a few requests a minute, set `OCRConfig(max_concurrency=2)`; with 1 it sends one after the other, as before. A picture that the model does not find clear is sent twice; `OCRConfig(structured=False)` asks for the plain text only, once. A recognizer of your own needs no change.
- **`extract_images=True` and large JSON files:** `load()` no longer raises `LimitError` for pictures beyond a limit and for JSON with its records in an object. Look at `warnings` and `metadata["incomplete"]` instead. A file that is a picture itself still raises it.
- **The pictures of `extract_images=True`** come as OCR would get them: upright, as PNG, with white behind transparent parts. One that comes again is in `images` once, with all its `places`, and the text has `![description](img-3f9c2a81b04d.png)` where it had `[Image 640 × 480]`. A picture that holds nothing to read is in `images` with the reason under `skip`, and has no sign in the text.
- **XML and HTML of `convert()`:** a line break is `<br/>` within `<p>`, where there were two `<p>`; what stands below an item of a list is inside `<item>`, and a table in a cell is inside `<cell>`. Take the new [`convert.xsd`](docs/convert.xsd).
- **Rust:** `Format` has three more variants, `Slk`, `Dif` and `Gnumeric`, so an exhaustive `match` needs them. `Options` has the new field `math`, and `Picture` has four more fields.

### What to update for

- **Hidden text of web pages and mails** came out when two or more equal elements within a line stood side by side, such as two `<span style="display:none">` one after the other. It stays out now.
- **Columns that only the usual width of a sheet hides stay hidden** (XLSX, XLSM, XLS). Where a sheet gives the width 0 to every column without an entry of its own, 0.3.3 gave the text of these columns.
- **Passwords inside messages and formulas of macros stay out,** also behind short words such as PIN: `MsgBox "PIN: 4711"` is described as "shows a message". A Power BI parameter named `Kennwort`, `비밀번호` or `dbPw` no longer shows its value, and neither does the description of a table, column or measure such as `pw = 'x7Kq'`.
- **Two sheets with one name are told apart** (XLSX, XLSM, XLS). 0.3.3 gave the cells of the first one twice, also where that one is hidden, and left out those of the second. The second one is called `Plan_2` now, or by the next free number, and a warning says so.
- **A password that a macro takes from somewhere else stays out as well:** where it runs `ActiveSheet.Unprotect Key()`, the words about `Key` say "a value that is not shown". 0.3.3 told it.
- **Signs that no viewer shows are left out of every format.** A sentence in Unicode tag letters, which a model reads and no person sees, no longer reaches text, passages or search text. `metadata["hidden_content"]["characters"]` counts them.
- **Words that a PDF page does not show stay out in more cases:** a sentence in a font whose glyphs are empty, white words over things that show nothing, words that several covers hide only together, words behind a mask that lets nothing through, and a replacement text (`/ActualText`) that says something else than its letters. A page that shows `denied` and whose replacement text says `approved` gives `denied`, where 0.3.3 gave `approved`.
- **White words on white paper stay out of DOC text,** as in DOCX files since 0.3.3, and `hidden_content` counts them. White words on a fill, in a table cell or on a coloured page are still read.
- **Hidden words of Word and RTF files stay out in three more places:** in a link that stands inside a link field, in a note whose mark stands alone in a hidden text box (DOCX), and in headers and footers that no page of an RTF file uses.
- **Words beside a slide stay out** also where they stand on its layout or its master, and in PPT files. Nobody sees them in a show.
- **Chinese and Japanese PDF pages whose letters are drawn as shapes, with the text behind them, are read in full.** 0.3.3 left out lines of such pages.

### Old and new formats

- **Gnumeric, SYLK and DIF workbooks** (`.gnumeric`, `.slk`, `.dif`, also when named `.xls`) are read by `load()`, `ingest()` and `read_workbook()`, with number formats, notes and merged cells; hidden parts stay out and are counted. A price of 0.5 in the format `0.00` gives `0.50`. A Gnumeric file holds no results of its formulas: `read_workbook()` lists them in `uncached_formulas`, and the workbook saved as XLSX has the numbers.
- **Lists of Word 6 and 95 files** have their numbers and bullets, and numbered headings have their numbers: `# 1. Safety`, `1. drill`, `- bolts`. Their tables have the columns that a person sees: `| Bolt | 10 | 0.20 |`, where 0.3.3 could make seven columns of three.
- **Word 6 and 95 files from Japan, Korea, Taiwan and China give their own letters.** 0.3.3 gave others, without a warning: `ꯘꗟ띳ꓥꗳ` for `建立新文件`.
- **Workbooks of Excel 2** show their cells as their formats say, `11-Aug-87` and `1,234.50`, where `load()` gave `32000` and `1234.5`. XLS files whose list of texts gives a wrong count keep their texts. A value that is no number shows as `#NUM!`, as in Excel.
- RTF files written on a Macintosh are read in Japanese, Korean, Chinese, Greek, Turkish and the languages of Central Europe; `お読みください` came out as `���`. RTF files show the words of buttons and equations, and `word(kan)` for a word with its reading above it. DOC files written by LibreOffice keep the text of a box in the page header. ODT and ODS files in which a span or a repetition is nought or negative are read, where 0.3.3 refused them, and so are ODS files in which it is absurdly large. The note of a sensitivity label is no text any more. ODT files show letters of Wingdings and other symbol fonts as the signs of the page: `☎ 2237`.

### PDF: text

- **Text that a page draws as pictures is read where the tags of the file hold it.** Word and PowerPoint draw it so when they may not embed a font, and such files came out empty or nearly so. Where a picture does not surely show what its tag says, a warning names the page.
- **The columns of a page are read one after the other on more pages:** where paragraphs of both columns happen to start side by side, in German text, below a title that stands over two columns, and where the tags of a file tear the sentences of both. A page whose program paints its lower part first is read from its top: on some cover pages the title came sixth. Cards in rows are read row by row, and a text beside the first point of a list comes with that point.
- **`math="latex"` writes the formulas of a PDF as LaTeX** where the reader is sure of them, mostly in papers set with TeX: `$x_i \leq 5$`, in `load()`, `ingest()` and `convert()`, and with `--math latex` on the command line. In 105 papers of arXiv 97 of 100 such formulas were right, in other public PDFs about nine in ten. The others stay text, and so do all of them without the option. [Formulas in PDF files](docs/formulas.md)
- **Articles that a layout program placed as figures are text,** column by column, as in some newspapers and journals. 0.3.3 gave them as the lettering of a drawing, in `figure_text`. The labels of a chart stay there.
- **Hebrew, Arabic and Persian pages with three or more columns** are read one column after the other, from the right.
- **Scans in Hebrew and Arabic whose text layer is stored letter by letter from the left** are read in the right direction. 0.3.3 gave every word backwards.
- **Old PDFs of TeX with bitmap fonts keep the points and signs of their formulas:** `4.7`, where 0.3.3 gave `47`.
- **Numbered steps that stand in rows come in the order of their numbers** if they have more than one line. All versions so far gave 1, 3, 5, 2, 4, 6.
- **PDFs in fonts older than Unicode give readable text:** Kruti Dev, Walkman Chanakya and AARitu (Hindi), SutonnyMJ (Bengali), CirTimes (Serbian), LitNusx (Georgian) and Arial Armenian. `fgUnh` is now `हिन्दी`, `Op{tina` is `Општина`. For other such fonts a warning names the font whose text stays in codes.
- **Signs of Wingdings, Webdings, Symbol and Zapf Dingbats are read by the place of their glyph** where the file lists no characters for them or wrong ones: `the first shelf → the second`, where 0.3.3 gave `↓`. Empty boxes of these fonts come too, `- □ Individual`.
- **Calibri and Cambria are read also where the file does not tell their letters:** `Betroffenen lediglich`, where 0.3.3 gave `Betroffe e ledigli h`. A PDF that is cut off, as by a broken download, gives more of its words and fewer wrong ones.
- **A damaged file whose index of objects is lost keeps its letters.** 0.3.3 could give codes instead, without a warning. Text in a font that is missing or broken stays out, and the warning names the font and counts the glyphs.
- **Text in typewriter letters is text.** A typed letter is no longer one code block; its paragraphs stand apart, and its titles can be headings. A program keeps its block, its lines and the blanks before them, so that Python from a PDF is Python again.
- Mail and web addresses in the text of a page are links on more pages: `[info@harbour.example](mailto:info@harbour.example)`. Such an address ends before the bracket that closes the text around it. The layout signs of InDesign, which tore words, stay out.
- **Letters with an outline in their own colour are bold.** Office writes them so in fonts that have no bold face, as most Chinese, Japanese and Thai ones, and such titles are found as headings now.
- The stretched lines of a narrow justified column are text, no table. A sentence is torn less often on pages with tables, and a foot note comes behind the paragraph that refers to it. Two lists beside each other, each below its own title, stay two. Plain text has no backslash that the page does not show: `# Total` below a table, not `\# Total`.
- Whole numbers stand apart from the fraction behind them, `19 1/2x39 inches`. A small index is read at its letter, `BOD<sub>5</sub>`, and the number of a note is marked as raised, `mars 1970<sup>1</sup>`, where 0.3.3 could give `19701`; so are long lists such as `<sup>12,16,18,33</sup>` and the notes of scans with a text layer. Foot notes and addresses of authors that count up begin paragraphs of their own.
- Hindi, Punjabi and Thai words are torn less often at a vowel sign or tone mark. A word that a line end or the foot of a page divides is whole more often, and an accent stays with its letter: `önemli`, `Aurélie`.
- The tags of a file are used on pages with large drawings too, so a tagged title there is a heading. A page that a program puts into one single tag is read by where its text stands.

### PDF: headings, contents and page furniture

- **Titles that look like the text are headings where the bookmarks of a PDF name them,** with the level of their bookmark, or where its table of contents names them with their page. A title over two lines of a narrow column is one heading.
- **A bold title behind a light sign or number is a heading:** `§ 7 Rules of the harbour`.
- **`ingest()` takes the heading of the highest level at the top of page 1 as the title of a PDF,** no longer the first one, which is often the name of a journal or a firm. A PDF without a heading there has the short lines at its top as its title.
- **The clauses of a contract are text,** also where the file gives each of them the tag of a heading, and each numbered one, `3.5 The tenant pays the rent`, begins a paragraph of its own, as does each article of a Chinese or Japanese law, `第五十三条`. 0.3.3 could make a table of them. A date, an address or an amount below a title stays out of it, and a label such as `Methods:` or a bold `Article 5` before its paragraph is no heading. Neither is a sentence in Japanese or Punjabi that ends with the full stop of its script.
- Labels such as `ITEM 1A.`, `Table 4` or `Annex B` stand before their titles in contents, and page numbers beside them, `10 The Flood`, wherever the page paints them. Each entry has the box of its own line in `metadata["block_boxes"]`.
- **A line printed up the side of every sheet, or across it, is in the text once,** and so are the line that a browser prints with the time and the running line of each part, `Annex 2`. Page numbers right below a text that ends early leave it, and so do those in Persian or Hindi digits and those with their word in more languages, `Strona 1 z 2`. `metadata["page_furniture"]` holds the other copies.

### PDF: tables and forms

- **Links in the cells of tables keep their addresses:** `[Download](https://example.org/2.pdf)`, where 0.3.3 gave `Download`.
- **More tagged PDFs give their tables back.** Many programs tag the fields of a table as paragraphs, and a row came out as text.
- **Tables without upright lines in Hebrew, Arabic and Persian PDFs are tables,** with their first column at the right. 0.3.3 gave each field as a line of text.
- **A label in the middle of its rows covers them:** `<td rowspan="3">Harbour</td>` beside Ribbon, Saddle and Falcon. Names of groups stay in a table whose sides are not drawn.
- **A table that came out as two, the second without names, is one,** and a row of names or years below a table begins the next one.
- **Amounts that are painted in one piece stand in cells of their own, each with its sign:** `| $ (59) | $ (157) | $ 205 |`, where 0.3.3 gave `| $ (59) $ (157) $ | | 205 |`. A sum without a label is a row of its own. `512 × 128 × 1` stays in one cell.
- **A dash in the place of a value has its own cell:** `| 62,253 | - | 13,124,055 |`, where 0.3.3 could give `| 62,253 | | - 13,124,055 |`, which reads like a negative amount. Two texts of one row that stand close together, such as a long label and its value, are parted where the other rows have the edge of a column. The number of a page in large type is no part of the number beside it.
- **More figures that a page paints apart from their names stand in the rows of their table:** `| Ropes of hemp | 318 | 290 |`, where 0.3.3 gave all names first and all figures below them. A numbered caption, or a short note right below the table, is no row of it.
- **Boxes that a form's own font draws are read as boxes, empty or ticked:** `Yes □ No ☒`, where 0.3.3 gave `Yes ¢ No £` or nothing. So are boxes that a page draws itself, now also as four single lines, a painted border or a white square on a colour, where they are a choice among others, and round buttons where one of them has its point: `☒ Yes ☐ No`. A filled box that shows only its edges is an empty one, and the printed boxes of a list show, `- □ Trust`, on a page with empty frames or lines of strokes to fill in. An unreadable sign beside an empty box no longer ticks it: `Yes □ No □`, where 0.3.3 gave `Yes ☒ No □`.
- **Each label of a form stands with its own value** on pages that also have a table, where the file holds all labels first and the values after them: `| Telephone: | 020 7382 9026 |`, also where a label has two or three lines. On a page without a table a line to write on follows its label too: `Fiscal Year`, `______`.

### Tables in every format

- **Names of columns are found in more tables:** above a row that counts the columns, `1 | 2 | 3 | 4`, as official forms have it; with `(1) | (2) | (3)` above them, as in papers; where they count up themselves, such as half hours, `I | II | III` or `01 | 02 | 03`; where a name goes on in a second row, `No. of / the list`; and where a title and empty rows stand between the names and the numbers. The days of a month are no longer taken for names.
- A field of a form right above a table is no name of its columns: `as of | 31.12.2025` above `Line | Opening | Closing`.
- **Groups of columns keep their names** where a number stands in their line or is their name, and where an empty row follows them: `Boats Sign | Boats Set | 1250 Price | Ropes Sign`.
- **A merged group of columns ends where its cell ends:** with `Boats` over the first two of `Sign | Price | Sign | Price`, 0.3.3 named all four after the boats. A heading with a colon keeps its place above the names, `Measure: average income / 2022`.
- Passages keep the lines of a merged cell apart with `<br>`, as those of other cells.
- **HTML and XML from `convert()` hold a table that stands in a cell inside this cell,** up to 32 deep. Markdown and text have it behind the outer table, as before.
- Up to three short lines can stand between a title and its table, and a title below its table stays with the table that it touches (Word, RTF, OpenDocument, web, mail and Markdown).

### Slides

- **Headings within a slide** (PPTX, PPT): a poster or a slide of several parts gives a heading for each part, right above its text; two parts are enough where they fill half of the slide. Passages begin at these headings.
- **Tables without lines are read by columns:** where boxes with a few words or more stand in rows below a row of headings, each heading has the boxes of its column below it.
- Titles of PPT slides have level 2, `## Results`, as those of PPTX and ODP. Two large lines of one size at the top of a slide, without bullets, are one title: `## Water on the island A report of farmers`.
- White words of drawings on dark PPT slides are read, and so are the words of drawings made with Office for Mac. The title of a drawing is bold text, no heading of the document.

### Word, RTF and OpenDocument text

- **DOC: headings in a style of the author's own are found** if the style is bold, in capitals, larger or underlined, as in DOCX files. Letters that a style makes bold or italic have their marks, and those that switch it off read plain, as on the page, also in notes, comments, headers and text boxes.
- `Article 1` above a title in larger letters is a heading too, and so is `Contents` above a table of contents whose entries are bold.
- **More titles that no style names are headings in Word, RTF and ODT files:** plain lines that count, `1. Opening hours`, `2. Fees`, each above a text of its own, titles over several lines, and the numbers between two found ones. A heading set by hand stands below the nearest one that is louder, and beside one that is as loud.
- DOCX words in a tinted colour of the theme are read, where 0.3.3 left some out as white ones. A colour that is no colour no longer ends a Word file or a presentation with an error.
- Raised and lowered figures are marked too where an RTF file only moves them up or down, and in charts and equations that Office stores as drawings (EMF, WMF): `Load, 10<sup>3</sup> kg CO<sub>2</sub>`.

### Spreadsheets

- **The text of diagrams (SmartArt) on worksheets is read** (XLSX, XLSM), at the place of the diagram and in its own order. 0.3.3 left it out without a word.
- **Each month of a calendar is a table of its own.** Four or more lines above values are rows of the table and no longer its title. `Soil | 1 | 2 | 3` above `Crop | wheat | oats | maize` gives the names `Soil Crop | 1 wheat | 2 oats | 3 maize`. A first column whose name stands one line above the others stays with its rows. The digits of a number in cells of their own, as in a form, are no names of columns.
- **The title of a sheet stands above the tables that it is for:** one merged over two small tables is said with both, `Part II` takes over from `Part I`, and an approval or a date in the right half of a sheet is no title of the tables further down.
- **Excel tables and pivot tables that stand side by side are passages of their own** (XLSX, XLSM): `Month | Sum` and `Way | Sum`, where 0.3.3 gave one table of four columns.
- `read_workbook()`, `read_agent()` and `read_layout()` read workbooks that write each cell as a row of its own, as `load()` does. A chart title of two lines keeps a blank between them.
- **More macros are read:** those of large projects, of files written by other programs, and of projects that name no code page.

### Web pages, mails and Markdown

- **Web pages that raise text by a style,** as every page exported from Google Docs does, give `10<sup>3</sup> kg CO<sub>2</sub>`, where 0.3.3 gave `103 kg CO2`.
- The plain version of a mail loses raised figures. A mail that has them only in its HTML version is read from that one.
- Mails that begin with a line of blanks have their subject, sender and attachments. 0.3.3 gave their parts as the file has them, in base64.
- **Links in table cells keep their addresses** in web pages, mails, ODT, ODP, RTF, DocBook and JATS files, as in Word and PowerPoint files: `| [Prices](https://example.org/prices) | 2026 |`. A cell that holds nothing but an amount has no address in any of them, now in Word and PowerPoint files too. The cells in `tables` and the words for search stay plain.
- **A line break in the document is one in HTML and XML,** `<p>Harbour office<br>12 Quay Street</p>`, and what stands below an item of a list stays inside it: `<li value="1">Open the valve.<p>Wait for a minute.</p></li>`. In plain text it is set in by two blanks.
- Words that stand apart on a web page stay apart: the text before and behind a table in a cell, `Price list<br>valid from May`, and buttons beside each other, `Reset Done`, where 0.3.3 gave `ResetDone`.
- A link whose words have a bracket without a partner is whole in a viewer. Words that show themselves again inside a hidden cell are read (`visibility: visible` within `visibility: hidden`).
- A link that a program left in several pieces is one link (ODT, ODP, RTF, DocBook, JATS and web pages): `[Sealamps](https://example.org/sea)`. Items with letters have a bullet in ODT, ODP and RTF files, `- a) check the ropes`, as in Word files; without it viewers run them together.

### OCR of pictures

- **Without OCR, `extract_images=True` gives the pictures of every format,** in `load()`, `ingest()` and `convert()`, for a reader of your own: each with its places, its description and an `id`. A passage names its pictures in `packet["images"]`. Read them with whatever you have and give the texts back with `readings={id: text}`: each stands where its picture does, like an answer of OCR. [Pictures without OCR](docs/ocr.md#pictures-without-ocr)
- **A hosted model says what it is not sure of.** It fills a form beside the text: words and numbers that can be read in another way, the numbers printed in a chart, the arrows of a diagram, the ticks of a form. These stand in the entry of `readings`, and the numbers of a chart become a table. A picture that is not clear is read twice, and a warning names the words in which the two readings differ. A word that cannot be read is `[?]`. [What a model says beside the text](docs/ocr.md#what-a-model-says-beside-the-text)
- **All pictures of a file are asked for at the same time,** up to 16 with a hosted provider. In a trial with a hosted model, 20 pictures took 7 seconds instead of 65. The answers stand at the places of their pictures, as before. When a server answers "too many requests", DocTwill sends half as many at a time and asks again for the refused pictures. Your own recognizer can take part, with `max_concurrency` or with `recognize_many()`. [Many pictures at the same time](docs/ocr.md#many-pictures-at-the-same-time)
- **What OCR reads in one picture stays together in `ingest()`:** its title, text, tables and last lines stand in one passage, with the caption that the document gives it. A figure longer than a passage is cut between its rows, and each part has the title, the names of the columns and a line such as `Part 2 of 5 of the same picture`. `packet["figures"]` names the pictures that a passage shows.
- **`ingest()` gives the readings of pictures too:** `readings` and the counts and tokens in `metadata`, so that the `reading` in the evidence of a passage leads to its picture, its provider and its status. In 0.3.3 that number led nowhere.
- **The title inside a figure is no heading of the document any more.** It is bold text and names the table in the figure, and the text behind the figure stays in its section. Table cells of an answer lose the marks of Markdown: `ACT score`, where 0.3.3 gave `\*\*ACT score\*\*`.
- **Pictures that float beside the text of DOC and RTF files are read.** 0.3.3 left them out without a word.
- **Pictures of about fifty formats reach OCR and `to_png()`,** alone and inside documents. New are JPEG-LS, QOI, OpenEXR in every packing but DWA, DDS, DPX, FITS, DICOM, JBIG2, Photo CD, SGI, XPM and more, JPEG files with arithmetic coding or 12 bits, and TIFF files of any depth. A picture that is not read is named with its place. The library is 1.7 MB larger for it.
- A slide or a file whose only words describe its pictures says so, `No text in slides 5-6: only pictures. OCR may be required.`, and is `partial` in `ingest()`.
- A picture that OCR does not read, because it fills a shape or a cell, lies behind a slide or a sheet, stands in a footnote or on the page of the notes, or is only linked, has a reading with the status `skipped`, and a warning names its place and the reason (DOCX, PPTX, XLSX, XLSM and OpenDocument). The file is `partial` then, where it was `ok`.

### Search and passages

- **A small table and the short text beside it are one search unit.** In 0.3.3 they were two or three that all gave the same passage, so the first hits could repeat one text.
- **Several small tables that follow each other share one passage and one search unit,** so that one hit gives what a page shows side by side. `packet["data"]["further"]` lists the rows and cells of the second and later ones.
- **A long table of contents, list of figures or index is a search unit of its own,** and its units have `contents: True`, so that a search can leave them out or rank them last. `packet["contents"]` tells where such lists stand in the passage.
- **Search units of wide tables name their columns:** each unit lists the names once, so a question for `Shelf 17` finds the rows (XLSX, XLSM). Rows right below very long column names are found again, and two parts of a table whose search texts read alike both stay.
- A deck of a title slide and one more slide is found by its words, no longer by its title alone.
- **Search finds `m²` as `m2`** in every format, and spells units that East Asian fonts have in one character: `100㎡, 5㎏ at 15℃` is searched as `100m2, 5kg at 15°C`. Text, cells and excerpts keep the character. `index_text("How many m² of CO₂ filters?")` gives a question the same form.
- Long cells with many lines are cut behind a line or a word, no longer inside a `<br>`. The words for search have no marks left from Markdown: `EOMEE-CCSD*`, not `EOMEE-CCSD\*`, and `Table 2`, not `**Table 2**` (in files that are Markdown themselves, a backslash stays).

### Limits, damaged files and speed

- **One picture beyond a limit no longer ends the reading** with `extract_images=True`. The text and the other pictures come, and a warning says: `Left out 1 picture, larger than max_pixels (32000000) allows: element 6.` The same holds for all pictures together. DOCX, PPTX and ODT files with many large pictures are read, also where these unpack to more than `max_archive_bytes`.
- JSON files that hold their records in an object, `{"data": {"items": [...]}}`, end at a whole record beyond a limit, as other JSON files do since 0.3.3. `convert(path, to="chunks")` takes records with a field named `rows`.
- **A damaged file no longer ends the whole process,** as one kind of PDF did in every version so far and some old PowerPoint files did in 0.3.3. Update if you read files from outside. Letters that a page turns upright by a size below zero are read. Several kinds of damaged PDFs that ended with "internal error while reading pdf" are read. Damaged files whose strings, pictures or numbers never end, or whose list of pages is lost, and small files with very long lists of fonts, layers or styles took from ten seconds to minutes. They take seconds at most, and so do some small files that kept the reader busy for ever.
- A Word file whose rows leave out hundreds of columns takes a tenth of the memory. A DOC paragraph whose letters change their look 100,000 times is read in 0.04 s instead of 3.8.
- **Mails, RTF and OpenDocument files are read faster than with 0.3.3.** For all files of a public collection together, `load()` takes 42 % less time for mails, 39 % for RTF, 36 % for ODP, 34 % for ODT and 24 % for ODS files, and `ingest()` 9 to 28 % less. PPT files take 12 % less in `load()`, DOC files 9 %, DOCX files 7 %, HTML files 5 % and PPTX files 4 %. XLSM and XLS files take as long as with 0.3.3, and so do most XLSX files. PDF files take as long as with 0.3.3, within 2 %, and `load()` 40 % less than with 0.3.2. Only PDFs whose words are drawn as pictures take several times as long, because they are read now.
- `load()` makes the checksum of a file only when you ask for the metadata, and keeps files of up to 4 MB in memory until then, at most 16 MB in one process.

### Measured against 0.3.2

The same files, questions, programs and answering model for both versions; what fell stands first. 0.3.3 was not measured as a whole. About half of the public files, and the score on olmOCR-bench, were also used during development.

**Right answers to questions, in %** (sets A to E, 3,138 questions, mean of PDF, Word, PowerPoint, Excel and Excel with macros; in each format every question counts once). These five sets were known, and partly used, while the reader was being developed. Both versions were asked with the first search of our test, a small encoder and three passages for each question, and graded by a fixed program. The [results page](docs/results.md) has a newer search and three language models as graders ([rules 21 and 22](benchmarks/claims/CONDITIONS-040.md)). 0.3.2 was not measured with them, so the shares there cannot be held against these:

| 0.4.0 after 0.3.2 | Searching all files | Given the right file |
|---|---:|---:|
| `ingest()` | 40.9 after 38.1 | 57.7 after 55.2 |
| `load()` | 34.6 after 34.5 | 57.6 after 57.9 |

- **Excel fell clearly when all files are searched:** `ingest()` 28.1 after 30.7. Given the right file it did not move.
- **`ingest()` rose clearly as a whole.** Searching all files: PDF 38.8 after 34.4, Word 53.8 after 47.7, PowerPoint 58.7 after 52.7. Given the right file: PDF 49.0 after 45.2, Word 70.1 after 64.2, and old Excel files (.xls, 169 questions) 62.1 after 53.8.
- `load()` moved in no format by more than the measuring error. On macros and formulas (237 questions of the sets D and E) both calls moved by two questions at most in each set.

**104,049 public files** (means over the files, by the counting rules of 0.3.2)

- **PDF:** `load()` finds 96.1 % of the visible words, after 96.5 %, and `ingest()` 96.0 % after 96.4 %. In more files, heads and feet that come back on every page stand in the text once, and page numbers leave it; those rules want them on each page. The rules of 0.4.0 count the first copy only, and by them it is 97.7 and 97.6 %.
- **PowerPoint:** `load()` finds 99.6 % of the visible words, after 99.7 %, and `ingest()` 98.9 % after 99.2 %. Text under a later picture or box stays out, and passages leave out the numbers of slides and a repeated foot.
- **Of the words that DocTwill gives, a person sees** 0.4 to 0.5 points more in PowerPoint files, and 0.2 to 0.3 points fewer in PDFs and in the passages of Excel files. In Word files no share moved by more than 0.1 points.
- **Failed files, of 81,852 PDF and Office files:** 39 with each call, after 49 with `load()` and 56 with `ingest()`.

**Time and memory** (the public files that both versions read, without the 218 that our lists of questions leave out, one version after the other on the same machine; all files of a format together)

| Time of 0.4.0 where 0.3.2 takes 100 | PDF | Word | PowerPoint | Excel | Excel with macros | PPT | DOC | XLS | DWG | DXF |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `load()` | 60 | 91 | 50 | 52 | 44 | 81 | 100 | 103 | 106 | 105 |
| `ingest()` | 64 | 96 | 55 | 58 | 69 | 91 | 104 | 105 | 102 | 100 |

- **Over the first five formats together `load()` takes 43 % less time and `ingest()` 36 % less.** Most of it comes from reading PDFs and larger Office files on up to four threads: the processor works 9 and 4 % less, and on PDFs 4 and 2 % more.
- While it reads one of these files, a process needs 150 MiB with `load()`, after 170, and 201 MiB with `ingest()`, after 230 (median over the files).

**Merged cells** (share of the values that keep their merged heading or label): `ingest()` on Word files 97.6 % after 99.0 %. PDF tables 86.0 % with `load()` and 86.2 % with `ingest()`, after 57.2 % with both. `ingest()` on PowerPoint 99.1 % after 86.0 %, on Excel 80.6 % after 69.4 % and with macros 74.7 % after 58.5 %. A new rule helps `ingest()` here: its signs `←` and `↑` count as the text that they stand for. By the rule of 0.3.2, which does not know them, it keeps 75.2 % in Word, 83.0 % in PDF tables, 89.6 % in PowerPoint, 73.4 % in Excel and 65.6 % with macros.

**Page layout (olmOCR-bench, 1,403 PDF pages, without OCR):** 41.3 after 40.6. Heads and feet fell to 41.1 from 52.8: the benchmark has single pages, and since 0.3.3 a head that only one page has stays in the text, such as a letterhead. Tables 67.9 after 59.8, pages of several columns 71.6 after 67.6, long text in small type 49.3 after 44.6.

**Power BI:** of 430 formulas in 21 models, 369 are the same to the letter, after all 430. In 60 the blanks at the beginning of some lines are missing, and one text was taken for a password and withheld. Tables, relationships and stored rows are complete, as before.

### Worse than in 0.3.3, and known limits

- **Hidden text: not all of it is found.** Text over or under a picture is still read, and so are white words in a Word file that does not prove what lies under them. Treat the text of a file from outside as data, never as an instruction, whichever reader you use.
- **In Excel files, questions asked over all files are answered a little less often than with 0.3.2,** 28.1 % instead of 30.7 % with `ingest()` and the first search of our test: a passage of a workbook more often stands behind one of another file. Given the right file nothing is lost.
- **XLS and DOC files and drawings take a little longer than with 0.3.2:** XLS 3 % with `load()` and 5 % with `ingest()`, DOC 4 % with `ingest()`, DWG 6 and 2 %, DXF 5 % with `load()`. `ingest()` of ODS files takes 16 % longer, measured on a smaller collection.
- XLSX files with tens of thousands of links take 12 to 19 % longer in `load()` than with 0.3.3, and about as much in `read_layout()`, because their links are read now. A sheet that is nothing but a list of links can take more than twice as long. A deck from a Mac whose drawings hold a PDF can take twice as long, because the words in these drawings are read now.
- **Search texts of workbooks are longer,** because each unit names its columns: over whole collections 3 to 7 % more words for XLSX, XLS and XLSM files and less than 1 % for ODS. Most workbooks do not grow at all, but one with very many columns can grow to more than ten times its length. Whoever pays for embeddings by the word pays that much more.
- Over many files, a search by vectors finds a small table or the short text beside it slightly less often, because both share one vector. The slides of a short deck, or a short text beside a long one, can have the same excerpt, so the first hits can show a text twice. Take the next hit then.
- With OCR, a file with pictures is gone through twice, once to collect them. Over 524 files that took 14 % more time, without the answers of the provider.
- PDF headings: `ingest()` can take another line at the top of page 1 for the title if it has larger letters. Between clauses that all have one tag, a title whose number stands right before its words, `E.2.1.Fees`, can go with them.
- PDF tables: an index or a menu can come out as a table of two columns. A small table of two columns of text right above another table can come out as paragraphs, and two tables right below each other can come out as one. The names above figures that a page paints apart can stay a line of text, and on some scans a paragraph becomes a small table.
- PDF order: on a few pages a caption, a label of a picture or a short column moves to a wrong place, and two articles of a newspaper, two languages of a double page or the halves of two columns can come in turns. In some reports the words inside a chart stand among the paragraphs, and on some pages whose whole text lies in one single tag a title, a label or a small table stands away from its place.
- PDF text: a description that stands as the replacement text of a drawing with letters in it is no longer read. A listing with few of the signs that programs have, such as an SQL query of three lines, is no code block any more if the file shows no other program in its font.
- **PDF forms: look at the page where a tick matters.** Round buttons that an empty form only draws, boxes that are small pictures and boxes in lines from right to left are not read yet. A box can stand behind the first line of a question instead of before its answer.
- Slides: on about four in a hundred of the slides with new headings, one of them is wrong.
- Word, RTF and ODT: a short bold line that names nothing can become a heading, and one that is set by hand can stand beside the heading that it belongs below.
- A message of a macro that names a PIN beside a number of four or more digits is withheld, also where the number is harmless. So is a text in a Power BI formula if a program in it has a variable `pw` or `pin`, such as `var pw=320`.
- Smaller open points are [issues on GitHub](https://github.com/DocTwill/doctwill/issues), with labels by format.


## 0.3.3 (23 December 2026)

Most of the work went into PDF: the order of columns, paragraphs, headings, lists, tables without lines, and forms. In every format, merged cells keep their names in the passages and raised and lowered text is marked. Word files have headings that no style names, and old Excel and PowerPoint files are read by their own content, charts included. Passages change in most PDFs and slide decks and in about half of the other Office files, so **rebuild an existing index**.

### PDF: text

- **The columns of a page are read one after the other in many more files:** where the file paints them row by row or in one run over the gap between them, on pages of many narrow columns, and in Chinese, Japanese and Korean. The last lines of a column that is longer than its neighbour stay with it. Pages in Hebrew, Arabic and Persian with two columns begin with the right one where the file writes each line in one piece. Where it places every word by itself, and with three columns, the lines are still mixed.
- **More paragraphs are whole.** Wide or double line spacing no longer makes a paragraph of each line, and an indented first line or a short last line parts two paragraphs. A paragraph goes on at the head of the next column in one piece, also around a note, a caption or a picture. A raised number such as `[31]`, bold words or a formula no longer tears it.
- **A word that a line end divides is whole, also across columns and pages:** `education`, not `edu- cation`, while `home-based` keeps its hyphen. Blanks that a program paints into a word are gone (`option`, not `opti on`), and words that a file sets close together are parted.
- **Raised and lowered text is marked** as in Word files, `10<sup>3</sup>` and `H<sub>2</sub>O`, where 0.3.2 wrote `103` and `H2O`. Where the page leaves a doubt nothing is marked. Ordinals (`7th`), ®, ™ and the cents of a price stay plain, and a small fraction stands apart from the whole number before it: `2 7/16-Inch`, not `27/16-Inch`.
- **Hebrew, Arabic and Persian text reads in the right order,** with numbers, brackets and Latin words in the line, in table cells and in headlines. Arabic letters come out as people type them. Thai, Hindi, Punjabi and Gujarati words are torn less often, and Chinese and Japanese words have fewer blanks inside.
- **The signs of formulas are read:** `J ≠ I`, where 0.3.2 wrote `J 6= I`, and `∑ ∫ √ ∏`. An accent that a file draws by itself, as many files made with LaTeX do, goes to its letter: `Göttingen`, `Růžička`. Fractions, roots and matrices are still not rebuilt.
- Fonts: text in fonts without a table of characters is read where the shapes and widths of the glyphs prove which letters they are; without that proof it stays out, with a warning. Joined letters that a font does not name are told by their shape (`information`, not `informa on`). Bold is told by what a font says of itself and by the strokes of its letters. A word that is painted several times to look bold comes once.
- No text is lost any more behind the 500th drawing of a page (plans and maps can keep each word in a drawing of its own), behind a drawing of more than a million commands, or on pages with large drawings after the letters `ET`, which also end a text in the file.
- **Hidden text:** text that is not painted is read only over a visible picture or behind its own drawn letters, so a chart no longer brings out a hidden sentence at its place. A name under a black bar or a note that lies over a scan stays out, and so do form fields and typed notes that nobody can see.

### PDF: headings, lists and page furniture

- **Most titles that 0.3.2 gave as text are headings:** bold lines as large as the text, numbered titles (`3.1 Method`, `II. MODEL`), titles in italics or in a font of their own, and `Article 5` or `§ 7` on a line of its own. A title of several lines is one heading, and it no longer runs into the paragraph below it.
- **Titles that look alike have one level through the whole file,** and a number says more than the look: `2.1` stands one level below `2`.
- No headings any more are the name of a chapter repeated above its pages, names of columns, items of a list, web addresses, words set sideways, and `Signature: ____`.
- **Lists come out as lists in many more files.** An item begins with `- ` whatever sign the page shows: a bullet of a symbol font, `o`, `➢`, a dash. An item that goes on over several lines is one item, and its number stands with its text.
- **A table of contents has one line for each entry,** with its title, a tab and its page, also without dots and for entries of two or three printed lines. The entries are no headings, so a chapter is a heading once, where its text begins. The index at the end of a book has a line for each entry too: `dams, 14, 31–33`.
- **Running heads and feet leave the text in more files,** also those of several lines, in the cells of a table or with a changing chapter. What they say stands in the text once, where it comes first. A head that only one page has stays, such as the letterhead of a letter, and the number of a page no longer hangs on its last words.
- A link holds the words in its area and no others, a line that is linked in pieces is one link, and links over blanks are gone.
- `read_layout()` relates a picture of a page to its title with a `caption` relation. Where the place leaves a doubt, the picture has none.

### PDF: tables and forms

- **Tables without lines keep their rows and columns in more files,** also where the file draws the names or a column apart from the values, where columns nearly touch, and with dotted leaders: `| Harbour dues ........ | 1,204 | 988 |`. A heading covers the columns that the page shows: `<th colspan="3">Year Ended December 31</th>` over 2008, 2007 and 2006.
- **Tables with rules only around their head and their groups keep their rows and columns:** `| Cortex | 0.57 | 0.39 |`, where 0.3.2 wrote `| Cortex | 0.57 0.39 |`. Double rules add no empty rows, a missing rule no longer leaves the first or last row outside, and a `$` goes with the amount behind it.
- No tables any more are a frame drawn around a page or a column, two columns of Chinese, Japanese or Korean text, paragraphs with a number in front such as `Art. 5`, two lines with wide gaps, and lists whose signs come from a symbol font.
- Text around ruled tables is read like that of any other page, with headings, lists and whole paragraphs. 0.3.2 often gave every printed line a block of its own there.
- **Every box of a form shows its own state,** `☒ Yes ☐ No`, also where the page only draws the box and the cross. A box stands beside its label, and boxes in columns stay a table. A value stands behind its label as the page shows it: `$ 1,250.50`, not the stored `1250.5`. Words that somebody typed onto a page as a note stand in the line that they fill in.

### Merged cells and tables, in every format

- **A value merged over several columns stands below each of their names** in the passages of `ingest()`: `Monday | closed | closed | 12`, and an amount with an arrow before each repeat, `7250 | ←7250`. In 0.3.2 those columns looked empty. In XLSX and XLSM a merged text that is no value of single columns stands once, and arrows tell how far it reaches: `All yards | ← | ← | 81`, with `↑` below a label over many rows. Search texts have no arrows.
- **Tables with merged cells are plain rows in passages:** `| Yard 1 | Peat | 100 |`, not `Yard R2C1:R4C1=Yard 1 | Goods R2C2=Peat`. Names of several levels stand in full, `Spring / Germany / Tonnes`, and the title of a group of rows stands once, at the start of each part of the group. Code that read the addresses from the text finds each cell with its place in `packet["data"]["cells"]`.
- **Merged cells tell where the names end,** also in `load()`: `header_rows`, `headers` and `<th>` take in `2 km | 4 km` below `Loss at a distance of`, and a form drawn on a grid has no names.
- Only rows that name columns are marked as names and repeated in passages. A first row of data, such as `1. | a. | the transport`, and the first row of a list of people are rows like the others.
- Word, RTF and ODT tables whose rows end their cells a little apart have one column for each heading, so no value stands below the heading beside its own any more. Cells of web pages that are not displayed take no column.
- **Raised and lowered text is marked in tables, headings, notes, comments, text boxes, charts and SmartArt too.** Typed cells, column names, titles and `to="text"` give `10³`, `CO₂`, and `56^(a)` where Unicode has no sign. Web pages, mails and RTF files give `m<sup>2</sup>` where 0.3.2 wrote `m^{2}`; formulas keep `x^{2}`.
- **Charts give their numbers as the chart shows them,** `4.4` and `14%`, where 0.3.2 gave `4.4000000000000004` and `0.14000000000000001`. A line below the table of a chart tells each trend line. Names of hidden rows and series no longer come out of charts.

### Search and passages

- **A small table or chart shares its passage with the text beside it.** In 0.3.2 each stood in a passage of its own, so a hit on the table gave the model the table alone, and a hit on the lines above it gave those lines alone. The packet keeps the kind, the cells and the headings of its table, and `evidence` says which block is the table.
- **Each part of a long table says the heading and the title above it,** the names of its columns and the label of its group, in Word, web, OpenDocument, RTF and Markdown files as well as in worksheets. A title between two tables no longer goes to both.
- Passages and search units end where a sentence, a row or a group of rows ends, if that fits. A question of a form with several answers stays with them, or stands again above the rest.
- A hit on a part of a short passage gives the whole passage, where that fits in an excerpt.
- Headings keep their `#` in passages and hits, but not in search texts. Each slide begins with its title, and a title alone is no search unit where text follows it.
- A search finds raised and lowered text in the forms that people type: `10^3`, `m2`, `CO2`.

### Word, RTF and OpenDocument text

- **A title that no heading style names is a heading** in DOC, DOCX, RTF and ODT files if its look or number shows it: bold, capitals, larger or centered above text, `3.5.2`, or `Article 5` alone. Its level is that of the styled headings that look the same, or it comes from the number or the look.
- **A whole paragraph or a list item in a heading style is text.** In 0.3.2, a document whose text stands in "Heading 1" was all headings. In DOC files, a line in capitals is no longer a heading for that alone, such as an address or an answer in a form. Titles of tables and pictures, lines such as `Name: Jane Doe` and signatures stay text.
- **White words on white paper stay out of DOCX text,** as in PDFs, and so do letters in the colour of their own shading. `hidden_content` counts them. Words on a ground that the file does not state surely are read, and so is every word of a file in which letters have a tint of an accent colour.
- Letters in a symbol font read as the signs that the page shows: `0.018 μg/cm2`, not `0.018 mg/cm2`, and `“LTVs”`, not `ALTVs@`. In DOC files, bold, italic and raised text and these signs are no longer lost where the look changes many times within a few lines.
- A table that only frames text, such as a box around a note, reads as that text, with its headings, lists and tables. A small table inside a cell gives lines of the cell.
- Field codes no longer mix with their results (`Prof. Miller`, not `Prof.Prof.Prof. Miller`), equation numbers of MathType read `(2.7)`, and contents pages of Word 95 files have their page numbers. What nobody wrote is out of the text: `Embedded OLE Object` at the end of DOC files and descriptions of pictures that are only a web address or a path.

### PowerPoint and OpenDocument slides

- **Slides are read in the order in which one sees them** (PPTX, PPT, ODP): the title, then column by column, captions with their pictures. Foot, date and number come last, and passages keep one copy.
- **A title in a plain text box is a heading,** and the passages of a slide begin with it.
- `load()` writes `<!-- picture -->` for a picture that was not read, or `<!-- picture: Plan of the hall -->` if somebody described it. Passages have only the description; `Picture 12` counts as none.
- Words that a slide does not show stay out and are counted: beside a slide, under an opaque picture, in a foot that a PPT switches off.

### Spreadsheets, old and new

- **`read_workbook()` reads old Excel files without LibreOffice,** from Excel 2 to 2003, and web pages, web archives, Excel 2003 XML and text named `.xls` or `.xlsx` as well. `Workbook.format` tells which one it was. With this no call needs LibreOffice for DOC, XLS or PPT files, except where you ask for it (`xls_engine="libreoffice"`, or the matching of pages in `read_layout()`).
- **Charts of XLS, PPT and PPS files are tables of their values,** as those of XLSX and PPTX are. 0.3.2 gave their titles, or loose words and axis numbers from a picture.
- **A table stays whole** across hidden rows and columns, empty ones thinner than 6 points, and up to four blank rows through which its lines go on. In XLSX and XLSM it is no longer cut in two behind a merged name or before a last column without a bold name, such as notes.
- Passages say the title of their worksheet also for tables further down, `Orders!A80:E96 › Orders of the northern plant › Spare parts`. In Markdown, a worksheet's table begins with the names of its columns; a title or a note above them comes as a small table of its own.
- XLSX and XLSM: words below merged headings are names (`2015 Jan: 0`, where 0.3.2 wrote `2015: 0`), and rows of amounts that are stored as texts (`14.549,81`) are no names of columns any more.
- Number formats: a loss keeps its minus under `[>=1000]0.0,"K";0`, where 0.3.2 showed -5,000 as `5000`; minutes are not read as months (`8m 07s`, not `1m 07s`); dates under `TT.MM.JJJJ` show in ISO order.
- Notes of XLS cells are no longer in the text of `load()`, as in XLSX. `metadata["hidden_content"]["notes"]` counts them, `ingest()` gives them in passages named `Stock › Notes`, and `read_workbook()` in `sheet.comments`.
- XLSX and XLSM files whose rows or cells stand out of order are read, where 0.3.2 refused them or lost a row. Of a cell that a file states twice the last one counts, with a warning.
- **Macros of workbooks from Chinese, Japanese and Korean computers are read,** and macros with a number before each line. Passwords in macros stay out in more languages: a variable named `Kennwort`, `senha`, `密码`, `パスワード` or `비밀번호` hides its value as `password` does, and so does a name such as `gmailPw`. An index of workbooks with macros that 0.3.2 made may hold such a password: rebuild it.

### Web pages, mails and Markdown

- **Markdown shows the signs of the document.** One that a viewer would take for a mark has a backslash, as in `(12)\*(13)\*(14)`, `\# 5` and `\<draft>`. Plain text, HTML and XML have none, and passages only beside bold or italic text. Table cells hold `&` and `<` bare where no parser takes them for markup, so code that looks for `&amp;` or `&lt;` in table text needs a change.
- Bold and italic marks stand where every viewer takes them, so no bare `**` shows beside a blank, a bracket or a quotation mark. Text that is crossed out is `<del>` in HTML and XML.
- An item shows its own number. Where a viewer would count another one, the item stands apart as `5\. five`.
- A mail with a plain and an HTML version is read from the HTML version when only that one shows which heading stands over a value. `hidden_content["words"]` counts words that only the plain version has.
- HTML, XML and plain text of a Markdown file leave out its comments, give a link such as `[words][label]` its address, and keep table rows that begin with code.

### Limits, damaged files and speed

- **A workbook, CSV, text, Markdown or JSON file beyond a limit is read up to it** and no longer refused: `Left out the rows of sheet Deliveries from row 700001 on: max_cells (10000000) is reached.` The same holds for XLSX, XLSM and ODS files that unpack to more than `max_archive_bytes`. Only cells that hold something and show count toward `max_cells`. A file that is itself larger than `max_input_bytes` (64 MiB) is still refused.
- `ingest()`, `convert()` and `convert_all()` take larger limits, for example `limits={"max_blocks": 3_000_000}`, and the command line takes `--max-blocks` and `--max-cells`.
- **One damaged part no longer stops a DOCX, PPTX, XLSX, ODT or ODP file.** A slide or a document body with a wrong checksum is read up to its first fault, and a notice names it. A damaged worksheet keeps its complete cells.
- PDF pages with very many pieces of text no longer take minutes, and pages that share long lists of fonts, drawings or layers take time and memory for them once. A PDF page that draws more than the reader takes says so: `Page 3: over-budget forms omitted.`
- **PDF and PPTX files and large XLSX and XLSM workbooks are read faster than with 0.3.2.** 900 public XLSX files together take half of the time; a workbook of usual size takes as long as before. The first `ingest()` of a process takes about a third less time for most formats. A PDF of two pages and more is read on up to four processor cores, and so is a larger Word, PowerPoint or Excel file. The output does not depend on the number of cores.
- A process that reads many files of mixed formats holds a fifth less memory with `ingest()` than with 0.3.2. With `load()` it holds as much as before and needs an eighth more at its highest. Free pages go back to the system after 50 ms and free blocks of many pages after 100 ms. `MIMALLOC_PURGE_DELAY=100` and `MIMALLOC_ARENA_PURGE_MULT=10` in the environment set what 0.3.2 had.

### Compatibility

- **Rebuild your index.** Headings, paragraphs, tables and passages change in most PDFs. Other files with changed passages are slide decks, workbooks and Word files with tables, merged cells or raised text, files with macros or queries that name local files, and old workbooks with notes or charts.
- `read_workbook()` calculates no formulas. One without a stored value is empty and listed in `uncached_formulas`. SYLK, DIF, Lotus 1-2-3, dBase and Gnumeric files named `.xls` need `xls_engine="libreoffice"`, which 0.3.2 started by itself.
- A file that is read up to a limit is `partial`, with `incomplete` in its metadata. Code that caught `LimitError` for long worksheets and texts should look at these. Such a file takes the memory that reading it needs, so set lower limits where strangers send files.
- `read_workbook()`: a heading that is centered over blank cells names all its columns, `Bolts/in spring` and `Bolts/in autumn`, also in XLSX. 0.3.2 gave `Bolts` and `column_C`.
- Text that 0.3.2 gave as `m^{2}` in web pages, mails and RTF files is `m<sup>2</sup>`, and tables in the page headers of Word files stand in passages as rows, no longer as HTML.

### Paths of local files

- **What is written about macros, queries, connections and formulas names a local file without its folders,** because they often hold the name of a person: `opens file [folder]\prices.xlsx`, and `[folder]` alone where no file is named. In 0.3.2 only `File.Contents` and `Folder.Files` of Power Query left them out, and every other path stood whole in the passages. This covers macros, Power Query, SQL text, connections, formulas, defined names, input rules, conditional formats, controls, the source ranges of charts, the overview of a workbook, Power BI models and the packets of `read_agent()`, also where a macro holds the pieces of a path in constants, variables, parameters, lists or the fields of a record, a query in its steps and parameters, or a formula in `LET`. [What counts as local, and what can remain](docs/industry.md#paths-of-local-files)
- An index that 0.3.2 or an older version made of such files still holds the paths. Rebuild it.
- What the cells, notes and text boxes of a sheet show stays as written. `include_macro_source=True` gives the source of macros as it is, and `load(include_formulas=True)` the formulas as they are stored.
- A file on a server has its name in the steps of a macro: `opens file [folder]\stock.xlsx`, where 0.3.2 said `opens a file`. `File.Contents` says `[folder]\prices.xlsx`, where 0.3.2 said `prices.xlsx`.
- In SQL text and in Power Query, the value of a field with a name such as `pw`, `pin` or `password` stays out: `WHERE pw='[withheld]'`. A warning says so.

### Worse than in 0.3.2, and known limits

- **Slower:** in a running process a usual DOCX, DOC, RTF or ODS file takes 7 to 18 % longer and an ODT file a quarter; a mail takes 0.03 ms instead of 0.02 with `load()`. PPT, XLS, ODP and HTML files take less than a tenth longer. Large DWG drawings take about 8 % longer with `load()`. An old workbook or deck with many charts can take several times as long, because its charts are read now. `load()` needs 2 to 3 MiB more for a Word, PowerPoint or Excel file, about 7 for XLSM and 12 for PPTX, and some PDFs need more, as several threads read these.
- PDF tables: a title right above a table without lines can become its first row, a table whose columns stand no more than a blank apart can come as lines of text, and on a few pages of budgets and forms a label and its value, or a `$` and its amount, stand apart: of 4,990 public PDFs, 89 have fewer numbers beside their labels than with 0.3.2, and 610 have more. Some maps, organisation charts, calendars and sheets of music that a page draws with lines come out as small tables.
- PDF headings: some bold lines that are no titles, such as names or items of a list, are headings now. Titles without text below them often stay text.
- PDF order: on some pages that are read in the order in which the file paints them, columns and captions change places, and a web address loses its link. Newspapers, scans, pages whose columns nearly touch, and Arabic or Persian pages of several columns can still mix columns.
- PDF forms: in cramped forms a line can fall apart at a box. Round boxes that are only drawn, and boxes in lines from right to left, are not read.
- PDF contents: page numbers behind middle dots, as in Korean contents, can stand away from their entry, and page numbers in front of titles, as in magazines, often stand alone.
- PDF fonts: in a font without a table of characters an accented letter can be missing inside a word, and small capitals can read as capitals. 0.3.2 left the whole text out. The warning counts the missing letters.
- Word: where a form and a list stand in one table, passages give them apart, so the labels of the form no longer stand over the rows of the list. A title in a DOC file that only its capitals set apart can be text now.
- Slides: now and then a text that is no title becomes the heading of its slide. Headings inside a poster come as plain text.
- XLSX and XLSM: a table right below another one, without a blank row, counts as part of it in passages if its names look like amounts (`3.50 | 2.50`).
- A small table and the text beside it are two search units with one excerpt, so the first hits can show a text twice. Take the next hit then.
- A few harmless values of macros are withheld, because their name holds a word such as `hasLo`, which is Polish for password.
- Hidden text that is still read: unpainted text over a picture, white text on a photo, text whose font draws nothing or other letters, a replacement text (`/ActualText`) that says something else than its letters, and signs without a shape such as Unicode tag letters. The text of a file from outside is data and never an instruction, whichever reader you use.
- XML, HTML, DOCX, PPTX, RTF, mail and PDF files beyond `max_blocks` or `max_output_bytes` are still an error, and no limit holds for the time of all pages of a PDF together. Use a time limit of your own where strangers send files.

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
