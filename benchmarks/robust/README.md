# Does the reader hold up with files that nobody here chose?

This benchmark compares DocTwill with other readers on files that we did not make and did not pick. It measures
and repairs nothing. The repository holds only the code: no test file of another project, no extracted text and no
result. Keep inputs, readings and reports in a private folder outside the checkout.

## Five properties, each counted apart

* **Ends.** The reader answers: no crash, abort, panic, memory over 2 GiB or more than 60 seconds of processor
  time, for an input under 10 MB. With no failure in n inputs the report gives about 3/n as the 95 % upper
  bound, never "never".
* **Says so.** When words are lost, the reader says so with an error or a notice. A silent loss is the worst case
  and leads the report. Only words that are still in the file count: the unchanged lines of a damaged text file,
  or every word when no byte of the content is gone (renamed or rewrapped files). What the damage removed no
  reader can know of; such losses are counted apart. Two files joined into one are counted apart too: PDF and ZIP
  are read from the end, so the second document is a right answer as well.
* **Invents nothing.** Words that the intact reading does not have, that are not in the file and not short, not
  pieces of old words (a word cut in two, or two joined) and not of the second of two joined files. The report
  also gives the share of new words that are pieces of old ones.
* **Keeps the rest.** The share of the words still in the file that the reading of the damaged copy has.
* **Says the same again.** Six readings, three processes with one thread and three with two, give the same
  status and text.

On published files of other projects nobody has the right text. There a word counts as lost when two other
families of readers give it and this one does not (`agree.py`). This is blind where all readers lose the same
words, and it says little where some readers print the raw file (the group codes of a DXF drawing): DXF is shown
but left out of the total.

One rule decides for every engine whether a notice tells of a loss (`reader.told`): it must say that content was,
or may be, left out, cut or misread. Notices about other things (a language check that could not judge, page
offsets, table structure, styles, settings that will change, a guessed encoding) do not count. A notice that an
engine writes only to its log is counted apart ("told only in the log"): a caller does not get it with the text.
What an engine leaves out on purpose and counts (`hidden_content` of DocTwill) is shown as "counted".

## Four sources

1. **Published test files of other projects** (`outside.py`): 39 projects, each at a pinned commit, only the
   files that a pattern names, checked by Git against their digests. Half of them, those whose SHA-256 begins
   with 8 to f, stay closed until the output freeze and are then read once: that first reading is the blind one and
   stays as recorded. Its list of the largest silent losses may lead to repairs; a second reading at a later head is
   then published beside it, with the note that it is no blind number. Sets under GPL or AGPL are left out.
2. **The same content in another wrapping.** `rewrap.py` takes published files of source 1 and writes them again
   by 28 rules that keep the content, each named after the clause of its standard: ZIP storage, order, folders,
   comment and ZIP64; prefixes, attribute order, character references, CDATA, UTF-16 and line ends in every XML part
   (each change is compared with the original part before it counts); PDF written again by qpdf (object streams,
   linearized, uncompressed, an empty incremental update, pages parted and joined); a byte order mark, UTF-16 and
   CR LF for text; base64 and quoted-printable for mail; letters as codes and line breaks for RTF. One engine must
   give the same text for the copy as for the original. `wrap.py` does the same for ten small documents of its
   own, and adds a round trip through a word processor.
3. **Damage with a known answer** (`damage_cases.py`): cuts, zeroed or random bytes, changed bytes, renamed
   files, joined files, broken packages; the same bytes for every engine. From the public files above, or from
   the development files of a local corpus, which never leave the machine where the corpus is.
4. **Fuzzing, DocTwill only** (`fuzz/`): libFuzzer with structure-aware changes, seeded from the open public
   files. Each distinct failure is kept as a small file.

Two more suites are made here, not taken from anywhere:

* `ways.py`: one PDF page for each of 41 ways in which programs write words (ligatures known by name, by
  ToUnicode to two letters or to one ligature character, by ActualText; a word or a letter at a time; gaps by TJ;
  letter spacing; small capitals by size; CID, Type 3 and an invisible OCR layer; flipped, scaled and turned
  pages; right-to-left and vertical scripts). The words of each page are known, so every reader is judged
  without a truth from elsewhere. We wrote this set ourselves, so the numbers of other readers depend on our
  choice of ways. The 41 ways are fixed since 17 December 2026, before any repair was made for them.
* `makers.py`, a second group of ways, dated 17 December 2026: one short document written by the PDF programs
  that people use (pdfLaTeX with and without ToUnicode, XeLaTeX, LuaLaTeX, LibreOffice with and without tags,
  Chromium, WeasyPrint, groff, Ghostscript, Cairo, ReportLab, fpdf2, Typst). It needs TeX Live, LibreOffice,
  Ghostscript, groff, poppler-utils, the Libertine and Noto fonts, and `pip install weasyprint reportlab fpdf2
  typst playwright` with Chromium in `$MAKERS` (default `~/run/cache/envs/makers`).
