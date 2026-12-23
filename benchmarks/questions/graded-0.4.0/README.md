# Right or wrong, question by question

Every share of right answers on the [results page](../../../docs/results.md) comes from these rows. There is one file for
each set, and one row for each question, reader and way of asking. This adds them up again:

```sh
python benchmarks/questions/graded-0.4.0/shares.py          # every set
python benchmarks/questions/graded-0.4.0/shares.py f pdf    # set f, PDF files only
```

| Column | What it says |
|---|---|
| `question` | the id of the question in [`../a/questions.jsonl`](../a/questions.jsonl) to `../f/` |
| `part` | `main`; `macros` for the questions about the program of a workbook; `merged cells` for those about merged cells |
| `format`, `maker` | the format of the file, and a number for whoever published it; the numbers begin anew in each set |
| `answer_in_file` | 0 where the file does not hold the answer. The right reply is then that it cannot be told |
| `apart` | 1 for a question that asks for what a drawing does not show. No share counts it |
| `withheld` | 1 for a question that we do not publish, because it tells something about a private person or the like |
| `reader`, `given` | who read the file, and whether the reader's passages were searched in the `right file` or in `all files` |
| `reply`, `right` | what our grader found in the model's reply, and 1 where that is right |

The page shows the plain share, or the mean over makers where one maker made more than a fifth of the files.
`shares.py` prints both. PyMuPDF4LLM reads PDF files only, so its shares are over the PDF files.

The model's replies are not here yet. They go through the same search for private people as the questions first.
