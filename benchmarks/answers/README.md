# Answers from each reader's text

Can a model answer a question from what a reader extracted, and cite the passage that holds the answer? This panel
asks that for six readers on the same natural questions, with the same search, the same budget and the same model.
The first panel ([`chunking/rag`](../chunking/rag/README.md): `blind.py`, `generate.py`, `grade.py`) has 97 questions
per engine, 79 of them on PDF files. It stays as it is. This panel is larger and sits beside it.

*Added on 24 December 2026:* this page describes the panel with its first search. For 0.4.0 the questions were asked
again with a newer one. Its programs are in [hybrid/](../hybrid/README.md), and three language models grade its answers
([three_graders.py](three_graders.py)). [Rules 21 to 23](../claims/CONDITIONS-040.md) say how, and
[questions/](../questions/README.md) has the commands.

## Questions

All natural questions in `qa/*/dev.jsonl`: drawings (`cad`), documents (`docs`), Office files (`office`), workbooks
(`sheets`) and macro workbooks (`xlsm`). Claude agents wrote them from the original files, in the way a person asks,
and a second agent answered each of them again without seeing the first answers. Claude agents also ran the checks
that removed or reworded some of them. No human wrote or checked them. They include questions whose answer is not in
the file. Development questions only: held-out questions and `verify` folders are refused. Only the final run, made by
the integrator with `--split all`, reads them.

## Arms

| Arm | Text | Passages |
|---|---|---|
| `tika`, `xberg`, `docling`, `markitdown`, `pymupdf4llm` | The recorded output of the frozen benchmark | The 256-word windows of the retrieval study and their recorded vectors |
| `doctwill` | The build under test (`text/` of a `read.py` run) | The same 256-word windows, encoded with the study's encoder |
| `doctwill-ingest` | The build's own `ingest()` packets (`rag.py ingest`) | Index text embedded with the same encoder; the packet text is what the model reads |

Two scopes: `global` searches every file of the split (the whole corpus in the final run), `known` searches only
the question's file. The model gets the first three passages, each cut at 1,600 characters, under the unchanged
system prompt of `blind.py`, at temperature 0 with at most 96 tokens and thinking off (`generate.py`). A request
holds the question and the passages, nothing else: no file name, reader or answer. Its id is a salted hash, and the
requests of all arms are shuffled together. If an arm finds no passage, nothing is sent and the question counts as
refused. PyMuPDF4LLM reads PDF files only, so it refuses every other file in the `known` scope.

**Without a document.** `panel.py OUT --natural ... --without-document` asks every question once with nothing but the
question (arm and scope `none`), under its own instruction: no file is attached, answer from what you know, in the
same short form, or 無法判定. What the model gets right there is known without a file. The page gives that share, and
the main table also without those questions. The unseen set (`qa/unseen`) gets a panel of its own, never pooled
with other questions.

## Grading, fixed before the first reply was graded

`grade.py` reads the reply as `answer, n`, with the numbers of the passages it rests on, or as 無法判定. Passage
numbers are taken off the end after a comma, semicolon, bar, full stop 。 or line break, in brackets, or after a word
such as "passage". After a plain space or an ASCII full stop they stay, because they may belong to the answer
(`Floor 3`, `No. 3`). The bar, 。 and the line break were added on 16 December 2026. Labelling showed replies that
ended in `| 1`, which the grader and the judge had read as part of the answer. This was before any reader was graded.

- **Correct:** the reply gives an accepted form of the answer, or says 無法判定 to a question without an answer.
  The rules for accepted forms, in order:
  - the same words;
  - the form's words standing together in the reply, without a cut through a code (`F20` does not stand in `F20-15D`);
  - every date of the form as the same calendar day, written in any form, with the form's numbers and other words;
  - every number of the form in the reply with a compatible unit, plus the form's other words. Numbers are
    compared as numbers, so `4271` = `4,271` and `33,200,000` = `33.2 million`. Units convert within their kind,
    so `9 in` = `228.6 mm`, but never across kinds. Imperial units written in Chinese (吋, 英寸, 呎, 英尺, 英里, 磅,
    加侖) were added on 16 December 2026. Labelling showed `12 吋` read as a bare number; this was before any reader
    was graded. 尺, 寸 and 碼 stay out, because they also name Chinese units of other sizes or other words.

  These rules also refuse a reply that contains a number, a date or, where the answer has one, a code that nothing
  explains, so a list of guesses never counts as correct. A form without numbers and dates allows other numbers.
