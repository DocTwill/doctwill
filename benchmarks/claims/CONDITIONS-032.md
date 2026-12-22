# The measurement of 0.3.2: rules written before the first score

Written on 21 December 2026 at 15:06 Taipei time, before any score of 0.3.2 and before its code was final, when the
owner asked for the public report to be measured on the next release. Completed on 22 December 2026 at 11:56, before the
answering model is asked the first question. [CONDITIONS.md](CONDITIONS.md) and [CONDITIONS-030.md](CONDITIONS-030.md)
stay in force where this page does not change them; this page adds what is new. What was added after 21 December, 15:06,
is dated where it stands.

1. **The reader** is DocTwill 0.3.2 as people install it: the wheel on PyPI, tag v0.3.2 = `0116dffdf4d65c01286085570a1d2bf177962683`. The
   commit is entered here when the tag is made, before the first score. Nothing in the reader, the questions, the
   prompt, the answering model, the grader or the scoring changes after the first score, whatever it says.
2. **One version.** Every number of the README, the results page, the report and the web page is 0.3.2's, measured in
   one way, in the runs that these rules name. No number of an earlier version stands beside it; how numbers moved
   between versions is said only in the [changelog](../../CHANGELOG.md) and the release notes.
   *Added on 22 December:* from the tag until the pages are made from 0.3.2's numbers, the README and the results page
   keep the numbers of 0.3.1 and say so in one sentence.
3. **The other readers** keep their versions (Apache Tika 3.3.1, Xberg 1.5.5, MarkItDown 0.1.10, Docling 2.159.0,
   PyMuPDF4LLM 2.2) and their settings, except where rule 6 names a change. Each run below measures every reader that it
   names in the same way as DocTwill.
4. **Five question sets, each with one label.** Each set has its own mean and interval and is never pooled in that main
   number; the README's tables put all five together and say so. Only set E is called blind.
   - **A, benchmark files, held out:** "not blind: held out from development by their hash, but its scores were known
     and chose part of the work".
   - **B, newly collected documents:** "seen during development: files of it were opened, faults found in them were
     repaired, and its scores chose part of the work".
   - **C, new public files, first draw:** "not blind: its scores were known while later work was done".
   - **D, new public files, second draw:** "not blind: its scores were known while later work was done". It was the
     blind set of 0.3.1, and the answers of 0.3.1 to it were graded on 21 December, before the code of 0.3.2 was final.
   - **E, new public files, third draw:** "blind: written by two AI sessions that have not worked on the reader; frozen
     before the code was final, and graded only after the release". The files are the next ranks in the fixed order of
     benchmarks/harvest/draw.py, from the closed half: 181 to 270 of PDF, DOCX, PPTX, XLSX and XLSM and 61 to 90 of DOC,
     XLS, PPT, DWG and DXF, none of them a file of the first four sets (checked by hash). Two sessions that have never
     worked on the reader wrote parts a and b, each checked the other's blind, and a block on the program of macro
     workbooks stands beside them. Nobody who changes DocTwill's code sees a question, an answer, a file name or a score
     of it before its first grading. *Entered on 21 December, 20:19:* it was frozen on 21 December 2026 at 19:27
     (Taipei), before 0.3.2's code was final, as one tarball of 1,120 questions, SHA-256
     86317cafd6c1debc07da0b43458c338d60e57057508a08dd907cf9067689f3a9; its source list (600 files) has SHA-256
     deb2fd0dfa78bed2388ce7fc2627df5136ab8d907622631c4b64e271c51c452d; the hashes of its ten files were published in
     [FROZEN-032.md](FROZEN-032.md) (commit 06e653ef). If a rule of this page about set E is not kept, set E is not
     called blind, and every text that names it says so.

     *Added on 22 December, 19:47, before any answer was graded and before any total existed:* benchmarks/harvest/draw.py,
     which this page, [CONDITIONS-030.md](CONDITIONS-030.md) and [FROZEN-032.md](FROZEN-032.md) name, is not in the
     published repository, and neither are the other programs that collected and read the 104,049 public files. Its
     rule: a file belongs to the closed half when the last hex digit of its SHA-256 is 8 to f, unless DocTwill had
     read it before the halves were fixed on 18 December. Within each format, the files of the closed half stand in
     the order of the SHA-256 of the text `doctwill-new-qa|` followed by the file's own SHA-256 in hex, and each set
     takes the next ranks. The program looks at no reader's answer, no size and no content.

   *Added on 22 December:* We searched the logs of every session that changed the reader after the writing of set E had
   begun for its questions and answers, in pieces of 24 characters: none of them holds a question or an answer. The
   coordinating session, which merges their branches, saw the name of one source file by mistake on 21 December, after
   the set was frozen, and passed it to nobody.

   *Added on 22 December:* The answering model may be asked the questions of sets A to D with the passages of the five
   other readers before 0.3.2 is released, because those readers do not change. It is asked no question of set E, with
   any reader, before the tag v0.3.2 exists. No answer of any set is graded before the tag.

   *Clarified on 22 December, 19:20:* "No answer" means no answer of this measurement. The answers recorded in the run
   of 0.3.1, whose scores were known, were graded again on 22 December to try the new patterns of the grader (rule 6).

   *Added on 22 December, 19:17, before any answer of set E was graded:* From the afternoon of 22 December on, the
   coordinating session also wrote changes of the reader itself, most of them for PDF files. It had seen the name of
   one file of set E, so for that file the rule above was not kept. The six questions on this file, three of the 1,000
   and three of the 120 on the program of macro workbooks, are therefore left out of set E, for every reader alike.
   Set E counts 1,114 questions on 395 files: 997, and 117 on the program. Only the measuring session was given the
   list of the six; its SHA-256 is 2a0851649e1c94ff032cc6368f5d2b39341456f9a60ae1cea05e99b38984672c. The frozen files
   stay as they are.

   The search of the logs was repeated after the release, for every session that has worked on DocTwill, up to the tag:
   no log of a session that changed the reader holds a question or an answer (the longest stretch that one of them shares
   with one is 31 characters long, a common phrase), and of these logs only the coordinating session's holds the name of
   a file of set E.

   *Changed on 22 December, 19:23, before the first score, at the owner's word:* The README, the results page, the
   report and the web page give the labels in a short form: "blind" for E, "not blind" for A to D, with one sentence:
   "Only set E is blind. The other four were known, and partly used, while the reader was being developed." How each
   set was used, and every rule that was not kept, stands on this page and in [CONDITIONS.md](CONDITIONS.md), and the
   texts link here.

   *Added on 22 December, 19:25, before any answer of set E was graded:* The last sentence of the entry of 21
   December, 20:19, says that set E is not called blind if a rule about it is not kept, and that every text that names
   it says so. The rule was not kept for one file. With its six questions left out, it was kept for every question
   that is graded, so these 1,114 questions are called blind. The README, the results page, the report and the web
   page give only the short label and point here; the reasons and the exceptions stand on this page.
