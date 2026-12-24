# Right or wrong, question by question, with DocTwill 0.4.0

The rows of DocTwill 0.5.0, which stand behind the [results page](../../../docs/results.md) now, are in
[graded-0.5.0](../graded-0.5.0/README.md). These stood behind it on 24 December 2026, one file for each set. A row stands for one question, one reader and one way of searching. This does it, with Python alone:

```sh
python benchmarks/questions/graded-0.4.0-tika430/shares.py                # all questions together, then every set
python benchmarks/questions/graded-0.4.0-tika430/shares.py f              # set f, format by format
python benchmarks/questions/graded-0.4.0-tika430/shares.py macros         # formulas and macros, all sets, then each
python benchmarks/questions/graded-0.4.0-tika430/shares.py --f1           # with precision and F1 of the answers
python benchmarks/questions/graded-0.4.0-tika430/shares.py --grader=jev   # by one grader: jev, hydrogen, qwen
```

**The search.** How the passages were found stands in [rule 21](../../claims/CONDITIONS-040.md). Search and model got
every text exactly as its reader gives it ([rule 26](../../claims/CONDITIONS-040.md)). Not here are the 50 questions
that we do not publish and the questions about files that our [lists](../README.md#what-is-not-here) leave out. Those
files were not searched either, for any reader.

**Tika** is version 4.3.0: "Tika" is the Markdown that it gives by default, "Tika, plain text" its other output. We claim
a lead over Tika only against both ([rule 24](../../claims/CONDITIONS-040.md)).

**The graders.** Three language models read every reply, each on its own: Jev 1.16 of TypeSafe, Gemini 4 Hydrogen of
Google and Qwen3.8 Flash Next. A reply counts as right when two of them call it right ([rule
22](../../claims/CONDITIONS-040.md)), and that gives the numbers of our pages. All their verdicts are here. We say that a
reader leads only where two of three show it and each of the three alone.

**What counts.** Only questions that the file answers. The main number is that of all questions together: in each of the
five formats PDF, Word, PowerPoint, Excel and Excel with macros every question counts once, then the mean of the five,
without the questions on macros and on merged cells. The number of a single set is the mean of the five formats, too.
There each maker counts once in Excel with macros, and wherever one maker made more than a fifth of a format's files. In
the questions about formulas and macros each maker counts once, also over all sets.

**Precision and F1.** Precision is the share of right replies among those that give an answer; `refused` and
`no passage` give none. F1 is the harmonic mean of precision and accuracy ([rule 27](../../claims/CONDITIONS-040.md)).
`--f1` prints both beside accuracy.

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

A model calls a reply `right`, `part` (only a part of the answer), `several` (more than one candidate), `wrong` or
`refused` (the reply says that it cannot be told). Where no two models say the same, `reply` is `wrong`. `no passage`
means that the reader gave no passage to send, so that no answer was asked for. Where the file holds no answer, the
right reply is that it cannot be told, and `right` is 1 for `refused` as well. No share above counts these questions;
the results page gives them on their own.

"Tika, macros on" and "Tika, plain text, macros on" are Tika with its reading of macros switched on. They have rows for
the questions about formulas and macros alone, for all of these; the search looked in every file as Tika reads it so
([rule 28](../../claims/CONDITIONS-040.md)).

PyMuPDF4LLM reads PDF files only. Its replies to questions about other files are `not graded`, and no share counts them.

The replies themselves are not here yet. They go through the same search for private people as the questions first.

The folders beside this one, `graded-0.4.0` and `graded-0.4.0-search2`, hold rows of earlier states. No page counts them.
