# Right or wrong, question by question: the first search

The questions were asked twice. These are the rows of the first time, one file for each set: a small encoder looked for
the passages, and the model got three of them for each question. The main numbers of the [results
page](../../../docs/results.md) come from the second time, whose rows are in
[graded-0.4.0-search2](../graded-0.4.0-search2/README.md). The page shows the first beside it, on the questions that were
asked both times; `../graded-0.4.0-search2/shares.py --first` counts them.

A row stands for one question, one reader and one way of searching. This adds up all questions of the first time, with
Python alone:

```sh
python benchmarks/questions/graded-0.4.0/shares.py            # the main number of every set and of all together
python benchmarks/questions/graded-0.4.0/shares.py f          # set f, format by format
python benchmarks/questions/graded-0.4.0/shares.py f macros   # its questions about formulas and macros
```

Only questions that the file answers count. The main number of a set is the mean of the five formats PDF, Word,
PowerPoint, Excel and Excel with macros, without the questions on macros. In Excel with macros, and wherever one maker
made more than a fifth of a format's files, each maker counts once. All sets together: in each format every question
counts once, also in Excel with macros; then the mean of the five formats.

| Column | What it says |
|---|---|
| `question` | its id, as in `../a/questions.jsonl` to `../f/questions.jsonl` |
| `block` | `values`; `macros` for questions about formulas and macros; `merged cells`, a block of its own in set `f` |
| `format`, `maker`, `file` | the file's format, and a number for its maker and for the file; they begin anew in each set |
| `answerable` | 0 where the file does not hold the answer |
| `apart` | 1 for a question about something that a drawing does not show. No share counts it |
| `withheld` | 1 for a question that we do not publish, because it tells something about a private person or the like |
| `reader`, `files` | who read the files, and whether the passages of the `right` file or of `all` files were searched |
| `reply`, `right` | what our grader found in the model's reply, and 1 where that is right (see below) |

A reply is `correct`, `wrong`, `refused` or `invalid`; `no passage` means that the reader gave no passage to send, so that
the model was not asked. Where the file holds no answer, the right reply is that it cannot be told: `right` is 1 for it,
and 0 where the model answered all the same. No share above counts these questions. The page gives those of
the second time on their own, for the five formats without the questions on macros.

"Tika, macros on" is Tika with its reading of macros switched on. The page uses it for the questions about macros.
PyMuPDF4LLM reads PDF files only.

The model's replies are not here yet. They go through the same search for private people as the questions first.
