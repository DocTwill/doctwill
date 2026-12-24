# Before and after

The README and the results page give the present numbers of DocTwill 0.4.0 alone. This page keeps the numbers that stood
there before, as the [rules](CONDITIONS-040.md) promise. *Before* is what was published on 24 December 2026 at 09:33,
with Apache Tika 3.3.1. *Now* is what stands there with Tika 4.3.0. An arrow leads from one to the other; a number alone
did not change, as printed. Shares are in %, and a program wrote them from the files of the numbers.

Between the two lies the state of rule 24, with Tika 4.3.0 and still with marks and addresses taken off the texts. Its
accuracy stands on this page alone.

## Words

[Rule 24](CONDITIONS-040.md) changed what counts for and against a reader, for every reader alike, when the numbers
before were known: names of pictures, marks such as `<u>`, the words of files inside a file, and what stands in a file
but not on its pages count neither way. Tika 3.3.1 stands here as it was counted before and as today's rules count it.
F1 was not given before.

### Recall, the mean over the files

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.7 | 99.96 | 99.7 | 99.5 | 98.5 |
| DocTwill `ingest()` | 97.6 | 99.93 | 99.0 | 99.5 | 98.5 |
| Tika 3.3.1 | 98.0 | 99.88 | 99.6 | 99.2 | 98.2 |
| Tika 4.3.0 | 98.1 | 99.94 | 99.8 | 99.3 | 98.2 |
| Tika 4.3.0, plain text | 98.1 | 99.97 | 99.86 | 99.3 | 98.2 |
| Xberg | 97.2 | 98.0 | 99.1 | 92.6 | 89.7 |
| MarkItDown | 95.3 | 98.2 | 97.2 → 97.1 | 92.6 | 88.7 |
| Docling | 92.5 | 97.8 | 96.0 | 94.3 | 93.2 |
| PyMuPDF4LLM | 95.5 | not run | not run | not run | not run |

### Precision, the mean over the files

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.1 | 99.6 → 99.7 | 97.8 → 98.4 | 97.2 → 98.5 | 94.3 → 95.6 |
| DocTwill `ingest()` | 97.3 | 98.4 → 98.6 | 97.1 → 98.1 | 92.5 → 93.7 | 84.0 → 85.1 |
| Tika 3.3.1 | 93.2 → 96.0 | 97.4 → 98.6 | 84.7 → 94.6 | 90.3 → 92.9 | 63.4 → 65.5 |
| Tika 4.3.0 | 95.5 | 98.3 | 95.1 | 93.3 | 66.3 |
| Tika 4.3.0, plain text | 96.0 | 98.5 | 95.3 | 93.3 | 66.5 |
| Xberg | 96.7 | 97.8 → 99.8 | 87.0 → 98.6 | 90.3 → 91.5 | 65.7 → 66.7 |
| MarkItDown | 93.9 | 97.5 → 99.6 | 86.5 → 98.9 | 68.7 → 69.6 | 35.2 → 35.6 |
| Docling | 96.6 → 96.7 | 93.2 | 98.6 → 98.8 | 75.3 → 75.4 | 55.4 → 55.7 |
| PyMuPDF4LLM | 96.2 → 97.1 | not run | not run | not run | not run |

### Recall, all words together

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 98.0 | 99.95 | 99.6 | 99.5 | 97.8 |
| DocTwill `ingest()` | 97.9 | 99.93 | 98.8 | 99.7 | 98.1 |
| Tika 3.3.1 | 97.9 | 99.87 | 99.6 | 97.4 | 76.2 |
| Tika 4.3.0 | 97.9 | 99.93 | 99.7 | 97.4 | 76.2 |
| Tika 4.3.0, plain text | 97.9 | 99.96 | 99.8 | 97.4 | 76.2 |
| Xberg | 97.4 | 98.9 | 99.4 → 99.3 | 22.0 | 28.4 |
| MarkItDown | 79.5 | 97.8 | 97.5 → 97.4 | 31.0 | 29.8 |
| Docling | 86.4 | 97.9 | 96.5 | 51.2 | 52.4 |
| PyMuPDF4LLM | 62.5 | not run | not run | not run | not run |

