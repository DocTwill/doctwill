# Words found, and words really there

Every reader was given the public PDF, Word, PowerPoint and Excel files of the [results page](../../docs/results.md#public-files).
This folder has one row for each of the 77,207 files that show at least one word, and the program that makes the shares of
words on the results page from these rows:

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

`tika` is Apache Tika 4.3.0 by its default Markdown, `tika-text` its plain text. PyMuPDF4LLM reads PDF files alone.

**Words found** is found divided by expected: what a reader leaves out lowers it. **Words really there** is there divided by
written: what a reader makes up, writes twice or takes from where nobody sees it lowers it. The results page gives the mean
over the files, where each file counts once, and beside it all words together, where a few very large files decide.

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

**The second one changed a result of ours.** We first published that only 28.4 % of all words of Tika 3.3.1 on slides are
words of the slides. That was our error: Tika also reads files that lie inside a deck. On all 9,728 public decks outside our
private lists, 62.8 % of the words of Tika 4.3.0 stand in the sheets of Excel files inside the decks. Counted by the rule
above, the share for 3.3.1 is 85.8 %, and 94.6 instead of 84.7 % as the mean over the files.

We found it when we looked at the words that count as not there, for every reader, on 400 files of each format. Most were
habits of writing, ours included, and are neutral now. What still counts against its reader:

- `NaN`, `None` and `Unnamed: 3` where nothing stands (MarkItDown);
- the title of a section that `ingest()` repeats in each passage, and its own sentences on conditional formats and hidden
  cells;
- values that Docling repeats in each cell of a merged area;
- dates written another way than Excel shows them, such as `2020-01-02` for 1/2/2020, by every reader, `load()` in fewer files
  than the others that we looked at (Xberg, Docling, MarkItDown);
- codes of page headers in Excel, such as `&"Times New Roman"&P`, as they stand in the file (Tika).

## Limits

- 2,028 public files hold 12,446 files inside. These stayed unread, and their words, if any, still count against a reader
  that gives them: 1,105 objects of think-cell, 116 drawings of other programs, 120 other objects, one OpenDocument file, and
  770 objects in which our program found no file that it knows (old equations, clip art, fonts, films).
- 218 of the public files are on our lists of files with private data. They were read on our own machine. Their rows are
  here like all others.
- The words of a text count, not their place. Two readers with the same share can differ in how well their text reads;
  `order` says a little about that.