* `grow.py`: 47 plain constructs in 15 formats (paragraphs, rows, pages, nesting, one long line, one wide row) at
  256 KB, 1 MB and 4 MB where the construct reaches them: 130 files. Four times the content should take about four times as long; sixteen times means the square.

Engines: DocTwill at the revision under test, DocTwill 0.1.1, Tika 3.3.1, Xberg 1.5.5, Docling 2.159.0,
MarkItDown 0.1.10 and PyMuPDF4LLM 2.2 (PDF only). All have the same limits. An answer that a format is not
supported is counted as such, not as a failure.

## Prepare a Linux machine

Ubuntu 24.04 with Python 3.12, uv, bubblewrap, util-linux and qpdf, systemd user scopes and cgroup v2 memory
control, a user that may create network namespaces. Every reader runs in a child process inside its own scope
(2 GiB, no swap, at most 1,024 tasks) without network, pinned to one or two processors.

```sh
B=benchmarks/robust
R=/private/run                # inputs, readings and reports; never in the checkout
E=$R/cache/envs
REVISION=$(git rev-parse --short HEAD) bash $B/setup.sh $E doctwill   # our reader, built from these sources
bash $B/setup.sh $E 0.1.1 tika xberg docling markitdown pymupdf4llm  # the others, from PyPI
echo $REVISION > $R/cache/built.txt
```

## Make the suites

```sh
python3 -I $B/outside.py $R/foreign --collect --count 24      # download, then sample: foreign/open
python3 -I $B/damage_cases.py $R/damaged --suite $R/foreign/open --per-format 12
python3 -I $B/wrap.py $R/wrap
python3 -I $B/rewrap.py $R/rewrap $R/foreign/open --per-format 20
python3 -I $B/ways.py $R/ways
python3 -I $B/makers.py $R/makers
python3 -I $B/grow.py $R/grow
```

Each suite folder has `cases.jsonl` (what to read, by digest), `limits.json` (the counts and seeds that made it)
and a private, content-addressed `cache/`.

## Read and report

```sh
bash $B/all.sh $R foreign/open f1 --once doctwill:16 tika:8 xberg:8 markitdown:8 pymupdf4llm:8 0.1.1:8
bash $B/all.sh $R foreign/open s1 --sample docling:12          # six readings of the sample, slow engines
bash $B/all.sh $R damaged d1 "" doctwill:4 tika:3 xberg:4 docling:12 markitdown:4 pymupdf4llm:4 0.1.1:4
python3 -I $B/agree.py $R foreign/open f1                      # who gives which words
python3 -I $B/report.py $R foreign/open:f1 damaged:d1 rewrap:r1 --out $R/report --known known.json \
    --grow grow.txt --fuzz $R/fuzz.stats
python3 -I $B/rewrap.py $R/rewrap --tag r1                     # per rule: changed copies and how, one word each
python3 -I $B/ways.py $R/ways --tag w1                         # per way of writing: words found, words added
python3 -I $B/ways.py $R/makers --tag m1                       # the same for the programs
python3 -I $B/grow.py $R/grow --tag g1 > grow.txt              # seconds at three sizes
```

`known.json` names the published files that are also in our corpus or tests; `outside.py ROOT --known FOLDER...`
makes it where the corpus is, from file names alone, and the report leaves those files out.

`all.sh ROOT SUITE TAG OPTIONS ENGINE:PROCESSES...` splits a suite among processes and writes
`SUITE/reads-TAG/ENGINE.PART.jsonl`. `--once` reads each input once; without it each input is read six times.
Each process keeps to its own processor; with `FIRST=24`, a run starts at processor 24, so that two runs at the
same time do not share processors.
A run of an engine can come from another tag: `foreign/open:f1 foreign/open:f2:doctwill` takes our reader from
f2, and `agree.py ROOT foreign/open f1+f2:doctwill` judges that combination. `report.py` writes `report.md` and
`numbers.json`: per suite, format and engine, our reader and the others side by side, losses beside wins.
`lost.py ROOT TAG [--before TAG]` puts our reader's readings of the damaged copies beside Tika's: words kept, copies
that lose words (silent, told, refused), the lost words by kind of damage, format and how (refused whole, cut and told,
cut and silent), the messages of the copies refused whole, and the readings with invented words by format and damage,
with Tika's on the same copies. With `--before`, each copy against an earlier head of our own: read now and refused
before, with or without a notice, and the share of words kept per format at both heads. `--words` lists the new words
of the copies read at one head and refused at the other; `--table` prints the per-format table as Markdown, and
`--label TAG=NAME` names a head or the other reader in it. Concatenated copies hold two files: they count neither for
words kept nor for invented words, since what the bytes of a copy say is no invention.