- **Numbers with a unit.** When the question gives the answer's unit (field `unit`), the grader then checks the unit
  itself instead of trusting the accepted forms, which often hold the bare number:
  - value and unit right: correct. A value in another unit that converts to the answer (`60 in` for `5 ft`) is
    correct too.
  - value right, unit missing: its own column, for every reader alike. It counts only when the question names the
    unit (field `unit_in_question`; without it, the unit's words or another word for it in the question), when the
    unit only counts things (patients, 件: no measure, so a bare count is complete), or when the answer itself is
    written without a unit, because then the source gives none.
  - a wrong unit (`5 m` or `5 kg` for `5 ft`): wrong, even when an accepted form without a unit let it through.
  - a word that no table knows in the unit's place: counts as the value without its unit does, in the same column.
  - a unit where the answer has none (`5 km` for `5`): not counted by the rules, left to the judge.

  Known limits: scale words (million, 億) are left to the accepted forms, and a word that gives the sign (`baisse de
  10,6 %` for `-10,6 %`) is not read as one. The column "correct by the first rules" grades the same replies without
  this check. The check was added on 16 December 2026, before any reply was graded.
- **The last repairs** (16 December 2026, the last round, before any reader was graded). The first 240 labelled
  replies showed that the rules refused about one right reply in five. These general rules were added for every reader,
  each with near misses in `test_answers.py` that must stay wrong: a digit changed, a neighbouring row, the right
  number with the wrong unit, the sum instead of the part.
  - **The question's language.** Where the question's language writes a decimal comma (French, German, Spanish,
    Italian, Portuguese, Dutch), `-10,6 %` is -10.6 and `3 355` is 3355: a plain, no-break or narrow no-break space
    groups thousands, only before exactly three digits. A point groups three digits when a decimal comma or another
    group follows: `1.234,56` is 1234.56 and `1.234.567` is 1234567. `1.234` alone has two readings: a form of the
    answer settles which (a form `1234` or `1 234` makes it 1234, a form `1,234` makes it 1.234); with neither, it
    agrees only with the same writing, and `1,234` does not agree with it. The question decides, never the reply. In
    English `3 355` stays two numbers, `1,234` is 1234 and `1.234` is 1.234. In every language an apostrophe (`'` or
    `’`) between digits groups thousands, only before exactly three digits: `1'234` is 1234, while `5'10"` (feet and
    inches) and `12' 600` stay apart. Words drop separators and signs, so the rule of the same words now also asks for
    the same numbers: `1'234` is no answer for `1.234`, and `4.5 °C` none for `-4.5 °C`, which that rule let through
    before. The point and the apostrophe were added on 16 December 2026, before the second draw.
  - **Rounding.** A measure that shows decimals may be given with more digits that round to it (`2886.3856` for
    `2,886.39`), or with fewer, down to the digits of the answer itself and never fewer (`2886.386` when a form says
    `2886.3856` and the answer `2,886.39`). A finer accepted form must agree at the reply's digits: `54.34%` is no
    answer when a form says `54.35%`. A measure is a number written with a unit of the table, or a bare number when
    the question's unit is a measure. Whole numbers, counts and codes never round, and a rounded number keeps its unit.
  - **A sum shown before its result.** `66175 - 7163 = 59012` is read by the single number after the last `=`, when
    numbers joined by an operator stand before it.
  - **Several numbers.** A number that the question itself states may be left out of the reply when the form has words
    of its own and the reply has all of them, the 3 of `Q3` too: `Q3` for `Q3 2019` when the question names 2019. Not
    when the reply has a number that only the question explains (`13` for `12` when the question asks "12 or 13"),
    and never for a form of numbers alone.
  - **Another way to write the answer.** A form's single bare number of another value (`0.18` beside `18.00%`)
    counts when the reply gives it bare, and is a wrong unit with one (`0.18 %`). A form's single number needs the unit
    only when it is a value written with the unit, also without its scale (`5` beside `5 ft`, `464` beside `$464
    million`).
  - **Currencies.** Each currency is a unit of its own. `$`, "dollars", ¥ and 元 name a family of currencies and
    agree with each member: `US$ 5` is right for `$5`, `€5` and `A$5` are not. A currency sign or word in the question
    names the unit, unless the question's record (question, locator, evidence) shows two currencies with that sign, as
    a table with CAD and USD columns.
- **The third opening** (17 December 2026). There was to be none after the second. The rules were opened once
  more, for this reason: a checker who has seen no reader's result found by reading them that they called right replies
  wrong and wrong ones right, and no reply to a held-out question had been graded yet. The checker, who has no part in
  any reader, repaired them: first tests from made-up replies in nine languages, right ones and near misses
  (`test_faults.py`, `test_judge.py`), then the rules, then a commit. A sixth fault came the same day from the second
  reader of the unseen questions, who has seen no reader's result either, and was repaired in the same way in a second
  commit. Only after both were the stored replies to the development questions graded again. Nobody opens the rules
  after this; what is found later goes to the known limits. The faults:
  - **"in" after a number.** It is inches only at the end of a phrase, before a sign, or before a word that cannot follow
    the preposition (`23 in`, `23 in x 5 in`, `23 in wide`). In `£7.36 billion in 2033` and `574 in der Klinik` it is
    the preposition. "im", "en", "em" and "på" never were units.
  - **Codes as a whole.** The rules compared only some of the digits of a code, so `F21-15D` passed for `F20-15D` and `Q2
    2033` for `Q1 2033`. A code of letters and digits now has to stand in the reply as a whole; capitals, hyphens and
    spaces do not count, and `x` and `×` between numbers are the same sign. Digits that end in capitals (`4A`) are a
    code where an accepted form writes one. A number with two points or more (`17.204.36`) is read as a whole too, and
    numbers joined by x keep their order (`600x400`). A unit with a power is a unit of its own: `mm²` is neither `mm` nor
    `mm³`.
  - **A right date with a wrong other fact.** The right date alone was enough for any answer with a date. Now the rest
    is compared as in every other answer. `16.04.2033`, with points, is read as a date, the day first.
  - **Capitals.** `48 MM` was refused for 48 mm and `2,480 M2` for m². Capitals now make another unit only where they do
    so in fact: `Mm` is no mm, and `5 mW` no `5 MW`.
  - **The gate for an answer without digits.** It let every reply through to the judge, so `5 wards` could pass for
    "four". It now opens only when every number of the reply stands in an accepted form or in the question.
  - **The right number with a wrong unit.** The rules knew few units and passed over a word that they did not know, so
    `574 days` counted for `574 months`. Now, where the answer has a unit and the reply has another one in its place that a
    table knows, the reply is wrong. The tables in `grade.py` (from `_NAMED` on) hold the SI units with their prefixes,
    imperial units, currencies, times, rates (`km/h`, `mg/L`) and the words for persons and pieces, in symbols and in
    English, German, French, Spanish, Italian, Portuguese, Dutch, Swedish and Chinese words.
    - The same unit in other words stays right (`574 Monate`, `574 kilowatt-hours`, `574 mg per litre`), and so does
      another scale with the same amount where the first rules accept it (`0.574 t` for `574 kg`).
    - A word that no table knows makes no reply wrong, because it may be no unit at all. The value counts as without a
      unit, and the reply is listed: its `unit_check` in `graded.jsonl` is `unknown word`.
    - A unit where neither the answer nor one of its forms nor the question has one (`574 km` for `574`) may be a mistake
      or more knowledge. The rules do not count it (`added unit`), the judge may.
    - A scale that the reply leaves out (`$574` for `$574 million`) is a unit left out. `$574M` is the same as `$574
      million`.
  - **Smaller ones, from the same list.** A number in the place of another one of an accepted form makes the reply wrong
    (`the harbour board (575 members)` where a form says 574), also where a form without numbers stands in it. Long
    numbers are compared to the last digit. Three zeros behind a point or a comma (`57.000`) are thousands when a form of
    the answer settles it, else what the question's language makes of them, so `57` is no answer for `57,000`. Two kinds
    stay: half of an answer counts where an accepted form gives only that half, and an answer without its brackets is
    refused when a number stands in them, since code cannot tell whether that part was asked for.

  What code cannot tell without calling wrong replies right, or right ones wrong, is left to the judge: a code said in
  words (`erstes Quartal 2033`, `stage 3` for `S3`), letters written to the right number (`T12` for 12), a number behind
  the right name (`VESNA-7` for `VESNA`), a code beside the right one that is no other guess for it (`Q1, see table
  A3`), a right date whose other facts are in other words, and a unit that the answer does not have.

  Known limits, the same for every reader. **Right replies that the rules refuse and the gate keeps from the judge:** a
  number in words that no accepted form has (`seven` for 7), a decimal for a fraction (`3.5` for `3 1/2`), a date in
  another writing when its month is named in another language than English (`14.03.2033` for `14. März 2033`),
  `3/14/2033`, a year of the Republic of China for one of the common era, `17.45 Uhr`, `3h 45m`, a year that neither the
  answer nor the question names (`574 m in 2033`), another scale of a unit that only the new tables know (`0.574 MWh` for
  `574 kWh`), and a unit in letters that no table knows where the question does not name it (`574 MEUR`). **Wrong replies
  that the rules accept:** the numbers of a form in another order (`from 2033 to 2031`), a conversion within half a
  percent (`601 mm` for `60 cm`), two answers in words (`the harbour board or the town council`), a word that no table
  knows in the place of a unit that the question names (`57.4 patients` for `57.4 %`, `574 persons` for `574 joints`),
  and letters behind a bare number (`12A` for 12). The judge reads these too and may say otherwise. **Right replies that
  the gate keeps from the judge:** a passage number after a full stop or a list number before the text (three replies
  of the development panel, DocTwill, MarkItDown and Tika one each, which the judge called right before).
- **Questions that ask for what the drawing does not show** (field `needs`: a block name, a layer name, an attribute
  or object data) get rows of their own and stay out of every other row, the main numbers included.
- **Correct and cited:** also cites a passage from a right file that holds the answer: the question's file, or a file
  that its `same_answer_in` names because it gives the same answer (the same holds for the evidence given). "Holds" uses track
  `rag`'s rule: an answer form of four or more letters and digits, or a quoted piece of the source that contains a
  shorter one.
- **Wrong:** any other answer. **Refused:** 無法判定 to a question that has an answer, or nothing sent.
  **Invalid:** no usable reply from the server. Refusals are split in three, per reader: by the model with the passage
  that holds the answer among those given, by the model without it, and nothing sent because the search found no
  passage. Code decides all of them; no grader judges them. In the development panel of 16 December 2026, 3,280 of the
  5,102 replies sent for the questions that still count were refusals by the model (5,505 replies were sent in all).

`test_answers.py` checks these rules on invented replies, both right and wrong. Shares come with 95 percent
intervals from 2,000 bootstrap samples over files, because the questions of one file are not independent. DocTwill's
arms are compared with every other arm on the same questions, using an exact McNemar test and a paired bootstrap over
files. They are compared overall, per format, per question set, and for macro workbooks (XLSM) and drawings (DWG,
DXF) on their own.

## A second grader: TypeSafe

Answers are graded by fixed rules and by TypeSafe (`jev-1.14.0`), with labels by a Claude agent and no human.
DocTwill itself calls no model: the judge belongs to the benchmark only. It was decided on 16 December 2026,
before any reply was graded.

*Added on 24 December 2026:* this section tells what held until then. The answers to the second search of 0.4.0 are
graded by three language models, two of three decide, and the fixed rules stand beside them, by decisions of DocTwill's
owner of 23 and 24 December 2026 ([rule 22](../claims/CONDITIONS-040.md)). So three things below no longer hold: that
there is no third round, that a judge needs 95 percent to give the main number, and that a claim has to stand under the
fixed rules as well. It has to stand under each of the three models instead. How a reply is labelled stays.

- **What decides what.** Code decides refusals, questions without an answer, numbers, units, dates and whether the
  cited passage holds the answer: the judge cannot turn a wrong number or a wrong unit into a right one. The judge
  decides whether the reply says the same as the expected answer, in other words, another language, another order or
  with harmless extra words. A reply is right by the judge when code lets it through and the judge's probability of
  "same" reaches the threshold.
- **The question.** One Choice (`judge.py`, `QUESTION`): `same`, `part` (only a part of the expected answer),
  `several` (more than one candidate, or hedging) and `other`. Each option is described so that it stands alone. The
  wording was fixed after six invented replies, before the judge read any reply of the panel.
- **What is sent.** For one reply: the question, the expected answer with its accepted forms and unit, and the reply
  without its passage numbers. Nothing else: no passage, document text, file name or hash, reader, scope, project or
  person. Only questions whose file has a recorded public address are sent: the corpus manifest and the source lists
  under `benchmarks/` give one for 425 of the 437 development questions. The other 12 keep the rules alone. The same
  question and reply are asked once, for every reader that gave it. The key stays in the process on the Mac.
  Answers and probabilities stay in `$DOCTWILL_DATA/runs/bench/`, outside Git.
- **Proof before use.**
  - **Draw:** 240 replies drawn by chance, as evenly as possible over the four cells of the two verdicts (both
    right, both wrong, only the rules right, only the judge right at 0.5) and, within a cell, in turn over formats
    and languages.
  - **Labels:** a Claude agent labels them from the question, the expected answer and the reply alone. The sheet is
    shuffled and carries no verdict and no reader. The labels are written down before they are joined with the
    verdicts.
  - **Threshold:** chosen on one half of the labels, and every measure taken on the other half: agreement, wrongly
    accepted (a share of the wrong replies) and wrongly refused (a share of the right ones). Each is weighted back to
    the whole by cell, with 95% intervals, for the rules and the judge, overall and per reader.
  - **Second asking:** 100 of the 240 are asked a second time, and the report counts the changed verdicts.
  - **Two proofs, both kept.** The first proof (240 replies drawn on 16 December 2026) found the judge at 92.9 percent,
    under the bar, so the rules stayed the main number. Its labels showed faults in reading replies (passage numbers
    after a bar, 。 or a line break), in the unit list (imperial units written in Chinese) and in the rules (the last
    repairs above). The first two were repaired before that proof was finished, which is why it is kept twice: before
    and after the unit list. The last repairs came after it. The grader was then frozen in a commit, and `judge.py`
    records a hash of it at the draw: grade.py, the reading of words, the gate, the model and its question. A proof
    refuses to run when the grader changed after its draw. It was opened once more on 16 December 2026, for six
    faults that the checker of the sheets questions found by reading the rules against the questions (named in
    `benchmarks/claims/CONDITIONS.md`): tests on made-up replies first, then the repair, then frozen again. The second
    draw takes the replies as graded by that version. A third opening followed on 17 December 2026 (above), before any
    reply to a held-out question was graded. In the first proof the rules refused fewer right replies of
    Xberg than of all readers, so they favoured it: its share accepted by the rules less its share labelled right stood
    +0.2 to +15.2 points above that of all readers before the unit list was repaired, and -0.4 to +14.6 after (45
    replies, one interval for all readers together); no number is corrected for it.
  - **The second draw, the last.** Its pool is every reply the judge read in the final development panel, less every
    reply of the first draw: the same state as drawn or as read again, or the same question and reply. It draws by
    the same cells and strata, with seed `SEEDS[1]` (20261217), at most 240 replies; a smaller pool is drawn whole,
    and its intervals show what that costs. Another Claude agent labels it, not the author of the gate, from
    `blind.md` alone; the sample, the second asking and the proof stay beside it, outside the labeller's folder. The
    bar is the same. Whatever comes out is final: there is no third round.
- **Which number is the main one.** The judge gives the main number only if it agrees with the labels better than
  the rules do, on at least 95 percent, and no difference between readers is found for it. A difference is found when
  the judge's bias for a reader differs from its overall bias with 95 percent confidence for all readers together.
  The bias is the share accepted minus the share labelled right. "No difference found" is not "the same": a reader
  with few replies has a wide interval (PyMuPDF4LLM had 6 replies in the first proof, with an interval from -0.84 to
  0.18), so the proof shows the replies and the interval beside every reader. Otherwise the rules stay the main number and the
  judge is a second opinion. Both stand in the tables in any case. `differ.csv` lists the requests on which they
  differ.
- **A claim against another reader.** The claims page says that DocTwill answers more (or fewer) questions than a
  reader only where the paired interval on the same questions leaves out zero under the rules and also under the
  judge, whichever grader gives the main number. Where the two disagree it says "no difference shown"; without the
  judge's difference it claims nothing. It lists every proof with each reader's interval, per grader.
- **No change afterwards.** No threshold, wording or rule changes after the readers' scores are known. A fault found
  later is fixed for all readers, with both numbers shown.

**How a reply is labelled** (fixed before the first label):
- **Right:** the reply gives the expected answer. That means every part the question asks for and the same facts,
  in any words, language or order. Extra words or details are fine if they neither change the answer nor offer
  another one.
- **Numbers:** a number must equal the expected one; rounding to the precision of the expected answer, and a
  conversion to another unit of the same quantity, are fine.
- **Units:** a number needs its unit unless the question names the unit, the unit only counts things, or the
  expected answer has none.
- **Wrong:** anything else. That includes a reply with only a part of the answer, a reply with several candidates or
  a hedge, a wrong number or unit, and a needed unit left out.

## Makers

One maker can hold much of a lane. In the development questions OSHPD/HCAI made 12 of the 17 macro workbooks, and
Portland's Bureau of Environmental Services 11 of the 19 drawings. So wherever one maker made more than a fifth of a
group's files, the group's main number is the mean over makers: each maker counts once, its questions averaged
first. The plain share stands beside it, and so does the number of makers. The interval of the mean resamples makers.
Pairs add the mean difference over makers, with an exact sign-flip test up to 16 makers and a sampled one above. For
macro workbooks the mean over makers is always the number that counts. No claim about macro workbooks in general
rests on the plain share alone.

Every panel (development, held-out, unseen) is graded with one table of makers, the one that
`benchmarks/claims/makers.py` writes from the source records alone (round 5 of the review, 17 December
2026, before any held-out score): `$DOCTWILL_DATA/runs/bench/makers-all/makers.jsonl`, beside its record
`makers.json`. The grader runs only through `grade_frozen.py`, which refuses another table, a question about a file
that the table does not name, and a question that carries a `maker` key of its own that says otherwise; it says only
how many. `grade.py --makers TABLE...` takes JSON lines with `file` and `maker`, and a `maker` key on a question comes
first, so none may disagree. A group with a file of unknown maker gets no mean over makers, and `answers.md` says so;
with this table no file is without one. The table below, by reading the development questions, served the panels
graded before round 5 and is no longer used:
- the maker is the organisation the questions name;
- or it is the evident publisher of the form, data set or programme they name (an IRS form, a Tealbook of the Federal
  Reserve, California's hospital data of OSHPD/HCAI);
- a file whose maker is not named counts as a maker of its own.

The table lives beside the runs, as questions do (`$DOCTWILL_DATA/runs/bench/makers/dev.jsonl`). On 16 December
2026 the largest maker held these shares of each lane's development files:
- cad: 11 of 19 files, 6 makers;
- docs: 5 of 29, 22 makers;
- office: 4 of 39, 27 makers;
- sheets: 6 of 29, 22 makers;
- xlsm: 12 of 17, 5 makers.

The mean over makers is therefore the main number for cad, sheets, xlsm, macro workbooks and drawings. For the final
run the held-out files need makers too: a `maker` key on each held answer, or a table made by someone allowed to read
them.

## A second folder of files

Files that are not in the frozen corpus, such as `$DOCTWILL_DATA/fresh/`, are added as a second source folder.
It holds `files/<sha256>.<ext>` and `sources.jsonl`, one line per file with `file`, `format` and `maker`. Every reader
reads them with the settings of the timing run (`run.py text`). DocTwill's packets come from rag.py's own
`ingest_one` (`ingest.py`). The panel cuts and encodes them as the study cut the recorded text, and searches them
together with the corpus. Their questions (`qa/fresh/dev.jsonl`) form the lane `fresh`. The grader reports them in rows
of their own, `fresh macro workbooks` and `fresh drawings`, never mixed into the corpus's macro workbooks and drawings.
Their makers are in the one table of makers too (makers.py reads `fresh/sources.jsonl`).

## Commands

```sh
# from the repository. rag.py is not in this branch: take the one of the build, never commit it. WORK is any
# folder outside the repository; QA the folder of the questions; DOCTWILL_PYTHON a Python with the DocTwill build;
# TOOLS_PYTHON a Python with the scorers' packages. The development panel used f218ce7's (SHA-256 ab29622c...), as its build.json records.
RAG=$WORK/rag/benchmarks/loop/rag.py; mkdir -p "$(dirname $RAG)"; git show COMMIT:benchmarks/loop/rag.py > $RAG
$DOCTWILL_PYTHON -I $RAG ingest RUN_INGEST --jobs 4
$TOOLS_PYTHON -I benchmarks/answers/panel.py OUT --rag $RAG \
    --natural $QA/*/dev.jsonl --text $DOCTWILL_DATA/runs/merge-pdfrows/text \
    --ingest RUN_INGEST --cache CACHE
# once the model server runs, a script of the team's own sends OUT/tasks.jsonl to it and writes OUT/receipts.jsonl
# (it resumes where it stopped)
# then, on the Mac, with the question files as they are after the checkers, and the one table of makers
# (python -I benchmarks/claims/makers.py $DOCTWILL_DATA/runs/bench/makers-all writes it)
.venv/bin/python -I benchmarks/answers/grade_frozen.py OUT --natural $QA/*/dev.jsonl \
    --makers $DOCTWILL_DATA/runs/bench/makers-all/makers.jsonl
.venv/bin/python -I benchmarks/answers/grade_frozen.py --prove OUT --natural $QA/*/dev.jsonl \
    --makers $DOCTWILL_DATA/runs/bench/makers-all/makers.jsonl
```

With a second folder of files (FRESH = `$DOCTWILL_DATA/fresh`):

```sh
target/bench/envs/controller/bin/python -I benchmarks/speed/run.py text FRESH_TEXT --corpus FRESH --split dev \
    --envs target/bench/envs --home target/bench/home --docling-device cuda \
    --engines doctwill doctwill-ingest tika tika-macros xberg docling markitdown pymupdf4llm
$DOCTWILL_PYTHON -I benchmarks/answers/ingest.py FRESH_INGEST --corpus FRESH --split dev --rag $RAG
$TOOLS_PYTHON -I benchmarks/answers/panel.py OUT --rag $RAG \
    --natural $QA/*/dev.jsonl --text $DOCTWILL_DATA/runs/merge-pdfrows/text \
    --ingest RUN_INGEST --fresh FRESH --fresh-text FRESH_TEXT --fresh-ingest FRESH_INGEST --cache CACHE --reuse OLD
.venv/bin/python -I benchmarks/answers/grade_frozen.py OUT --natural $QA/*/dev.jsonl \
    --makers $DOCTWILL_DATA/runs/bench/makers-all/makers.jsonl
```

This path was run end to end on an NVIDIA DGX Spark with a synthetic folder of one DXF and one CSV and two
questions (a script outside the repository).
- **Reading:** every reader read both files with the timing settings, and PyMuPDF4LLM, which reads only PDF files,
  was given neither.
- **Retrieval:** the fresh windows and packets joined each arm's library. The known-file scope returned the fresh
  file's own passages, and the global scope ranked fresh files and corpus files together.
- **Timing:** the run warmed up on four files of the frozen corpus.

A new build can pass earlier panels with `--reuse OLD...`. Each request whose messages are identical to an earlier
request gets that request's receipt, and only the others are sent. At temperature 0 the server repeated 97 of 97
answers exactly. An answer that was cut off, or that differed between two earlier panels, is asked again. So a new
DocTwill build costs only its two arms. A question that a checker drops or rewrites costs only itself.

When grading with `--natural`, removed questions and questions now asked differently (another text or file) leave
their requests out, and the next build asks them again. Questions whose answers changed are graded with the new
answers. Fields that only grade (`unit_in_question`, `needs`, `maker`) are always read from the question files as
they are now. `changes.json` and `answers.md` count the questions and requests affected.

`grade.py` writes `graded.csv` (one row per request), `summary.csv` (every arm, scope and group, with intervals),
`pairs.csv` (paired tests) and `answers.md`.

The judge, on the Mac (the key stays there), then the grade with both graders:

```sh
J=$DOCTWILL_DATA/runs/bench  # judge-dev: answers; judge-labels: the first draw; judge-labels-2, judge-draw-2: the second
python3 -I benchmarks/answers/judge.py ask OUT --natural $QA/*/dev.jsonl --judge $J/judge-dev
python3 -I benchmarks/answers/judge.py draw OUT --natural $QA/*/dev.jsonl --judge $J/judge-dev \
    --labels $J/judge-labels-2 --sample $J/judge-draw-2/sample.jsonl --exclude $J/judge-labels/sample.jsonl
# another Claude agent labels judge-labels-2/blind.md into judge-labels-2/labels.jsonl
python3 -I benchmarks/answers/judge.py again OUT ... --labels $J/judge-labels-2 --sample $J/judge-draw-2/sample.jsonl
python3 -I benchmarks/answers/judge.py prove OUT ... --labels $J/judge-labels-2 --sample $J/judge-draw-2/sample.jsonl
.venv/bin/python -I benchmarks/answers/grade_frozen.py OUT --natural $QA/*/dev.jsonl \
    --makers $DOCTWILL_DATA/runs/bench/makers-all/makers.jsonl --judge JUDGE_COPY --proof JUDGE_COPY/proof.json
```
