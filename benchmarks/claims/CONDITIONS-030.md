# The measurement of 0.3.0 and 0.3.1: rules written before the first score

Written on 21 December 2026 at 00:58 Taipei time, when the owner asked for 0.3.0 to be measured again with more
questions. [CONDITIONS.md](CONDITIONS.md) of 16 December stays in force; this page adds what is new. No score of 0.3.0
existed when it was written. Later entries are dated below.

This copy was published with 0.3.1. It keeps the entries and their times, with small changes for readers outside: the
names of our machines and a quotation of the owner are left out, the hashes of the frozen files are given in full, and
the last entry says which commit the release became.

1. **The reader** is DocTwill 0.3.0 as people install it: tag v0.3.0 = cd5aca9f, the wheel on PyPI. Nothing in the
   reader, the questions, the prompt, the answering model, the grader or the scoring changes after the first score,
   whatever it says.
   *Not kept on 21 December:* 0.3.1 was scored on all four sets between 07:08 and 07:29. After that, an audit of the
   benchmark led to three changes for every reader alike, made together between 13:15 and 13:27 and dated in
   [CONDITIONS.md](CONDITIONS.md): the index no longer sees marks that are not words, the main number counts answerable
   questions only, and the grader recognises refusals in more languages. All answers were then asked again and graded
   by 16:25. These changes turned two results: searching all files, the text of `load()` moved from behind Tika beyond
   the measuring error to within it; given the right file, Tika's lead over `ingest()` on the first draw of the new
   public files moved from within the error to beyond it.
2. **The other readers** keep their versions and their recorded outputs. They read only what they have not read:
   nothing, since their texts of all new public files exist.
3. **The questions:** the three sets as they are (benchmark questions, newly collected documents, third set of 994
   questions on 395 new public files), and a **fourth set**: about 1,000 questions on about 400 further files of the
   closed half, the next files in the same fixed order (benchmarks/harvest/draw.py: ranks 91 to 180 of PDF, DOCX, PPTX,
   XLSX, XLSM, ranks 31 to 60 of DOC, XLS, PPT, DWG, DXF). Nobody who builds DocTwill has opened a file of the closed
   half. Written and checked by two AI sessions that have not worked on the reader.
   *Correction, made when this copy was published:* that sentence is not right as it stands. Sessions that build
   DocTwill did open the few files of the closed half on which the reading of 0.2.0 stopped hard, from 18 December on,
   to repair those stops; none of the files named in those repairs is among the files drawn for the fourth set.
4. **What is blind:** for 0.3.0 only the fourth set. 0.2.2 and 0.3.0 were made after the scores of the first three were
   known, though no file of the third set was opened; the page says so.
5. **The main number** of each set stays the mean of the five formats, file known and whole index, for `ingest()` and
   `load()`, with its interval. Sets are not pooled there. The README's table puts all questions together, as the owner
   wants it, now four sets, and says so.
6. **Also measured again:** words, order, numbers, tables and failures on all 6,605 files; olmOCR-bench; retrieval with
   the small encoder; DocTwill's time and memory on one ARM machine of ours in the same way as before, with one other
   reader as a control that the machine is the same; the speed test on rented x86 machines. **Not repeated:** the
   answers with Gemini embeddings (they stay dated to f017b3bd, the frozen build of 0.2.0) and the reading of the 104,049
   files.
7. **Everything is published, better or worse,** beside the numbers of 0.2.0, each with the version it was measured
   with. A fall is said in the first sentence that names the number.
   *Changed on 21 December, after the release of 0.3.1, at the owner's word, in place of a note of the same morning
   that kept the version of each number beside it:* from 0.3.1 on, every number of the README, the results page, the
   report and the web page is that of the released version, measured in one way; now 0.3.1. Everything is still
   published, better or worse, but no number of an earlier version stands beside it, and how numbers moved between
   versions is said only in the [changelog](../../CHANGELOG.md) and the release notes. Two rules of
   [CONDITIONS.md](CONDITIONS.md), under "The unseen set in detail", change with it. Rule 6 no longer puts the first
   reading of the newly collected documents beside the last; instead every question set carries a label that says how
   development touched it, from "blind" to "seen during development: faults found in it were repaired". Rule 7 there
   stays and applies to the reading of 0.3.1: a sentence about words kept gives the mean and the counts of files where
   DocTwill keeps more and where another reader does.
8. Held-out and closed files appear in totals only. Rented machines get only public files, never questions, never the
   benchmark's own files.

   *Changed on 21 December, before any request was sent, at the owner's word:* the answers are asked again tonight for
   every reader, because an audit changed the search index for every reader cut into windows alike, and our own
   answering server alone would take about 13 hours. So the requests are answered on machines rented from vast.ai that
   run the same model and engine. Each request (one question and the passages found for it) goes to them; our setup writes no
   request to their disks, no file of the benchmark is copied there, and the machines are destroyed after the run. The
   Gemini Embedding 2 trial sends the texts and questions that it encodes to Google's Vertex AI, as its first round did.