5. **The main number** of each set is the mean of the five formats (PDF, DOCX, PPTX, XLSX, and XLSM by its values, text,
   tables and charts), each format once and by its makers where one maker made more than a fifth of its files, given the
   right file and searching all files, for `ingest()` and `load()`, with its 95 % interval, **on the questions whose
   answer is in the file**. The questions without an answer in their file are reported apart, per set and reader:
   rightly declined (the reader gave passages, and its answer says that the file does not hold the answer) and answered
   all the same; a reader whose search found no passage gets neither. The blocks on formulas and macros stand on their
   own, never in the mean.
6. **The corrected pipeline** (the benchmark audit of 21 December, recorded in [CONDITIONS.md](CONDITIONS.md); the code
   of neon/bench-review up to ad2ef554):
   - **The search index.** Every reader cut into windows of 256 words (DocTwill `load()`, Tika, Xberg, Docling,
     MarkItDown, PyMuPDF4LLM) is searched through benchmarks/chunking/rag/projection.py: the marks that are not words
     (the rules of a table and the bars between its cells, the asterisks of bold text, quotation marks, brackets, braces
     and backticks) are left out of what the search sees. The windows and the passages handed to the answering model are
     unchanged, and so is `ingest()`. The pin of panel.py is
     `999ef1f933a7d2c91e719f634809d214a3dd9dbeb0ba3fd9c14d61a05bf4a49b`.
   - **The grader** is that of ad2ef554, hash `926ac8c386d1c4fd64343ac37a504d3a73210d49247c52929de99bbc099496bb`: the
     main numbers count the answerable questions only (rule 5), and it knows the refusals of every language of the sets.
     *Changed on 22 December, 12:42, before any score of 0.3.2:* a check with made-up sentences showed that the grader
     knew no refusal in four of the 35 languages of set E, and only one of two common forms in fifteen others. The
     missing patterns were added, and in three languages "does not contain" counts as a refusal only when it speaks of
     the source (commits 8cf8a784 and 7f9bf90d). Nothing else in the grader changed; its hash is now
     `ffab633bf4953f4116400c225c78c1a68291f5a7d96eeb0deec91d818928f3c8`. The known answers of sets A to D were graded
     again with it: one of 63,870 verdicts changed, a refusal in Serbian that had counted as a wrong answer. The session
     that wrote the patterns measures and changes nothing in the reader.
   - **Speed.** All seven ways of reading in one run on rented AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB). A
     ratio between two readers is computed only from times measured on the same machines; times from different machines
     are never mixed.
   - **Memory in the reading of the 104,049 public files:** the same limit of 8 GiB for every reader; Tika's Java heap
     is no longer set below it: Tika read the files on which it had failed again with that much memory.
   - **What `ingest()` is scored on** in the reading of the 104,049 files: the text that it reads from the file, not
     what it writes itself. The text is that of each passage of `Document.records()` of `doctwill.ingest(path)`, once,
     with the parts below left out; speaker notes stay in, as for `load()`, and ingest()'s statuses are load()'s:
     - passages that tell in words a workbook's overview, its formulas, its procedures and controls (macros), and its
       input rules;
     - the heading and context lines that open a passage: each stands once a document, where it first comes;
     - in worksheet passages: the first line (sheet, cell range and titles) only in the first passage of a table,
       without the cell range; the column headings that every passage of one table repeats only in the first one; a cell
       written `Name: value` whose name is one of the passage's own column names keeps its value, and the names stand
       once a table;
     - in table passages: a cell written with its address, in A1 form (`A3:A4=value`) or R1C1 form (`Heading
       R2C1:R2C4=value`), keeps its value; a name written before the address stands once a document; the head lines that
       a part of a split table shares with the part before it stand once.

     *Added on 22 December:* the reading of `ingest()` records its own count of what it leaves out on purpose (hidden
     sheets, rows and columns), as that of `load()` does, so that the count of words lost without a notice takes those
     words as told.

     *Added on 22 December, before the first score:* the program that applies this rule also recognises the worksheet
     passages of 0.3.2. Small tables that share one passage count as tables of their own; the line of column headings
     stands once a table, wherever a passage repeats it; a column name that `ingest()` shortens with `…`, or that holds
     a colon itself, is the same name. What the rule does not name counts as added words (conditional formats, Power
     Query, data connections). The program was corrected on 1,447 public files that belong neither to the benchmark nor
     to the 104,049. The result of the program of 21 December stands beside the scored one in the appendix.
7. **Measured with 0.3.2:** every measure that the texts show, and nothing else is shown:
   - the answers of sets A to E, with their blocks on macros;
   - the text measures of the 6,605 benchmark files;
   - olmOCR-bench;
   - the reading of the 104,049 public files: failures, files that give none of the visible words, words found and words
     that are really there, for `load()` and `ingest()`;
   - time and memory, in the one run on rented AWS machines (rule 6), from 23 December on in the run of rule 13;
   - the proofs of the Power BI reader.

   *Added on 22 December:* the folder calls are not measured, because no text shows them. The trial with Gemini
   Embedding 2 is not run.
