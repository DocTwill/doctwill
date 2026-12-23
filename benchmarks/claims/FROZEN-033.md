# Set F, frozen on 23 December 2026 at 01:44 Taipei, before the code of DocTwill 0.3.3 is final

The measurement of DocTwill 0.3.3 uses a sixth set of questions, set F, that is blind for that version. Its hashes are
published here, before 0.3.3's code is final: they fix the set, and any later copy of it can be checked against them. It is
graded only after 0.3.3 is released. The rules stand in [CONDITIONS-033.md](CONDITIONS-033.md).

Two AI sessions that have not worked on the reader wrote it, each checking the other's part blind. Nobody who changes
DocTwill's code sees a question, an answer, a file name or a score of it before its first grading, and its files are left
out of the development work by their SHA-256.

The set: 1,000 questions (500 on 200 files in each of its two parts), a block of 120 questions on the program of macro
workbooks (22 and 23 workbooks) and a block of 98 questions on merged cells (51 on 32 files and 47 on 21), 1,218 in all. The
files come from the closed half, the next ones in the same fixed order: ranks 271 to 360 of PDF, DOCX, PPTX, XLSX and XLSM,
ranks 91 to 120 of DOC, XLS, PPT, DWG and DXF. By SHA-256, none of them is a file of an earlier set. Each part was answered
blind by the other author: 608 of 611 and 606 of 607 the same at once. In the check eight questions were dropped, and a new
question took the place of each.

The SHA-256 of the frozen files, which stay closed:

```
7e598c0c5dab93986926c7d067750a5002b249e6fc1346bf77e3c8c6afb7286a  qa/new4/a/held.questions.jsonl
e4e10aeba2448cd053a3cdfeccdce2735a6759497cb57649a20a4fe8da991d29  qa/new4/a/held.answers.jsonl
3c60a3f7f6134049105b85d8b072edc19c482c74503c7eb8196cd0a754fc8144  qa/new4/a/program.questions.jsonl
f81161a5a1c770683079379fbc4a17c48d825ccc03f659bb0fa250099adfbcd7  qa/new4/a/program.answers.jsonl
518bdbcf17c1f7d9a8637c4ae36a6149881237ebdd84cf67b2072313f218e787  qa/new4/a/merged.questions.jsonl
009abb14042675bc524b3864fe9e79748f85bb1d3b12e1a55b0a19c34591bd20  qa/new4/a/merged.answers.jsonl
a1a2dddab87f8c45f77ab75fef892ee9c7cc4b845d8ae757b6c836006d02c848  qa/new4/a/merged.levels.jsonl
47b00c1c580f7f09910eedc4426568032aa707a3af3a422dad8cc38b06a7aa88  qa/new4/a/skipped.jsonl
a9fb8d5aa3677e958a1f2f8eaf64c615d4f59c6c35ac8e8041316e665443b9b3  qa/new4/b/held.questions.jsonl
3bc69c04a8f0d7ce5ea18656f30c2a2469856dd62cdda5323f6e51a47a2670fb  qa/new4/b/held.answers.jsonl
79082848af2853c54d6bf35d51ab2dad2b0bcc273bcb4578d5244c0b02dd360c  qa/new4/b/program.questions.jsonl
1eb778f2ec2fcc2290001dcc7d14549a712c12767a1a777f12817dca33481b6c  qa/new4/b/program.answers.jsonl
3b8293f5d60f10fa6daa83526ef6c2fb2be42367954df45f2f8885440290fe35  qa/new4/b/merged.questions.jsonl
9750e55c1b259402ec6351872e4639df3e1e224d3aeb3e06da79c3d7602f04f3  qa/new4/b/merged.answers.jsonl
edc842004d33746345e321c122792c20d85c5cdd8172dd7189f24e707cb9df52  qa/new4/b/merged.levels.jsonl
4c996e16ae6261e78c67bfba31d4edd220383bd96be3f7d5ceb50d43657e6a3e  qa/new4/b/skipped.jsonl
```

All of them together, with the notes of the check, in one tarball: SHA-256
`74cbe90f333b2d3d931ab51659bf88e40562a85bc217b197c1c711bc31d5ce55`. The list of the set's 600 source files: SHA-256
`07fdf6a5c397bba8569a75a9721e70e1e20bc1cf7c4e785d72f01b512e975ac2`.