### Precision, all words together

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.1 | 99.4 → 99.6 | 96.7 → 98.0 | 99.6 | 97.4 |
| DocTwill `ingest()` | 95.4 | 98.3 → 98.5 | 96.1 → 97.6 | 98.7 | 94.5 → 94.6 |
| Tika 3.3.1 | 88.9 → 91.3 | 97.8 → 98.8 | 28.4 → 85.8 | 90.9 → 93.9 | 49.1 → 49.6 |
| Tika 4.3.0 | 92.4 | 98.4 | 91.4 | 95.0 | 50.7 |
| Tika 4.3.0, plain text | 92.9 | 98.8 | 91.7 | 95.0 | 50.4 |
| Xberg | 94.6 → 94.7 | 96.6 → 97.6 | 90.3 → 97.8 | 88.0 → 88.1 | 55.1 → 55.3 |
| MarkItDown | 82.7 → 82.8 | 98.5 → 99.6 | 90.5 → 98.5 | 74.6 → 74.7 | 26.9 |
| Docling | 94.2 → 94.3 | 82.2 → 82.3 | 97.2 → 97.7 | 83.7 → 83.8 | 43.1 |
| PyMuPDF4LLM | 95.4 → 95.9 | not run | not run | not run | not run |

The recall of Tika 3.3.1 was not counted again by today's rules.

### By the rules of 0.3.2

The same shares, the mean over the files, without rules 16 to 19 and 24, for the present readers. [Rule
24](CONDITIONS-040.md) and the paragraph "Both values" before rule 20 promise them. The results page gives the numbers
without rules 17, 18 and 19 instead, the three that help DocTwill.

Recall:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 96.1 | 99.96 | 99.6 | 99.5 | 98.5 |
| DocTwill `ingest()` | 96.0 | 99.93 | 98.9 | 99.5 | 98.5 |
| Tika 4.3.0 | 98.1 | 99.94 | 99.8 | 99.3 | 98.2 |
| Tika 4.3.0, plain text | 98.1 | 99.97 | 99.86 | 99.3 | 98.2 |
| Xberg | 96.2 | 98.0 | 99.1 | 92.6 | 89.7 |
| MarkItDown | 95.3 | 98.2 | 97.2 | 92.6 | 88.7 |
| Docling | 91.1 | 97.8 | 96.0 | 94.3 | 93.2 |
| PyMuPDF4LLM | 95.1 | not run | not run | not run | not run |

Precision:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 97.8 | 99.6 | 97.7 | 97.2 | 94.2 |
| DocTwill `ingest()` | 96.9 | 98.4 | 97.0 | 92.5 | 83.9 |
| Tika 4.3.0 | 92.9 | 95.6 | 77.2 | 90.5 | 64.1 |
| Tika 4.3.0, plain text | 93.3 | 97.3 | 85.3 | 90.6 | 64.3 |
| Xberg | 96.4 | 97.8 | 87.1 | 90.3 | 65.7 |
| MarkItDown | 93.9 | 97.5 | 86.5 | 68.7 | 35.2 |
| Docling | 96.4 | 93.2 | 98.6 | 75.3 | 55.4 |
| PyMuPDF4LLM | 96.0 | not run | not run | not run | not run |

## Merged cells

The share of the pairs of [rule 15](CONDITIONS-040.md) that Tika keeps, the better one of its outputs. No other reader's
share moved. Precision and F1 were not given before.

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: |
| Tika 3.3.1 | 0.0 | 0.6 | 0.7 | 2.0 | 0.4 |
| Tika 4.3.0 | 0.0 | 0.6 | 0.7 | 2.0 | 0.4 |

## Time, memory and failures

Times are multiples of `load()`'s, on the files that gave every reader text: 75,516 → 75,336 files. They moved for other
readers too, because Tika decides which files these are, and because files with private data are no longer timed ([rule
24](CONDITIONS-040.md)).

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros | All five |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 1.0 | 1.0 | 1.0 | 1.0 | 1.0 | 1.0 |
| DocTwill `ingest()` | 1.3 | 1.6 | 1.8 | 2.4 | 4.8 | 1.9 |
| Tika 3.3.1 → 4.3.0 | 1.7 → 1.8 | 4.4 → 2.9 | 12 → 6.9 | 5.1 → 4.9 | 5.7 → 5.4 | 3.6 → 3.1 |
| Xberg | 3.1 | 1.3 | 0.9 | 4.8 | 5.5 | 3.2 |
| MarkItDown | 37 | 54 | 12 | 76 | 98 | 49 |
| Docling | 533 → 534 | 206 | 322 | 79 | 92 | 373 |
| PyMuPDF4LLM | 80 | not run | not run | not run | not run | not run |