8. **Rented machines.** Held-out and closed files appear in totals only. Rented machines get only public files, never
   the benchmark's own files, and never questions, with one exception: the answering servers may be rented from vast.ai.
   Each request (one question and the passages found for it) goes to them; nothing is written to their disks, no file of
   the benchmark is copied there, and the machines are destroyed after the run (CONDITIONS-030, entry under rule 8).
   *Added on 22 December:* before it is used, every answering server must answer a set of recorded requests exactly as
   the reference server answered them. No text goes to any other outside service.
9. **Left for later,** not in 0.3.2's numbers, and named so in the report: a second judge of the answers (until then the
   rules allow no claim on answers); a second encoder measured the same way as the main answers; each library's own
   chunker against `ingest()`; Tika's Markdown output; Docling on a graphics card.

   *Added on 22 December, 19:22, before the first score:* Left for later as well is the run on copies of the newly
   collected documents in other formats, which [CONDITIONS.md](CONDITIONS.md) announces under "Siblings". The 120
   copies exist; the run was never made, for no version, and no page said so until now.
10. **Everything is published, better or worse.** "Blind" stands only for set E. A lead of DocTwill's on answers is said
    with "we claim no advantage from that lead", as no second judge graded them. *Added on 22 December:* the results
    page says how often the answers of each set have been graded, counted from the graded files, earlier versions
    included.
11. **What the public texts take from the older rules.** *Added on 22 December, 19:42, before the first score:* "The
    page" and "the final page" of [CONDITIONS.md](CONDITIONS.md) are the pages of claims that `build.py` writes for
    each measured version: every measure of every reader on the 6,605 benchmark files and on set B, with the counts of
    files and makers. They are not published. The README, the results page, the report and the web page show less, by
    these rules:
    - **Claims.** The claims that meet every condition of 17 December stand on the final page of claims. For 0.3.1
      they were two, both against Docling, on XLSX and XLSM files that give text, and no text repeats them. What the
      texts say in DocTwill's favour on time, memory, failures and words is not put to those conditions, so it is no
      claim by that rule: it is what one run found on the files and machines that the text names. On the 104,049
      public files such a sentence stands only where it holds in each of the two halves.
    - **No clear lead.** Bold marks the best value of a row, whoever has it. For the words found and the words that
      are really there, the results page says "no clear lead" where the reader with the best mean does worse than the
      next of the other readers on more files than it does better, and gives both counts. *Added on 22 December, 22:18,
      after the scores:* the results are now given in one table for each format, in which every reader has a row, so
      there bold marks the best value of a column. Which value is best, and all else in this rule, stays the same. The
      columns of right answers have no bold, because no second judge has graded them; a line below each table names the
      reader with the most, whoever it is.
    - **Files better, worse and the same.** The results page gives these counts for the words found: per format
      against Tika, and on PDF against every reader. All other comparisons, and the counts of makers, stand on the
      pages of claims only.
    - **What a person sees.** The texts use the reference of what a person sees in its repaired version. Its first
      version stands beside it on the pages of claims only, and no text makes a claim on the words of DOCX and PPTX
      files. Where the older reference, the plain text of the file, names another leader for a format, the results
      page says so with the numbers of both.
    - **Words kept.** The README gives the counts of files for PDF; those of the Office formats stand on the results
      page.
    - **Generated test files.** The report gives the text measures of the benchmark files for the files that people
      made; the line for the generated test files stands on the pages of claims only. No question of the five sets is
      about a generated file.
    - **Sums.** Time, memory, failures and files without a visible word are also given for the PDF and Office files
      together, beside the five formats. Only the answers use the plain mean of the five.
    - **Other formats** of the benchmark files stand in the order of the alphabet, HTML among them, and with their
      answers only. Their text measures and failures stand on the pages of claims.
    - **Retrieval** at one, three and five hits, by the one rule and by the old one, is shown in no text. *Added at 19:56,
      before any answer was graded and before any total existed:* the report gives, for set E, the share of questions
      whose answer stands in the three hits that are handed to the model, as it has since 0.3.0.
    - **Settings.** The other readers run with the settings that the table of [the speed test](../speed/README.md)
      names: their defaults, but with OCR and Xberg's cache off, and with one thread of Docling for each physical
      core. We did not look for better ones. Tika prints slide masters by default, its extraction of macros is
      switched on only in the blocks on macros, and Xberg's layout models are off.
    - **The grader's lean.** The intervals of each reader, by grader and proof, are in no public text. What the two
      proofs found: in the first, the rules refused fewer right replies of Xberg than of all readers; in the second,
      `ingest()` was among the readers of 13 of the 15 right replies that they refused. No number is corrected for it.
    - **The runner of sets C, D and E.** `grade_frozen.py` accepts only the files of the one table of makers of 17
      December. These three sets are graded by the same grader, with the same hash, through a second runner that takes
      that table and a second one: the makers of the new public files, as their source records name them. Set B graded
      by both runners gave the same result in every cell.
    - **Makers.** That over a third of the held-out files of each format come from one maker, and that the files of
      set B come from few portals, stands in the tables of CONDITIONS.md. The texts give the number of makers where a
      format counts by its makers.
    - **Also shown, beside the measures of rule 7:** the reading order, the numbers found, and the words of a file's
      own XML that a reader leaves out without a notice (104,049 files); the running heads and page numbers that
      DocTwill moves out of the text of a PDF, and the procedures of macro workbooks that a reader names (benchmark
      files); the text measures of set B; the second proof of the grader, of 18 December; and a trial of 16 December
      in which Docling read 20 PDFs with and without a graphics card. The last two are older than 0.3.2 and do not
      measure DocTwill.
12. **The questions become public.** *Added on 22 December, 19:56, at the owner's word, before any answer was graded and
    before any total existed:* after the grading, whatever its result, the questions of the five sets, their answers
    and the list of their files (address, day of the fetch and SHA-256) are published. The files themselves are not:
    they belong to their makers, and anybody can fetch them from the address and check the hash. A question, an answer
    or an address that names a private person or holds a secret is left out, and the list says how many. From then on
    none of these five sets can be blind or held out for a later version.
