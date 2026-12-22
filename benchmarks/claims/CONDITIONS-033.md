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
16. **Marks of HTML are no words.** *Written on 23 December 2026, 05:20, together with rules 17 and 18.* None of the
    three is blind: the results of 0.3.2 were final, and three unreleased states of the next version had been counted
    by the rules of 0.3.2, as a rehearsal, on 19,442 of the 104,049 public files. Before the words of a text are
    counted, and before it is cut into windows for the search, the marks of HTML leave it, for every reader. The list
    of these marks had `<sup>` but not `<sub>`, so that `CO<sub>2</sub>` gave the words co, sub, 2, sub; and a comment
    (`<!-- … -->`) was a mark only up to 500 characters in one line. Now `<sub>` is in the list, and a comment is a
    mark up to 20,000 characters, over any number of lines.
    - **It helps DocTwill,** which will write `<sub>` in PDF files too, **and Xberg,** which does so already. On the
      6,538 PDF files of the rehearsal the words that are really there rise by 0.25 points for DocTwill and by 0.14 for
      Xberg. The other four write these marks in a handful of files.
    - **The answers.** The windows of a text change where it has such a mark: in up to one of twenty texts of Xberg's,
      and in a handful of the others'. The model is asked again wherever a request has changed, for every reader.
17. **Text under a later shape of the slide.** *Written on 23 December 2026, 05:20.* The reference of a PPTX file took
    every box of a slide for text that a person sees, even one that lies wholly under a picture or a filled box drawn
    after it. It asked what lies underneath only for the shapes of layouts and masters. Such text is neutral now, for
    every reader: whoever leaves it out misses nothing, and whoever writes it invents nothing.
    - **What hides it:** one later shape whose box holds the whole box of the text and which, by the file, lets nothing
      through. That is a rectangle with a solid fill without transparency, a JPEG picture, or a picture in another
      format without one clear pixel; not turned, not cut to another outline, not made see-through. A box that does
      not wrap its lines and was not fitted to them counts with the whole width of the slide, because its text may run
      out of it.
    - **Neutral as well** are a chart that lies so, and a shape in a group that lies wholly beside the slide while its
      group does not. Single shapes and whole groups beside the slide have been out of the reference from the beginning.
    - **Counted as before** are a placeholder whose place stands only in the layout, and the shapes of a turned group:
      the program does not work out where they lie. The rule is also stricter than the eye at the edge of a box: a box
      whose empty edge reaches a point or two past the later shape counts as before, though nobody can read its text.
    - **It helps DocTwill,** which will leave such text out and say how much it left out. In the rehearsal 117 of 2,366
      PPTX files had such text, 23,957 words. The rule raises the words found of DocTwill's next version by 0.7 points.
      Those of the other readers move by 0.02 points at most, their words really there by 0.12.
