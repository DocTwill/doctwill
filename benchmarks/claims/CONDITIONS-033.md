# Conditions of the measurement of the next version (0.3.3)

The rules of [CONDITIONS-032.md](CONDITIONS-032.md) hold, with the changes below. Each change says when it was written
and what was known then. Nothing here changes a number of 0.3.2.

15. **Merged cells.** *Written on 23 December 2026, 04:35.* Not blind, as before. By then the results of 0.3.2 were
    final, and two unreleased states of the next version had been counted by the rule of 0.3.2, as a rehearsal. The
    rehearsal showed that DocTwill's passages lose pairs in Word files, because they now write a long text once and
    leave the other covered cells empty. That stays a loss: a text followed by empty cells does not pass. Two things
    change, for every reader alike:
    - **An arrow stands for a text.** DocTwill will write the sign `←` or `↑` in the passages of `ingest()`, in a cell
      that a merged cell covers and where it does not repeat a long text. So this change of the rule helps DocTwill,
      and no other reader that we know writes such a sign. A cell with nothing but `←` is read as the text of the
      nearest filled cell to its left, a cell with nothing but `↑` as that of the nearest filled cell above it, in the
      same table and, for `ingest()`, in the same passage. A passage that begins below the text therefore keeps
      nothing by the sign. An arrow in front of an amount (`← 5,000`) changes nothing: signs have never counted. Some
      files have an arrow alone in a cell as a text of their own. It is read in the same way, for every reader, and
      that is wrong, but rare: among the files with pairs, 4 Word files and up to 30 macro workbooks, depending on the
      reader. In the outputs measured for 0.3.2 the new reading changes not one pair of any reader, in the strict or
      in the lenient count.
    - **The old rule stays beside it.** Wherever the results page gives a value of `ingest()`, it also gives the value
      by the rule of 0.3.2, for which these arrows are signs like any other (`merged_run.py score --without-arrows`).
      If DocTwill leads a format only with the arrow, every text that says so says this in the same place. *Added on
      23 December, 04:52, at the word of a reader of this page, before any state of DocTwill that writes the arrow
      alone was counted.*
    - **Tables beside the slide.** A table that lies wholly outside its slide is not shown, so it leaves the count,
      for every reader. Its place comes from the file: the frame of the table and those of its groups, with the larger
      of the frame and the sum of its columns and rows. A table that touches the slide stays in, and so does one whose
      place the file does not say, or that stands in a turned group. This leaves out 51 tables in 20 of the 9,452 PPTX
      files. Only two of them, in one file, have pairs: 34 of the 5,807 of the format. 505 files have pairs, as
      before.