13. **Time and memory on all 104,049 public files.** *Added on 22 December, 22:17, at the owner's word, after the scores
    of 0.3.2, the times of the 2,000 files among them, and before the first of these times:* failures and words are
    counted on every one of the 104,049 files, time and memory so far on 2,000 of them. This run closes the gap. **Its
    result is published whatever it is, and replaces the numbers of the 2,000 files in every text.**
    - **What is timed.** The seven ways of reading of the run on 2,000 files (`load()`, `ingest()`, Tika, Xberg,
      MarkItDown, Docling, PyMuPDF4LLM), with the same versions, settings and limits: one file at a time, 300 seconds a
      file, 26 GiB, no network, no OCR, no graphics card. Each of them reads each file once.
    - **Machines.** Rented AWS m7i.2xlarge machines (8 vCPU on 4 cores, 32 GiB) in Tokyo, as many as there are to be
      had.
    - **Blocks.** The files of each format, in the order of a hash of their SHA-256, are cut into blocks of about 250.
      One machine reads a block with all the ways of reading that take the format, one after the other, each in a new
      process, which therefore reads files of one format only. Their order is turned by one place from block to block,
      and reversed after each full turn. A time is only ever compared with times of the same block.
    - **Warm-up.** Readers get faster while they run, and Tika, a Java program, by far the most: on the 2,000 files it
      needed 2.4 times as long as Xberg for one of the first PDFs of a run and 0.6 times as long for one of the last
      (medians). Short processes would make it look slower than it is. So every new process first reads files that are
      not counted: files of the same format from the open half, the same list in the same order for every reader, up to
      200 files or 60 seconds, whichever comes first. None of them belongs to the 2,000 files or to the block.
    - **Not tried again.** A file that a reader did not finish in the reading of the 104,049 files (an error, a
      time-out, a format it does not take) is not given to that reader; it stands in its count of failures already. This
      favours the readers that ran out of time there, PyMuPDF4LLM on about 600 PDFs and MarkItDown on about 800 files:
      those files are not in their times.
    - **The limit.** A file that takes more than 300 seconds counts as not read in this run. That will be about two of a
      hundred PDFs for Docling, which read the 104,049 files on graphics cards and runs on the processor here, like all
      others. Such files are in no ratio, which favours Docling, and their number stands beside the table.
    - **Which files count.** A ratio between two readers is the sum of the one's times by the sum of the other's, over
      the files from which both got text in this run. A table of several readers takes the files from which every reader
      in it got text. "Five formats" is the sum over the files of PDF, DOCX, PPTX, XLSX and XLSM.
    - **Intervals.** The blocks of each format are drawn again 10,000 times, with replacement; the interval holds the
      middle 95 % of the ratios. A reader is called quicker only where the interval lies on one side of 1 and, in
      DocTwill's favour, only where the ratio holds in each of the two halves (rule 11).
    - **Memory.** The highest point of the process, with the processes it starts, while it reads a file, and of these
      the median over the files of the table; the highest of all stands beside it. For the first time each format has a
      number of its own, because a process reads one format: up to 200 files of warm-up and one block. The memory
      measured on the 2,000 files came from processes that read all formats in turn, and is not comparable.
    - **First document.** From the start of a process to the end of the first file that it reads: the median over the
      processes that read PDF files.
    - **Interruptions.** A block counts when all its ways of reading have run on one machine. One that is interrupted is
      done again whole on another machine, and nothing of the first try is used. If a block was read twice in full, the
      try that began first counts. A file timed beside other work on the machine is timed again, as before.
    - **The check.** The 2,000 files stand in 12 blocks of their own, some of them smaller, which are read first. On
      these files `load()` was 2.36 times as fast as Tika and 1.80 times as fast as Xberg on the five formats. The ratio
      against Tika may come out lower now, because Tika is warmer here. A difference changes none of these rules; the
      report gives both numbers. If the check shows a fault of the set-up, the run stops, all its times are thrown away,
      and this page says so.
    - **The end.** The run ends when every block is read, when it has cost 150 USD, or at 08:00 on 23 December (Taipei).
      If blocks are missing then, the numbers are those of the blocks that were read, and every text says how many files
      that is. No measured time decides which block comes next.
    - **The machines hold public files only.** They read all 104,604 files that were fetched. The 555 that were left out
      of the 104,049 afterwards are dropped when the numbers are made, on a machine of our own, because no rented
      machine may learn which files these are. The closed half is read by programs only and seen in totals only. *Added
      on 22 December, 22:23:* these 555 were left out on 18 December, right after the fetch and four days before 0.3.2,
      509 of them so that no maker has more than 1 % of the files of a format, and 46 because the file or its maker
      already stands in our own sets.
    - **The result.** *Added on 23 December, 02:18, after the run:* every block was read, 104,022 files, by 100
      machines between 22:35 on 22 December and 02:11 on 23 December, for 93 USD. The other 27 of the 104,049 files
      had been finished by no reader before, so they were given to none. 2 blocks were broken off because AWS took the
      machine back, and read again whole on another. No fault of the set-up was found, so no time was thrown away.
      **The check:** on the 2,000 files `load()` was 2.30 times as fast as Tika (2.36 before) and 1.81 times as fast
      as Xberg (1.80 before) on the five formats. Files over 300 seconds: Docling 238 (0.8 % of the PDFs that it was
      given). The numbers of this run now replace those of the 2,000 files in every text. The changelog's comparison
      of 0.3.2 with 0.3.1 on the 2,000 files stays, because the new run did not read 0.3.1. The timer, the programs
      that cut the blocks and count the numbers, and one row for each file and reader, without the names of the files,
      are in [benchmarks/speed](../speed/README.md).
    - **The first document of a process.** *Added on 23 December, 03:04:* the rule did not say which file that is. At
      22:29 on 22 December, before any public file was timed, the first file of middling size in each warm-up list
      (from the 40th to the 60th percentile) was put at its head. For PDF it has 137 KB and 7 pages. One of the 120
      PDF blocks holds this file itself; there the next file of the list came first.

