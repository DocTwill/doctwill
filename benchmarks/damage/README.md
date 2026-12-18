# Reading broken files

Run on Linux with each reader installed in its own Python environment. Only
the reader and the standard library are needed. Use one input folder of
regular files and a separate private directory for the results.

```sh
D="$DOCTWILL_DATA/benchmark-0.2.0.dev7/corpus/files"
R="$DOCTWILL_DATA/runs/damage"
"$OLD_PYTHON" -I benchmarks/damage/run.py "$D" "$R/old.jsonl" --dev --per-format 20 --jobs 4
python -I benchmarks/damage/run.py "$D" "$R/current.jsonl" --dev --per-format 20 --jobs 4
python -I benchmarks/damage/report.py "$R/old.jsonl" "$R/current.jsonl" --matrix "$R/matrix.csv"
```

On an ordinary folder omit `--dev` (which admits only development SHA-256
names) and omit `--per-format` to take every file. Selection is smallest
first within each extension. Use `--formats docx,ods` to limit a repeat.
The seed defaults to 20261217. It is combined with the file digest. Use
the same Python and zlib versions on both sides. The report checks the
digest of every copy, including the originals, before comparing results.
The output stores file names, digests, counts and error classes. Text and
copies stay in memory or temporary files. Do not publish run directories.

## Damage

* Interrupted download or save. Keep the first 10, 50, 90 or 99 percent,
  or remove the last 100 bytes.
* Bad sector. Overwrite 512 or 4096 contiguous bytes with zeros or random
  bytes at a matching offset. Change 1, 10 or 100 distinct bytes for
  scattered damage. Stop at the file length for small inputs.
* Incomplete package update. Omit, halve, replace with non-XML or duplicate
  a content part, corrupt its directory sizes, change one attribute, or
  break a package link. Use the largest slide, sheet or chapter when
  applicable. A link or attribute must exist to be changed. Rewrites
  require a readable ZIP with at most 16384 members and 128 MiB expanded.
  EPUB is included for testing routing even on readers without EPUB support.
* Export and transmission mistakes. Supply a conflicting character set
  or byte order mark, mix line endings, leave a delimiter or element open,
  or omit the final terminator. Plain text may still be valid.
* Wrong extension, empty file or one surviving byte.

## Reading the results

Each API reads the good copy and each variant in a fresh process. A worker
loads the vocabulary once before forking. No document state is shared.
BLAS and OpenMP thread counts are set to one so that importing a numerical
library does not reserve a stack for every CPU of the host.
The default address-space ceiling is 1536 MiB (`--memory-mib`). A good read
gets 60 CPU seconds. Damaged reads get at least 11 seconds and at least
ten times their own good read plus one. An independent wall alarm bounds
stalls at five times the CPU budget or 90 seconds, whichever is larger.

Each row in the matrix counts copies. Either API can raise a flag and a
single copy can have several flags. Investigate in this order.

1. Death by signal or nonzero exit.
2. Timeout or process CPU above both 10 seconds and ten times the good read.
   For successfully read, nonempty prefixes of 10, 50, 90 and 100 percent,
   the report also flags a strictly increasing CPU cost per byte that more
   than doubles on a file costing at least 50 ms. This is a screening
   heuristic attributed once to the 90 percent copy. Recheck with controlled
   sizes before drawing conclusions about complexity.
3. Peak resident bytes over one billion when the good read stayed below
   that, or an explicit allocation failure.
4. Unexpected exception or no ingestion outcome.
5. Panic on native stderr, even if the reader returned successfully.
6. A word absent from the good read of that API. Inspect these before
   calling them errors. A word cut in two, a changed digit or different
   generated markup may also be new. This comparison alone cannot prove
   that a source was hidden.
7. Half or more of the good words gone without a warning from load, or
   with an ok status from ingest. Count repeated words up to their
   original multiplicity, separating Han characters. Compare load content
   and ingestion passage text independently. A syntactically valid prefix
   may be impossible to tell apart from a shorter original.

Refusals are shown separately. A DocumentError or an ingestion status of
failed, unsupported or limit can be the correct response to damage.
The growth and word comparisons do not apply when the original was
unreadable. A generation error stops comparison so missing cases cannot
quietly improve a result.
