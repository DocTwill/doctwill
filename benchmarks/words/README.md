# Recall, precision and F1 of the text

Every reader was given the public PDF, Word, PowerPoint and Excel files of the [results page](../../docs/results.md#public-files).
This folder has one row for each of the 77,207 files that show at least one word, and the program that makes recall,
precision and F1 on the results page from these rows:

```sh
python -I benchmarks/words/recount.py
```

It needs NumPy and takes about ten seconds. The rows name no file.

| Column | Meaning |
|---|---|
| `number`, `half`, `maker` | the number of the file within its format; its half of the public files, 1 or 2; its maker, as a number. The makers are drawn for the intervals |
| `expected`, `order_expected`, `numbers_expected` | the words that the pages show, their groups of three words in a row, and their numbers of two digits or more |
| `READER_written` | the words that the reader wrote, without those that count neither way |
| `READER_there` | how many of these the pages show |
| `READER_found` | how many of the words of the pages the reader has |
| `READER_order`, `READER_numbers` | how many of the groups of three, and of the numbers |

`doctwill` and `doctwill-ingest` are `load()` and `ingest()` of DocTwill 0.5.0. A file from which they get the same
text as 0.4.0 keeps its row; 342 of the 77,207 rows are other ones now. The columns of the other readers are those of
24 December 2026, and none of them was run again ([rule 29](../claims/CONDITIONS-050.md)). `tika` is Apache Tika 4.3.0
by its default Markdown, `tika-text` its plain text. PyMuPDF4LLM reads PDF files alone.

- **Recall** is found divided by expected. What a reader leaves out lowers it.
- **Precision** is there divided by written. What a reader makes up, writes twice or takes from where nobody sees it lowers
  it. A file for which a reader writes no word has no precision and is left out of its mean.
- **F1** is the harmonic mean of the two, made on each file. It is 0 where a reader writes nothing.

The results page gives the mean over the files, where each file counts once, and beside it all words together, where a few
very large files decide ([rule 27](../claims/CONDITIONS-040.md)). For each call of DocTwill the program also prints the
difference to every other reader, file by file, with its interval. That is not yet a verdict: a text of ours speaks of a lead
only where the reader is also better on at least as many files as it is worse, and where both hold in each half.

What the pages show is taken from the file itself by [seen.py](../claims/seen.py), with LibreOffice for the cells of a
workbook and pdftotext for PDF files.

## What counts neither way

A reader also writes words that stand in the file but not on its pages, or that it sets beside the text itself. They count
neither for nor against any reader ([rule 24](../claims/CONDITIONS-040.md)). Two programs take them from the file, without
any of the readers:

- [aside.py](aside.py): names of pictures and other files, addresses of links, bookmarks, names and values of form
  fields, notes pinned to a PDF page, names of sheets, numbers of pages, slides and footnotes, and labels such as "Notes",
  "Chart" and "ERROR".
- [inside.py](inside.py): the words of files inside a document, three levels down.

They matter most for Tika, which also reads files that lie inside a document: on 9,728 public slide decks, 62.8 % of its
words stand in the sheets of Excel files inside the decks. `load()` and `ingest()` do not read such files.

We looked at the words that count as not there, for every reader, on 400 files of each format. What counts against its
reader:

- `NaN`, `None` and `Unnamed: 3` where nothing stands (MarkItDown);
- the title of a section that `ingest()` repeats in each passage, and its own sentences on conditional formats and hidden
  cells;
- since 0.5.0, text boxes and tables on the notes pages of slides, which `ingest()` reads now, and the shortened name
  of its column that it sets before each value of a wide row (`… 3: 12`);
- also since 0.5.0, words that a page of a PDF shows as pictures of its letters. `load()` and `ingest()` take them
  from the text that lies unseen behind the pictures. A person can read these words on the page, but the list of its
  words is taken from what is painted as text and lacks them. We looked at three such files, and in two of them nearly
  all words of the reader count as not there;
- values that Docling repeats in each cell of a merged area;
- dates written another way than Excel shows them, such as `2020-01-02` for 1/2/2020: in 75 of 1,500 workbooks by `load()`, in
  161 by Xberg, 165 by MarkItDown and 200 by Docling (we did not look at the others);
- codes of page headers in Excel, such as `&"Times New Roman"&P`, as they stand in the file (Tika).

## Limits

- 2,028 public files hold 12,446 files inside. These stayed unread, and their words, if any, still count against a reader
  that gives them: 1,105 objects of think-cell, 116 drawings of other programs, 120 other objects, one OpenDocument file, and
  770 objects in which our program found no file that it knows (old equations, clip art, fonts, films).
- 218 of the public files are on our lists of files with private data. They were read on our own machine. Their rows are
  here like all others.
- The words of a text count, not their place. Two readers with the same share can differ in how well their text reads;
  `order` says a little about that.