14. **The reference for Excel files is made again.** *Added on 22 December, 22:30, after the scores of 0.3.2 and before
    any total with the new reference:* what a person sees in a workbook is taken from LibreOffice, which writes each
    sheet as it shows it ([CONDITIONS.md](CONDITIONS.md), 16 December). For the 104,049 public files it did so on 18
    December, on a rented machine on which the language setting `en_US.UTF-8` was not installed. That reference has a
    fault and is made again. **The result is published whatever it is, and replaces every number that rests on the old
    reference, in every text.**
    - **What was wrong.** Without this setting LibreOffice loses every sheet whose name has a character outside plain
      ASCII, such as `Лист1` or `Übersicht`: it writes no file for the sheet, or one under a garbled name that our
      program did not find. The program then took the lost sheet for an empty one. Of the 22,400 workbooks, 3,333 have
      only such names; they had no reference, so their words counted for no reader. In 2,092 others the reference
      lacked one visible sheet or more, and words that a reader rightly gave from these sheets counted as not really
      there. Another 358 workbooks, most of them large, had no reference either, although some or all of their sheets
      have plain names. The reason was not recorded. The likely one is that the machine gave each program 8 GiB of
      memory at most: on our own machine, without that limit, LibreOffice wrote the sheets of 210 of the first 211
      that we tried, and took about five times as much memory for them as for others.
    - **The fault hits every reader,** because all were measured against this one reference. Their readings of the
      files are not touched, nor are failures, times, memory and the words of a file's own XML that a reader leaves
      out without a notice.
    - **What is repaired.** [seen.py](seen.py) stops where the setting is missing. A visible sheet that LibreOffice did
      not write is now an error: such a workbook has no reference, counts for no reader and is counted.
    - **What is made again.** The references of all workbooks, also of those with plain names, by the same version of
      LibreOffice (24.2.7.2) and by the same program but for the repairs named here. The 346 workbooks on which
      LibreOffice ran into the limit of 600 seconds are not tried again and stay without a reference. Where the new
      reference differs from the old one, the new one counts, and the results say how often and why.
    - **What is counted again.** Every reader, and both calls of 0.3.2 and of 0.3.1, from the texts that they gave on
      18, 21 and 22 December. No file is read again.
    - **Where the fault is not.** The references of the benchmark's own 6,605 files were made on another machine that
      has the setting: the 135 workbooks among them with such names were made again and came out the same, byte for
      byte. The files of set B are measured on their plain text, which is taken without LibreOffice. PDF, Word and
      PowerPoint files do not pass through this step, and no words are counted in the public files of the other
      formats (DOC, XLS, PPT, DWG and DXF).
    - **Cells without an address.** *Added on 22 December, 22:54, also before any total with the new reference:* the
      address of a cell is optional in the format, and some programs leave it out. Our reference program found no place
      for such a cell and dropped it. That hit 235 of the 15,000 XLSX files and no XLSM file: 189 had a reference
      without a single word and left the count for every reader, 46 lacked some of their cells. The program now takes
      such a cell as the one after the cell before it, as the standard says and as LibreOffice does. The references of
      these 235 files are made by it. For 300 others, drawn at random from the 9,100 made until then, it gives the same
      words as without this repair; only the time of day in cells that show a clock differs, and these are left out of
      the count. The gap was found when the new references were compared with the strings stored in the files. For 86 of
      the 189 that comparison also showed what the five readers of such files give: 94 to 100 % of the strings. The
      benchmark's own workbooks have no such cell, and the one file of set B that has some was counted in full.

    *Result of rule 14, added on 22 December, 23:47:* the new reference counts, and every number on words in Excel
    files comes from it. Excel (XLSX): 14,892 workbooks count, before 11,781; Excel with macros (XLSM): 6,957
    workbooks count, before 5,917. Each cell gives the old value and, in bold, the new one; averages over the files,
    as on the results page. PyMuPDF4LLM reads no Excel files.

    | Excel (XLSX) | Words found | Words that are really there | Files with none of the visible words |
    | --- | ---: | ---: | ---: |
    | DocTwill 0.3.2 `load()` | 99.5 → **99.5 %** | 93.8 → **97.2 %** | 1 → **2** |
    | DocTwill 0.3.2 `ingest()` | 99.5 → **99.5 %** | 90.0 → **92.7 %** | 1 → **1** |
    | DocTwill 0.3.1 `load()` | 99.5 → **99.5 %** | 93.8 → **97.2 %** | 1 → **2** |
    | DocTwill 0.3.1 `ingest()`, program of 21 December | 99.2 → **99.2 %** | 88.7 → **91.0 %** | 1 → **1** |
    | Tika | 99.2 → **99.2 %** | 87.7 → **90.3 %** | 2 → **4** |
    | Xberg | 92.6 → **92.6 %** | 87.2 → **90.3 %** | 24 → **26** |
    | MarkItDown | 92.4 → **92.6 %** | 66.8 → **68.7 %** | 278 → **338** |
    | Docling | 94.1 → **94.3 %** | 75.1 → **75.3 %** | 246 → **282** |

    | Excel with macros (XLSM) | Words found | Words that are really there | Files with none of the visible words |
    | --- | ---: | ---: | ---: |
    | DocTwill 0.3.2 `load()` | 98.5 → **98.5 %** | 89.5 → **94.3 %** | 2 → **6** |
    | DocTwill 0.3.2 `ingest()` | 98.5 → **98.5 %** | 80.3 → **84.2 %** | 3 → **8** |
    | DocTwill 0.3.1 `load()` | 98.5 → **98.5 %** | 89.5 → **94.3 %** | 2 → **6** |
    | DocTwill 0.3.1 `ingest()`, program of 21 December | 97.6 → **97.5 %** | 80.9 → **85.0 %** | 3 → **8** |
    | Tika | 98.2 → **98.2 %** | 62.0 → **63.4 %** | 9 → **11** |
    | Xberg | 90.4 → **89.7 %** | 62.9 → **65.7 %** | 38 → **41** |
    | MarkItDown | 89.7 → **88.7 %** | 33.9 → **35.2 %** | 231 → **346** |
    | Docling | 93.1 → **93.2 %** | 53.9 → **55.4 %** | 149 → **169** |

    *The two versions of `ingest()`, added on 22 December, 23:52:* the row of 0.3.1 was counted with the program of
    21 December, that of 0.3.2 with the corrected one of 22 December (rule 6), so these two rows cannot be compared
    with each other. Counted with the program of 21 December for both versions, 90.6 % of the words that `ingest()`
    gives are really there in XLSX files, after 91.0 % in 0.3.1, and 84.0 % in XLSM files, after 85.0 %: a little
    less than before. The words found are the same in both to one decimal place (XLSX 99.2 %, XLSM 97.5 %).

    How often the new reference differs from the old one, and why:

    - **Names outside plain ASCII:** 3,698 (2,852 XLSX, 846 XLSM) workbooks count now, and in 1,752 (968 XLSX, 784
      XLSM) others a lost sheet came back.
    - **Plain names, sheets lost all the same** (the likely reason is the limit of memory): 263 workbooks count now,
      and in 26 others a lost sheet came back.
    - **Cells without an address:** 189 workbooks count now, and in 46 others the cells came back.
    - **The day of the run:** in 75 workbooks only numbers and dates differ, in cells that show the present day or a
      number by chance.
    - **Links to other files:** in 21 workbooks a cell shows the folder in which LibreOffice ran.
    - **Other reasons:** 5 workbooks.
    - **Files that could not be read before:** 3 workbooks count now.
    - **No longer counted:** 2 XLSM workbooks. LibreOffice did not write a visible sheet under its name, which is an
      error now.
    - In the other 15,771 of the 17,696 workbooks that counted before and count now, the words that count are the
      same.
    - **The control, workbooks with plain names only:** of the 15,907 that counted before, 15,732 (98.9 %) count now
      with the same words. The others are among the cases above.
    - **Without a count, for every reader:** 551 workbooks (108 XLSX, 443 XLSM). LibreOffice ran over 600 seconds on
      347 of them (346 of these already on 18 December), wrote no sheet for 16 and not every visible sheet under its
      name for 9; 6 files are damaged; in 173 a person sees no word.

