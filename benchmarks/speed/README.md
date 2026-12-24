# Speed on every file

This folder times DocTwill and five other readers on **every file of the 6,605-file benchmark corpus**, not on a
sample. Every failure stays in the count. The other readers are Apache Tika 4.3.0, Xberg 1.5.5, Docling 2.159.0,
MarkItDown 0.1.10 and PyMuPDF4LLM 2.2 (PDF only). Each engine gets the settings its makers recommend. Losses are
reported next to wins. Run the same commands again to repeat the measurement.

The page that timed 100 files on 15 December 2026 is kept as a [record](../engines/README.md). It makes no claim.

## What is measured

- **One engine at a time, one file per call.** Each engine runs in its own warm Python process with no network.
  macOS cuts the network with `sandbox-exec`; Linux runs the process in a new network namespace made by
  bubblewrap. OCR is off. Each call has a deadline of 300 s. A call that passes it counts as a timeout at 300 s, and
  the next file gets a fresh process. A process that crashes or holds more than 32 GiB is handled the same way.
- **The timer starts when the engine gets the path and stops when the Markdown string is complete.** Start-up
  (imports, models, the JVM) is timed separately. So are four warm-up files, PDF, DOCX, XLSX and PPTX, which no
  corpus holds: the run writes five pages of text, a sheet with formulas and three slides as flat ODF documents and
  has LibreOffice turn them into the four files (in `OUT/warmup`, with their SHA-256 in `plan.json`). A warm-up file
  that is a corpus file is refused.