`net.py ENV DIR...` sends every input of the folders through every public entry point of a build: load and
load_bytes (module and Loader), batch and batch_files (1 and 4 workers), convert to each output, convert_all (1 and 4
workers), rows and records, and for PDFs and pictures to_png (module and Loader) when the build has it. Each input
runs in a child process of its own, with 4 GiB and 120 s of processor time for all its calls together; a call gives ok,
an ordinary error, PANIC when a PanicException reaches the caller, or NOT PNG when to_png answers with anything but a
list of PNG files. It tests that a fault inside the reader becomes an ordinary error everywhere. An input that ends the
process is named with the number of calls it passed: a slow input can end it after several calls, each of them under
the release limits.

`png.py ENV ROOT [--dpi 72]` draws every damaged copy of a PDF with to_png and compares the pictures with those of its
intact copy, which is drawn twice: an error, the same pictures, another picture, fewer or more pages, each with or
without a Python warning. A page that cannot be drawn whole must be an error; pictures without a word are counted by
damage and listed. A changed byte can rightly draw another picture; a cut copy cannot draw the intact one.

`drawings.py make ROOT OUT [--per 6]` takes the SVG, EMF and WMF parts of the open half's Word and PowerPoint files, six
of each kind spread over their sizes, and writes each with its gzip form (svgz, emz, wmz), its damaged copies (cut at
10, 50 and 90 %, a tail added, bytes changed, noise) and a package that holds each damaged copy in place of the part.
`drawings.py check ENV OUT` draws each with to_png and reads it with a caller's recognizer: a cut or changed drawing must
be an error, the same picture, or another picture with a notice in the reading; a reading of a cut drawing that loses
text needs a notice more than its intact reading.

`many.py make OUT [--only KINDS] [--big BYTES]` writes one big part named from 100 and from 1,000 places, for 42 kinds in
XLSX, XLSM, DOCX, PPTX, ODT, ODS, ODP, EPUB, PDF and DXF: sheets, slides or sections naming one drawing, chart,
comments, layout, header or picture; one content stream, form, font, colour profile or picture under every PDF page;
nested forms and blocks; one block under many DXF dimensions or leaders. The part holds 20 MB of markup that says
nothing (it compresses to some KB), or is costly to read: a picture of 4 million pixels, a block of 2,000 lines. No file
is over 1 MB. An XML part over the reader's limit of one part is skipped at once, which says nothing of reading it
again: `--big 4000000` makes the parts just under that limit. `many.py check ENV OUT` reads each file with load,
ingest, and a Loader with tesseract and extract_images, each in a child with 60 s of processor time and 8 GiB, and
prints per kind the size on disk and, for each call, the seconds and the characters of the result at both counts:
OVER past the limit, GROWS when the time grows fivefold and the result does not.

`jxl.py` holds JPEG XL pictures (finding 72: a chain of frames that the renderer followed by recursion). `jxl.py make OUT
PICTURE...` puts each picture, and a small healthy one, into an XLSX, DOCX, PPTX, ODT, a mail (an attachment and a
picture of the HTML body) and a PDF (an attachment, and an image with the filter JXLDecode); it also writes an animation
of 500 frames of 32 million pixels. `jxl.py layers OUT --frames 500` writes one still picture made of 500 layers, each
added to the one before, so that drawing it draws every layer: the encoder from PyPI (imagecodecs) writes several frames
only as an animation, so this calls the libjxl it bundles through ctypes. `jxl.py check ENV OUT` reads each file with
load and with tesseract and extract_images, each in a child with 60 s of processor time.

`ends.py ENV DIR...` counts how each input of the folders ends with one call of load: read, refused with or without a
message, out of time, out of memory, or ended by a signal. The inputs, their formats and the recognizer for "+ocr"
inputs are those of `net.py`; each runs in a child with 120 s of processor time and 8 GiB.

`heads.py ROOT SUITE BEFORE NOW` says what changed in our reader's readings of a suite from one head to the next: same
text, same text with other notices, another text, refused and read, by format. A healthy file must read the same.
`twoheads.py BEFORE AFTER SOURCES` takes the two folders of readings (`reads-TAG`) and the `sources.jsonl` of the suite
and lists each file whose status got worse, that ends the process, that takes over 1.5 times and 0.5 s more
processor time or over 1.5 times and 50 MiB more memory, or that gives fewer words. The memory of a file read in a
long-lived worker includes what the allocator still keeps from earlier files, and it lets go by the clock: the same
head read twice gave 140 such files of the open half. Read a head twice before taking a memory difference as real.