Memory over the five formats, in MiB:

| Reader | Median of a file | Highest |
| --- | ---: | ---: |
| DocTwill `load()` | 148 | 947 |
| DocTwill `ingest()` | 200 | 1,985 |
| Tika 3.3.1 → 4.3.0 | 731 → 692 | 4,643 → 8,010 |
| Xberg | 224 | 4,000 |
| MarkItDown | 263 | 2,665 |
| Docling | 1,180 | 5,915 |

Failed files of Tika; no other reader's number moved:

| Reader | PDF | Word | PowerPoint | Excel | Excel with macros | All five |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Tika 3.3.1 | 43 | 40 | 9 | 5 | 9 | 106 |
| Tika 4.3.0 | 43 | 0 | 7 | 5 | 2 | 57 |

## Accuracy

The questions, the search, the answering model and the three graders are the same in all three states. [Rule
24](CONDITIONS-040.md) put Tika 4.3.0 in the place of 3.3.1. [Rule 26](CONDITIONS-040.md) gives every text to the search
and to the model exactly as its reader gives it; before, marks of HTML and addresses were taken off, signs rewritten,
runs of blanks and dashes shortened, and text that two passages share was given once. We decided both when every earlier
result was known. The three numbers of a cell: before, by rule 24, now.

Accuracy, searching all files:

| Reader | Mean of the five formats | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.2 → 86.2 → 84.2 | 80.3 → 80.3 → 80.8 | 96.3 → 96.3 → 95.5 | 88.2 → 88.2 → 87.9 | 85.1 → 85.1 → 81.0 | 80.9 → 80.9 → 75.5 |
| DocTwill `ingest()` | 87.0 → 87.0 → 87.2 | 81.8 → 81.8 → 81.6 | 95.1 → 95.1 → 95.4 | 91.7 → 91.7 → 92.4 | 85.6 → 85.6 → 86.3 | 81.1 → 81.1 → 80.5 |
| Tika 3.3.1 → 4.3.0 | 85.6 → 86.3 → 85.7 | 80.2 → 80.7 → 80.1 | 95.9 → 95.5 → 94.7 | 91.5 → 92.5 → 92.1 | 83.3 → 83.7 → 84.0 | 77.1 → 78.9 → 77.5 |
| Xberg | 82.9 → 82.9 → 81.9 | 77.7 → 77.7 → 76.6 | 94.4 → 94.4 → 93.9 | 87.5 → 87.5 → 87.0 | 83.1 → 83.1 → 81.1 | 71.8 → 71.8 → 70.8 |
| MarkItDown | 80.8 → 80.8 → 80.7 | 77.3 → 77.3 → 77.6 | 94.6 → 94.6 → 94.9 | 89.4 → 89.4 → 90.6 | 78.0 → 78.0 → 77.1 | 64.7 → 64.7 → 63.5 |
| Docling | 81.3 → 81.3 → 76.0 | 76.3 → 76.3 → 73.5 | 93.0 → 93.0 → 90.4 | 87.2 → 87.2 → 86.3 | 79.7 → 79.7 → 66.9 | 70.4 → 70.4 → 62.7 |
| PyMuPDF4LLM | not run | 77.5 → 77.5 → 77.8 | not run | not run | not run | not run |

Accuracy, given the right file:

| Reader | Mean of the five formats | PDF | Word | PowerPoint | Excel | Excel with macros |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 87.1 → 87.1 → 86.3 | 81.6 → 81.6 → 81.7 | 95.9 → 95.9 → 94.7 | 87.8 → 87.8 → 88.5 | 86.0 → 86.0 → 83.6 | 84.3 → 84.3 → 83.0 |
| DocTwill `ingest()` | 87.7 → 87.7 → 88.4 | 81.1 → 81.1 → 81.6 | 93.8 → 93.8 → 94.7 | 90.8 → 90.8 → 92.7 | 86.1 → 86.1 → 87.7 | 86.9 → 86.9 → 85.2 |
| Tika 3.3.1 → 4.3.0 | 86.4 → 86.9 → 87.5 | 80.7 → 80.1 → 81.1 | 94.3 → 94.3 → 93.9 | 91.5 → 91.5 → 92.3 | 85.4 → 86.1 → 86.7 | 80.1 → 82.8 → 83.4 |
| Xberg | 84.3 → 84.3 → 83.5 | 78.8 → 78.8 → 77.2 | 93.9 → 93.9 → 93.8 | 87.3 | 85.6 → 85.6 → 84.7 | 76.0 → 76.0 → 74.3 |
| MarkItDown | 83.2 → 83.2 → 82.9 | 78.0 → 78.0 → 77.3 | 93.6 → 93.6 → 94.1 | 90.0 → 90.0 → 90.9 | 82.3 → 82.3 → 81.0 | 72.1 → 72.1 → 71.1 |
| Docling | 83.1 → 83.1 → 77.3 | 77.6 → 77.6 → 73.8 | 92.7 → 92.7 → 89.8 | 86.6 → 86.6 → 86.3 | 83.7 → 83.7 → 70.1 | 75.0 → 75.0 → 66.3 |
| PyMuPDF4LLM | not run | 77.5 → 77.5 → 78.3 | not run | not run | not run | not run |

