# Set E, frozen on 21 December 2026 at 19:27 Taipei, before the code of DocTwill 0.3.2 is final

The benchmark report of DocTwill 0.3.2 will use a fifth set of questions, set E, that is blind for that version. Its
hashes are published here, before 0.3.2's code is final: they fix the set, and any later copy of it can be checked
against them. It is graded only after 0.3.2 is released. The rules of that measurement will stand in CONDITIONS-032.md
before any score.

Two AI sessions that have not worked on the reader wrote it, each checking the other's part blind. Nobody who changes
DocTwill's code sees a question, an answer, a file name or a score of it before its first grading, and its files are
left out of the development work by their SHA-256.

The set: 1,000 questions (500 on 196 files, 500 on 200 files) and a block of 120 questions on the program of macro
workbooks (26 and 24 workbooks), 1,120 in all. The files come from the closed half, the next files in the same fixed
order (benchmarks/harvest/draw.py: ranks 181 to 270 of PDF, DOCX, PPTX, XLSX and XLSM, ranks 61 to 90 of DOC, XLS, PPT,
DWG and DXF). By SHA-256, none of them is a file of an earlier set. Each part was answered blind by the other author:
555 and 552 of 560 the same at once. No question was dropped in the check.

The SHA-256 of the frozen files, which stay closed:

```
d8164c7baff67897afeb9ec8d6bce7bbe9853af14205d86030139e8bd1206dbc  qa/new3/a/held.questions.jsonl
15db3cb0280e39ee8b80aa68e65ee1c16f7c10a3367375132251a6affad5da9b  qa/new3/a/held.answers.jsonl
192232b3805b317f1b72ead1f2bea40242d557cf6fc94871701c8bc9ead8eb5d  qa/new3/a/program.questions.jsonl
a21060187e2106a7dce5d3ec3d99b584558fe45335645e0c7088cd79a6e0a2e0  qa/new3/a/program.answers.jsonl
e67690a536ea758e97b5b223b5ebdc0faff76af1f293f5f65e906099132c946c  qa/new3/a/skipped.jsonl
fcd24ffe72b664e4f9c3155b4826e7e629fae7c0ce19e4365d08869748607c4d  qa/new3/b/held.questions.jsonl
93820160442c1421ad8aecafc8c69eb870d68b2ee3ab531506c77d24f0dd8e58  qa/new3/b/held.answers.jsonl
5faf77c0f4928fb97f32e5afe8b83e9c7219ecfdfc4b5c77194fd03baa64f5cf  qa/new3/b/program.questions.jsonl
02e49b481a904fb157974899ee94b3421d59db1aa64499e9f863f99836636abf  qa/new3/b/program.answers.jsonl
6719f39347067525f6355d88d404f67080c2dea6610c422553a68a2bacc1db51  qa/new3/b/skipped.jsonl
```

All of them together in one tarball: SHA-256 `86317cafd6c1debc07da0b43458c338d60e57057508a08dd907cf9067689f3a9`.
The list of the set's 600 source files: SHA-256 `deb2fd0dfa78bed2388ce7fc2627df5136ab8d907622631c4b64e271c51c452d`.

*Added on 22 December 2026, 19:17, before any answer of set E was graded:* six of the 1,120 questions, all on one file, are
left out when the answers are graded, for every reader alike, because a session that later changed the reader had seen the
name of that file. The files above stay as they are. The entry in rule 4 of [CONDITIONS-032.md](CONDITIONS-032.md) says
more.

*Added on 22 December 2026, 19:47:* benchmarks/harvest/draw.py is not in the published repository; its rule stands in
rule 4 of [CONDITIONS-032.md](CONDITIONS-032.md).