For the closed half, after the freeze and once: `python3 -I $B/outside.py $R/foreign --split closed`, then the
same commands with `--once`. Do not look at single closed results before. A second reading at a later head takes a
new tag (`c4` beside the first `c3`), so the first stays whole; `twoheads.py` compares the two file by file.
When the list of the first reading was handed on to be repaired, the second reading is no blind number on the files of
that list. `named.py ROOT NAMED SPEC... --known KNOWN` gives the silent share of each reader over all files, without
the named ones and over those alone (NAMED: their digests, one per line or in a CSV column `sha256`); compare the
second reading without them with the first reading without them, since leaving out the files where our reader lost
most lowers its share by itself. `--top N --out CSV` lists the files still silent, by weight, marking the named ones.

## Faults found, read again at every head

`findings.json` lists each reported file by digest (or by name for the small files that `findings.py` makes
itself), with words that a right reading has and words it must not have.

```sh
python3 -I $B/findings.py FOLDER --env $E/doctwill-$REVISION          # repaired, told or open, at this head
python3 -I $B/findings.py FOLDER --suite $R/found                      # a suite of them for all engines
python3 -I $B/findings.py FOLDER --suite $R/found --tag f1             # after all.sh: a table of all engines
```

A finding with `"time": true` is judged by its seconds alone, a reading or an ordinary error within them being repaired;
with `"png": "time"` the same holds for to_png at the default resolution, as a caller draws.
A finding with `"png": true` is about to_png: an error is repaired, PNG files with a Python warning are told,
PNG files without a word are open, and a build without to_png counts it as absent. These files were chosen because DocTwill failed on them; their table says what can
be read from them, not which engine is better.

At a new head, read with our reader only, once, and compare with the head before:

```sh
REVISION=$NEW bash $B/setup.sh $E doctwill                               # then echo $NEW > $R/cache/built.txt
bash $B/all.sh $R foreign/open f2 --once doctwill:48                     # the same for ways, makers, rewrap, damaged
python3 -I $B/report.py $R foreign/open:f1 foreign/open:f2:doctwill --out $R/report-f2
python3 -I $B/agree.py $R foreign/open f1 --agreed-for doctwill --formats pdf --out agreed.jsonl.gz
```

The last line writes, for every file, the words that two families of readers other than ours give, counted as the
report counts them, for a comparison made elsewhere.

## Fuzzing

```sh
python3 -I $B/fuzz/seeds.py $R/foreign/open $R/fuzz              # first documents, from the open files
bash $B/fuzz/fuzz.sh build $R/fuzz
UNTIL=$(date -d '+8 hours' +%s) bash $B/fuzz/fuzz.sh run $R/fuzz pdf:12 docx:4 xlsx:4 pptx:4 doc:4 ...
bash $B/fuzz/fuzz.sh stats $R/fuzz                              # executions, branches, kept inputs per format
```

Pictures are decoded only when a recognizer reads them. With Tesseract installed (`apt install tesseract-ocr`),
`python3 -I $B/fuzz/pictures.py $R/foreign/open $R/fuzz` adds first documents for `png+ocr`, `jpg+ocr`, `gif+ocr`,
`tiff+ocr` and `pdf+ocr` (pictures taken out of the packages, and one PDF page around each JPEG 2000, JBIG2, CCITT
and JPEG picture of the PDF files); a format with `+ocr` is read with `OCR=tesseract`, or with `RECOGNIZER=caller`
through a recognizer of the caller's own that answers at once, so that the time goes to decoding and drawing.
`LIMIT_KB` sets the address space of each process (8 GiB in round 9). The target is built without `--cfg fuzzing`:
the checksums of pictures stay as released, and the mutator writes the CRC of each PNG chunk again.

Each input is read in a thread with the 2 MiB stack of a batch worker, so a fault in a deep recursion shows as
it would there. Inputs that end the process, hang or take more than 1 GiB are kept under `found/`. Confirm each
with the released reader before reporting it; a stop by the fuzzer's own memory limit is not a fault of the
reader, nor is an end by `fuzz.sh stop` (libFuzzer's exit code 72). At a new head, build into a new folder, stop
the old round with `fuzz.sh stop`, keep its `stats`, and start the new one on a copy of the old corpus.

## What the numbers do not say

The public files are the test files of other projects: many are made to break readers, and the projects of three
rivals are among them (their own files favour them, and are marked). They are not a sample of the files of users,
so a rate here is not a rate in use. Same software, locale, fonts and models are needed to compare two runs.
Processor time is the limit, so a busy machine does not shorten it; no speed claim follows from these runs.
