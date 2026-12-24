# Right or wrong, question by question

No page counts these rows any more; the [results page](../../../docs/results.md) counts those of
[graded-0.5.0](../graded-0.5.0/README.md). These stood behind it on the morning of 24 December 2026, with DocTwill
0.4.0, with Apache Tika 3.3.1 and with marks of HTML and addresses taken off the texts ([rules 24 and
26](../../claims/CONDITIONS-040.md)). There is one file for each set, and a row stands for one question, one reader
and one way of searching. This counts the shares of that morning again, with Python alone:

```sh
python benchmarks/questions/graded-0.4.0-search2/shares.py                # all questions together, then every set
python benchmarks/questions/graded-0.4.0-search2/shares.py f              # set f, format by format
python benchmarks/questions/graded-0.4.0-search2/shares.py macros         # formulas and macros, all sets, then each
python benchmarks/questions/graded-0.4.0-search2/shares.py --grader=jev   # by one grader: jev, hydrogen, qwen, program
python benchmarks/questions/graded-0.4.0-search2/shares.py --first        # the first search, on the same questions
```

**The search.** How the passages were found stands in [rule 21](../../claims/CONDITIONS-040.md). The same questions had
been asked once before, with a simpler search; its rows are in [graded-0.4.0](../graded-0.4.0/README.md). Not here are
the 50 questions that we do not publish and the questions about files that our [lists](../README.md#what-is-not-here)
leave out. Those files were not searched either, for any reader.

**The graders.** Three language models read every reply, each on its own: Jev 1.16 of TypeSafe, Gemini 4 Hydrogen of
Google and Qwen3.8 Flash Next. A reply counts as right when two of them call it right ([rule
22](../../claims/CONDITIONS-040.md)), and that gives the numbers of our pages. A fixed program read every reply, too.
All the verdicts are here. We say that a reader leads only where two of three show it and each of the three alone.

**What counts.** Only questions that the file answers. The main number is that of all questions together: in each of the
five formats PDF, Word, PowerPoint, Excel and Excel with macros every question counts once, then the mean of the five,
without the questions on macros and on merged cells. The number of a single set is the mean of the five formats, too.
There each maker counts once in Excel with macros, and wherever one maker made more than a fifth of a format's files. In
the questions about formulas and macros each maker counts once, also over all sets.

| Column | What it says |
|---|---|
| `question` | its id, as in `../a/questions.jsonl` to `../f/questions.jsonl` |
| `block` | `values`; `macros` for questions about formulas and macros; `merged cells`, a block of its own in set `f` |
| `format`, `maker`, `file` | the file's format, and a number for its maker and for the file, the same in all six files |
| `answerable` | 0 where the file does not hold the answer |
| `apart` | 1 for a question about something that a drawing does not show. No share counts it |
| `withheld` | 0 in every row: the questions that we do not publish were not asked |
| `reader`, `files` | who read the files, and whether the passages of the `right` file or of `all` files were searched |
| `reply`, `right` | what two of the three models say of the reply, and 1 where that is right |
| `jev`, `hydrogen`, `qwen` | what each of them says alone |
| `program`, `program_right` | what the fixed program says, and 1 where that is right |

A model calls a reply `right`, `part` (only a part of the answer), `several` (more than one candidate), `wrong` or
`refused` (the reply says that it cannot be told). Where no two models say the same, `reply` is `wrong`. The program
calls it `correct`, `wrong`, `refused` or `invalid`. `no passage` means that the reader gave no passage to send, so
that no answer was asked for. Where the file holds no answer, the right reply is that it cannot be told, and `right` is
1 for `refused` as well. No share above counts these questions; the results page gives them on their own.

"Tika, macros on" is Tika with its reading of macros switched on. The page uses it for the questions about macros.
PyMuPDF4LLM reads PDF files only. Its replies to questions about other files are `not graded`, and no share counts them.

The replies themselves are not here yet. They go through the same search for private people as the questions first.
