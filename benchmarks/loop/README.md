# Regression loop for reader changes

Use this while changing a reader. It reads the frozen corpus with the installed build and compares every file with the recorded baseline and the five recorded competitors. Reading and scoring the development split takes about 25 seconds on a 16-core Mac. It needs the [local data](../local_data.py), which the repository does not distribute.

~~~sh
RUN=$(python -c "import sys; sys.path.insert(0, 'benchmarks'); import local_data; print(local_data.root())")/runs/my-change
maturin develop --release --locked
python -I benchmarks/loop/read.py "$RUN"
python -I benchmarks/loop/score.py "$RUN"
python -I benchmarks/loop/retrieve.py "$RUN"
python benchmarks/local_data.py view field target/field
python -I benchmarks/loop/links.py target/field/papers "$RUN/links.csv"
python -I benchmarks/loop/rag.py ingest "$RUN"
python -I benchmarks/loop/rag.py score "$RUN" --natural ../qa/*/dev.jsonl
~~~

| Step | Measures | Writes |
|---|---|---|
| [read.py](read.py) | Status and time of each file | `documents.csv`, `text/`, `run.json` |
| [score.py](score.py) | Words, numbers and order against independent text, Office relationships, journal rows and captions | `scores.jsonl`, `regressions.csv` |
| [retrieve.py](retrieve.py) | Fixed questions answered by the top five passages, in three scopes | `index/`, `retrieval.csv` |
| [links.py](links.py) | Table pairs joined across pages, true and false | One CSV |
| [rag.py](rag.py) `ingest` | What `doctwill.ingest()` gives an index: index text and evidence of every packet | `ingest/` |
| [rag.py](rag.py) `score` | The same flow searched in four scopes, hits in the first one, three and five embedded texts at 1,600 characters each, against every reader's windows on the same files, then the earlier rule by passage; vectors and index size per format. A unit's hit gives its excerpt; `--given own` gives its stretch alone, without the names, and `--given near` the passage around it; `--layers units+scope` embeds a passage's units and its scope layer | `rag/` |

`score.py`, `retrieve.py` and `rag.py score` need [these packages](../chunking/rag/requirements.txt) and no reader. `read.py`, `links.py` and `rag.py ingest` need the build under test.

For the final search, run `bash benchmarks/final/search.sh dev` after `extract.sh dev` with the same environment and `RIVALS` as `panels.sh`. It passes `--rival-text ENGINE=FOLDER ...` to `rag.py score` for all five readers. Give every input folder in order, repeating the engine for its shards and later readings. A status is required for each applicable file in the split, including failures. Only successful readings give windows. The original 256-word windows remain the evidence for both the plain and the punctuation-cleaned index. The summary and log identify the searched texts, and `identity.json` records the folders, hashes, questions and build. Without `--rival-text`, the scorer uses the study's recorded windows as before.

`retrieve.py` cuts every reader's text into the same 256-word windows. `rag.py` measures what a user runs instead: `ingest()` with its defaults, the index text of `records()` embedded with the same fixed encoder, and the packet text handed to the answer model. The main measure is the same for every reader: a hit is one embedded text, and each hit gives at most 1,600 characters, what [blind.py](../chunking/rag/blind.py) gives per passage. A question counts at k = 1, 3 and 5 when the answer stands in what the first k hits of the right file give, each hit judged alone; k = 3 is the budget of blind.py. A reader's hit is one of its windows, cut at 1,600 characters. With `--layers units` the search units of each passage (`packet.units`) are embedded instead of the index text, and a unit's hit gives what a user hands a model, the unit's `excerpt`: the names that its stretch needs (the heading above prose; the title, heading and column names above a row of a table), then its stretch, cut at 1,600 characters. `--given own` gives the stretch alone, the count before units had excerpts. `--given near` gives the 1,600 characters of the passage around the unit; it was the default before excerpts, so results scored earlier hold it and compare with `--given near` only, and a later hit in a passage that an earlier hit gave from gives only text that no earlier hit gave; result folders scored before the excerpt, without a `given` in their name, hold this rule. The earlier rule follows as a second block: the best vector ranks a passage, two units of one passage are one place, a hit at k needs the answer anywhere in one of the first k whole passages, and the budget gives the first three places 1,600 characters each. The scopes are the whole split, the whole split without XLSX and XLSM files and their questions (`no-xlsx`: workbooks hold most of the vectors, so this scope shows what the other formats gain), the files of the question's format, and the question's own file. PDF, DOCX, PPTX, XLSX and XLSM stand first. The readers keep their recorded windows and vectors, plain and cleaned of table punctuation, and meet the same distractors: only files of the split that `ingest` read. Pass `--cache` and `--rivals` folders to reuse encoded index text and the readers' results between runs, and `--baseline` to compare with an earlier run.

## Keep the held-out files unseen

The development split is every file whose SHA-256 name starts with `0` to `3`, about a quarter of the corpus. Diagnose, read files and tune rules there. Run `--split held` once the rules are frozen, and report both. A rule that only helps development files has learned those files.

An unmodified 0.1.1 build scores zero change in every row. Check that first when the environment is new, because a different encoder backend or package version can move results. `regressions.csv` lists each loss by file and dimension. Read the source document before accepting one. The reference can be wrong, and a higher score can come from output that is worse to read.

These scores repeat the published definitions and do not replace the [complete replay](../complete/README.md), which checks positions, types and citations that plain text cannot show.