15. **Merged cells.** *Added on 22 December, 23:10, at the owner's word, after the scores of 0.3.2 and before any total
    of any reader in this test:* a heading can span several columns of a table, and a label several rows. The share of
    the values that a reader's output still ties to such a cell becomes a column of its own, "Merged cells", in the five
    tables. **The result is published whatever it is.** If it is not ready when the tables of 0.3.2 are published on 23
    December, the column is added as soon as it is, whatever it says; until then the results page says that it is under
    way.
    - **Not blind.** Merged cells have been a goal of DocTwill from the beginning. Its own [earlier
      study](../engines/merged/README.md) of 15 December was used in its development, and so were about half of the
      public files. But 0.3.2 was released before this rule was written, and nothing in it changes. Before writing it,
      we looked at what every reader makes of two small tables made by hand, to know the forms in which they write a
      merged cell.
    - **The question** is whether one can still tell from the output which values belong to the merged cell. Every way
      of saying it passes: a span (`rowspan` and `colspan`, or cell addresses in a passage), the text repeated in the
      covered cells or, in a passage, in the line right above the row, or a joined name such as `2023 / Revenue`. The
      text once, with empty cells after it, does not pass: an empty cell of the table looks the same.
    - **The Office files** are all DOCX, PPTX, XLSX and XLSM files among the 104,049 public files that have at least one
      pair (below), no sample. What is right comes from the merged cells that the file's own XML declares, read by
      [merged_truth.py](merged_truth.py), which uses none of the readers: the tables in the body of a document, on the
      slides shown, and in the sheets, rows and columns shown. A worksheet counts as one table.
    - **PDF** declares no merged cells, so this column rests on other files than the rest of its table: the test part of
      [SciTSR](https://github.com/Academic-Hammer/SciTSR) (MIT licence), a collection made by others. It has 3,000
      tables from arXiv papers, each cut out as a PDF of its own, with the structure taken from the LaTeX source; 716 of
      them have a merged cell with text. Nobody who works on DocTwill may open them; on 22 December we searched our work
      for an earlier use of SciTSR and found none.
    - **A pair** is a merged cell and a value that belongs to it. Below a cell merged across columns, each covered
      column but the first gives one pair; beside a cell merged down rows, each covered row but the first; a value that
      spans several of them counts once. The first one is where every reader writes the text, so it proves nothing. The
      value is the first cell below (for rows: to the right) that lies wholly inside the merged columns (rows), does not
      reach into the first one, and whose text stands only once in the table, hidden cells included. The search ends at
      the first row (column) that is empty along the whole merged cell, and after 100 rows (columns) at the latest. A
      cell merged both ways gives pairs of both kinds. The results also give three parts apart: cells merged across,
      down, and both ways.
    - **Something to tell apart.** A merged cell counts only where the column (row) next to it, on one side at least,
      holds such a value as well. A title over the whole table does not count: everything below belongs to it.
    - **Kept.** A pair is kept when a table of the output has the value below the heading and inside its columns (beside
      the label and inside its rows), and when this also holds for the first such value of the first column (row), if
      there is one. Without this second condition a row that slipped by one column could pass by accident. For
      `ingest()` one passage must show the tie. A pair that stands in a file several times is kept as often as the
      output shows it.
    - **False pairs.** The nearest value outside, in the column before and in the one after the merged columns (the row
      above and the one below the merged rows), must not stand under (beside) the merged cell. A reader that repeats a
      text too far, or whose cells slip, is wrong here.
    - **No pass by accident.** Before a reader is looked at, the program writes the file's own tables in two wrong ways:
      the merged text once with empty cells after it, and with the covered cells left out. A pair that would be kept in
      one of them can pass by accident, for example because the heading's words stand there a second time, and is left
      out for every reader. In the same way a false pair is left out that a right copy of the table would show. Over all
      files, right copies (one with spans, one with repeated text) must then reach 100 % without a false pair, and the
      two wrong ones 0 %; else the program is at fault.
    - **Texts** are compared by their letters and digits, for every reader alike; signs, spaces, capitals and markup do
      not count. A number in a worksheet counts as stored, as its number format shows it, and rounded as programs round
      long numbers (to 6 decimals, or to 7 or 9 to 15 digits). Not used, as heading or as value, are cells without a
      letter or digit or with more than 200 characters; dates, times, truth values, errors and zeros, which programs
      write in many ways; formulas without a stored result; and cells with pictures, notes, equations, or hidden or
      deleted text.
    - **What is read** is what each reader hands to a language model, with the versions and settings of rule 3: the
      Markdown stored from the reading of the 104,049 files on 18 and 22 December. Two are read again, on our own
      machine: Tika in its XHTML form, because the plain text of the other columns holds no tables; and `ingest()`,
      because the stored text does not say where a passage ends. For `ingest()` the text of a passage is read as it is
      handed to a language model. SciTSR is read by all for the first time. Tika writes a PDF as lines of text in either
      form, so it cannot keep a pair there.
    - **Counting.** For each file the share of its pairs that is kept, then the mean over the files of a format. A file
      that a reader did not finish, and a table that it left out, count as nothing kept. The 95 % interval comes from
      drawing the makers again 10,000 times, for SciTSR the papers. Each half of the public files is also counted apart
      (rule 11). False pairs are counted in the same way.
    - **A lenient count beside it.** That an empty cell does not pass is our judgement: many people, and language
      models, read a heading followed by empty cells as a span. So the results page shows a second count. There, in a
      table that marks no span, an empty cell is read as if it held the text of the nearest filled cell to its left (for
      labels: above it), with the false pairs that this makes. The results page gives the order of the readers in both.
      If another reader is first in the second count, every text that shows the column says so.
    - **Structured output,** on the results page: the same count on the tables that DocTwill (`include_table_cells=True`),
      Docling and Xberg offer to programs, and on PDF also on the output of PyMuPDF4LLM when it is asked for tables as
      HTML (`table_output="html"`), which has spans. Tika and MarkItDown have no such form. The column itself stays with
      the settings of rule 3. Directly under every table that shows the PDF column, a sentence says how much PyMuPDF4LLM
      and Xberg keep in this way. If such a form of another reader keeps more of a format than the better call of
      DocTwill does in the column, every text that shows the column of that format says so in the same place, and none
      says that DocTwill leads there. *PyMuPDF4LLM's form and the last three sentences were added on 23 December, 01:29;*
      until then this rule said that it had none. By then a second program, written apart from ours, had counted these
      forms on the 100 made-up PDFs; no total on public files existed for any reader.
    - **Made-up tables,** on the results page only: 100 layouts, each as XLSX, DOCX, PPTX and ruled PDF, from our
      generator [merged_inputs.py](../engines/merged_inputs.py), the first 50 from its dense and the others from its
      financial tables. The seed of layout N is the SHA-256 of `COMMIT|N`, with the hash of the commit that puts this
      rule on main, so nobody can choose them. A merged cell is right when all its pairs are kept and none is false; a
      table is right when every text stands in its row and column as well. `ingest()` gives passages and no whole
      tables, so for it only the merged cells are counted.
    - **What a text may say.** Bold marks the best value of the column, whoever has it. A text says that a reader leads
      only where the 95 % interval of the difference to the next other reader leaves out 0, and in DocTwill's favour
      only where this also holds in each of the two halves (SciTSR has no halves). Since 23 December it must hold in the
      generous reading of titles too (last paragraph). Every text that shows the column says that this test is not
      blind, that a merged text followed by empty cells does not count as kept, on how many files the column rests for
      each format, and that Tika is read in its XHTML form and cannot keep a pair in a PDF, because it writes no tables
      there.
    - **What the test cannot tell.** It looks at places, not at meaning: a merged cell among the values is counted like
      a heading, and so is a title whose merge stops before the table does. It sees only merged cells that a file
      declares, not headings that are centred by hand. It does not say whether a language model understands a span as
      well as a repeated text. Some workbooks hold the text of a merged cell in every cell under it; there a reader
      passes that only copies cells, and the results say how many these are. The PDFs hold one table each, all from
      scientific papers, so finding a table on a full page is not tested. SciTSR has been public for years; we do not
      know whether the models of Docling and PyMuPDF4LLM were trained on it.
    - *Made exact on 22 December, 23:46, before any total of any reader:* we compared the marks of
      [our program](merged_cells.py) with the outputs of all readers on 36 files of the half that was used in
      development (12 DOCX, 12 XLSX, 6 PPTX, 6 XLSM), pair by pair, and repaired what was wrong. Where the text above
      says something else or nothing, this holds:
      - *Joined names* count with a sign between the parts (`2023 / Revenue`) or with a space (`2023 Revenue`), which is
        how `ingest()` joins the headings of a worksheet, also before the value itself (`2023 Revenue: 10`; this form and
        the limit of 5,000 below were added here at 23:51, before any total too). With a space, every word before the
        heading must come from cells of the file near it, and what follows must as well, or hold a number. In Office
        files no other reader that we saw joins with a space, so there this helps DocTwill alone (corrected on 23
        December, 01:14: on PDF, Docling, Xberg and PyMuPDF4LLM put a heading and a value into one cell with a space too).
      - *The second condition* takes the value of the first column (row) that stands nearest to the pair's own value, no
        longer the first one below the heading, which can stand far away in another table of the output.
      - *Parts of a table.* A value below a later cell that is merged over the same columns, or over more, belongs to
        that later cell. It makes a pair with the upper one only if the nearest value of the first column stands below
        the later cell too; then that cell is the title of a part of the table. And a heading that stands several times
        above the same value makes one pair, the nearest one. Without this, readers that rightly start a new table there
        lose the pair; that helps Docling and DocTwill.
      - *False pairs.* One is also left out where its text stands elsewhere in the file and does cover the value. Where
        a reader joins the rows of a header to one row, a label is not taken to stand beside the title above it.
      - *Numbers* also count as Python prints them and rounded to up to 17 digits. Not used either are numbers beyond 60
        digits, or shown as a fraction, as a power of ten, in thousands or not at all; cells with a table inside; cells
        merged over more than 5,000 rows or columns; and labels of SciTSR with LaTeX left in them.
      - *Of `ingest()`* the tables and the rows of worksheets count, not the passages that describe a workbook in words.
      - *Files.* What a reader wrote before it stopped early counts as read. A file whose XML our program cannot read is
        left out, and so is, for every reader, a file on which our program fails or needs more than 600 seconds with the
        output of one of them. The results say how many there are.
      - *The seeds* of the made-up tables come from commit `c593becd417061138c0c5f03b3b7baa8748b5b78`, with N from 0 to
        99.
    - *The program repaired on 23 December, 00:58, before any total of any reader:* as a control, LibreOffice wrote 800 of
      the files as HTML, 200 of each format, and our program read that output like a reader's. It showed that the program
      did not know two ways in which a worksheet shows a number: with signs of its format between the digits (8809 as
      `88-09`), and rounded as Excel does it, to 15 digits first (76.349999999999994 as `76.4`). Both are the number "as
      its number format shows it", so the rule stays as it was. All XLSX and XLSM files were then counted again.
    - *Several columns in one cell, added on 23 December, 01:14, before any total of any reader:* a tie inside one cell
      does not count when the cell also holds a value from the other side of the merged cell's edge. There the reader ran
      the columns together, and nothing shows which value belongs to which heading; for the same reason it is no false
      pair either. A table written as one single cell shows neither pairs nor false pairs. A second program, written
      apart from ours, found the need for this: Docling writes some PDF tables as one cell, and our program had kept every
      pair in them. Docling and Xberg also write a table inside a cell of a DOCX file as the running text of that cell.
      This lowers Docling on PDF (by 13 points on the 100 made-up PDFs), and Docling and Xberg on DOCX by less than half
      a point; on the files on which we tried it, no other value moved by a tenth of a point. Every file was then counted
      again with the changed program.
    - *Two forms of `ingest()` that the program had not read, repaired on 23 December, 02:11, after the first totals of
      all five formats were known (since 01:36 and 02:07):* while we looked for the causes of lost pairs, we found two
      faults of our own program. Both had worked against DocTwill's second row, so repairing them is in our favour. (1)
      The program knew a table with bars only by the line of dashes below its header, and `ingest()` leaves that line
      out where the table of a slide has no header row. Now a block of lines that all begin and end with a bar is a
      table, whoever wrote it. (2) A name before a value (`North: 10`) counted for headings, but not for labels merged
      down rows; now it counts for both. Then every reader was counted again on every file. The marks of the other
      readers and of `load()` are the same as before, file by file. `ingest()` went from 84.1 to 86.0 % on PPTX, from
      69.0 to 69.4 % on XLSX and from 57.9 to 58.5 % on XLSM; its values on DOCX and PDF and its false pairs stayed (to
      0.05 points), and no reader changed its rank. The author of the second program read both changes and added
      everything up again from the rows.
    - *Titles above a table, added on 23 December, 02:42, after the totals:* a heading in a line of its own above a
      table, in the title of a passage (`Report!A3:F7 › Applicant`) or alone between two rows does not count as kept,
      for any reader, because the line does not say over which columns it stood. This stays so, but it is a judgement of
      ours, and many of these texts are titles: of 40 headings that `ingest()` puts into the title of a passage, drawn
      at random from 40 workbooks of the half used in development, 32 were titles, notes or lines of a form about the
      whole table, and 2 were surely headings of some columns. So we also counted a generous reading
      ([merged_titles.py](merged_titles.py)), in which such a line covers all columns of the table: up to three lines
      right above it, a table that holds a single text, the title of a passage, and a line of its own between the rows
      of a worksheet. There `load()`, `ingest()` and Docling keep 99.6, 99.0 and 97.6 % on DOCX, 99.99, 87.7 and 98.6 %
      on PPTX, 98.4, 76.7 and 96.5 % on XLSX, 98.2, 71.8 and 96.0 % on XLSM and 72.9, 57.9 and 86.9 % on PDF, where the
      false pairs of `load()` rise from 1.1 to 16.1 %. The other readers, counted so on DOCX, PPTX and PDF, stay behind
      them. The same reader is first in each format, but on XLSX DocTwill's lead over Docling is no longer certain (+1.9
      points, -0.3 to +4.4). A lead that hangs on our judgement is none that we may claim: a text says that a reader
      leads only where it does so in both readings.
    - *Each call on its own, added on 23 December, 03:37, after the totals:* the paragraph on structured output spoke of
      the better call of DocTwill only. When the tables of the Office formats had been counted, Docling's tables as data
      kept 99.1 % on DOCX, less than `load()` (99.6 %) but more than `ingest()` (99.0 %) in the column. So each call is
      now judged on its own: a text says that a call of DocTwill leads only where, besides what stands above, no form
      that another reader offers as data keeps as much as this call does in the column, as printed. With that, `load()`
      leads on DOCX, PPTX and XLSM, and `ingest()` in no format. On DOCX Docling comes close: the difference between
      `load()` and its tables as data is +0.5 points (-0.2 to +1.5), not certain, while text against text it is +2.0
      (+1.0 to +3.2) and data against data +0.9 (+0.2 to +1.8). Every text that says that `load()` leads on DOCX names
      the 99.1 % beside it. On PPTX, XLSX and XLSM the difference between `load()` and Docling's tables as data is +1.3
      (+0.4 to +2.5), +4.0 (+1.6 to +6.7) and +4.8 (+3.6 to +6.3). [merged_sums.py](merged_sums.py) counts these
      differences since then.

*Made exact on 22 December, 19:58:* the programs had begun to write rows for single public files at 19:47, some
seconds before the entry of that minute and before those of 19:56, so these say "before any answer was graded and
before any total existed". Rule 11 itself (19:42) came before every score.