18. **Later copies of running heads and feet in PDF files.** *Written on 23 December 2026, 05:20.* The head of a page
    can be written once, or again for every page. The reference wanted it on every page. Now the first copy counts as
    before, and all later ones are neutral, for every reader: neither found, nor missing, nor too much. **We wrote this
    rule after we had seen that DocTwill's own share would fall without it:** the next version writes running heads and
    feet once and leaves page numbers out, and by the rules of 0.3.2 its words found in PDF files were 0.6 points below
    those of 0.3.2. In Word files the reference has done the same from the beginning: a head counts once, and page
    numbers are neutral.
    - **What a running head is, the page says, and no reader.** The words and their places are Poppler's (`pdftotext
      -bbox`). A running head or foot is a line in the top or the bottom eighth of the page whose words, numbers aside,
      stand at the same height on three pages or more (3 points apart at most, measured from that edge). A gap wider
      than one and a half times the height of the words parts a line, so that its left, its middle and its right are
      each judged alone. A line of numbers alone, three at most, is one where every number stays the same or grows with
      the pages: a page number.
    - **What else falls under it.** The rule does not know what a line means. The column heads that a long table
      repeats at the top of every page fall under it too, for every reader.
    - **A copy that nobody sees,** clipped, covered or invisible, is no copy: it stays among the words that nobody sees.
    - **Why an eighth.** In 900 of the public PDF files 56 % of the words between 2.5 and 5 % of the page's height come
      back at the same height on other pages; at 12.5 % it is 7 %, hardly more than further down the page. With a tenth
      or a fifth of the page in its place, DocTwill's words found would move by 0.14 points at most. With a fifth, those
      of Docling, MarkItDown and PyMuPDF4LLM would be 0.6 to 0.7 points higher.
    - **It helps DocTwill and most of the others.** In the rehearsal the words found rise by 1.5 points for the next
      version of DocTwill and by 1.0 for 0.3.2, by 1.7 for Docling, 0.9 for Xberg, 0.5 for MarkItDown and PyMuPDF4LLM,
      and by less than 0.1 for Tika. The words really there fall for everybody, by 0.3 points at most.
19. **Words that the end of a line divides in PDF files.** *Written on 23 December 2026, 06:16.* A word that the end
    of a line divides counts as its two halves, whether a reader joins it or not. The page has `con-` at the end of a
    line and `gress` below it, and the reference holds the two halves as two words. A reader that wrote `congress` had
    missed both and invented one. **This rule is not blind either:** we wrote it after we had seen that the next
    version of DocTwill joins more such words than 0.3.2, 76 of 100 in place of 69, and that this counted as a loss.
    - **Which words these are, Poppler's lines say, and no reader** (`pdftotext -bbox-layout`). The last word of a line
      ends with a hyphen after a letter, and the next line begins with a letter, over the ends of columns and pages
      too. In the rehearsal 2,496 of 6,538 PDF files had such words, 176,005 among 30 million words.
    - **How they count.** A joined word is taken for its two halves as often as the pages divide the word, as far as the
      text lacks a half, and only where the text has the joined word more often than the pages show it in one piece. A
      text with the two halves stays as it is.
    - **What the rule forgives.** The page does not say whether the hyphen belongs to the word, so `wellknown` passes
      for `well-` and `known`. Some files show it elsewhere: they have the word with its hyphen inside a line, and
      nowhere in one piece. That is so for 3.4 % of the words that PyMuPDF4LLM joins, 2.7 % for Docling, 0.6 % for
      Xberg and 0.05 % for DocTwill.
    - **It helps the readers that join, and it changes no order.** In the rehearsal the words found rise by 0.9 points
      for the next version of DocTwill and for Docling, by 0.8 for 0.3.2 and for Xberg and by 0.5 for PyMuPDF4LLM, their
      words really there by 0.4 to 0.5. Tika and MarkItDown write the two halves; their values move by less than 0.01
      points. No reader loses a word by the rule in any of the files.

**A repair of the program of rule 6.** *Written on 23 December 2026, 07:03, after the words of further unreleased states
had been counted.* Rule 6 counts the name of a column once, however often a passage of `ingest()` repeats it. The next
version of DocTwill shows raised and lowered text in worksheets too, so a passage has `Occupation<sup>[1]</sup>`, where
the evidence beside it has the plain form of that name. The program did not see that the two are one name and counted it
at every value; now it does. This helps DocTwill only, as rule 6 speaks of no other reader. In one workbook of the
rehearsal the program had counted 2.2 million words in place of 319,000. The passages of 0.3.2 have no such names: the
repaired program gave the same text for each of the 453 workbooks on which we tried it, among them all four of the 5,586
in the rehearsal whose passages have such marks at all.

**Both values.** `seen.py score --as-032` counts without rules 16 to 19; on the 8,904 PDF and PPTX files of the
rehearsal it gave the numbers of 0.3.2 again, file by file. Wherever the results page gives the words found or the words
really there, it gives the value by the rules of 0.3.2 as well, for every reader. The model answers once, from windows
cut by rule 16. The search without the model is run both ways, and the page says in how many questions its result
changes.