The 90 questions about merged cells and the 454 on formulas and macros:

| Reader | Merged cells, all files | Merged cells, right file | Formulas and macros, all files | Formulas and macros, right file |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 76.7 → 76.7 → 70.0 | 80.0 → 80.0 → 73.3 | 18.9 → 18.9 → 16.6 | 18.8 → 18.8 → 18.0 |
| DocTwill `ingest()` | 82.2 → 82.2 → 80.0 | 83.3 → 83.3 → 81.1 | 58.7 → 58.7 → 59.5 | 61.6 → 61.6 → 62.0 |
| Tika 3.3.1 → 4.3.0 | 81.1 → 84.4 → 80.0 | 82.2 → 88.9 → 80.0 | 17.7 → 19.6 → 19.8 | 17.2 → 19.1 → 19.7 |
| Xberg | 66.7 → 66.7 → 64.4 | 71.1 → 71.1 → 65.6 | 15.2 → 15.2 → 15.1 | 14.8 → 14.8 → 14.9 |
| MarkItDown | 71.1 | 74.4 → 74.4 → 73.3 | 15.4 → 15.4 → 12.4 | 14.4 → 14.4 → 13.4 |
| Docling | 74.4 → 74.4 → 58.9 | 76.7 → 76.7 → 62.2 | 14.9 → 14.9 → 14.2 | 15.0 → 15.0 → 13.9 |

Where a call of DocTwill stood beyond the measuring error, before and after, wherever that changed:

| Comparison | Before | Now |
| --- | ---: | ---: |
| `load()` against Tika in the mean, searching all files | no clear lead | behind |
| `ingest()` against Tika in the mean, searching all files | ahead | no clear lead |
| `ingest()` against Tika in the mean, given the right file | ahead | no clear lead |
| `load()` against Xberg on PDF, searching all files | no clear lead | ahead |
| `load()` against PyMuPDF4LLM on PDF, searching all files | no clear lead | ahead |
| `ingest()` against Xberg on PDF, given the right file | no clear lead | ahead |
| `load()` against Xberg on Word, searching all files | ahead | no clear lead |
| `ingest()` against Docling on Word, searching all files | no clear lead | ahead |
| `load()` against Tika on Word, given the right file | ahead | no clear lead |
| `load()` against Xberg on Word, given the right file | ahead | no clear lead |
| `load()` against MarkItDown on Word, given the right file | ahead | no clear lead |
| `ingest()` against Docling on Word, given the right file | no clear lead | ahead |
| `load()` against MarkItDown on Excel, searching all files | ahead | no clear lead |
| `load()` against Docling on Excel, searching all files | no clear lead | ahead |
| `ingest()` against Xberg on Excel, searching all files | no clear lead | ahead |
| `load()` against MarkItDown on Excel, given the right file | ahead | no clear lead |
| `load()` against Docling on Excel, given the right file | no clear lead | ahead |
| `ingest()` against Docling on Excel, given the right file | no clear lead | ahead |
| `load()` against Tika on Excel with macros, searching all files | ahead | no clear lead |
| `load()` against Tika on Excel with macros, given the right file | ahead | no clear lead |

### How often each set was graded

Counted since the first version: set A 11 times, set B 11 times, set C 9 times, set D 7 times, set E 4 times and set F 3
times.

### Tika with macros on

[Rule 28](CONDITIONS-040.md): before it, Tika with macros on was asked 323 of the 454 questions on formulas and macros
given the right file, and all files were searched only for sets F, E and D, in a smaller index without their other new
files. Now it is asked every question both ways, and the search looks in every file as Tika reads it with macros on.
Before and now, with the difference to each call of DocTwill in points and its 95 % interval; above 0 is better for
DocTwill:

