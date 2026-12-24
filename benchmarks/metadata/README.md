# Metadata and markup

A file holds more than its pages show: where a link leads, the name of a picture file, the names of sheets, bookmarks, the
names of form fields. This folder counts how much of that stands in the text that a reader returns. It also counts how
much of that text is form and not content. Both are on the [results page](../../docs/results.md); the rules are at the end
of [rule 27](../claims/CONDITIONS-040.md).

The rows of the counted files are here, and the program that makes the values from them:

```sh
python -I benchmarks/metadata/recount.py
```

It needs NumPy and takes about ten seconds. The rows name no file.

`rows-FORMAT.csv.gz` has 12,214 public files, drawn by lot from the 54,820 that have at least one of these things:

| Column | Meaning |
|---|---|
| `number`, `maker` | the number of the file within its format, and its maker as a number. The makers are drawn for the intervals |
| `items_KIND` | how many items of a kind the file has that its pages do not show |
| `READER_KIND` | how many of them stand in the reader's text |

`form-FORMAT.csv.gz` has 12,435 public files, drawn by lot from all:

| Column | Meaning |
|---|---|
| `READER_text`, `READER_bare` | the characters of the reader's text, and those left without its form |
| `READER_text_tokens`, `READER_bare_tokens` | the same in tokens of o200k_base, for up to 1,000 files of each format |

`tika` is Apache Tika 4.3.0 by its default Markdown, `tika-text` its plain text. PyMuPDF4LLM reads PDF files alone.

## Metadata

[items.py](items.py) takes the items from the file, without any of the readers: the addresses of links, the names of
pictures and other files inside, the names of the sheets that a person sees, the bookmarks of a PDF, the names of its form
fields, and the words of notes pinned to a page (only 44 of the public PDFs have such notes, so there is no value for
them). [count.py](count.py) looks for each in the text of each reader.

- **What the pages show is not counted here.** It is text, and [benchmarks/words](../words/README.md) counts it. So an
  address counts only when the page does not show it. Where the page says `a@b.org` and the link `mailto:a@b.org`, the
  page shows it.
- **Given** means that the words of the item stand in a row in the text as the reader returned it, marks and addresses
  included. `%20` and the like are read as the letters that they stand for, in the file and in every text.
- **The value** is the mean over the files that have an item of the kind, each file alike.
- **Only the text counts.** What a reader gives in fields beside the text is not counted, for any reader.
- **It is a recall and nothing else.** A precision would have to say which of the words that a reader writes beside the
  pages are right, and they may come from anywhere in the file.
- **Not counted:** the numbers of pages, slides and footnotes. A number is found everywhere, so it proves nothing.

## Markup

A reader marks what it found: headings, lists, tables, links. The marks help, and a model has to read them and is paid
for them. `count.py` takes them off and gives the share that is gone: tags, the marks and addresses of pictures and
links, the bars and dashes of tables, the marks of headings, lists and emphasis, runs of blanks and empty lines, and the
labels that a reader sets above notes and charts. A high share is neither good nor bad. `load()` writes tables with merged
cells as HTML, which takes more room and says which cells belong together.

## Limits

- At most 200 items of a kind are looked for in a file, and items of fewer than four letters or digits are left out,
  because they would be found anywhere.
- A few giant workbooks are left out for every reader, because one reader's text of them is over 1.5 MB packed.
- No file of our lists of files with private data is among the files drawn.