- **Per file:** wall time, CPU time of all threads and of the processes that the call starts (Docling starts
  LibreOffice), status (`ok`, `empty`, `error`, `timeout`, `crash`, `memory`), the SHA-256 of the text and the peak
  memory of the call: the worker's own peak by the kernel's counter, plus the highest resident size of the processes
  that the call starts, which run.py samples every 10 ms from outside, so that no sampler runs inside a timed call.
  Those are the processes below the worker's own pid, which its ready line gives (`worker_pid`; `started_pid` is the
  process that run.py started, bubblewrap on Linux). The limit of memory counts the whole tree from `started_pid`.
  The two peaks need not fall at the same moment, so their sum is an upper limit. Until 17 December 2026 the
  processes were counted below `started_pid`, so on Linux, where bubblewrap stands above the worker, the worker was
  counted twice. Then a program that a call started counted, between its start and its own program, every page
  that it still shared with the worker (the third review saw it in 110 of 2,000 calls that start `/bin/true`). Now a
  process below the worker that still runs the worker's own program (a fork) counts only its private pages
  (`Private_Clean` and `Private_Dirty` of `/proc/PID/smaps_rollup`); any other counts its resident size, as a
  program of its own shares only libraries with the worker, and `smaps_rollup` walks every page (on the NVIDIA DGX Spark below, 3 ms at
  0.2 GiB, 38 ms at 1 GiB, 155 ms at 4 GiB, too slow to read for every child every 10 ms). A child started by
  `vfork` (Python's `subprocess` on Linux) shares the very map of the process that started it until it runs its own
  program, so its `smaps_rollup` is the worker's: a process whose `/proc/PID/statm` equals that of the process that
  started it counts nothing, in the peak and in the limit (17 December 2026; a worker of 400 MiB that starts
  `/bin/true` in each of 2,000 calls is the test). Every memory number of a Linux run whose `plan.json` does not name
  this rule (`memory_version` 3) is void, and report.py and the page show none of it. Memory on the graphics card is given
  apart: Docling's peak through `torch.cuda`. On macOS that peak is the physical footprint, which the
  kernel resets before each call, together with retired instructions and cycles. On Linux it is the resident set
  high-water mark, reset through `/proc/self/clear_refs`. Instruction counts are not available on Linux, because
  perf events are closed to users there.
- **Per engine and pass:** start-up time, peak memory, restarts, and the load on the machine once a second before
  and during the pass.
- **Passes.** Each engine whose first pass took under an hour gets three passes; the others get one. The hour is
  the longer of the pass's wall time without pauses and its time in calls from the journal, which a stop and a
  continuation do not shorten. The engine
  order changes between passes (forward, reversed, rotated). The file order is a seeded shuffle, the same for every
  engine within a pass and different between passes. Each pass first reads every input once, so every engine
  starts with the same warm file cache.
- **A quiet machine.** The run refuses to start while other processes use more than `--busy` cores (default 1) or
  while less than `--min-free-gib` (default 8) is free. It pauses before the next file while the machine is busy.
  A file timed while other work ran is timed again at the end of its pass, up to `--retries` times. A file that is
  still disturbed after that is marked in the report. Foreign load is the machine's busy CPU time minus the CPU time
  of the controller and every process below it. Each process is counted separately, so a worker that exits takes
  none of its time out of the sum. The load is sampled once a second, and a sample covers the second before it: a
  call is judged by the samples from its start to the first one that ends after it, so the run writes each record
  once that sample has come, and a burst that starts during a short call is seen.
- **Stop and continue.** Press Ctrl-C or send SIGTERM, and the workers stop with the run. The same command
  continues where it stopped. A lock refuses a second run on the same folder.

## Engines and settings

| Engine | Call | Settings and why |
|---|---|---|
| DocTwill | `Loader().load(path).content` | Native reader only. `ingest()` is timed as a separate line, `doctwill-ingest`, which gives every passage text. PDFs of two or more pages and larger Office files are read on up to four threads, the caller's among them and never more than the cores (`pdf_ahead.rs`, `threads.rs` and `digest.rs` in `crates/parsers/src`); every other file on one thread. |
| Tika 4.3.0 | `AutoDetectParser`, made by `TikaLoader`, in one JVM through JPype ([tika4.py](../engines/tika4.py)). `tika` gives the default of Tika 4, Markdown (`ToMarkdownContentHandler`), `tika-text` the plain text (`BodyContentHandler`), each in a run of its own | OCR off (no text recognizer; the pages of a PDF give the text they hold), every other setting the default of the library. JVM defaults. Apache's program zip, pinned by its SHA-256, runs on a complete Temurin 25.0.5.1 runtime, because the runtime that ships with jdk4py lacks `jdk.charsets` and cannot open Word files in Big5 and other extended character sets. Parsing runs on the calling thread; the JVM adds its own threads (garbage collector, compiler), as by default. |
| Xberg 1.5.5 | `extract(uri)`, Markdown output | OCR off, cache off. Default thread budget, `min(cores, 8)`. |
| Docling 2.159.0 | `DocumentConverter.convert(path)`, `export_to_markdown()` | Standard PDF pipeline, Heron layout model, accurate TableFormer, OCR off. Threads = physical cores (4 on the AWS `m7i.2xlarge` machines, which have 4 physical cores / 8 SMT vCPUs; the Macs and the Grace machine have no SMT, matching Docling's recommendation and default of 4). Device: CPU or GPU, whichever `run.py device` found faster on 50 development PDFs. With `odfdo` for OpenDocument and LibreOffice on the PATH for DOC, PPT, PPS, XLS and RTF, both of which it needs and does not install. |
| MarkItDown 0.1.10 | `MarkItDown(enable_plugins=False).convert_local(path)` | Local conversion, no plug-ins. The pinned `exiftool` beside it (`setup.sh`), with which it writes a picture's metadata. Threads as installed: MarkItDown starts its own pool of threads, which sets its affinity to all cores, so its wall time, processor time and threads are as installed. |
| PyMuPDF4LLM 2.2 | `to_markdown(path, use_ocr=False)` | PDF only. Run as a program, as installed. Threads: library default, no setting. |

A file counts as read (`ok`) only if its text still has a letter or digit once every reader's placeholders for a
picture are removed: comments (Docling's `<!-- image -->`), image links and DocTwill's `[Image W × H]`. A picture's
metadata alone, the fields that MarkItDown writes with exiftool, is `empty` too. The page of claims counts files that
give text with the same function (`has_text` in `worker.py`).

`folder` also times each engine's own interface for many files once, over the whole corpus folder:
`Loader.batch(folder, workers=4)` for DocTwill, `DocumentConverter.convert_all` for Docling and `extract_batch` for
Xberg. That of Tika 4 has not been tried, so a folder run leaves Tika out. MarkItDown has no such interface; PyMuPDF4LLM 2.2 ships `convert_batch()` (`batch_converter.py`), which is not wired into `folder` here (PDF-only). Docling's `convert_all` stops
the whole folder at the first file whose optional backend is missing or fails. So it is called once per file type,
with one converter; a backend that fails then fails only the files of its own type, as it does when files are read
one by one. Every worker has the programs that its formats need: `odfdo` and LibreOffice for Docling, `exiftool`
for MarkItDown, the full Java runtime for Tika (`setup.sh`).

## The run on all public files (23 December 2026)

Time and memory of DocTwill 0.4.0 and the other readers on all 104,049 public files, by rule 13 of
[CONDITIONS-040.md](../claims/CONDITIONS-040.md). Tika was version 3.3.1 in this run; [the second
run](#the-second-run-tika-430-24-december-2026) says how 4.3.0 took its place. `run.py` is the program that measured,
and so is `worker.py`, but that it reads Tika with version 4 now. The rest of this page describes the older way: one
process reads files of all formats after four made-up warm-up files. What is new here:

- **Blocks.** [cut.py](cut.py) cut the files of each format, in the order of a hash, into blocks of about 250, 424 in
  all. One machine reads a block with every reader that takes the format, one after the other, each in a new process,
  each file once. The order of the readers is turned by one place from block to block and reversed after each full turn.
  Times are only compared within a block.
- **The release before.** DocTwill 0.3.2 was timed in the same blocks, from its published wheel in an environment of its
  own (`doctwill-before` and `doctwill-ingest-before`), directly beside 0.4.0. It is there for the changelog and stands
  in no table.
- **The wheel of 0.4.0.** The wheel that was timed came from a trial run of the release workflow, so that the run could
  begin before the release. PyPI's wheel holds the same Python files and the same 13,038,928 instructions of compiled
  code; only the time of the build in it is another.
- **Warm-up.** Every process first reads up to 200 files of the same format, for at most 60 seconds (`--warm-seconds`).
  They are the same files in the same order for every reader. None of them is in the block, and no time of them counts.
  At the head of each list stands a file of middling size, so that the time to the first document is that of a typical
  file; for PDF it has 137 KB and 7 pages.
- **Not given again.** A file that another reader or 0.3.2 did not finish in the reading of all files, whose failures
  the results page counts, is not given to it again (`skip` in the block's list of files). 0.4.0 got every file. The
  limit is 300 seconds a file.
- **Machines.** 116 rented AWS `m7i.2xlarge` (8 vCPU on 4 cores, 32 GiB, no graphics card) in Tokyo, one file at a time.
  A block that was interrupted was read again whole on another machine.
- **Threads.** Every reader runs in one process with its own default. DocTwill reads PDFs of two or more pages and
  larger Office files on up to 4 threads and every other file on one. Docling gets 4, which is its own default and, as
  one for each physical core, its own recommendation; it starts LibreOffice for DOC, PPT and XLS. Xberg takes up to 8.
  Tika parses on one thread, beside the threads of its Java runtime. MarkItDown and PyMuPDF4LLM run models in ONNX
  Runtime, which by itself takes one thread for each physical core and model. On the 25,306 PDFs from which all got
  text, this many of the 8 hardware threads were busy on average: `load()` 2.3, `ingest()` 2.1, Tika 1.9 for its
  Markdown and 1.8 for its plain text (both in the second run), Xberg 1.3, MarkItDown 2.1, Docling 2.8, PyMuPDF4LLM 6.5.
- **Numbers.** [evaluate.py](evaluate.py) compares two readers over the files from which both got text, and draws the
  blocks again 10,000 times for the interval that holds the middle 95 % of the ratios.

```sh
$P -I benchmarks/speed/run.py files $O-block --corpus BLOCK --warmup-corpus WARM_FILES_OF_THE_FORMAT --warm-seconds 60 \
   --envs target/bench/envs --home target/bench/home --engines READERS_IN_THE_ORDER_OF_THE_BLOCK --passes 1 \
   --docling-device cpu --memory-gib 26 --min-free-gib 2 --probe 5 --wait-quiet --settle 10
```

**Rows.** [results/all-files-0.4.0](results/all-files-0.4.0) (15 MB) holds one row for each file and reader: the block,
a running number, the half, the reader, how it ended, milliseconds, processor time, memory and characters. `attempt` is
2 for the 2 times that were taken again because other work ran on the machine, and `disturbed` would mark a time taken
beside other work; none is left. Beside them stand the blocks and the processes. The files have no names there, so that
nobody can tell from the rows which files belong to the closed half. With numpy, this makes every ratio, interval, time
and memory number of the results page from them; `--before` gives the numbers of 0.3.2 in the same run:

```sh
python benchmarks/speed/evaluate.py numbers benchmarks/speed/results/all-files-0.4.0 \
   --tika benchmarks/speed/results/tika-4.3.0 --out numbers.json
```

[results/tika-4.3.0](results/tika-4.3.0) holds the rows of the second run, which the next section describes; a file has
the same block and number in both folders. Without `--tika` the command gives the numbers as they were with Tika 3.3.1.

The rows of the run of 22 December 2026, for DocTwill 0.3.2, are in [results/all-files-0.3.2](results/all-files-0.3.2);
`cut.py` takes from there how long each block took.

## The second run: Tika 4.3.0 (24 December 2026)

Tika 4.3.0 took the place of 3.3.1 by rule 24 of [CONDITIONS-040.md](../claims/CONDITIONS-040.md). We had published the
run above with Tika 3.3.1, although 4.3.0 was out. So `load()`, `ingest()` and Tika 4.3.0 read every block again, one
after the other, on 49 machines of the same type, with the same timer, limits, warm-up files and order; DocTwill came
from the same package. Tika was read twice, for its default Markdown (`tika`) and for its plain text (`tika-text`), side
by side, the one in front in one block and the other in the next.

- **Files.** 103,831 of the 104,049. The others are 218 public files that our lists leave out because they hold private
  data of people, have an address that names a person or holds a key, or are spam or copied books. This run did not read
  them. The first one did, and its rows still hold them, but no time and no memory counts them any more, for any reader.
- **Ratios** of Tika to DocTwill are counted within the second run. On the five formats Tika's Markdown took 3.22 (3.11
  to 3.34) times as long as `load()` and 1.74 (1.69 to 1.80) times as long as `ingest()`; its plain text 2.86 (2.76 to
  2.96) and 1.54 (1.50 to 1.59) times.
- **Seconds side by side.** In a table of all readers the seconds of Tika stand on the scale of the first run: for each
  block, times the seconds that `load()` took for it in the first run, over those that it took in the second. The factor
  lies between 0.88 and 1.14 for nine blocks of ten. The sums as measured are `seconds_measured` in the output.
- **The check.** On the same files of the five formats `load()` took 0.992 times as long as in the first run (0.982 to
  1.002), and `ingest()` 0.995 times (0.985 to 1.005). On 7 of 22 lines of format and call the difference is larger than
  chance between blocks gives: XLSX `load()` 0.977 and `ingest()` 0.977; DWG `load()` 1.039 and `ingest()` 1.042; DXF
  `load()` 1.037 and `ingest()` 1.052; PPT `ingest()` 1.035. The cause is the speed of the machines and not the program:
  both calls move together in a block (correlation 0.95), processor time moves as the time on the clock does (0.997),
  every text is the same byte for byte, and the median of the memory differs by 7 MiB at most. Machines of one type
  differ by about 5 %. The reader before, the zone, the age of a machine and the number of our machines at work explain
  almost nothing, and why the blocks of one format move together is open. Between 22 and 23 December the same release
  moved as much. The ratios are not touched, because one machine reads a block with every reader.
- **Not given again.** Tika 4.3.0 got every file, as 0.4.0 did. The other readers were not given what they had not
  finished in the reading of all files, so the numbers of files over 300 seconds are not comparable.

## The third run: DocTwill 0.5.0 beside 0.4.0 (25 December 2026)

DocTwill 0.5.0 was measured alone, by [rule 29](../claims/CONDITIONS-050.md). `load()` and `ingest()` of 0.5.0, from
PyPI's wheel, and of 0.4.0, from the package of the first run, read all 424 blocks again on 32 machines of the same
type, the two versions side by side and in turn first and second. Tika 4.3.0 read 88 of the blocks by its Markdown, as
a control.

**One control missed its limit, so no time of 0.5.0 stands beside another reader.** The seconds of 0.4.0 had to come
within 3 % of those of the first run over the five formats, and within 7 % on each format. Over the five they did,
0.996 times for `load()` and 0.999 times for `ingest()`, and on the blocks of Tika its ratio to `load()` was 1.002
times that of the second run. But on DWG `ingest()` took 1.073 times as long. The rule was written before the run and
says what follows: every table of all readers keeps the times and the memory of 0.4.0, and only the ratio of 0.5.0 to
0.4.0 is given. No block was read again. Why DWG moved is open: 16 of its 19 blocks were the first of a machine, a
minute after its start, but blocks of XLSM in the same place were not slower.

Seconds of 0.5.0 over those of 0.4.0, on the files from which both got text. Over 1 is slower:

| Format | Files | `load()` | `ingest()` |
|---|---|---|---|
| **the five formats** | 77,757 | 1.012 (1.010 to 1.013) | 1.000 (0.998 to 1.003) |
| PDF | 26,404 | 1.000 (0.998 to 1.001) | 0.999 (0.997 to 1.000) |
| DOCX | 19,858 | 1.008 (1.005 to 1.011) | 1.004 (1.002 to 1.006) |
| PPTX | 9,172 | 1.012 (1.009 to 1.015) | 1.004 (1.000 to 1.007) |
| XLSX | 14,962 | 1.014 (1.010 to 1.018) | 1.023 (1.014 to 1.034) |
| XLSM | 7,361 | 1.059 (1.053 to 1.067) | 0.981 (0.977 to 0.984) |
| DOC | 4,993 | 1.000 (0.995 to 1.005) | 0.997 (0.989 to 1.006) |
| XLS | 4,924 | 1.048 (1.039 to 1.056) | 1.171 (1.138 to 1.206) |
| PPT | 2,989 | 1.005 (1.001 to 1.010) | 1.011 (1.000 to 1.024) |
| DWG | 4,466 | 0.997 (0.991 to 1.001) | 1.001 (0.988 to 1.011) |
| DXF | 4,789 | 1.001 (0.997 to 1.005) | 0.998 (0.991 to 1.005) |

- **`ingest()` on XLS** is slower through the formulas that it now reads and explains: the 1,849 files whose text got
  longer bring 99 % of the difference, the other 3,144 take 1.004 times as long.
- **`load()` on XLSM** is slower because 0.5.0 counts the macros that its text leaves out, on every read, to say so in
  a note. The middle file takes 6.7 milliseconds where it was 5.7. The 827 files without a macro project take as long
  as before; on the others the difference grows by 3 milliseconds for each MB of the project.
- **Memory** is about the same. For the middle XLSX file `ingest()` needs 398 MiB, where it was 447.

**Rows.** [results/0.5.0-beside-0.4.0](results/0.5.0-beside-0.4.0) (7 MB) has the form of the other folders, and a
file has the same block and number. `doctwill` and `doctwill-ingest` are 0.5.0, `doctwill-before` and
`doctwill-ingest-before` 0.4.0:

```sh
python benchmarks/speed/evaluate.py numbers benchmarks/speed/results/0.5.0-beside-0.4.0 --out numbers.json
```

The pairs `doctwill|doctwill-before` and `doctwill-ingest|doctwill-ingest-before` hold the seconds of 0.4.0 over those
of 0.5.0, so the values above are one divided by them.

## Comparing engines

`report.py` compares two engines only over the files that **both** read. For each pair, each format and in total it
gives the summed time, the median time per file, and the share of files on which each engine is quicker. Beside
that it gives each engine's time over all the files it was given: an error or an empty answer at its own time, and a
timeout, a lack of memory or a crash at the deadline, since the worker was killed or ended before it answered. Per engine it lists files read, empty, failed, timed out and unstable (a file whose
passes ended differently, which is not read), so that they add up to the files given; CPU time, instructions (macOS),
peak memory, start-up and foreign load; and the time of each pass over the files that every pass read, with the
spread between passes. A pass that did not time every file of the plan stops the report (`--partial` reports it all
the same, and the page of claims takes no time from such a report). Where an engine's text matches the recorded output of
the frozen benchmark, the report says so per engine.

Times from different machines are never mixed. Since 16 December 2026 measurements are made off the laptop, so
the trial runs below were made on an NVIDIA DGX Spark ( 10 Cortex-X925 and 10 Cortex-A725 cores, 121 GiB, Linux
6.17, aarch64). The harness also runs on macOS unchanged.

## Trial on the NVIDIA DGX Spark, 16 December 2026

The harness was proven on 66 development files, two per format, with one pass of every line. Docling's device
check ran on 20 PDFs. The run folders of the trial and of Docling's folder run after the fix above are
under `$DOCTWILL_DATA/runs/bench/`. Other workers used 12 to 19 cores of the machine throughout. The trial
therefore ran with `--busy 99`, and its times prove the harness and size the full run. They are not a measurement and
nothing is claimed from them.

- **Same text as recorded.** Every competitor's text equals the frozen benchmark's recorded output on every file
  both read: Tika 45 of 45, Xberg 45 of 45, MarkItDown 33 of 33, Docling 21 of 21, PyMuPDF4LLM 2 of 2. DocTwill's
  timing worker gives the same text as `read.py` of the same commit on all 65 files it read.
- **Docling's device.** CUDA read the 20 PDFs in 66.7 s, CPU in 1,977.8 s (18 and 17 read). The two gave the same
  text on 14 files. The full run uses the device that `run.py device` finds faster.
- **Folder interfaces.** Over the same 66 files: DocTwill 3.9 s, Xberg 2.9 s, Tika 5.5 s, Docling 125.3 s, each with
  the same statuses as its per-file run.
- **Fixed by the trial.** Docling's folder run stopped at the first OpenDocument file (see above). An earlier trial
  on the Mac found that a worker's CPU time vanished from the foreign-load sum when it exited; each process is now
  counted on its own.

## How long the full run takes

For each line, the trial's time over the recorded time of the same files (Mac, 15 December 2026) gives a ratio. That
ratio times the recorded time of a full pass gives the projection. It sizes the run and is not a timing: times from
two machines are never compared.

| Line | One pass | Passes | Hours |
|---|---:|---:|---:|
| DocTwill `load()` | 0.29 h | 3 | 0.9 |
| DocTwill `ingest()` | 0.65 h | 3 | 1.9 |
| Tika | 0.38 h | 3 | 1.1 |
| Xberg | 0.32 h | 3 | 1.0 |
| MarkItDown | 1.86 h | 1 | 1.9 |
| PyMuPDF4LLM (2,016 PDFs) | 3.96 h | 1 | 4.0 |
| Docling, CUDA | 14.37 h | 1 | 14.4 |
| Folder interfaces (Docling 13.0 h, the other three 0.8 h) | | 1 | 13.8 |
| Docling's device check on 50 PDFs | | | 1.5 |
| **Total** | | | **about 40 h** |

That is at the trial's load, with 12 to 19 cores busy with other work. Docling takes about 29 of the 40 hours. Without its
folder run, the total is about 27 h. With the default `--busy 1`, the run waits while other work runs. On a shared
machine it starts only once the machine is quiet.

## Commands

From the worktree, on the machine that measures:

```sh
bash benchmarks/speed/setup.sh                       # environments in target/bench: pins, wheel, Tika runtime, Docling models
P=target/bench/envs/controller/bin/python
C=$DOCTWILL_DATA/benchmark-0.2.0.dev7/corpus
O=$DOCTWILL_DATA/runs/bench/speed
$P -I benchmarks/speed/run.py quiet                   # is the machine quiet enough?
$P -I benchmarks/speed/run.py device $O --corpus $C --envs target/bench/envs --home target/bench/home
$P -I benchmarks/speed/run.py files  $O --corpus $C --envs target/bench/envs --home target/bench/home \
   --engines doctwill doctwill-ingest tika xberg markitdown pymupdf4llm docling
$P -I benchmarks/speed/run.py folder $O --corpus $C --envs target/bench/envs --home target/bench/home
$P -I benchmarks/speed/report.py $O
```

`files` defaults to the whole corpus (`--split all`). During development only `--split dev` is used.

## A second folder of files

`--corpus` may also name a folder of files that are not in the frozen corpus, such as `$DOCTWILL_DATA/fresh/`.
That folder holds `files/` and `sources.jsonl`, one JSON line per file with at least `file`. A missing `format` comes
from the name, and a missing `sha256` and size from the file. The warm-up files are made as for the corpus;
`--warmup-corpus` may name another folder of them, never the timed one. `text` reads every file once with
each engine and keeps the text, for files that have no recorded output (`OUT/text/<engine>/<file>.txt`). It uses
the settings of `files` and records every status in `OUT/text/<engine>.csv`. Its times are no measurement. Times of
a second folder come from `files` and `report.py` over it, as for the corpus.

```sh
F=$DOCTWILL_DATA/fresh
$P -I benchmarks/speed/run.py text  $O-fresh-text --corpus $F --split dev --envs target/bench/envs --home target/bench/home \
   --docling-device cuda --engines doctwill doctwill-ingest tika tika-macros xberg docling markitdown pymupdf4llm
$P -I benchmarks/speed/run.py files $O-fresh --corpus $F --envs target/bench/envs --home target/bench/home \
   --engines doctwill doctwill-ingest tika xberg markitdown pymupdf4llm docling --docling-device cuda
$P -I benchmarks/speed/report.py $O-fresh
```
