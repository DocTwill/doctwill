# Conditions of the measurement of 0.5.0

The rules of [CONDITIONS-040.md](CONDITIONS-040.md), 1 to 28, hold as they stand on 25 December 2026, with the one rule
below. Where they say 0.4.0 of what is measured, they now mean 0.5.0; their dated entries and results tell what was.

29. **DocTwill 0.5.0 is measured again, and no other reader.** *Written on 25 December 2026, 02:20, before 0.5.0 had
    read a file of this measurement.* The owner of DocTwill asked on 25 December for the benchmark once more, for
    DocTwill alone.
    - **What was known.** Every result of 0.4.0 and of the other readers, by all rules up to 28. All six question sets
      are public, set F since 23 December, so **no set is blind for 0.5.0.** A check in the night before had compared an
      earlier state of 0.5.0 (commit 1a9b323db) with 0.4.1, which reads as 0.4.0 does. In a search without a language
      model over 4,617 held-out questions of the sets A to E, `ingest()` had the answer in its first three texts as
      often as before: 29.7 % after 29.6 over all files, 45.3 and 45.3 in the right file, and `load()` stayed the same.
      The text of `load()` had changed in 243 of 91,000 files, the passages of `ingest()` in most workbooks with macros.
      On an ARM server `ingest()` took 0.92 of the processor time and `load()` 1.01, over 746 files. Its counts of words
      and of merged cells were not finished.
    - **The reader** is DocTwill 0.5.0 as people install it: the wheel on PyPI, tag v0.5.0. It is read first with a
      build of the release's commit, 4262b07c46e8f44d636af188d3f1e38dba28fc77. When PyPI has the wheel, it reads at
      least 3,000 of the files, drawn by lot from every format, and every text, passage, search unit, warning and field
      has to be the same to the byte. Until then no number is called one of 0.5.0. If one file differs, the wheel reads
      them all again.
    - **What is measured again, for `load()` and `ingest()`:** the words (rules 14 to 19, 24 and 27), merged cells
      (rules 15 and 27), metadata and markup (rule 27), the files that fail, warn or give no visible word, time and
      memory (rule 13), and the questions of the six sets with the blocks on macros and on merged cells (rules 21 to 23
      and 26).
    - **What stays.** The files, the references, the questions, the search, the models and the rules for counting. The
      other readers keep their versions, texts, replies, grades and times: Apache Tika 4.3.0 in both outputs and with
      its macros on, Xberg 1.5.5, MarkItDown 0.1.10, Docling 2.159.0 and PyMuPDF4LLM 2.2. None of them is run or asked
      again. On 25 December newer versions of two of them were out, Docling 2.159.2 and PyMuPDF4LLM 2.3; they are not
      measured, and every text that compares says so. The reference for slides still lacks the words of tables and
      charts that were pasted as vector pictures. To add them would help DocTwill most, so it is not done now that
      results are known.
    - **What is the same is not counted twice.** Where a text of 0.5.0 is the same as that of 0.4.0, byte for byte, its
      file keeps the row of 0.4.0, because the programs that count and the references are the same. A lot of such files
      is counted again all the same, and their rows must come out equal. A request to the answering model that is the
      same as an earlier one, letter for letter, keeps its reply and its verdicts.
    - **Metadata.** 0.5.0 lists links, bookmarks, form fields and the names of pictures in fields beside the text. Rule
      27 counts what stands in a reader's text and nobody's fields, and that stays, so these lists raise no number of
      ours. Beside the number the texts say how many of the same items stand in the fields of 0.5.0. What other readers
      give in fields has not been counted, so no comparison rests on it.
    - **Who answers the new requests.** The stored replies come from one model in one form: Qwen3.8 Flash Next in four
      bits as NVIDIA published it (`nvidia/Qwen3.8-Flash-Next-NVFP4`, commit `fc694b54`) on vLLM 0.35.0. New requests
      are asked of the same files in the same version, on a machine of our own or one that we share; no graphics card is
      rented. No other model and no other form of this one answers a request of this measurement. Whatever has to be set
      differently on that machine is entered here before it is asked.
    - *Entry of 25 December, 03:28, before the first request to that machine.* It is a DGX Spark of our own, one card of
      the type GB10 and 121 GiB of memory for card and processor together. The files are those that NVIDIA lists, each
      compared by its SHA-256; vLLM is 0.35.0, and every argument but three is that of the stored replies. The three: the
      model's table of word groups, 53.7 GB, stays in its file, from which the rows are read as they are, in place of
      being held in memory (`--engram-config '{"disk_offload": true}'`, an option that vLLM has for such machines); at
      most 24 requests run at once, not 64; and the card's part takes at most 70 % of the memory, not 94. The lot of the
      control below was drawn at 02:41, before any machine had answered: 1,983 different requests for its 2,000 places,
      the SHA-256 of the list is `f52c2fc778faf7c01f0ce5120b3dde44b6b1243751d86a435648d1d9b59f0230`. For 190 of the 250
      places of PyMuPDF4LLM the question is about another file than a PDF; rule 22 never had those stored replies graded.
      The lot stays as it is, and the three graders get these stored replies together with the repeats. Known of 0.5.0 at
      this hour: on how many files its text, its passages and its search units differ from those of 0.4.0. No answer, no
      grade and no sum.
    - **The control comes first.** The machine is asked 2,000 requests that have a stored reply and an answer in their
      file: 250 of each of the eight rows (`ingest()`, `load()`, the two outputs of Tika, Xberg, MarkItDown, Docling,
      PyMuPDF4LLM), the first by the SHA-256 of the request. The three graders of rule 22 grade these repeats. Counted
      is the share that is right now less the share that was right with the stored replies, on the same requests, each
      alike; the interval holds 95 % of 120,000 draws of the makers. **The bar: zero lies in the interval, and neither
      of its ends is farther than 2 points from zero.** The lot is drawn and graded once. The last machine, on 1,340
      repeats, gave +0.3 points (−1.3 to +2.1), counted by maker. The repeats enter no number. Before the machine grades
      as Qwen, it has to agree with at least 94 of 100 stored verdicts of Qwen on right or not, the bar of the last run.
    - **If no machine passes,** or none can hold the model, 0.5.0 has no accuracy, and no text gives one. The recall of
      the search (rule 27) needs no reply and is given.
    - **Time.** `load()` and `ingest()` of 0.5.0 and of 0.4.0 read every block again on machines of the type of rule 13,
      with the two versions side by side and in turn first and second, as rule 13 says for 0.3.2. Tika 4.3.0 reads a lot
      of the blocks by its Markdown. **The controls:** over the five formats the seconds of 0.4.0 in this run lie within
      3 % of those of 23 December, for `load()` and for `ingest()`, on each single format within 7 %, and on its lot the
      ratio of Tika to `load()` of 0.4.0 lies within 5 % of that of 24 December. Between the earlier runs of the same
      program it was 1 % over the five formats and up to 5 % on one. If all of this holds, the seconds of 0.5.0 stand
      beside those of the others, brought to the scale of the run of 23 December block by block by the time of `load()`
      of 0.4.0, as rule 24 does it for Tika; the sums as measured are published, too. If not, only the ratio of 0.5.0 to
      0.4.0 is given.
    - *Entry of 25 December, 05:24: how the controls came out.* **Time:** 0.4.0 and 0.5.0 read all 424 blocks side by
      side on 32 machines, from 04:39 to 04:57. 22 of the 23 checks hold: 0.996 for `load()` and 0.999 for `ingest()`
      over the five formats, 1.002 for Tika. One does not: `ingest()` of 0.4.0 took 1.073 of its earlier time on DWG,
      and the limit is 1.07. So no second of 0.5.0 stands beside another reader, and no value of its memory; times and
      memory beside the others stay those of 0.4.0, and the ratio of 0.5.0 to 0.4.0 is given. No block was read again.
      **The answering model:** it passes. Of the 2,000 requests 1,332 were right with the stored replies and 1,330 are
      right with the repeats, −0.10 points (−0.67 to +0.48); 1,576 of the repeats are the stored replies letter for
      letter. As a grader the machine gave 99 of 100 stored verdicts again. So the 2,064 new requests of 0.5.0 are asked
      of it now. Known at this hour: the counts of words, merged cells, metadata and warnings, the ratio of the times,
      and the recall of the search; no reply to a new request.
    - *Entry of 25 December, 05:46: three public benchmarks made by others.* 0.5.0 also goes through olmOCR-bench,
      opendataloader-bench and ParseBench 2, with `load()`, as 0.4.0 did, by [their own
      rules](../independent/PUBLIC-BENCHMARKS-RULES.md). Whoever leads this work asked for it at 05:42, for one reason: so
      that the pages name two versions no more often than they must. Known at that hour: the counts of words, merged cells,
      metadata and warnings, the ratio of the times, the recall of the search, and how the controls came out. The accuracy
      was not known. Of these three benchmarks the scores of 0.4.0 and of the other readers were known, and none of 0.5.0.
      The other readers keep their stored scores. 0.4.0 goes through the same steps on the same machine first, and its
      published scores have to come out again. Then 0.5.0 reads every file once and is scored once, and the pages show
      its scores, better or worse. Microsoft's questions on Office files are not asked again and stay those of 0.4.0.
      Times and memory stay those of 0.4.0, as said above.
    - *Entry of 25 December, 07:03: the counts on Power BI files.* The pages say how much DocTwill returns of 30 public
      Power BI files: the parts and the formulas of 21 models beside the models' own catalogues, the rows of three
      reports beside their public source workbooks, and a public table of 2,098,633 rows. These counts were of 0.4.0.
      They are made once more with 0.5.0 from PyPI, by the programs of 23 December, unchanged, and the pages then give
      what comes out, better or worse. Whoever leads this work said so at 07:01. Known at that hour: every result above,
      the accuracy of 0.5.0 with it, and one of these very counts. A check whether a sentence of the report was still
      true had found that with 0.5.0 429 of the 430 formulas are the same to the letter, where it was 369, and that in
      the last one a text is withheld, because it was taken for a password. The other counts were not known. No other
      reader is counted on these files, so no comparison rests on them.
    - **When a lead may be said: as before,** by the rules 11, 13, 15, 22, 24 and 27. The other readers' values are the
      stored ones. A lead over all questions still has to show the same sign on set F alone, though set F is no longer
      blind. A lead of another reader is said as soon as its rule allows it. A lead of DocTwill that 0.4.0 had and 0.5.0
      does not is taken out of every text.
    - **0.4.0 beside 0.5.0** stands in the changelog alone: what got worse is told first and as plainly as what got
      better.
    - **The result is published whatever it is.** No second form of any count is tried beside it. After the first number
      this rule changes only by a dated entry that says what was known.