| Reader | Questions | Right file | All files | All files, set F | All files, set E | All files, set D | `ingest()` minus it, right file | `load()` minus it, right file |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Tika, macros on | 323 → 454 | 63.6 → 61.9 | none → 53.3 | 45.7 → 43.6 | 56.6 → 54.4 | 59.9 → 61.0 | −1.8 (−8.5 to +4.8) → +0.1 (−5.4 to +5.6) | −53.5 (−59.9 to −47.0) → −43.9 (−49.9 to −38.1) |
| Tika, plain text, macros on | 323 → 454 | 63.7 → 60.6 | none → 50.6 | 41.1 → 40.5 | 56.6 → 57.0 | 55.9 → 58.0 | −1.9 (−8.5 to +4.6) → +1.5 (−4.0 to +6.8) | −53.6 (−60.4 to −46.1) → −42.6 (−48.7 to −36.4) |

### The first search

Until the evening of 23 December the questions were asked with another search, which gave the model three short passages
([rule 21](CONDITIONS-040.md)). A fixed program alone graded those answers, and by [rule 26](CONDITIONS-040.md) its
numbers stand on no page any more. The rows are in [graded-0.4.0](../questions/graded-0.4.0).

### Twice the text for the model

A control of [rule 21](CONDITIONS-040.md), made before rule 26: the questions of set F with 16,000 characters for the
answering model in place of 8,000, from the same order of passages. It replaces no number. Accuracy with its 95 %
interval:

| Reader | Searching all files, 8,000 | Searching all files, 16,000 | Given the right file, 8,000 | Given the right file, 16,000 |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 86.1 (83.1 to 89.1) | 88.3 (85.3 to 91.1) | 87.3 (84.5 to 90.0) | 87.9 (85.1 to 90.5) |
| DocTwill `ingest()` | 87.2 (84.2 to 90.2) | 88.4 (85.5 to 91.2) | 87.1 (84.1 to 90.0) | 88.2 (85.3 to 90.9) |
| Tika 3.3.1 | 86.4 (83.3 to 89.5) | 87.8 (84.9 to 90.7) | 85.8 (82.9 to 88.8) | 87.9 (84.9 to 90.7) |
| Xberg | 83.4 (80.0 to 86.6) | 85.1 (81.9 to 88.2) | 84.2 (81.0 to 87.2) | 85.1 (81.9 to 88.1) |
| MarkItDown | 80.4 (76.7 to 84.0) | 82.2 (78.5 to 85.7) | 82.6 (79.1 to 86.0) | 84.3 (80.8 to 87.7) |
| Docling | 82.6 (79.1 to 86.0) | 84.4 (80.8 to 87.6) | 85.1 (81.9 to 88.2) | 86.1 (83.0 to 89.1) |

### The first search with and without rule 16

The first search alone, without a model, was run with and without [rule 16](CONDITIONS-040.md), which took marks of HTML
off the texts: for 1,256 questions of set A and 98,705 more on the benchmark files, nearly all of them made by a
program. For how many the first hit with the answer comes to another place among the first five, and in brackets, where
there are any, how many answers came into the first three hits and how many fell out:

| Reader | Set A, all files | Set A, right file | Made by a program, all files | Made by a program, right file |
| --- | ---: | ---: | ---: | ---: |
| DocTwill `load()` | 1 | 1 | 242 (47, 38) | 709 (147, 131) |
| DocTwill `ingest()` | 0 | 0 | 4 (3, 0) | 17 (16, 0) |
| Tika 3.3.1 | 0 | 0 | 0 | 0 |
| Xberg | 1 | 0 | 281 (53, 46) | 655 (111, 115) |
| MarkItDown | 0 | 0 | 21 (2, 4) | 13 (1, 2) |
| Docling | 0 | 0 | 1 | 1 |
| PyMuPDF4LLM | 0 | 0 | 1 | 0 |

The files of the numbers, by their SHA-256: before `bfb20e5959fccff26fe7042919e0337459d0ec52c27cb4c159041205be1bbf75`;
rule 24 `4fc735500c1d727e1ce2e7c9f8f6cf942ded215f222bee9e0b1166b07844209e`; now
`3a944b90e6a6be934c77b5af9e47442ccfe288c1d0088b4872f8470daa61fa61`.