## Addition, 21 December, 01:00 Taipei, before any score of 0.3.0

The owner counts workbooks with macros, and above all their VBA, among the strengths. The third set held five such
questions, too few for a claim. So the fourth set gets a **block on the program of macro workbooks**: 60 more questions
per part, on the XLSM files of the part that hold at least one procedure with statements (by olevba), in the order of
rank and with the reserves, at most 3 per file; types `button or macro`, `automatic macro`, `macro across sheets`,
`result and basis`, `formula`, `named range`, `purpose`, which the rules of 16 December already count in a block of their
own ("formulas and macros"), never in the mean of the five formats. At least 45 of the 60 are about VBA. It is reported
better or worse, beside the earlier numbers (11.9 % for `ingest()`, 12.7 % for Tika with the file known).

## Cut-off rule, 21 December, 01:14 Taipei, before any score of 0.3.0

The fourth set is frozen when both checks are closed, at the latest at 06:30 on 21 December. At 06:30 the questions
whose blind check is closed are frozen, files in the order of rank; the others are left out, and their number is
published.

## Frozen, 21 December, 03:04 Taipei, before any score of 0.3.0 on it

The fourth set: 1,000 questions (500 on 199 files, 500 on 200 files) and the block on the program of macro workbooks,
120 questions (31 and 28 workbooks). Both parts were answered blind by the other author: 553 and 552 of 560 the same at
once. Nothing was left out at the cut-off. The SHA-256 of the frozen files, which stay closed:

```
75dfb3641aaec94acd7ac7fc11b97f156348636d36569567859ca723880c2549  qa/new2/a/held.questions.jsonl
fe985c7e8db216e6d5016c04270214dd1b02963ea9acc6b3e338171cdc1edc3e  qa/new2/a/held.answers.jsonl
085787e2757c27d6e877fd6c2cd04a3fa1e38f1303f54232f33cf1304369caa1  qa/new2/a/program.questions.jsonl
e900a37aba026d356e58e4a03ab54a06bf61cfc735855fc58a4ad42baab58179  qa/new2/a/program.answers.jsonl
91dda8873c8333f360b1873fa5f8c722712034f1dedf67462131d8b8385afe47  qa/new2/b/held.questions.jsonl
49899d70ea1918a375f9bc30aa7a8efed5efc24e5cb7ccaf42f5244c47dd9784  qa/new2/b/held.answers.jsonl
059d75669fe327a19dde38019a566ccc855fd37fd1582f91bd19833fb387531c  qa/new2/b/program.questions.jsonl
644067a100f790879179a431488e69aca17640f8bde25d640ea4e3e82cc7f0d1  qa/new2/b/program.answers.jsonl
```

## 0.3.1 frozen, 21 December, 05:41 Taipei, before any score of the fourth set was known

0.3.1 = commit 0cca5f98 (branch claude/release-031): thirteen repairs of what a trial of 0.3.0 by an AI agent that saw
no score found, and of what the files with visible words but no text from 0.3.0 showed, plus the version commit. Fixed
before the fourth set was graded and before anybody who works on the reader knew a score of it; so the fourth set is
blind for 0.3.1 as well. If 0.3.1 is released, it is measured like 0.3.0 and becomes the version the public texts speak
of; 0.3.0 stands beside it.

## 0.3.1 frozen again, 21 December, 06:46 Taipei, still before any score of the fourth set was known

The review of 0cca5f98 found that text which a metafile picture hides could come out, and that some pages in Chinese,
Japanese and Korean read by 0.3.0 gave no text. 0.3.1 = 5ed14656f36da396f1c4b3c09174c2967f297bd1 adds two repairs for
these and corrects the changelog; it replaces 0cca5f98. Nobody who works on the reader knew a score of the fourth set
when it was frozen.

## The commit of the release, 21 December, 06:50 Taipei

The release of 0.3.1 is to be made from a child of 5ed14656 that changes only Markdown files. It became the tag v0.3.1,
which differs from 5ed14656 in the changelog, the OCR guide, the README, the results page, the public rules page
CONDITIONS.md and this page; no line of code, no test and no benchmark script differs, so the reader that was measured
is the reader that is released.

What the files show: the last two repairs of 0.3.1 were written at 06:01 and 06:09 and first committed at 06:23 and
06:17; the fourth set was graded for 0.3.0 at 06:34; the version commit 5ed14656 is of 06:37. So every repair of 0.3.1
was written before any answer to the fourth set was graded. That nobody saw a score before the freeze is true to our
knowledge but cannot be shown from files; the public texts use the sentence that can.
