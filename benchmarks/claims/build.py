"""One page of claims: six readers, every file, each measure with its denominator, built from ledgers only.

  python -I benchmarks/claims/build.py --doctwill RUN --ledger FULL --facets FACETS --journals JOURNALS
      --drawings DRAWINGS --out OUT [--split dev|held|all|unseen] [--speed SPEED] [--answers PANEL]
      [--proofs [NAME=]PROOF ...] [--independent OLMOCR] [--facts FACTS] [--rescore RESCORE]
      [--fresh FRESH --fresh-text FRESH_TEXT [--fresh-speed FRESH_SPEED]]
      [--seen [FORMATS=]SCORE ... [--seen-first [FORMATS=]SCORE ...]]

The DocTwill column comes from RUN: `documents.csv` of read.py and `scores.jsonl` of score.py for that build. The
other readers come from the folders of the scorers run over the texts of the data folder (rivals.py): text fidelity
(FULL, comparison/full.py), Office and workbook facts (FACETS, chunking/rag/facets/run.py), journal tables (JOURNALS,
chunking/rag/journals.py) and drawing facts (DRAWINGS, chunking/rag/cad/score.py). Speed, memory, answers, the
independent benchmark and what each reader gives of a workbook's program (facts.py) come from the folders of their own
runs, when given. Every folder must hold the record of what it was made from (identity.json, benchmarks/identity.py):
the page stops where a folder names other texts of the other readers, another build of DocTwill, a changed or unknown
tree, another reference, another split, or lacks a row for a file of the page's split. The page splits every folder's
rows itself, from its rows per file; a row over another set of files says so and makes no claim. Retrieval by the old
rule is the frozen study's (chunking/rag/results/retrieval.csv), over all files and the recorded texts, shown as such. With --rescore (rescore.py), the text measures of every reader,
DocTwill's included, come from one tokenizer for the reference and every output, and the page shows them beside the
recorded rule. With --fresh, files from outside the corpus (a folder with `sources.jsonl`, read by every reader with
speed/run.py text) get rows of their own. With --seen (seen.py score folders), the text a person sees is a block of its
own, each repaired row above the same row by the first rule (--seen-first); every extraction claim of the old
reference then needs it, and where the two put different readers first the page says both. FORMATS=SCORE takes only
those formats (comma between them) of a folder.

Every measure keeps its denominator, failures included. The best reader of each row is marked, whoever it is, and
every row that DocTwill does not lead is listed again under its own heading. An answer row claims against another
reader only from grade.py's paired differences (PANEL/pairs.csv): "more" or "fewer" where the interval leaves out zero
under the rules and under the judge alike, else "no difference shown". `--proofs` lists what each proof of the judge
(judge.py's proof.json) found per reader and grader. `--split dev` limits files to the
development split; the final page uses `--split all` with the frozen build. A row whose source is a different reader
version than RUN says so.
"""

from __future__ import annotations

import argparse
import csv
import functools
import gzip
import importlib.util
import json
import random
import re
from collections import Counter, defaultdict
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = HERE.parent
ENGINES = ("doctwill", "tika", "xberg", "docling", "markitdown", "pymupdf4llm")
NAMES = {
    "doctwill": "DocTwill",
    "tika": "Tika 3.3.1",
    "xberg": "Xberg 1.5.5",
    "docling": "Docling 2.159.0",
    "markitdown": "MarkItDown 0.1.10",
    "pymupdf4llm": "PyMuPDF4LLM 2.2",
    "doctwill-native": "DocTwill native records",
    "doctwill-ingest": "DocTwill ingest()",
    "tika-macros": "Tika 3.3.1, macros on",
}
DOCTWILL_VIEWS = ("doctwill", "doctwill-ingest", "doctwill-native")
PENDING_SPEED = (
    "*Time and peak memory per file come from the full timing run of [benchmarks/speed](../speed/README.md), which "
    "waits for a quiet machine. Nothing is claimed from a sample.*"
)
PENDING_RETRIEVAL = (
    "*Retrieval by the one rule for a hit, at 1, 3 and 5 ([CONDITIONS.md](CONDITIONS.md)), comes from rag.py once it "
    "carries that rule, in two lines for every reader and format: the files that people made and the generated test "
    "files. Until then the page shows retrieval only by the old rule, in a block of its own below, not ranked.*"
)
OLD_RETRIEVAL = (
    "Retrieval by the old rule of the frozen study, shown and not ranked: a DocTwill hit was a whole passage of up to "
    "4,096 tokens, and two units of one passage were one place. The one rule for a hit replaced it on 16 December 2026 "
    "([CONDITIONS.md](CONDITIONS.md))."
)
SPREAD_NOTE = (
    "Each comparison gives its spread ([spread.py](spread.py)): the files where DocTwill is better, worse and the same "
    "against the other reader, and the source groups of the corpus on each side, a group's side being the sign of its "
    "files' differences summed. Outside the corpus a file's maker is its group. Answer rows count each file's share of "
    "questions answered right under the row's grader."
)
HELD_PDF_TEXT = (
    "No sentence, claim or loss, is written about these rows until the reference of PDF text is checked "
    "(decided on 16 December 2026): it comes from pdftotext and also counts text that nobody sees on the page, such "
    "as a passage stored twice and shown once. A reference of the text that is seen would be a second block, dated, "
    "applied to every reader alike; these numbers stay."
)
HELD_SHEET_PRECISION = (
    "No sentence, claim or loss, is written about these rows (decided on 16 December 2026): the reference of a "
    "workbook holds its text cells only, so every number, date, boolean or error that a reader writes counts as "
    "invented, and the row measures how few numbers a reader writes. These numbers stay."
)
HELD = {  # row key -> why the row gives no sentence yet; its numbers stay in the tables
    **dict.fromkeys(
        [
            f"{key}_{where}"
            for key in ("recall", "precision", "order_recall", "numbers")
            for where in ("pdf", "five")
        ],
        HELD_PDF_TEXT,
    ),
    "precision_xlsx": HELD_SHEET_PRECISION,
    "precision_xlsm": HELD_SHEET_PRECISION,
}
DIGITS_IN_TEXT = (
    "xlsx",
    "xlsm",
)  # the reference of a workbook holds text cells only: its numbers are their digits
PENDING_ANSWERS = (
    "*The model's answers with their citations come from the answer panel of "
    "[benchmarks/answers](../answers/README.md), graded once the model has answered.*"
)
PROGRAM = (  # what facts.py measures, in the order of the page
    ("procedure_named", "macro procedures named"),
    ("formula_text", "formula expressions"),
    ("formula_inputs", "formulas with their cell and the cells they read"),
    ("defined_name", "named ranges with their reference"),
    ("chart_range", "chart data ranges"),
    ("control_named", "controls (buttons, boxes) named"),
)
PROGRAM_SOURCES = (
    "doctwill",
    "doctwill-ingest",
    "tika",
    "tika-macros",
    "xberg",
    "docling",
    "markitdown",
    "pymupdf4llm",
)
DEV = frozenset("0123")
DRAWINGS = ("dwg", "dxf", "dxfb")
FIVE = (
    "pdf",
    "docx",
    "pptx",
    "xlsx",
    "xlsm",
)  # the comparison with other readers (CONDITIONS.md, 16 December 2026)
FIRST_OTHER = "html"  # compared, but not one of the five: it opens the other formats
PROGRAM_FACTS = {  # facet of the bank -> what a user would call it: XLSM's program, a block of its own
    "formula_binding": "formulas with their cell",
    "cross_sheet_formula": "formulas that refer to another sheet",
    "module_procedure": "macro modules and procedures",
    "defined_range": "named ranges",
}
VALUE_FACTS = {  # facet of the bank -> its row, per format: XLSM as XLSX, among the five
    "header_row_value": "Table rows kept with their header",
    "chart_range": "Chart data ranges",
    "cross_sheet_cache": "Saved results of cross-sheet formulas",
    "field_binding": "Labels with their value in one line",
    "field_binding_plain": "Labels with their value in one line, links and emphasis taken out of every reader's text",
}
FAMILIES = (  # the rows of the five formats' table, each with its five formats and, where all have it, their mean
    "text_files",
    "recall",
    "precision",
    "precision_words",
    "order_recall",
    "numbers",
    "header_row_value",
    "chart_range",
    "cross_sheet_cache",
    "speed_median",
    "speed_total",
    "memory_peak",
)
PROGRAM_TYPES = frozenset(  # question types of XLSM's program (CONDITIONS.md): their own block of answers
    {
        "formula",
        "result and basis",
        "automatic macro",
        "button or macro",
        "macro across sheets",
        "named range",
        "purpose",
    }
)
ENOUGH_QUESTIONS, ENOUGH_UNITS = (
    30,
    10,
)  # a claim of one format alone: questions, and files or makers (unseen: makers)
# A claim of any other row (decided on 17 December 2026, before any held-out score): ENOUGH_FILES held-out files,
# ENOUGH_MAKERS makers of the held-out and the unseen files together, and on the unseen set alone UNSEEN_FILES files
# from UNSEEN_MAKERS makers (MAKER_OF, makers.py). Where one maker has more than ONE_MAKER of a page's files, the mean
# over makers leads as well.
ENOUGH_FILES, ENOUGH_MAKERS, UNSEEN_FILES, UNSEEN_MAKERS = 30, 10, 10, 5
ONE_MAKER = 0.2
FIVE_FORMATS = ("pdf", "docx", "pptx", "xlsx", "xlsm")
CAD_NO_CLAIM = (  # the sentence decided on 17 December 2026: DWG and DXF have no unseen files and few makers
    'CAD (DWG, DXF) has its own block with its numbers; it carries no "better than" sentence, for the reasons above.'
)
FIVE_INTRO = (
    "The comparison with other readers covers five formats: PDF, DOCX, PPTX, XLSX and XLSM, as decided on "
    "16 December 2026 ([CONDITIONS.md](CONDITIONS.md)). Each has a row of its own. No number pooled over all formats "
    "stands here, because the XML, CSV and ODS questions move it; where one number is needed, it is the plain mean "
    "over the five, beside the five values and their denominators. XLSM counts here by its cell values, shown text, "
    "tables and charts; its program has a block of its own."
)
PROGRAM_INTRO = (
    "The program of the workbook is a feature of DocTwill, in a block of its own: formulas with their cell and the "
    "cells they read, macros, controls, named ranges and steps. No workbook is run or recalculated. The other "
    "readers' results stand beside DocTwill's, also where they are better."
)
OTHER_INTRO = (
    "HTML opens the other formats: it is compared, but it is not one of the five. This page compares programs that "
    "read by rules; handing a page to a language model is another approach, which this page does not measure. Every "
    "other format follows, with every loss, every failure and every denominator."
)
CORRECTED = (
    "Every text value uses one tokenizer for the reference and every reader. The scorer was corrected after the "
    'development scores were known; its old and new numbers stand under "All formats together".'
)
TOGETHER_INTRO = (
    "Every format together, shown but not ranked: the formats of the corpus differ in number, so these numbers move "
    "with the mix, and no claim rests on them."
)
CAD_FACTS = {
    "literal": "answer text present",
    "typed_evidence": "typed field present",
    "linked_evidence": "answer linked to its object (handle, layer, field)",
}


def _speed_worker():
    """benchmarks/speed/worker.py, by its path: its has_text is the one rule for text of the page and of the timing."""
    spec = importlib.util.spec_from_file_location("claims_speed_worker", BASE / "speed/worker.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


has_text = _speed_worker().has_text
GIVES_TEXT = (
    "A file gives text when a letter or digit is left once every reader's placeholders for a picture are removed, "
    "ours too; a picture's metadata alone is no text ([has_text](../speed/worker.py), the rule of the timing run). "
    "PyMuPDF4LLM is given PDF files only."
)


def rows(path):
    with (gzip.open if str(path).endswith(".gz") else open)(path, "rt", newline="", encoding="utf-8") as f:
        return list(csv.DictReader(f))


def jsonl(path):
    return [json.loads(s) for s in Path(path).read_text(encoding="utf-8").split("\n") if s.strip()]


def num(value):
    return None if value in ("", None) else float(value)


class Measure:
    """One row: a value per reader with its numerator and denominator."""

    def __init__(self, key, label, unit, higher=True, source="", command="", note="", ranked=True):
        self.key, self.label, self.unit, self.higher = key, label, unit, higher
        self.source, self.command, self.note = source, command, note
        self.ranked = ranked  # False: shown beside a main number, never the base of a claim or a loss
        self.cells = {}
        # An answer row's paired differences, {(view, other): {grader: (difference, low, high, count)}}: set, such a
        # row claims only through them (pair_line).
        self.pairs = None
        self.graded = {}  # an answer row: reader -> [(question, file, 0 or 1)], for a mean over groups (over_groups)
        self.too_few = ""  # an answer row of one format below the questions a claim needs: their count
        self.per_file = {}  # reader -> {file: value}, for the spread of a comparison (spread.py)
        self.per_whole = {}  # reader -> {file: whole}, where the value counts a part of a whole (made())
        self.stat = (
            None  # how a value is made from the values per file, where the unit does not say it (made())
        )
        self.no_claim = ""  # why a ranked row gives no claim; its losses stand
        # A row ranked over the files that both readers have, {(view, other): (ours, theirs, files)}: set, the row
        # claims and loses only through these pairs (the median time per file read), and no value is in bold.
        self.paired = None
        # A row whose numbers come from files of its own, which the page cannot split (olmOCR-bench's pages, the frozen
        # retrieval study's questions): named here and in its label on the final page, and it has no held-out twin.
        self.files = ""

    def put(self, engine, value, part=None, whole=None, text=None):
        self.cells[engine] = {"value": value, "part": part, "whole": whole, "text": text}

    def best(self):
        """The readers with the best value among those measured on the full denominator. A reader that was given
        fewer files (PyMuPDF4LLM reads PDF files only) is shown but not ranked; a row where nobody scores is not
        ranked at all, and neither is a row shown only beside a main number."""
        if not self.ranked or self.paired is not None:
            return []
        known = [(c["value"], e, c["whole"]) for e, c in self.cells.items() if c["value"] is not None]
        wholes = [w for _, _, w in known if w is not None]
        full = max(wholes) if wholes else None
        known = [(self.shown(v), e) for v, e, w in known if w is None or w == full]
        if not known:
            return []
        top = max(v for v, _ in known) if self.higher else min(v for v, _ in known)
        if self.higher and top <= 0:
            return []
        return [e for v, e in known if v == top]

    def shown(self, value):
        """A value at the precision that the page shows: a lead that the page cannot show is a tie."""
        if self.unit == "share":
            return round(value * 100, 1)
        if self.unit in ("s", "ms"):
            return round(value, 1)
        if self.unit in ("count", "MiB"):
            return round(value)
        return float(f"{value:.4g}")

    def ahead(self, a, b):
        """True where reader a is ahead of reader b at the precision shown."""
        x, y = self.shown(self.cells[a]["value"]), self.shown(self.cells[b]["value"])
        return x > y if self.higher else x < y

    def show(self, engine):
        c = self.cells.get(engine)
        if c is None or c["value"] is None:
            return c["text"] if c and c["text"] else "—"
        if c["text"]:
            body = c["text"]
        elif self.unit == "share":
            body = f"{c['value']:.1%}"
        elif self.unit == "count":
            body = f"{c['value']:,.0f}"
        elif self.unit == "s":
            body = f"{c['value']:,.1f} s"
        elif self.unit == "ms":
            body = f"{c['value']:,.1f} ms"
        elif self.unit == "MiB":
            body = f"{c['value']:,.0f} MiB"
        else:
            body = f"{c['value']:.4g}"
        if c["part"] is not None and c["whole"] is not None and self.unit != "count":
            body += f" ({c['part']:,.0f} / {c['whole']:,.0f})"
        elif c["whole"] is not None and self.unit == "count":
            body += f" / {c['whole']:,.0f}"
        return f"**{body}**" if engine in self.best() else body

    def to_json(self):
        return {
            "key": self.key,
            "label": self.label,
            "unit": self.unit,
            "higher_is_better": self.higher,
            "ranked": self.ranked,
            "held": HELD.get(self.key, ""),
            "no_claim": self.no_claim,
            "best": self.best(),
            "too_few": self.too_few,
            "cells": self.cells,
            **(
                {
                    "pairs": [
                        {
                            "view": view,
                            "other": other,
                            "grader": grader,
                            "difference": d,
                            "low": lo,
                            "high": hi,
                            "count": n,
                        }
                        for (view, other), graders in sorted(self.pairs.items())
                        for grader, (d, lo, hi, n) in graders.items()
                    ]
                }
                if self.pairs is not None
                else {}
            ),
            "source": self.source,
            "command": self.command,
            "note": self.note,
        }


def statistic(m):
    """How a row's value is made from its values per file: the sum of the parts over the sum of the wholes ("ratio"),
    the median, the sum (counts and seconds of every file) or the mean."""
    if m.stat:
        return m.stat
    if m.per_whole:
        return "ratio"
    if m.paired is not None:
        return "median"
    return "sum" if m.unit in ("count", "s") else "mean"


def made(m, e, files):
    """Reader e's value of row m made again from its values per file over `files` (a file may come twice, as in a
    resample); None where it has no value there."""
    import statistics

    per = m.per_file[e]
    xs = [per[f] for f in files]
    if not xs:
        return None
    kind = statistic(m)
    if kind == "ratio":
        whole = sum(m.per_whole[e][f] for f in files)
        return sum(xs) / whole if whole else None
    if kind == "median":
        return statistics.median(xs)
    return sum(xs) if kind == "sum" else sum(xs) / len(xs)


SHOWN_STEP = {
    "share": 0.001,
    "ms": 0.1,
    "s": 0.1,
    "count": 1,
    "MiB": 1,
}  # the last digit the page shows of a value


def remade(m, e):
    """Whether reader e's values per file make its value of the row, to the last digit the page shows: only then
    does a difference of the row rest on them."""
    value = m.cells.get(e, {}).get("value")
    if value is None or not m.per_file.get(e):
        return False
    again = made(m, e, list(m.per_file[e]))
    step = SHOWN_STEP.get(m.unit, abs(value) * 1e-4)
    return again is not None and abs(again - value) <= step / 2 + 1e-9


def differences(m, intervals="above", samples=2000, seed=37, unranked=False):
    """{(view, other): {grader: (difference, low, high, count)}} of a ranked row: each DocTwill view against each other
    reader, the view's value less the other's. An answer row has its paired differences on the same questions under
    each grader (grade.py). Any other row: over the files that both have a value for, each value made again from its
    values per file (made()), with its 95 percent interval from resampling those files: where the difference is above
    zero at the precision shown ("above"), for every pair ("every") or for none ("none"). A reader whose values per
    file do not make its value has none. `unranked`: also a row shown beside a main number (the twin over the files
    with words, on which a claim of its row depends)."""
    if m.pairs is not None:
        return {pair: dict(graders) for pair, graders in m.pairs.items()}
    out = {}
    if not m.ranked and not unranked:
        return out
    usable = {e for e in m.per_file if remade(m, e)}
    sign = 1 if m.higher else -1
    for view in [v for v in DOCTWILL_VIEWS if v in usable]:
        for other in sorted(usable - set(DOCTWILL_VIEWS)):
            common = sorted(set(m.per_file[view]) & set(m.per_file[other]))
            ours, theirs = (
                made(m, view, common) if common else None,
                made(m, other, common) if common else None,
            )
            if ours is None or theirs is None:
                continue
            d, low, high = ours - theirs, None, None
            if intervals == "every" or (intervals == "above" and above(m.unit, sign * d)):
                rng = random.Random(seed)
                draws = []
                for _ in range(samples):
                    sample = rng.choices(common, k=len(common))
                    a, b = made(m, view, sample), made(m, other, sample)
                    draws.append(0.0 if a is None or b is None else a - b)
                draws.sort()
                low, high = draws[int(0.025 * samples)], draws[int(0.975 * samples) - 1]
            out[view, other] = {"": (d, low, high, len(common))}
    return out


def differences_json(m, intervals):
    """A row's differences for claims.json: each DocTwill view against each other reader under each grader, and the
    pairs where the view does worse on more files than better. A row with values per file gives the makers of the
    files that both readers have, with their counts, and the difference over makers (the floor of a claim, and the
    mean over makers beside it); the twin of a row of words not invented, over the files
    with words, gives its differences too, though it is not ranked."""
    found = differences(m, intervals, unranked=WORDS_TWIN in m.key)
    return {
        "differences": [
            {
                "view": v,
                "other": o,
                "grader": g,
                "difference": d,
                "low": lo,
                "high": hi,
                "count": n,
                "makers": maker_counts(m, v, o),
                "over_makers": over_makers(m, v, o),
                "over_joined": over_joined(m, v, o),
            }
            for (v, o), graders in sorted(found.items())
            for g, (d, lo, hi, n) in sorted(graders.items())
        ],
        "unclear": [[v, o] for v, o in sorted(found) if unclear_pair(m, v, o)],
    }


WORDS_TWIN = (
    "precision_words"  # in the key of a row of words not invented over the files with words (words_only())
)


def common_files(m, view, other):
    return sorted(set(m.per_file.get(view, ())) & set(m.per_file.get(other, ())))


def maker_of(f, table=None):
    """A file's maker (MAKER_OF) or its group of reading A (JOINED_OF): a file without one stops the page."""
    table = MAKER_OF if table is None else table
    try:
        return table[f]
    except KeyError:
        raise SystemExit(
            f"{f} has no maker in makers.jsonl: no page counts a file without one (run benchmarks/claims/makers.py "
            "on the records of its files)"
        ) from None


def maker_counts(m, view, other):
    """{maker: files} of the files that both readers have a value for (MAKER_OF), for the floor of a claim; None for
    an answer row, which has a floor of its own."""
    if m.pairs is not None:
        return None
    return dict(Counter(maker_of(f) for f in common_files(m, view, other)))


def over_groups(m, view, other, table):
    """The difference of the pair over each group's files (table: file -> group), then its mean over the groups, each
    group once. A row whose values per file make its value takes made() over the group's files; an answer row takes
    the mean of its paired differences over the group's questions that both readers were asked (m.graded), as
    paired_units() does over makers. None where neither holds."""
    by = defaultdict(list)
    if m.pairs is not None:
        a = {q: (f, v) for q, f, v in m.graded.get(view) or ()}
        b = {q: v for q, _, v in m.graded.get(other) or ()}
        for q in sorted(a.keys() & b.keys()):
            by[maker_of(a[q][0], table)].append(a[q][1] - b[q])
        found = [sum(x) / len(x) for x in by.values()]
    elif remade(m, view) and remade(m, other):
        for f in common_files(m, view, other):
            by[maker_of(f, table)].append(f)
        found = [
            a - b
            for files in by.values()
            if (a := made(m, view, files)) is not None and (b := made(m, other, files)) is not None
        ]
    else:
        return None
    return sum(found) / len(found) if found else None


def over_makers(m, view, other):
    """The difference of the pair over each maker's files, then its mean over the makers, each maker once; None for an
    answer row (whose mean over makers is grade.py's), or where the values per file do not make the row's value."""
    return None if m.pairs is not None else over_groups(m, view, other, MAKER_OF)


def over_joined(m, view, other):
    """The same over the groups of reading A (JOINED_OF: one group per name or registered domain, joined), for every
    row: the hurdle of a claim."""
    return over_groups(m, view, other, JOINED_OF)


def above(unit, d):
    """A difference above zero at the precision that the page shows: a smaller one is a tie."""
    step = SHOWN_STEP.get(unit, 0.0)
    return d > step / 2 if step else d > 0


def unclear_pair(m, view, other):
    """True where the view does worse than the other reader on more files than it does better (CONDITIONS.md, "no
    clear lead"); False where it does not or where the row keeps no value per file."""
    a, b = m.per_file.get(view), m.per_file.get(other)
    found = spreads().between(a, b, GROUP_OF, m.higher) if a and b else None
    return bool(found) and found.worse > found.better


# ------------------------------------------------------------------------------------------------ inputs


def split_files(manifest, split):
    """The files of a page's split: development, held-out, all, or the unseen set (every file of its manifest)."""
    cases = jsonl(manifest)
    return {
        c["file"]: c["format"]
        for c in cases
        if split in ("all", "unseen") or (c["file"][0] in DEV) == (split == "dev")
    }


def taken(page, folder, scorer, reader="engine", file="file", own=True, readers=(), whole=False):
    """A scorer's folder for this page: its record checked against the page and every folder taken before, and its
    rows over the page's files ((record, rows)); (None, None) without a folder. `readers` must each have rows, and with
    `whole` every file of the split must have its rows (Page.rows)."""
    if folder is None:
        return None, None
    record = page.take(folder, scorer, own)
    found = rows(Path(folder) / record["rows"])
    return record, page.rows(folder, record, found, reader, file, readers, whole)


def build_record(run, speed):
    """DocTwill's build on this page, as a label, and what is missing for a page: the commit and the SHA-256 of the
    native module of the quality run (read.py's run.json), and, with a timing run, one commit for both."""
    about = json.loads((run / "run.json").read_text()) if (run / "run.json").exists() else {}
    commit, native = about.get("commit") or "", about.get("native_sha256") or ""
    missing = []
    if not commit:
        missing.append("the commit of DocTwill's run")
    if not native:
        missing.append("the SHA-256 of its native module")
    if about.get("modified") is not False:
        missing.append(
            "a tree that was not changed (its run.json says "
            + ("that it was" if about.get("modified") else "nothing of it")
            + ")"
        )
    plan = json.loads((speed / "plan.json").read_text()) if speed and (speed / "plan.json").exists() else None
    if plan is not None:
        timed = plan.get("builds", {}).get("doctwill", {})
        if not timed.get("commit") or not any(timed.get("wheels", {}).values()):
            missing.append("the commit and the wheel's SHA-256 of the timing run")
        elif commit and timed["commit"] != commit:
            missing.append(f"one commit for the quality run and the timing run ({commit}, {timed['commit']})")
    label = (
        f"{run.name} ({about.get('version', '?')}, commit {commit[:8] or 'unknown'}, "
        f"native module {native[:8] or 'unknown'})"
    )
    return label, missing


def ledger_rows(page, folder):
    """full.py's ledger over the page's files: a row of every other reader for every file. DocTwill needs none, as
    its texts come from its own run; the switch makes the ledger without it (rivals.py)."""
    return taken(page, folder, "full.py", readers=ENGINES[1:], whole=True)


def doctwill_run(run, files):
    scores = {r["file"]: r for r in jsonl(run / "scores.jsonl") if r["file"] in files}
    documents = {r["file"]: r for r in rows(run / "documents.csv") if r["file"] in files}
    if set(documents) != set(files):
        raise SystemExit(f"{run} read {len(documents)} of the {len(files)} files of the split")
    return documents, scores


OLD_TEXTS = (
    "The other readers' texts: the recorded outputs of benchmark-0.2.0.dev7 (old), from an earlier set-up in which "
    "some readers lacked what their formats need."
)
NEW_TEXTS = (
    "The other readers' texts: every file read once more with the pinned versions of the timing run, each reader with "
    "everything that its formats need ([rivals.py](rivals.py)); the recorded outputs of benchmark-0.2.0.dev7 stay, "
    "named old."
)


def others_texts(outputs):
    """The other readers' texts that a row scores, by the outputs folder of the data: rivals.py export or the recorded."""
    return (
        "the other readers' texts of rivals.py"
        if (outputs / "export.json").exists()
        else "the recorded outputs (old)"
    )


def texts_source(files, documents, outputs):
    """Lines for the page: where the other readers' texts come from (the outputs folder of the data, rivals.py export
    or the recorded one) and, for the texts of rivals.py, the files each reader lost to the time limit."""
    about = outputs / "export.json"
    if not about.exists():
        return [OLD_TEXTS]
    runs = json.loads(about.read_text())["runs"]
    limits = sorted({json.loads((Path(r) / "text/plan.json").read_text()).get("timeout_s") for r in runs})
    lost, final, pages = {}, {}, {}
    for engine in ENGINES:
        folder = outputs / engine
        if engine in DOCTWILL_VIEWS or not folder.is_dir():
            continue
        answers = {}
        for path in sorted(folder.glob("worker-*.jsonl")):
            answers.update((r["file"], r) for r in jsonl(path))
        lost[engine] = sum(1 for f, r in answers.items() if f in files and r.get("status") == "timeout")
        final[engine] = {
            f: "partial" if r.get("engine_status") == "partial_success" else r.get("status")
            for f, r in answers.items()
        }
        pages[engine] = {f: r["lost_pages"] for f, r in answers.items() if f in files and "lost_pages" in r}
    limit = " or ".join(f"{x:g}" for x in limits)
    over = sum(1 for f in files if float(documents.get(f, {}).get("ms") or 0) > max(limits) * 1000)
    lines = [
        NEW_TEXTS,
        f"Time limit: {limit} s per file for every other reader. Files lost to it: "
        + ", ".join(f"{NAMES.get(e, e)} {n}" for e, n in lost.items())
        + f". DocTwill's run has no limit; {over} of its files took longer.",
    ]
    if "docling" in final:
        again = {f: {"first": s, "final": s} for f, s in final["docling"].items() if s in (*AGAIN, "partial")}
        again.update(json.loads(about.read_text()).get("read_again", {}).get("docling", {}))
        lines.append(docling_setup(again, files, pages["docling"]))
    return lines


AGAIN = ("timeout", "memory", "crash")  # as speed/run.py: what a text run reads again alone
ENDED = {
    "timeout": "time limit",
    "memory": "memory",
    "crash": "crash",
    "partial": "pages lost",
    "ok": "text",
    "empty": "no text",
}


def variation_line(path):
    """The sentence beside Docling's PDF row (decided on 17 December 2026): how much its text of a PDF varies from read
    to read by itself, from rivals.py variation."""
    v = json.loads(Path(path).read_text())
    moved = v["scores"]

    def points(key):
        m = moved.get(key)
        return f"{m['mean']:.1f} points on average and {m['max']:.1f} at most" if m else "not measured"

    return (
        f"{NAMES[v['engine']]} groups a PDF's pages into batches by what is waiting at that moment, so its text of a PDF "
        f"can differ from one read to the next by itself, alone or beside other work: read a second time, "
        f"{v['differ']} of {v['files']} PDFs drawn with a fixed seed gave another text ({v['lines']} lines in all); "
        f"words kept moved by {points('recall')}, words not invented by {points('precision')}, word order by "
        f"{points('order_recall')}."
    )


def docling_setup(again, files, lost=None):
    """How Docling ran (decided on 17 December 2026): its defaults, beside other work on a shared card, no time quoted,
    and every file of the page that ended at a limit or with pages lost (a partial success), with its first answer and
    the one that counts; then the files whose answer that counts still lost pages, with their number."""
    ended = sorted(f for f in again if f in files)
    kept = {f: n for f, n in (lost or {}).items() if f in files}
    tail = (
        f" {plural(len(kept), 'file')} kept a text with {sum(kept.values()):,} "
        f"{'page' if sum(kept.values()) == 1 else 'pages'} lost."
        if kept
        else ""
    )
    head = (
        f"{NAMES['docling']} ran with its default settings, beside other work on a shared graphics card: no time of "
        "it is quoted. Its texts do not depend on a time limit: "
    )
    if not ended:
        return head + "no file of these reached one." + tail
    named = ", ".join(
        f"{f[:12]} ({ENDED.get(again[f]['first'], again[f]['first'])}, then "
        f"{ENDED.get(again[f]['final'], again[f]['final'])})"
        for f in ended
    )
    return head + (
        f"{len(ended)} {'file' if len(ended) == 1 else 'files'} ended at a limit beside other work (time, memory "
        f"or a crash) or with pages lost, and {'was' if len(ended) == 1 else 'were'} read again with no other Docling "
        f"process; only that answer counts: {named}.{tail}"
    )


def same_texts(files, recorded, outputs):
    """Refuse a page whose ledger (full.py's full-files.csv) was not made from the outputs it reads: for every file of
    the split, the text hash in the ledger is the hash in the reader's record in `outputs`."""
    for engine, rows in recorded.items():
        folder = outputs / engine
        if not folder.is_dir():
            continue
        made = {}
        for path in sorted(folder.glob("worker-*.jsonl")):
            made.update((r["file"], r.get("sha") or "") for r in jsonl(path))
        wrong = sum(
            1 for f, r in rows.items() if f in files and (r["output_sha256"] or "") != made.get(f, "")
        )
        if wrong:
            raise SystemExit(
                f"The ledger of full.py does not hold the texts of {folder} for {wrong} files of "
                f"{NAMES.get(engine, engine)}: run comparison/full.py over that outputs folder first"
            )


def recorded_text(files, ledger):
    """{reader: {file: row}} of full.py's ledger rows, over the page's files."""
    found = defaultdict(dict)
    for r in ledger:
        if r["file"] in files and r["engine"] != "doctwill":
            found[r["engine"]][r["file"]] = r
    return found


# ------------------------------------------------------------------------------------------------ measures


def text_values(files, scores, recorded, rescored=None, rule="every"):
    """Per reader and file: recall, precision, order_recall, number_matched and number_expected, and the files with an
    independent reference. From the rescoring (rescore.py) under `rule` when given, else from the recorded ledgers."""
    values = defaultdict(dict)
    if rescored is not None:
        for (r_rule, engine, f), r in rescored.items():
            if r_rule == rule and f in files:
                values[engine][f] = {k: num(r[k]) for k in ("recall", "precision", "order_recall")} | {
                    "number_matched": int(r["number_matched"]),
                    "number_expected": int(r["number_expected"]),
                    "reported": num(r.get("reported")),
                }
        reference = sorted({f for e in values for f in values[e]})
        return reference, values
    reference = [f for f in files if recorded["tika"][f]["reference"] == "ok"]
    for f in reference:
        mine = scores.get(f, {}).get("text") or {}
        values["doctwill"][f] = {
            k: mine.get(k) for k in ("recall", "precision", "order_recall", "number_matched")
        }
        values["doctwill"][f]["number_expected"] = num(recorded["tika"][f]["number_expected"]) or 0
        values["doctwill"][f]["reported"] = (
            None  # not kept by score.py: words_only() falls back on the precision
        )
        for e in ENGINES[1:]:
            r = recorded[e].get(f)
            if r and r["status"] != "not_applicable":
                values[e][f] = {
                    k: num(r[k]) for k in ("recall", "precision", "order_recall", "number_matched")
                }
                values[e][f]["number_expected"] = num(recorded["tika"][f]["number_expected"]) or 0
                values[e][f]["reported"] = int(r["reported"] or 0)
    return reference, values


def words_only(m, reported, label):
    """The twin of a row of words not invented: each reader's mean over the files on which it wrote words, from
    {reader: {file: words written}}; where that count is unknown, a file with a precision above 0. Shown, not ranked."""
    twin = Measure(
        m.key.replace("precision", "precision_words", 1),
        label,
        "share",
        source=m.source,
        note=WORDS_ONLY,
        ranked=False,
    )
    for e, per in m.per_file.items():
        counts = reported.get(e, {})
        having = [f for f in per if (counts.get(f) if counts.get(f) is not None else per[f]) > 0]
        if having:
            value = sum(per[f] for f in having) / len(having)
            twin.put(e, value, text=f"{value:.1%} of {len(having):,} files")
            twin.per_file[e] = {f: per[f] for f in having}
    return twin


def lead_in_both(main, twin, why):
    """A claim on `main` needs DocTwill's lead also on its twin, alone where it leads alone: else the row gives no
    claim and says why. Its losses stand."""
    best = main.best()
    ours = [e for e in best if e in DOCTWILL_VIEWS]
    if not ours:
        return
    twin.ranked = True
    other = twin.best()
    twin.ranked = False
    alone = all(e in DOCTWILL_VIEWS for e in best)
    if ours[0] not in other or (alone and any(e not in DOCTWILL_VIEWS for e in other)):
        main.no_claim = main.no_claim or why


PRECISION_FAILED = (
    "A failed file counts as 0, so 1 minus this is not the share of invented words; the next row gives the value over "
    "the files with words."
)
WORDS_ONLY = (
    "Over the files on which the reader wrote words: 1 minus this is the share of words that it invented."
)
BOTH_LEADS = (
    "A claim on words not invented needs the lead over every file and over the files with words, and this row has "
    "not both."
)
TEXT_SHARES = (
    ("recall", "Words kept (token recall against the independent reference)", "A failed file counts as 0."),
    ("precision", "Words not invented (token precision)", PRECISION_FAILED),
    ("order_recall", "Reading order (three-word sequences kept in order)", "A failed file counts as 0."),
)


def text_verdicts(files, run, recorded, outputs):
    """{reader: {file: gives text}} by has_text over each reader's own text: DocTwill's from its run's text/ folder, the
    others' from their outputs (a folder of <engine>/<file>.z) where their status is ok."""
    import zlib

    def read(path):
        return zlib.decompress(path.read_bytes()).decode("utf-8", "replace") if path.exists() else ""

    found = {"doctwill": {f: has_text(read(run / "text" / f"{f}.z")) for f in files}}
    for e in ENGINES[1:]:
        found[e] = {
            f: r["status"] == "ok" and has_text(read(outputs / e / f"{f}.z"))
            for f, r in recorded.get(e, {}).items()
            if f in files
        }
    return found


def text_measures(files, documents, recorded, reference, values, source, fmt=None, gives=None):
    """Files that give text, words kept, words not invented, reading order and numbers kept: of one format, or of
    every file together when fmt is None, shown then but not ranked (CONDITIONS.md). A row that no reader is measured
    on is left out. `gives`, {reader: {file: gives text}}, decides the files that give text by one rule for all;
    without it, the statuses of the runs decide."""
    chosen = {f for f, x in files.items() if fmt is None or x == fmt}
    suffix, where = (f"_{fmt}", f": {fmt.upper()}") if fmt else ("", ", all formats together")
    ranked = fmt is not None
    given = {
        e: {f for f, r in recorded[e].items() if f in chosen and r["status"] != "not_applicable"}
        for e in recorded
    }
    given["doctwill"] = chosen
    m = Measure(
        "text_files" + suffix,
        "Files that give text" + where,
        "count",
        source="each reader's text by has_text" if gives is not None else "the statuses of the runs",
        note=GIVES_TEXT
        if gives is not None
        else "A file gives text when the output is not empty. PyMuPDF4LLM is given PDF files only.",
        ranked=ranked,
    )
    for e in ENGINES:
        if not given.get(e):
            m.put(e, None, text="not given")
            continue
        if gives is not None:
            per = {f: int(bool(gives.get(e, {}).get(f))) for f in given[e]}
        elif e == "doctwill":
            per = {f: int(documents[f]["status"] == "ok") for f in given[e]}
        else:
            per = {f: int(recorded[e][f]["status"] == "ok") for f in given[e]}
        m.put(e, sum(per.values()), whole=len(given[e]))
        m.per_file[e] = per
    out = [m]
    # Files with an independent reference: the same for every reader, so a file a reader fails stays in its
    # denominator with 0.
    pool = [f for f in reference if f in chosen]
    for key, label, note in TEXT_SHARES:
        m = Measure(key + suffix, label + where, "share", source=source, note=note, ranked=ranked)
        for e in ENGINES:
            mine = [f for f in pool if f in values.get(e, {})]
            if mine:
                value = sum(values[e][f][key] or 0.0 for f in mine) / len(mine)
                m.put(e, value, whole=len(mine), text=f"{value:.1%} of {len(mine):,} files")
                m.per_file[e] = {f: values[e][f][key] or 0.0 for f in mine}
        out.append(m)
        if key == "precision" and m.cells:
            reported = {e: {f: values[e][f].get("reported") for f in pool if f in values[e]} for e in ENGINES}
            twin = words_only(m, reported, "Words not invented, over the files with words" + where)
            twin.ranked = False
            out.append(twin)
            if ranked:
                lead_in_both(m, twin, BOTH_LEADS)
    name = "Digits in text cells kept" if fmt in DIGITS_IN_TEXT else "Numbers kept"
    m = Measure("numbers" + suffix, name + where, "share", source=source, ranked=ranked)
    for e in ENGINES:
        mine = [f for f in pool if f in values.get(e, {})]
        want = sum(values[e][f]["number_expected"] or 0 for f in mine)
        got = sum(values[e][f]["number_matched"] or 0 for f in mine)
        if want:
            m.put(e, got / want, got, want)
            m.per_file[e] = {f: values[e][f]["number_matched"] or 0 for f in mine}
            m.per_whole[e] = {f: values[e][f]["number_expected"] or 0 for f in mine}
    out.append(m)
    return [m for m in out if any(c["value"] is not None for c in m.cells.values())]


def reproduced(checks):
    """rescore.py's own count, from its record: how many values of the recorded rule it checked against the ledgers,
    and how many differ."""
    checked, differ = checks.get("recorded_rule_checked"), checks.get("recorded_rule_differ")
    if checked is None or differ is None:
        return "Its record does not say whether the recorded rule gives the ledgers' values."
    if differ == 0:
        return f"The recorded rule gives the ledgers' values: {checked:,} values checked, none differs."
    return f"The recorded rule gives other values than the ledgers: {differ:,} of {checked:,} values checked differ."


def correction_lines(files, rescored, folder, checks=None):
    """The text measures by the recorded rule and by the corrected one, side by side, and where they differ; `checks`
    is rescore.py's count of the values of the recorded rule against the ledgers (its identity.json)."""
    lines = [
        (
            "Found after the development scores were known: the recorded scorer tokenized the reference and Tika's "
            "output one way and the other five readers' output another (`markdown_words`, which drops link targets, "
            "some HTML tags and entities). Where the reference is the file's own source, as for Markdown, that "
            "counted numbers as lost for five readers although their text holds them; the table gives every reader's "
            "values by both rules. Every value on this "
            "page now uses one tokenizer for the reference and every reader, for every format "
            f"([rescore.py](rescore.py), `{folder}`). " + reproduced(checks or {})
        ),
        "",
        "| Reader | Words kept | Words not invented | Reading order | Numbers kept |",
        "|---|---:|---:|---:|---:|",
    ]
    by_rule = defaultdict(list)
    for (rule, engine, f), r in rescored.items():
        by_rule[rule, engine].append((f, r))
    for e in ENGINES:
        cells = []
        for key in ("recall", "precision", "order_recall"):
            pair = []
            for rule in ("recorded", "every"):
                got = [num(r[key]) or 0.0 for _, r in by_rule[rule, e]]
                pair.append(f"{sum(got) / len(got):.2%}" if got else "—")
            cells.append(" → ".join(pair) if pair[0] != pair[1] else pair[0])
        pair = []
        for rule in ("recorded", "every"):
            mine = [r for _, r in by_rule[rule, e]]
            pair.append(
                f"{sum(int(r['number_matched']) for r in mine):,} / {sum(int(r['number_expected']) for r in mine):,}"
            )
        cells.append(" → ".join(pair) if pair[0] != pair[1] else pair[0])
        lines.append(f"| {NAMES[e]} | " + " | ".join(cells) + " |")
    changed = []
    for fmt in sorted({files[f] for (_, _, f) in rescored}):
        for e in ENGINES:
            pick = {
                rule: [r for f, r in by_rule[rule, e] if files[f] == fmt] for rule in ("recorded", "every")
            }
            if not pick["recorded"] or not pick["every"]:
                continue
            old = {
                k: sum(num(r[k]) or 0 for r in pick["recorded"]) / len(pick["recorded"])
                for k in ("recall", "precision")
            }
            new = {
                k: sum(num(r[k]) or 0 for r in pick["every"]) / len(pick["every"])
                for k in ("recall", "precision")
            }
            numbers = [
                (
                    sum(int(r["number_matched"]) for r in pick[rule]),
                    sum(int(r["number_expected"]) for r in pick[rule]),
                )
                for rule in ("recorded", "every")
            ]
            moved = [k for k in ("recall", "precision") if abs(new[k] - old[k]) >= 0.0005]
            shares = [m / n if n else 0 for m, n in numbers]
            base = numbers[0][1]
            if (
                moved
                or abs(shares[0] - shares[1]) >= 0.0005
                or (base and abs(numbers[1][1] - base) >= 0.01 * base)
            ):
                parts = [f"{k} {old[k]:.1%} → {new[k]:.1%}" for k in moved]
                if numbers[0] != numbers[1]:
                    parts.append(
                        f"numbers {numbers[0][0]:,}/{numbers[0][1]:,} → {numbers[1][0]:,}/{numbers[1][1]:,}"
                    )
                changed.append(f"- {fmt}, {NAMES[e]}: " + ", ".join(parts))
    lines += [
        "",
        (
            "Where the correction moves a format's mean or share of numbers by 0.05 points or more, or the numbers "
            "expected by 1% or more:"
        ),
        "",
    ]
    lines += changed or ["- nowhere"]
    return lines


# ------------------------------------------------------------------------------- the text a person sees

SEEN_ORDER_DIFFERS = (
    "The order of the readers differs between the first and the repaired version of this format's reference, and "
    "the repair came after the first scores, so no claim rests on the format (decided on 16 December 2026). Its "
    "losses stand."
)
SEEN_DECIDED = (
    "DOCX and PPTX carry no claim in this block, whatever a single measure says (decided on 17 December 2026): "
    "their reference was repaired after the first scores. Their losses stand."
)
SEEN_NO_CLAIM = {"docx": SEEN_DECIDED, "pptx": SEEN_DECIDED}  # format -> why it gives no claim in the block
NEEDS_SEEN = (
    "An extraction claim needs the block of the text a person sees ([CONDITIONS.md](CONDITIONS.md)): these rows give "
    "their losses, and no claim."
)
EXTRACTION = re.compile(
    r"(?:recall|precision|order_recall|numbers)(?:_(?:people|generated))?(?:_[a-z]+)?"
)  # keys of the old reference's rows, in either line of their origin
SEEN_MEASURES = (  # key in seen.py's formats.csv -> its label and note
    ("recall", "Words kept", "A failed file counts as 0."),
    (
        "precision",
        "Words not invented",
        PRECISION_FAILED + " A word written twice, or one that nobody sees, is charged.",
    ),
    (
        "order_recall",
        "Reading order",
        "Three-word sequences kept in order; the labels of a chart each on their own.",
    ),
    ("numbers", "Numbers kept", "Numbers of two digits or more, as a person sees them."),
)
SEEN_OWN = {  # a kind of its own, with its own words kept
    "charts": "Chart text kept",
    "shapes": "Text of shapes kept",
    "controls": "Text of controls kept",
}
SEEN_ORDER = ("pdf", "docx", "pptx", "xlsx", "xlsm", "html")  # the five formats, then the first of the others
SEEN_TWICE = (
    "pdf",
    "docx",
    "pptx",
    "html",
)  # repaired after their first scores: shown with the first version
SEEN_INTRO = (
    "A second reference of extraction, made from each file by what its program shows: everything a person sees, "
    "once, as the program shows it ([seen.py](seen.py), [CONDITIONS.md](CONDITIONS.md)). Every reader is scored "
    "against it alike, on this page's files, every text split into words by one rule. Where the reference was "
    "repaired after its first scores, each measure stands above the same measure by the first rule, which is not "
    "ranked; the order of events and the list of faults are in CONDITIONS.md. No claim rests on a format whose order "
    "of readers differs between the two versions, and DOCX and PPTX carry none in this block at all. On PDF the "
    "first rule is the old reference as it stands, and the repaired one leaves out the words that nobody sees on the "
    "page: clipped, covered, white, painted twice over or outside the page. That rule runs on MuPDF, the library under "
    "PyMuPDF4LLM: if it leans at all, it leans towards PyMuPDF4LLM. Its last row counts such words that each "
    "reader prints, at most: a common word may also stand where it is seen. Workbooks have one version, built after "
    "the repair. The reference frozen at c352707 was repaired after the freeze in three rules, by decisions "
    "recorded in CONDITIONS.md: text at opacity 0 counts as transparent, HTML is read in the character set that it declares (the labels "
    "of the WHATWG Encoding Standard), and a PDF on which nobody sees a word gets an empty reference. Each was checked "
    "against the frozen code on every development file, and no row moved (CONDITIONS.md)."
)
SEEN_LEFT = (
    "Left as they are: the automatic numbers of lists and headings are neutral, although a person sees them, since "
    "changing that after the scores would favour DocTwill; text inside pictures is not part of the reference; comment "
    "boxes that stand open are neutral, as comments are; a number that a column too narrow shows as `###` counts as "
    "its value. The numbers at a chart's scale are the program's own: neutral where the file fixes the scale, and in "
    "no file where the program chooses it. Layout and master shapes off the slide were not checked blind, nor on PDF "
    "the words outside the crop box and the second paints."
)
CHECKS = HERE / "checks.json"  # the counts of the checks that were made by hand once, on development files


def seen_pdf_check(record):
    """The blind check of the PDF rule and the words of scans without a glyph, from their record (checks.json), named
    as results on development files."""
    b, s = record["seen_pdf_blind"], record["scan_words_without_glyph"]
    return (
        f"A blind check of the PDF rule on {b['files']} ({b['date']}, [CONDITIONS.md](CONDITIONS.md)): a Claude agent, "
        f"not a person, saw the pages as pictures and said for {b['places']:,} places whether a person sees the word "
        f"there, without any score or name of a reader. It agreed on {b['seen']['agree']:,} of the "
        f"{b['seen']['rule']:,} places that the rule calls seen, and on {b['unseen']['agree']:,} of the "
        f"{b['unseen']['rule']:,} that it calls unseen ({b['unseen']['agree_when_a_piece_is_unseen']:,} when a place "
        f"that is only a piece of a word counts as not seen); {b['cannot_tell']:,} more it could not tell. "
        f"{b['hidden_second_copy']:,} of the {b['differ_or_open']:,} places that differ or stay open are a hidden "
        "second copy of a word that stands on the same page a little beside it. On scans the rule also takes out words "
        f"of the text layer that have no glyph, which a person may see printed: on {s['files']}, at most "
        f"{s['at_most_seen']:,} of the {s['tokens_taken_out']:,} tokens it takes out, against {s['words']:,} words, "
        "which changes no row. These are results on development files; no held-out file was checked."
    )


def seen_cut_note(path):
    """The sentence on the references of the held-out files (final/seen_held.sh cut): made before the frozen head in a
    seeded order, the formats in turn; of each format the page takes the beginning of that order in which every file
    was finished, and names how many files of how many that is."""
    cut = json.loads(Path(path).read_text())
    counts = ", ".join(
        f"{fmt.upper()} {c['finished']:,} of {c['files']:,}" for fmt, c in cut["formats"].items()
    )
    return (
        "The references of the held-out files were made before the frozen head, in an order seeded by the word "
        f"`{cut['order']}` and each file's name, the formats in turn ([CONDITIONS.md](CONDITIONS.md)). Of each format "
        f"the block takes the beginning of that order in which every file was finished: {counts} held-out files. A "
        "file whose reference ran over the time limit has none and stays in that count."
    )


BANK_COUNTS = ("image_occurrences", "table_merge_count", "shape_count", "merge_count")  # counts, not text
BANK_TEXT = ("paragraph_quote", "office_negative", "running_text")
BANK_STORED = ("row_column", "row_lookup")  # the questions behind the table rows with their header
BANK_PURPOSE = ("formula", "cross_sheet_formula", "named_range", "vba_declaration", "chart_source")


def seen_bank_taken(page, folder):
    """seen_bank.py's record for this page: a study of the development files (bank_seen() says so on the page), which
    the pages of the held-out files and of all files take as it is. A folder that counted the table rows of a file
    otherwise than the facts ledger is refused."""
    differ = page.take(folder, "seen_bank.py", split="dev")["checks"].get("files_whose_count_differs")
    if differ:
        raise SystemExit(f"{folder} counted the table rows of {differ} files otherwise than the facts ledger")


def bank_seen(path):
    """Lines and rows about the questions whose answer stands only in text nobody sees (seen_bank.py): the bank's
    questions on DOCX and PPTX; on XLSX and XLSM those behind the table rows with their header, with the rows with
    and without their facts, and those that ask for what is not on the sheet; and the probes of retrieval and the
    questions of the panel. Nothing where no file is given."""
    if path is None:
        return [], []
    path = Path(path)
    found = json.loads((path / "bank.json" if path.is_dir() else path).read_text())
    kinds = Counter()
    for key, n in found["kinds"].items():
        source, fmt, kind = key.split(" ", 2)
        kinds[source, fmt, kind] = n

    def total(sources, formats, chosen=None):
        return sum(
            n
            for (s, f, k), n in kinds.items()
            if s in sources and f in formats and (chosen is None or k in chosen)
        )

    docs, books = ("docx", "pptx"), ("xlsx", "xlsm")
    office = total(("bank",), docs)
    feeds = total(("bank",), docs, ("paragraph_label",))
    stored = total(("bank",), books, BANK_STORED)
    purpose = total(("bank",), books, BANK_PURPOSE)
    probes, panel = (
        total(("retrieval",), docs + books + ("html",)),
        total(("panel",), docs + books + ("html",)),
    )
    lines = [
        (
            "Questions whose answer stands only in text that nobody sees, by this reference, on the development files "
            "([seen_bank.py](seen_bank.py)):"
        ),
        "",
        (
            f"- DOCX and PPTX: {office} questions of the bank: {total(('bank',), docs, BANK_COUNTS)} counts of "
            "pictures, merged cells or shapes whose number turns up only in a part that nobody sees, "
            f"{total(('bank',), docs, BANK_TEXT)} questions of text and {total(('bank',), docs, ('chart_point',))} "
            "chart points in a long stored form or of a series that the chart does not draw. "
            + (
                "None of them feeds a number on this page."
                if not feeds
                else f"{feeds} of them feed the facts."
            )
        ),
        (
            f"- XLSX and XLSM: {stored} questions behind the table rows with their header "
            f"({total(('bank',), books, ('row_column',))} `row_column`, {total(('bank',), books, ('row_lookup',))} "
            "`row_lookup`) have their answer only in the values that the sheet stores, since the sheet shows another "
            "text than it stores. The table rows with their header are shown below with every fact and without the "
            "facts of these questions, once."
        ),
        (
            f"- XLSX and XLSM: {purpose} questions of formulas, named ranges, VBA and chart data ranges ask by purpose "
            f"for what is not on the sheet; {total(('bank',), books) - stored - purpose} other questions of the bank "
            "feed no number on this page."
        ),
        (
            f"- {plural(probes, 'literal probe')} of retrieval and {plural(panel, 'question')} of the answer panel "
            "have their answer only in text nobody sees too; they stay as they are."
        ),
    ]
    out = []
    for fmt in books:
        readers = found["table_rows"][fmt]["readers"]
        for side, label in (("", "every fact"), ("_without", "without the facts of those questions")):
            m = Measure(
                f"bank_table_rows{side}_{fmt}",
                f"Table rows kept with their header: {fmt.upper()}, {label}",
                "share",
                source=f"seen_bank.py ({tilde(str(path))})",
                ranked=False,
            )
            for e, r in readers.items():
                want, got = r[f"expected{side}"], r[f"matched{side}"]
                if want:
                    m.put(e, got / want, got, want)
            out.append(m)
    return lines, out


NUMBERS = re.compile(r"number_matched|number_expected|excused|unseen_printed|.*_matched|.*_expected")


def seen_formats(found):
    """seen.py's own rows per reader and format (formats.csv), made again from its rows per file `found`."""
    seen = by_path("claims_seen", HERE / "seen.py")
    numbers = [
        {k: (int(float(v)) if v != "" else "") if NUMBERS.fullmatch(k) else v for k, v in r.items()}
        for r in found
    ]
    return [{k: str(v) for k, v in r.items()} for r in seen.summary(numbers)]


def seen_scores(folders, page=None):
    """{(format, reader): (its row of formats.csv, {file: its row of files.csv}, folder)} of seen.py score folders,
    each a folder or (formats, folder) to take those formats only. A reader's format in two folders of one version is
    an error. With a page, each folder is taken through its record and its rows per file over the page's files make
    the rows per format again."""
    found = {}
    for item in folders:
        chosen, folder = item if isinstance(item, tuple) else (None, item)
        folder = Path(folder)
        per_file = rows(folder / "files.csv") if page is None else taken(page, folder, "seen.py")[1]
        for r in rows(folder / "formats.csv") if page is None else seen_formats(per_file):
            if chosen is None or r["format"] in chosen:
                key = r["format"], r["engine"]
                if key in found:
                    raise SystemExit(f"{key[0]} of {key[1]} stands in two score folders of one version")
                found[key] = (r, {}, folder)
        for r in per_file:
            got = found.get((r["format"], r["engine"]))
            if got and got[2] == folder:
                got[1][r["file"]] = r
    return found


def seen_value(row, files, key):
    """(value, part, whole, text, {file: value}, {file: whole} or None) of one measure of a reader on a format; None
    where it has none."""
    if key == "numbers":
        want, got = int(row["number_expected"]), int(row["number_matched"])
        per = {f: int(r["number_matched"]) for f, r in files.items()}
        wholes = {f: int(r["number_expected"]) for f, r in files.items()}
        return (got / want, got, want, None, per, wholes) if want else None
    if key in SEEN_OWN:
        value, having = num(row.get(f"{key}_recall")), num(row.get(f"{key}_files"))
        per = {
            f: int(r[f"{key}_matched"]) / int(r[f"{key}_expected"])
            for f, r in files.items()
            if r.get(f"{key}_expected") not in (None, "", "0")
        }
    else:
        value = num(row[key])
        per = {f: float(r[key]) for f, r in files.items() if r.get(key, "") != ""}
        having = len(per) if key == "order_recall" and per else num(row["files"])
    if value is None or not having:
        return None
    return value, None, int(having), f"{value:.1%} of {int(having):,} files", per, None


def places(m, readers):
    """The readers of a row from the best, at three decimals as the page shows them: readers equal there share a
    place."""
    found = defaultdict(list)
    for e in sorted(readers):
        found[round(m.cells[e]["value"], 3)].append(e)
    return [found[v] for v in sorted(found, reverse=m.higher)]


def seen_measures(folders, first=(), page=None):
    """The block of the text a person sees, {format: [Measure]}: words kept, words not invented, reading order,
    numbers kept and the kinds of their own, each repaired row followed by the same row by the first rule where the
    format has one, shown and not ranked; on PDF last the words nobody sees that each reader prints. A format whose
    order of readers differs between the versions in any measure gives no claim, nor do DOCX and PPTX; their losses
    stand (CONDITIONS.md)."""
    repaired, before = seen_scores(folders, page), seen_scores(first, page)
    formats = sorted(
        {fmt for fmt, _ in repaired},
        key=lambda f: (SEEN_ORDER.index(f) if f in SEEN_ORDER else len(SEEN_ORDER), f),
    )
    alone = [f for f in formats if f in SEEN_TWICE and not any(x == f for x, _ in before)]
    if alone:  # CONDITIONS.md: these formats are shown with their first version, or not at all
        raise SystemExit(
            f"The text a person sees of {', '.join(f.upper() for f in alone)} goes with its first version: give "
            "--seen-first"
        )
    out = {}
    for fmt in formats:
        mine = {e: v for (f, e), v in repaired.items() if f == fmt}
        own = list(
            dict.fromkeys(c[: -len("_files")] for r, _, _ in mine.values() for c in r if c.endswith("_files"))
        )
        unknown = [k for k in own if k not in SEEN_OWN and any(r[f"{k}_files"] for r, _, _ in mine.values())]
        if unknown:
            raise SystemExit(f"no label for the kinds {unknown} of {fmt}")
        sides = [("", mine, repaired)]
        if any(f == fmt for f, _ in before):
            sides.append(("first_", {e: v for (f, e), v in before.items() if f == fmt}, before))
        found, pairs, twins = [], [], []
        for key, label, note in [*SEEN_MEASURES, *((k, SEEN_OWN[k], "") for k in own if k in SEEN_OWN)]:
            made = []
            for side, scores, _ in sides:
                m = Measure(
                    f"seen_{side}{key}_{fmt}",
                    f"{label}, as a person sees it: {fmt.upper()}" + (", by the first rule" if side else ""),
                    "share",
                    source="seen.py score "
                    + ", ".join(sorted({tilde(str(folder)) for _, _, folder in scores.values()})),
                    note=note,
                    ranked=not side,
                )
                for e, (row, files, _) in scores.items():
                    got = seen_value(row, files, key)
                    if got:
                        value, part, whole, text, per, wholes = got
                        m.put(e, value, part, whole, text)
                        m.per_file[e] = per
                        if wholes is not None:
                            m.per_whole[e] = wholes
                if m.cells:
                    made.append(m)
            found += made
            if len(made) == 2:
                pairs.append(made)
            reported = {
                e: {f: num(r.get("reported")) for f, r in files.items()} for e, (_, files, _) in mine.items()
            }
            if (
                key == "precision"
                and made
                and any(n is not None for x in reported.values() for n in x.values())
            ):
                twin = words_only(
                    made[0], reported, f"Words not invented, over the files with words: {fmt.upper()}"
                )
                twins.append((made[0], twin))
                found.insert(found.index(made[-1]) + 1, twin)
        differs = False
        for a, b in pairs:
            common = set(a.cells) & set(b.cells)
            differs = differs or places(a, common) != places(b, common)
        reason = SEEN_ORDER_DIFFERS if differs else SEEN_NO_CLAIM.get(fmt, "")
        for m in found:
            if m.ranked:
                m.no_claim = reason
        for main, twin in twins:
            lead_in_both(main, twin, BOTH_LEADS)
        printed = {e: num(r.get("unseen_printed")) for e, (r, _, _) in mine.items()}
        if any(n is not None for n in printed.values()):
            m = Measure(
                f"seen_unseen_printed_{fmt}",
                f"Words nobody sees, printed (at most): {fmt.upper()}",
                "count",
                higher=False,
                source=found[0].source if found else "",
                note="A reader's words that the old reference matches and the repaired one does not.",
                ranked=False,
            )
            for e, n in printed.items():
                if n is not None:
                    m.put(e, n, text=f"{n:,.0f} words")
            found.append(m)
        out[fmt] = found
    return out


def leader(m):
    """1 where DocTwill alone leads a row, 0 where it ties for the lead, -1 where another reader leads; None where
    nobody does."""
    best = m.best()
    if not best:
        return None
    if not set(best) & set(DOCTWILL_VIEWS):
        return -1
    return 1 if all(e in DOCTWILL_VIEWS for e in best) else 0


def firsts(m):
    """Who leads a row, and by what, without the bold of the table."""
    best = m.best()
    return f"{' and '.join(NAMES.get(e, e) for e in best)} first ({m.show(best[0]).replace('**', '')})"


def folder_spec(text):
    """A score folder as PATH, or as FORMAT,FORMAT=PATH to take those formats only."""
    head, sep, tail = text.partition("=")
    return (frozenset(head.split(",")), Path(tail)) if sep and "/" not in head else Path(text)


def gate_extraction(old, seen):
    """Marks the rows of the old reference that measure extraction as giving no claim, since an extraction claim
    needs the block of the text a person sees, and returns a sentence for each such row where the block puts another
    reader first, or DocTwill alone where the old reference does not."""
    new = {m.key: m for found in seen.values() for m in found}
    lines = []
    for m in old:
        m.no_claim = NEEDS_SEEN
        other = new.get("seen_" + m.key)
        if other is None or leader(m) is None or leader(other) is None or leader(m) == leader(other):
            continue
        name = other.label.replace(", as a person sees it:", ",")
        lines.append(
            f"- {name}: the old reference puts {firsts(m)}; the text a person sees puts {firsts(other)}."
        )
    return lines


WORKBOOK_FORMATS = ("xls", "xlsx", "xlsm", "ods")
SHOWN = "header_row_shown"  # claims/shown.py: each cell of a table row as shown or as stored
OLD_RULE = "header_row_stored"  # the same facts by the bank's one form of each cell, the rule before 17 December 2026


def shown_rule(ledger, scores, files, record=None, run=None):
    """The table rows of the four workbook formats by one rule for every reader: a cell counts as shown or as stored
    (claims/shown.py; decided on 17 December 2026). Where the other readers' ledger and DocTwill's scores both have
    SHOWN, its counts become those of the rows (facet header_row_value) and the bank's one form becomes OLD_RULE,
    which the page gives once; the two must come from the same forms (the ledger's record and RUN/shown.json). Where
    neither has it, nothing changes. (ledger, scores, whether the new rule holds)."""
    in_ledger = any(r["facet"] == SHOWN for r in ledger)
    in_scores = any(SHOWN in (s.get("facets") or {}) for s in scores.values())
    if not in_ledger and not in_scores:
        return ledger, scores, False
    if not (in_ledger and in_scores):
        raise SystemExit(
            "Cells as shown or as stored: give facets/run.py and loop/score.py the same --shown, or neither "
            f"({'the other readers' if in_ledger else 'DocTwill'} have them, "
            f"{'DocTwill' if in_ledger else 'the other readers'} not)"
        )
    if record is not None and run is not None:
        mine = (record.get("references") or {}).get("shown forms")
        theirs = (
            json.loads((run / "shown.json").read_text()).get("shown forms")
            if (run / "shown.json").exists()
            else None
        )
        if mine != theirs:
            raise SystemExit(
                f"DocTwill's run {run} and the other readers' facts were scored with other shown forms"
            )

    def facet(fmt, name):
        if fmt not in WORKBOOK_FORMATS:
            return name
        return {"header_row_value": OLD_RULE, SHOWN: "header_row_value"}.get(name, name)

    ledger = [{**r, "facet": facet(r["format"], r["facet"])} for r in ledger]
    scores = {
        f: {**s, "facets": {facet(files.get(f), k): v for k, v in (s.get("facets") or {}).items()}}
        for f, s in scores.items()
    }
    return ledger, scores, True


def old_rule_line(ledger, scores, files):
    """The table rows of the workbook formats by the old rule, once, after the page's own rows by the new one."""
    facts, found, given = defaultdict(int), defaultdict(int), defaultdict(set)
    counted = set()
    for r in ledger:
        if r["facet"] != OLD_RULE or r["file"] not in files:
            continue
        if r["file"] not in counted:
            counted.add(r["file"])
            facts[r["format"]] += int(r["facts"] or 0)
        if r["engine"] in ENGINES[1:] and r["state"] != "not_applicable":
            given[r["format"]].add(r["engine"])
            found[r["format"], r["engine"]] += int(r["matched"] or 0)
    for f, s in scores.items():
        fmt = files.get(f)
        if fmt in facts and OLD_RULE in (s.get("facets") or {}):
            given[fmt].add("doctwill")
            found[fmt, "doctwill"] += int(s["facets"][OLD_RULE] or 0)
    said = [
        f"{fmt.upper()}, {facts[fmt]:,} facts: "
        + ", ".join(f"{NAMES.get(e, e)} {found[fmt, e]:,}" for e in ENGINES if e in given[fmt])
        for fmt in WORKBOOK_FORMATS
        if facts[fmt]
    ]
    return (
        "**Table rows with their header in the workbook formats: cells as shown or as stored.** Widened on 17 December "
        "2026, after the first counts. Until then a cell counted only in the one form that the bank holds: the value "
        "that XLS, XLSX and XLSM store (`1234.5`), the text that ODS shows (`1,234.50`). A person sees the shown form "
        "and a reader may print either, so neither is wrong; now a cell counts in either form, in all four formats and "
        "for every reader, and a number rounded otherwise than its cell's format counts in neither "
        "([shown.py](shown.py), [CONDITIONS.md](CONDITIONS.md)). The rows above count by the new rule. By the old "
        "one: " + "; ".join(said) + "."
    )


def facet_measures(files, scores, run_label, ledger, source="facets/run.py"):
    """Facts of the facet bank: {facet: {format: row}} of the value facts of every format that has them (XLSM compared
    as XLSX), XLSM's program facts, and the table rows with their header of every format together (shown, not
    ranked). `ledger` is the rows of facets/run.py over the page's files; a file's facts are counted once, from the
    first reader's row of it."""
    expected = defaultdict(int)
    counted = set()
    matched = defaultdict(lambda: defaultdict(int))
    expected_files = defaultdict(lambda: defaultdict(int))  # (format, facet) -> file -> facts
    matched_files = defaultdict(dict)  # reader -> (format, facet) -> file -> facts found
    states = defaultdict(lambda: defaultdict(set))  # reader -> (format, facet) -> states of its ledger rows
    for r in ledger:
        if r["file"] not in files:
            continue
        key = r["format"], r["facet"]
        if (r["file"], r["facet"]) not in counted:
            counted.add((r["file"], r["facet"]))
            expected[key] += int(r["facts"] or 0)
            expected_files[key][r["file"]] += int(r["facts"] or 0)
        if r["engine"] in ENGINES[1:]:
            states[r["engine"]][key].add(r["state"])
            matched[r["engine"]][key] += int(r["matched"] or 0)
            found = matched_files[r["engine"]].setdefault(key, defaultdict(int))
            found[r["file"]] += int(r["matched"] or 0)
    for f, s in scores.items():
        for facet, n in (s.get("facets") or {}).items():
            matched["doctwill"][files[f], facet] += int(n or 0)
            found = matched_files["doctwill"].setdefault((files[f], facet), defaultdict(int))
            found[f] += int(n or 0)

    def measure(key, label, chosen, ranked=True):
        m = Measure(
            key,
            label,
            "share",
            source=f"DocTwill: {run_label}; others: {source}",
            ranked=ranked,
        )
        want = sum(v for k, v in expected.items() if chosen(k))
        keys = [k for k in expected_files if chosen(k)]
        with_facts = {f for k in keys for f, n in expected_files[k].items() if n}
        for e in ENGINES:
            mine = {s for k in keys for s in states[e].get(k, ())}
            if mine == {"not_applicable"}:  # a reader that was given none of these files
                m.put(e, None, text="not given")
                continue
            got = sum(v for k, v in matched[e].items() if chosen(k) and k in expected)
            m.put(e, got / want if want else None, got, want)
            if e == "doctwill" or any(k in matched_files[e] for k in keys):
                mine = matched_files[e]
                m.per_file[e] = {f: sum(mine[k].get(f, 0) for k in keys if k in mine) for f in with_facts}
                m.per_whole[e] = {f: sum(expected_files[k].get(f, 0) for k in keys) for f in with_facts}
        return m

    by_facet = defaultdict(dict)
    for facet, label in VALUE_FACTS.items():
        for fmt in sorted({k[0] for k, v in expected.items() if k[1] == facet and v}):
            by_facet[facet][fmt] = measure(
                f"{facet}_{fmt}", f"{label}: {fmt.upper()}", lambda k, x=(fmt, facet): k == x
            )
    program = [
        measure(f"xlsm_{facet}", f"XLSM: {label}", lambda k, x=("xlsm", facet): k == x)
        for facet, label in PROGRAM_FACTS.items()
    ]
    together = [
        measure(
            "header_rows",
            "Table rows kept with their header, all formats together",
            lambda k: k[1] == "header_row_value",
            ranked=False,
        )
    ]
    return by_facet, program, together


def journal_measures(files, scores, run_label, found, source="journals.py"):
    """Journal tables and their rows on PDF: DocTwill's from its run, the others' from journals.py's rows `found`."""
    papers = [f for f, s in scores.items() if s.get("journal") and f in files]
    ledger = defaultdict(dict)
    for r in found:
        if r["file"] in files and r["engine"] in ENGINES[1:]:
            ledger[r["engine"]][r["file"]] = r
    out = []
    for key, label in (("table", "Journal tables found: PDF"), ("row", "Journal table rows found: PDF")):
        m = Measure(f"journal_{key}", label, "share", source=f"DocTwill: {run_label}; others: {source}")
        want = sum(scores[f]["journal_expected"][key] for f in papers)
        m.put("doctwill", sum(scores[f]["journal"][key] for f in papers) / want if want else None, None, want)
        m.cells["doctwill"]["part"] = sum(scores[f]["journal"][key] for f in papers)
        m.per_file["doctwill"] = {f: scores[f]["journal"][key] for f in papers}
        wholes = {f: scores[f]["journal_expected"][key] for f in papers}
        m.per_whole["doctwill"] = wholes
        for e in ENGINES[1:]:
            got = sum(int(ledger[e][f][f"visible_{key}_matched"]) for f in papers if f in ledger[e])
            m.put(e, got / want if want else None, got, want)
            if ledger[e]:
                m.per_file[e] = {
                    f: int(ledger[e][f][f"visible_{key}_matched"]) if f in ledger[e] else 0 for f in papers
                }
                m.per_whole[e] = wholes
        out.append(m)
    return out


def drawing_measures(files, found, source="cad/score.py"):
    """The drawing bank's questions, per reader, from cad/score.py's rows `found`: DocTwill's text view (its run's
    text) and its native view (the records of the same build)."""
    ledger = [r for r in found if r["file"] in files]
    out = []
    readers = {}
    for r in ledger:
        name = "doctwill" if r["reader"] == "doctwill" and r["representation"] == "text" else r["reader"]
        if r["reader"] == "doctwill" and r["representation"] != "text":
            name = "doctwill-native"
        readers.setdefault(name, []).append(r)
    drawings = [f for f, fmt in files.items() if fmt in DRAWINGS]
    for key, label in CAD_FACTS.items():
        m = Measure(
            f"cad_{key}",
            f"Drawings: {label}",
            "share",
            source=source,
            note="Questions of the drawing bank on the split's DWG and DXF files.",
        )
        for e in [*ENGINES, "doctwill-native"]:
            found = readers.get(e, [])
            if found and all(r["status"] == "not_applicable" for r in found):
                m.put(e, None, text="not given")
                continue
            want = sum(int(r["questions"] or 0) for r in found)
            got = sum(int(r[key] or 0) for r in found)
            m.put(e, got / want if want else None, got, want)
        out.append(m)
    m = Measure(
        "cad_files",
        "Drawings that give text",
        "count",
        source=source,
        note="An echo of the raw DXF codes or metadata alone does not count.",
    )
    for e in ENGINES:
        found = readers.get(e, [])
        if found and all(r["status"] == "not_applicable" for r in found):
            m.put(e, None, text="not given")
        else:
            m.put(e, sum(r["status"] in ("text", "native") for r in found), whole=len(drawings))
    out.insert(0, m)
    return out


RETRIEVAL = (
    ("format", "Retrieval within the format, by the old rule (answer in the top 5)"),
    ("global", "Retrieval over the whole corpus, by the old rule (answer in the top 5)"),
    ("oracle", "Retrieval within the known file, by the old rule (answer in the top 5)"),
)


def unrecorded_formats(reader="docling"):
    """The formats of which the recorded texts (comparison/results/full-files.csv, the frozen study's ledger) hold no
    text of a reader: every file of them failed."""
    found = defaultdict(set)
    for r in rows(BASE / "comparison/results/full-files.csv"):
        if r["engine"] == reader:
            found[r["format"]].add(r["status"])
    return sorted(fmt for fmt, statuses in found.items() if statuses == {"error"})


def old_retrieval_intro(missing):
    """The sentence above the block of the old rule: what it is, and that it read the recorded texts."""
    names = ", ".join(f.upper() for f in missing)
    return (
        OLD_RETRIEVAL
        + (
            f" The study read the recorded texts, which hold no Docling text of {len(missing)} formats ({names}): its "
            "cells there say so, and no 0 stands for them; nor does Docling have a value for every format together."
            if missing
            else ""
        )
        + " Its ledger pools the questions of generated test files with those of files that people made and cannot "
        "give them apart, so it leads nowhere: no value of it is in bold, and it gives no claim and no loss."
    )


def retrieval_measures():
    """The frozen retrieval study, by the old rule for a hit, per scope: {scope: {format: row}}, and every question
    together. Shown, never ranked: the one rule for a hit replaced it (CONDITIONS.md). It read the recorded texts: a
    format of which they hold no Docling text gives Docling no value, and nor does every format together."""
    ledger = [r for r in rows(BASE / "chunking/rag/results/retrieval.csv") if r["dimension"] == "format"]
    missing = {f for f in unrecorded_formats() if any(r["name"] == f for r in ledger)}
    by_scope = defaultdict(dict)
    together = []
    for scope, label in RETRIEVAL:
        for name in sorted({r["name"] for r in ledger if r["scope"] == scope}):
            whole = name == "all"
            m = Measure(
                f"old_retrieval_{scope}" + ("" if whole else f"_{name}"),
                label + (", all formats together" if whole else f": {name.upper()}"),
                "share",
                source="chunking/rag/results/retrieval.csv (frozen study; DocTwill 0.1.1 as doctwill8)",
                note=(
                    "Every question of the fixed bank; the frozen study does not split them. The old rule: a DocTwill "
                    "hit was a whole passage of up to 4,096 tokens, and two units of one passage were one place; shown, "
                    "not ranked."
                ),
                ranked=False,
            )
            m.files = "the frozen study's own questions"
            for r in ledger:
                if r["scope"] == scope and r["name"] == name:
                    engine = "doctwill" if r["engine"] == "doctwill8" else r["engine"]
                    if engine == "docling" and (name in missing or (whole and missing)):
                        m.put(engine, None, text="no text recorded" if not whole else "not given")
                    elif engine in ENGINES and (engine != "doctwill" or r["engine"] == "doctwill8"):
                        m.put(
                            engine, int(r["hit5"]) / int(r["questions"]), int(r["hit5"]), int(r["questions"])
                        )
            if whole:
                together.append(m)
            else:
                by_scope[scope][name] = m
    return by_scope, together


QUESTIONS = (
    "Questions: qa/*/dev.jsonl. Claude agents wrote them from the original files, in the way a person asks, and a "
    "second agent answered each again without seeing the first answers. Claude agents also ran the checks that removed "
    "or reworded some; no human wrote or checked them. A number counts only with its unit, unless the question names "
    "the unit; questions about what a drawing does not show are counted apart. The grader, grade.py, was frozen "
    "before the first final answer and is run by grade_frozen.py, which checks its hash and gives its own writer every "
    "column of every row: as frozen, grade.py could not write the row of a question that a reader gave no passage for."
)
FIVE_GROUPS = ("pdf", "docx", "pptx", "xlsx", "xlsm values")  # five_groups' names of the five formats
GROUP_NAMES = {
    "xlsm values": "XLSM: values, text, tables and charts",
    "formulas and macros": "XLSM: formulas and macros",
}
MACRO_GROUPS = (
    "xlsm values",
    "formulas and macros",
    "fresh macro workbooks",
)  # the mean over makers always counts
HIDDEN = "not visible on the sheet"


GRADERS = {
    # grader: (correct, correct and cited, their means over makers, words for the row)
    "rules": ("correct", "correct_cited", "maker_correct", "maker_cited", ""),
    "judge": ("judge_correct", "judge_cited", "maker_judge", "maker_judge_cited", " by the judge"),
}
JUDGE_NOTE = (
    " Graded by fixed rules and by TypeSafe (jev-1.14.0), proven against labels by a Claude agent, no human; code "
    "decides refusals, numbers, units, dates and citations. DocTwill itself calls no model: the judge belongs to the "
    "benchmark only."
)


PAIR_KEYS = {
    # grader: the paired measure for "correct" and for "correct and cited" (grade.py's pairs.csv)
    "rules": {"correct": "correct", "cited": "correct_cited"},
    "judge": {"correct": "judge_correct", "cited": "judge_cited"},
}


def by_path(name, path):
    """A benchmark script loaded as a module (they are scripts, not a package)."""
    import importlib.util
    import sys

    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


@functools.cache
def identity():
    """benchmarks/identity.py: what a folder of results was made from, and the page's checks of it."""
    return by_path("bench_identity", BASE / "identity.py")


@functools.cache
def answers_grade():
    """grade.py of the answer panel, under a name of its own."""
    return by_path("claims_grade", BASE / "answers/grade.py")


GROUP_OF = {}  # file -> its source group: the corpus manifest's group (main()), or the maker of a file outside it
MAKER_OF = {}  # file -> its maker (makers.py, from the source records only): the floor of a claim, the mean over makers
JOINED_OF = {}  # file -> its group of reading A (makers.py: one per name or registered domain, joined): a hurdle
MAKERS_RECORD = {}  # the SHA-256 of makers.py and of the makers that it gave (main()): in the page's record
PAGE = {
    "split": "",
    "largest_maker": {},
    "portals": {},
}  # the page being built (main()): its split, the largest maker's share and the unseen portals per format


def makers_rule():
    """benchmarks/claims/makers.py, which finds every file's maker."""
    return by_path("claims_makers", HERE / "makers.py")


GENERATED = {  # the corpus groups that the benchmark's own generators wrote (comparison/inventory.py), and how
    "earlier-grids": "tables in DOCX, PPTX, XLSX and PDF from the earlier generators, their cells named by made-up "
    "labels",
    "matched": "one made-up content in every format ([cross_format/fixtures.py](../cross_format/fixtures.py))",
    "field-controls": "made-up contexts of paired labels and numbers in each format "
    "([accuracy](../accuracy/README.md))",
    "merged": "tables with merged rows and columns ([merged_tables.py](../merged_tables.py))",
    "aligned": "labelled financial tables ([realworld/aligned.py](../realworld/aligned.py))",
    "assembly": "drawings ([accuracy/placements.py](../accuracy/README.md))",
    "offline": "the fixture archive [rules/matched.zip](../rules/README.md)",
}
ORIGINS = (("people", "files that people made"), ("generated", "generated test files"))
SPLIT = {}  # format -> the share of generated test files among its files in the corpus; "" -> of all files (main())
SPLIT_ABOVE = (
    0.1  # a format whose generated test files are more than a tenth of its files has its rows in two lines
)
NOT_SPLIT = (
    "Its values per file do not make its values, so it cannot be given apart for the files that people made and the "
    "generated test files: not ranked."
)
for _key, _why in list(HELD.items()):  # a held row is held in both its lines
    _family, _where = _key.rsplit("_", 1)
    for _origin, _ in ORIGINS:
        HELD[f"{_family}_{_origin}_{_where}"] = _why


def generated(file):
    """Whether a file is a generated test file: by its record of origin, the group that comparison/inventory.py gave
    it by where it came from (the corpus manifest), never by its name or its text. A file outside the corpus is one
    that people made: its record names its maker."""
    return GROUP_OF.get(file) in GENERATED


def split_shares(cases):
    """{format: share of generated test files among its files}, and "" for all files: of the corpus manifest."""
    every, made = Counter(), Counter()
    for r in cases:
        for fmt in (r["format"], ""):
            every[fmt] += 1
            made[fmt] += r.get("group") in GENERATED
    return {fmt: made[fmt] / n for fmt, n in every.items()}


def origin_key(key, origin, fmt=None):
    """The key of a row's line for one origin: before the format, where the key ends with it."""
    if fmt and key.endswith(f"_{fmt}"):
        return f"{key.removesuffix(f'_{fmt}')}_{origin}_{fmt}"
    return f"{key}_{origin}"


def origin_label(label, words, fmt=None):
    """The label of a row's line for one origin: before the format, where the label ends with it."""
    tail = f": {fmt.upper()}" if fmt else ""
    if tail and label.endswith(tail):
        return f"{label.removesuffix(tail)}, {words}{tail}"
    return f"{label}, {words}"


FILES_TEXT = re.compile(
    r"[\d.]+% of [\d,]+ files"
)  # a value written with its files, as text_measures and seen write it


def by_origin(ms, fmt=None):
    """The rows of a format (fmt None: of all formats together) whose generated test files are more than a tenth of
    its files in the corpus, each in two lines: over the files that people made and over the generated test files
    (generated()). Each reader's value is made again from its values per file (made()); the sum of both is not shown,
    so it leads nowhere. A line without files is left out. A row whose values per file do not make its values stays
    whole and is not ranked. Answer rows and times are not split."""
    if SPLIT.get(fmt or "", 0.0) <= SPLIT_ABOVE:
        return ms
    out = []
    for m in ms:
        if m.pairs is not None or m.paired is not None:
            out.append(m)
            continue
        valued = [e for e, c in m.cells.items() if c["value"] is not None]
        if not valued or not all(remade(m, e) for e in valued):
            m.ranked = False
            m.note = f"{m.note} {NOT_SPLIT}".strip()
            out.append(m)
            continue
        for origin, words in ORIGINS:
            line = Measure(
                origin_key(m.key, origin, fmt),
                origin_label(m.label, words, fmt),
                m.unit,
                m.higher,
                m.source,
                m.command,
                m.note,
                m.ranked,
            )
            line.stat, line.no_claim, line.too_few = statistic(m), m.no_claim, m.too_few
            for e, c in m.cells.items():
                per = m.per_file.get(e)
                if c["value"] is None or per is None:
                    line.put(e, None, text=c["text"])
                    continue
                mine = [f for f in per if generated(f) == (origin == "generated")]
                value = made(m, e, mine) if mine else None
                if value is None:
                    continue
                part = whole = None
                if statistic(m) == "ratio":
                    part, whole = sum(per[f] for f in mine), sum(m.per_whole[e][f] for f in mine)
                elif c["whole"] is not None and c["whole"] == len(per):
                    whole = len(mine)
                    part = sum(per[f] for f in mine) if c["part"] is not None else None
                text = None
                if c["text"] and FILES_TEXT.fullmatch(c["text"]):
                    text = f"{value:.1%} of {len(mine):,} files"
                line.put(e, value, part, whole, text)
                line.per_file[e] = {f: per[f] for f in mine}
                if e in m.per_whole:
                    line.per_whole[e] = {f: m.per_whole[e][f] for f in mine}
            if any(c["value"] is not None for c in line.cells.values()):
                out.append(line)
    return out


def origin_lines(cases, files, asked=()):
    """What the page calls generated test files, by the corpus manifest's groups: how many of the corpus, of this
    page's files and of the answer panel's files (`asked`) are, which other files came from a test suite or a
    conversion, and which formats are split."""
    groups = Counter(r.get("group") for r in cases)
    made = sum(groups[g] for g in GENERATED)
    by_group = ", ".join(f"{groups[g]:,} {g} ({why})" for g, why in GENERATED.items() if groups[g])
    hashes = {r["sha256"]: r.get("group") for r in cases}

    def suite(path, field, value, group):
        return sum(1 for r in jsonl(path) if r.get(field) == value and hashes.get(r.get("sha256")) == group)

    office = suite(BASE / "complete/manifests/rich.jsonl", "group", "fixture", "rich")
    drawings = suite(BASE / "accuracy/cad-inputs.jsonl", "sector", "Format fixtures", "drawings")
    scans = [r for r in cases if r.get("group") == "scans"]
    kinds = len({r["format"] for r in scans})
    split = sorted(
        (f for f, share in SPLIT.items() if f and share > SPLIT_ABOVE), key=lambda f: (f not in FIVE, f)
    )
    ours = sum(generated(f) for f in files)
    panel = sum(generated(f) for f in asked)
    return [
        (
            "> **Files that people made and generated test files.** A file is a generated test file when its record "
            "of origin, the group that [comparison/inventory.py](../comparison/inventory.py) gave it by where it came "
            f"from, is one of the benchmark's own generators, never by its name or its text: {made:,} of the corpus's "
            f"{len(cases):,} files, {by_group}. The other {len(cases) - made:,} count as files that people made; "
            f"among them are {office + drawings:,} files of other projects' test suites ({office:,} Office files "
            f"and {drawings:,} drawings, by their records), whose records do not say whether a person or a program "
            f"wrote them, and {groups['scans'] + groups['converted']:,} files that a program converted from a "
            f"person's file ({len(scans):,} scans, {len(scans) // kinds if kinds else 0:,} photographs in "
            f"{kinds:,} image formats, and {groups['converted']:,} PPS). {ours:,} of this page's {len(files):,} "
            f"files are generated test files. In a format whose generated test files are more than a tenth of its "
            f"files in the corpus ({', '.join(f.upper() for f in split)}), and over all formats together "
            f"({SPLIT.get('', 0.0):.0%} of the files), every row of text and of facts stands in two lines, one for "
            "the files that people made and one for the generated test files; their sum is not shown and leads "
            "nowhere. Answers and times are given over all their files"
            + (
                f"; {panel:,} of the answer panel's {len(asked):,} files are generated test files."
                if asked
                else "."
            )
        ),
    ]


@functools.cache
def spreads():
    """spread.py of this folder, under a name of its own."""
    return by_path("claims_spread", HERE / "spread.py")


def five_groups(row):
    """The answer groups of CONDITIONS.md: each of the five formats, XLSM by its values, text, tables and charts
    alone, and XLSM's program apart, by the question's type, over answerable questions only (E1, 21 December 2026).
    A question about what a drawing does not show or whose file does not hold an answer belongs to none."""
    if row.get("needs") or row["format"] not in FIVE or not answers_grade().is_answerable(row):
        return
    if row["format"] == "xlsm":
        yield "five", "formulas and macros" if row["type"] in PROGRAM_TYPES else "xlsm values"
    else:
        yield "five", row["format"]


ANSWER_FILES = (
    set()
)  # the files whose questions a page counts: its split's, and the files from outside the corpus


def answer_files(files):
    """Count the questions of these files only (a page's split and its files from outside the corpus)."""
    ANSWER_FILES.clear()
    ANSWER_FILES.update(files)
    graded_index.cache_clear()


@functools.cache
def graded_index(panel):
    """grade.py's graded.csv, its verdicts as numbers, by (reader, scope, group, name): the groups of five_groups under
    "five", and grade.py's own groups, over the files of the page (ANSWER_FILES, once a page has set them). Empty
    without it. A file outside the corpus gets its maker as source group. A row whose maker is not its file's maker in
    makers.py's table (MAKER_OF) stops the page."""
    grade = answers_grade()
    index = defaultdict(list)
    path = panel / "graded.csv"
    if path.exists():
        flags = [m for keys in PAIR_KEYS.values() for m in keys.values()]
        for i, r in enumerate(rows(path), 1):
            if ANSWER_FILES and r["file"] not in ANSWER_FILES:
                continue
            if r.get("maker", "") != maker_of(
                r["file"]
            ):  # round 5: graded with makers.py's table, or no page
                raise SystemExit(
                    f"{path}: row {i} gives its file another maker than makers.py's table: grade the panel again "
                    "through grade_frozen.py with that table"
                )
            r = {k: v for k, v in r.items() if k not in flags or v != ""}  # a grader that did not grade it
            r = {**r, **{k: int(r[k] in ("1", "True")) for k in flags if k in r}}
            if r["file"] not in GROUP_OF and r.get("maker"):
                GROUP_OF[r["file"]] = f"maker {r['maker']}"
            for _, name in five_groups(r):
                index[r["arm"], r["scope"], "five", name].append(r)
            for group, name in grade.groups(r):
                index[r["arm"], r["scope"], group, name].append(r)
    return index


def graded_rows(found, column):
    """[(question, file, 1 or 0)] of `column`; None unless every row has the column."""
    if not found or not all(column in r for r in found):
        return None
    return [(r["question_id"], r["file"], int(r[column])) for r in found]


def file_shares(found, column):
    """Per file, the share of its questions that `column` marks right; None unless every row has the column."""
    if not found or not all(column in r for r in found):
        return None
    per = defaultdict(list)
    for r in found:
        per[r["file"]].append(r[column])
    return {f: sum(v) / len(v) for f, v in per.items()}


def group_rows(panel, scope, name, group="five"):
    """One row per reader of a group (five_groups' under "five", else grade.py's own), as grade.py's summary.csv gives
    them, built from graded.csv over the page's files with grade.py's own statistics."""
    grade = answers_grade()
    index = graded_index(panel)
    out = []
    for arm in sorted({a for a, s, g, n in index if s == scope and g == group and n == name}):
        mine = index[arm, scope, group, name]
        makers, top, _ = grade.concentration(mine)
        row = {
            "arm": arm,
            "scope": scope,
            "group": group,
            "name": name,
            "questions": len(mine),
            "files": len({r["file"] for r in mine}),
            "makers": makers,
            "main": "makers" if top is not None and top > grade.FIFTH else "questions",
        }
        if all("outcome" in r for r in mine):  # what code decides, no grader: units missing and refusals
            refused = [r for r in mine if r["outcome"] == "refused"]
            given = [r for r in refused if r.get("rule") != "no passage"]
            row["value_only"] = sum(r.get("unit_check") == "value only" for r in mine)
            row["refused_given"] = sum(r.get("evidence_given") in ("1", "True") for r in given)
            row["refused_missing"] = sum(r.get("evidence_given") not in ("1", "True") for r in given)
            row["nothing_sent"] = len(refused) - len(given)
        for column, maker in (
            ("correct", "maker_correct"),
            ("correct_cited", "maker_cited"),
            ("judge_correct", "maker_judge"),
            ("judge_cited", "maker_judge_cited"),
        ):
            if all(column in r for r in mine):
                row[column] = sum(r[column] for r in mine)
                for suffix, v in zip(("", "_low", "_high"), grade.over_makers(mine, column), strict=True):
                    row[maker + suffix] = "" if v is None else v
        out.append(row)
    return out


def five_pairs(panel, scope, name, group="five"):
    """Rows as in pairs.csv for a group, with grade.py's own paired test, from graded.csv over the page's files."""
    grade = answers_grade()
    index = graded_index(panel)
    arms = sorted({a for a, s, g, n in index if s == scope and g == group and n == name})
    found = []
    for view in (v for v in DOCTWILL_VIEWS if v in arms):
        for other in (a for a in arms if a != view):
            a, b = index[view, scope, group, name], index[other, scope, group, name]
            for m in (k for keys in PAIR_KEYS.values() for k in keys.values()):
                if all(m in r for r in a + b):
                    result = grade.paired(a, b, m)
                    if result:
                        found.append(
                            {"scope": scope, "arm": view, "other": other, "measure": m, "group": name}
                            | result
                        )
    return found


def units_of(rows_, key, by_maker):
    """What a format's value is resampled over, so that the value is the sum of the firsts over the sum of the
    seconds: per file, its count of `key` and its questions; per maker, its share and 1."""
    per = defaultdict(list)
    for r in rows_:
        per[r["maker"] if by_maker else r["file"]].append(r[key])
    if by_maker:
        return [(sum(v) / len(v), 1) for _, v in sorted(per.items())]
    return [(sum(v), len(v)) for _, v in sorted(per.items())]


def paired_units(a_rows, b_rows, key, by_maker):
    """units_of the difference a - b on the questions both readers were asked, and the count of those questions."""
    a = {r["question_id"]: r for r in a_rows}
    b = {r["question_id"]: r for r in b_rows}
    common = sorted(set(a) & set(b))
    diff = [{"file": a[q]["file"], "maker": a[q].get("maker"), key: a[q][key] - b[q][key]} for q in common]
    return units_of(diff, key, by_maker), len(common)


def five_mean(per_format, samples=2000, seed=29):
    """The plain mean over formats of each one's value, and its 95 percent interval from resampling each format's
    units on its own (units_of)."""

    def value(units):
        return sum(h for h, _ in units) / sum(n for _, n in units)

    point = sum(map(value, per_format)) / len(per_format)
    rng = random.Random(seed)
    draws = sorted(
        sum(value(rng.choices(u, k=len(u))) for u in per_format) / len(per_format) for _ in range(samples)
    )
    return point, draws[int(0.025 * samples)], draws[int(0.975 * samples) - 1]


def answer_pairs(panel, scope, group, name, key, by_maker):
    """For each DocTwill view and other reader, the paired difference of a row on the same questions under each
    grader: {(view, other): {grader: (difference, low, high, count)}}, as a mean over makers (count: makers) where the
    row counts makers, else over questions (count: questions). From grade.py's pairs.csv, or for a group of
    five_groups from its graded.csv (five_pairs). Empty without either."""
    found = defaultdict(dict)
    chosen = five_pairs(panel, scope, name, group)
    columns = ("maker_difference", "maker_low", "maker_high", "makers")
    if not by_maker:
        columns = ("difference", "low", "high", "questions")
    for r in chosen:
        for grader, measures in PAIR_KEYS.items():
            if r["measure"] == measures[key] and all(r.get(c, "") not in ("", None) for c in columns):
                found[r["arm"], r["other"]][grader] = tuple(num(r[c]) for c in columns)
    return found


def answer_measures(panel):
    """Answer rows in the order of CONDITIONS.md: each of the five formats ("five") and their mean ("five mean", the
    main number), formulas and macros ("program"), the drawings, the files from outside the corpus, the other formats
    with HTML first ("other"), and every question together ("all"). Only the main grader's rows are ranked; the other
    stands beside them. Drawings and every question together are not ranked. Where one maker made more than a fifth
    of a group's files, and for macro workbooks always, the mean over makers is the row that counts; the plain share
    stands beside it, shown but not ranked. A ranked row claims against another reader only through its paired
    differences under both graders, and a format alone only with enough questions (pair_line)."""
    out = defaultdict(list)
    if panel is None or not (panel / "summary.csv").exists():
        return out
    summary = rows(panel / "summary.csv")
    main_grader = (summary[0].get("main_grader") or "rules") if summary else "rules"
    graders = [g for g in GRADERS if g == "rules" or all(r.get("judge_share", "") != "" for r in summary)]
    others = {r["name"] for r in summary if r["group"] == "format"} - set(FIVE) - set(DRAWINGS)
    specs = [
        *(("five", "five", name, True) for name in FIVE_GROUPS),
        ("program", "five", "formulas and macros", True),
        ("drawings", "focus", "drawings", False),
        (HIDDEN, "needs", HIDDEN, False),
        ("fresh macro workbooks", "focus", "fresh macro workbooks", True),
        ("fresh drawings", "focus", "fresh drawings", False),
        *(("other", "format", name, True) for name in sorted(others, key=lambda f: (f != FIRST_OTHER, f))),
        ("all", "all", "all", False),
    ]
    for section, group, name, ranked in specs:
        for scope in ("global", "known"):
            chosen = group_rows(panel, scope, name, group)
            source = f"{panel}/graded.csv over this page's files, grouped as CONDITIONS.md says"
            if chosen:
                out[section] += group_measures(
                    panel, chosen, (group, name, scope), ranked, graders, main_grader, source
                )
    for scope in ("global", "known"):
        out["five mean"] += mean_measures(panel, scope, graders, main_grader)
        out["unanswerable"] += unanswerable_measures(panel, scope)
    return out


def known_without_document(panel):
    """The questions with an answer that the model answered right with no document (panel.py --without-document,
    graded by grade.py), by the main grader, and the page's line on them. 無法判定 to a question without an answer is
    right there too, but nothing about it is known without a file, so those questions stay."""
    path = panel / "graded.csv"
    if not path.exists():
        raise SystemExit(f"{path} is missing: grade the panel without a document first")
    found = [
        r
        for r in rows(path)
        if r["arm"] == "none"
        and r.get("answerable", "1") in ("1", "True")
        and (not ANSWER_FILES or r["file"] in ANSWER_FILES)
    ]
    summary = rows(panel / "summary.csv") if (panel / "summary.csv").exists() else []
    main_grader = (summary[0].get("main_grader") or "rules") if summary else "rules"
    column = "correct" if main_grader == "rules" else "judge_correct"
    known = {r["question_id"] for r in found if r.get(column) in ("1", "True")}
    asked = len({r["question_id"] for r in found})
    line = (
        f"Without any document, the model answered {len(known):,} of the {asked:,} questions that have an answer "
        f"({len(known) / asked:.1%}) right, by the {'rules' if main_grader == 'rules' else 'judge'} "
        f"({panel}/graded.csv): those answers are known without a file. The main table again without them:"
        if asked
        else f"{panel}/graded.csv holds no question with an answer"
    )
    return known, [line]


def answers_beyond(panel, known, out):
    """The five formats and their mean again, over the graded rows of PANEL without the questions in `known`. Those
    rows are written to OUT/answers-beyond-no-document, beside a copy of summary.csv, and scored as a panel."""
    folder = out / "answers-beyond-no-document"
    folder.mkdir(parents=True, exist_ok=True)
    with (panel / "graded.csv").open(newline="", encoding="utf-8") as f:
        reader = csv.DictReader(f)
        kept = [r for r in reader if r["question_id"] not in known]
        fields = reader.fieldnames
    with (folder / "graded.csv").open("w", newline="", encoding="utf-8") as f:
        writer = csv.DictWriter(f, fields, lineterminator="\n")
        writer.writeheader()
        writer.writerows(kept)
    (folder / "summary.csv").write_bytes((panel / "summary.csv").read_bytes())
    found = answer_measures(folder)
    out_rows = found["five"] + found["five mean"]
    for m in out_rows:
        m.key = f"beyond_no_document_{m.key}"
        m.label = f"{m.label}, without the {len(known):,} questions answered right without a document"
    return out_rows


def group_measures(panel, chosen, where, ranked, graders, main_grader, source):
    """The answer rows of one group and scope: per grader, the share of answers correct and of answers correct and
    cited, as a mean over makers where makers count; for every question together, also the answers with no unit and
    the refusals."""
    group, name, scope = where
    index = graded_index(panel)
    out = []
    known = all(r.get("maker_correct", "") != "" for r in chosen)
    by_maker = known and (name in MACRO_GROUPS or any(r.get("main") == "makers" for r in chosen))
    slug = f"answers_{scope}_{name.replace(' ', '_')}"
    shown = GROUP_NAMES.get(name, name.upper() if group in ("five", "format") else name)
    ours = next((r for r in chosen if r["arm"] == "doctwill"), chosen[0])
    questions = int(ours["questions"])
    units = int(ours["makers"] or 0) if by_maker else int(ours.get("files") or 0)
    counts_makers = by_maker
    if (
        PAGE["split"] == "unseen"
    ):  # the unseen set: 30 questions from 10 makers, its files' makers by makers.py
        asked = index.get((ours["arm"], scope, group, name), [])
        units, counts_makers = len({maker_of(r["file"]) for r in asked}), True
    too_few = ""
    if questions < ENOUGH_QUESTIONS or units < ENOUGH_UNITS:
        too_few = f"{questions} questions from {units} {'makers' if counts_makers else 'files'}"
    for grader in graders:
        correct, cited, maker_correct, maker_cited, words = GRADERS[grader]
        main = grader == main_grader
        rank = main and ranked
        tail = "" if grader == "rules" else "_judge"
        note_grader = JUDGE_NOTE if len(graders) > 1 else ""
        if not main:
            whose = "rules'" if main_grader == "rules" else "judge's"
            note_grader += f" The {whose} rows are the main number; these stand beside them, not ranked."
        for key, label in (("correct", "correct"), ("cited", "correct and cited")):
            if by_maker:
                column = maker_correct if key == "correct" else maker_cited
                m = Measure(
                    f"{slug}_{key}{tail}_makers",
                    f"Answers {label}{words} ({shown}, {scope} search), mean over {chosen[0]['makers']} makers",
                    "share",
                    source=source,
                    note=(
                        f"{QUESTIONS} Each maker counts once, its questions averaged first; 95% interval over "
                        f"makers.{note_grader}"
                    ),
                    ranked=rank,
                )
                for r in chosen:
                    v, lo, hi = num(r[column]), num(r[column + "_low"]), num(r[column + "_high"])
                    m.put(r["arm"], v, text=None if v is None else f"{v:.1%} ({lo:.1%}–{hi:.1%})")
                    found = index.get((r["arm"], scope, group, name))
                    shares = file_shares(found, PAIR_KEYS[grader][key])
                    if shares is not None:
                        m.per_file[r["arm"]] = shares
                        m.graded[r["arm"]] = graded_rows(found, PAIR_KEYS[grader][key])
                if rank:
                    m.pairs = answer_pairs(panel, scope, group, name, key, True)
                    m.too_few = too_few
                out.append(m)
            unranked = by_maker or name in MACRO_GROUPS or not rank
            note = QUESTIONS
            if by_maker:
                note += " The plain share stands beside the mean over makers and is not ranked."
            elif name in MACRO_GROUPS:
                note += (
                    " A file has no known maker, so there is no mean over makers and this row is not ranked."
                )
            m = Measure(
                f"{slug}_{key}{tail}",
                f"Answers {label}{words} ({shown}, {scope} search)" + (", plain share" if by_maker else ""),
                "share",
                source=source,
                note=note + note_grader,
                ranked=not unranked,
            )
            for r in chosen:
                part = int(r[correct if key == "correct" else cited])
                m.put(r["arm"], part / int(r["questions"]), part, int(r["questions"]))
                found = index.get((r["arm"], scope, group, name))
                shares = file_shares(found, PAIR_KEYS[grader][key])
                if shares is not None:
                    m.per_file[r["arm"]] = shares
                    m.graded[r["arm"]] = graded_rows(found, PAIR_KEYS[grader][key])
            if not unranked:
                m.pairs = answer_pairs(panel, scope, group, name, key, False)
                m.too_few = too_few
            out.append(m)
    if name == "all" and all(r.get("value_only", "") != "" for r in chosen):
        m = Measure(
            f"{slug}_value_only",
            f"Answers with the right value but no unit ({name}, {scope} search)",
            "share",
            source=source,
            note=(
                f"{QUESTIONS} Counted as correct only when the question names the unit, the unit only "
                "counts things, or the answer itself has none; shown, not ranked."
            ),
            ranked=False,
        )
        for r in chosen:
            part = int(r["value_only"])
            m.put(r["arm"], part / int(r["questions"]), part, int(r["questions"]))
        out.append(m)
    if name == "all" and all(r.get("refused_given", "") != "" for r in chosen):
        for column, label, said in REFUSALS:
            m = Measure(
                f"{slug}_{column}",
                f"{label} ({name}, {scope} search)",
                "share",
                source=source,
                note=(
                    f"{QUESTIONS} Questions that have an answer, where {said}. Code decides these; no grader "
                    "judges them. Shown, not ranked."
                ),
                ranked=False,
            )
            for r in chosen:
                part = int(r[column])
                m.put(r["arm"], part / int(r["questions"]), part, int(r["questions"]))
            out.append(m)
    return out


REFUSALS = (
    (
        "refused_given",
        "Refused by the model although the passage that holds the answer was given",
        "the passage that holds the answer was among those given, and the model still answered 無法判定",
    ),
    (
        "refused_missing",
        "Refused by the model, the passage that holds the answer not given",
        "the search did not give the passage that holds the answer, and the model answered 無法判定",
    ),
    (
        "nothing_sent",
        "Nothing sent, the search found no passage",
        "the search found no passage, so nothing was sent; it counts as a refusal",
    ),
)


def mean_measures(panel, scope, graders, main_grader):
    """The mean of the five formats, per grader: the plain mean of the five formats' values (each its share of
    questions, or its mean over makers where makers count), with its interval from resampling each format on its own;
    for the main grader with the paired differences of each DocTwill view against every other reader under both
    graders. Empty unless every one of the five formats has questions."""
    grade = answers_grade()
    every = graded_index(panel)
    index = {(a, s, n): v for (a, s, g, n), v in every.items() if g == "five"}
    arms = sorted({a for a, s, n in index if s == scope and n in FIVE_GROUPS})
    if not arms or any(not index.get((a, scope, n)) for a in arms for n in FIVE_GROUPS):
        return []
    by_maker = {}
    for n in FIVE_GROUPS:
        found = index[arms[0], scope, n]
        _, top, _ = grade.concentration(found)
        known = all(r.get("maker") for r in found)
        by_maker[n] = known and (n in MACRO_GROUPS or (top is not None and top > grade.FIFTH))
    # macro workbooks count by maker always: without their makers the mean cannot follow the conditions
    unknown = any(n in MACRO_GROUPS and not by_maker[n] for n in FIVE_GROUPS)
    counted = ", ".join(
        f"{GROUP_NAMES.get(n, n.upper())} by {'maker' if by_maker[n] else 'question'}" for n in FIVE_GROUPS
    )
    out = []
    for grader in graders:
        correct, cited, _, _, words = GRADERS[grader]
        main = grader == main_grader and not unknown
        for key, label in (("correct", "correct"), ("cited", "correct and cited")):
            column = correct if key == "correct" else cited
            if not all(column in r for a in arms for n in FIVE_GROUPS for r in index[a, scope, n]):
                continue
            m = Measure(
                f"answers_{scope}_five_{key}" + ("" if grader == "rules" else "_judge"),
                f"Answers {label}{words}: mean of the five formats ({scope} search)",
                "share",
                source=f"{panel}/graded.csv, grouped as CONDITIONS.md says",
                note=(
                    f"{QUESTIONS} The plain mean of the five formats' values ({counted}); 95% interval from "
                    "resampling each format on its own."
                    + (
                        " The makers of the XLSM files are not known, so this mean is shown, not ranked."
                        if unknown
                        else ""
                        if main
                        else " Shown beside the main grader's mean, not ranked."
                    )
                ),
                ranked=main,
            )
            for a in arms:
                v, lo, hi = five_mean(
                    [units_of(index[a, scope, n], column, by_maker[n]) for n in FIVE_GROUPS]
                )
                m.put(a, v, text=f"{v:.1%} ({lo:.1%}–{hi:.1%})")
                m.per_file[a] = file_shares([r for n in FIVE_GROUPS for r in index[a, scope, n]], column)
                m.graded[a] = graded_rows([r for n in FIVE_GROUPS for r in index[a, scope, n]], column)
            if main:
                m.pairs = defaultdict(dict)
                for view in (v for v in DOCTWILL_VIEWS if v in arms):
                    for other in (o for o in arms if o != view):
                        for g, keys in PAIR_KEYS.items():
                            mine = [index[view, scope, n] + index[other, scope, n] for n in FIVE_GROUPS]
                            if not all(keys[key] in r for found in mine for r in found):
                                continue
                            paired = [
                                paired_units(
                                    index[view, scope, n], index[other, scope, n], keys[key], by_maker[n]
                                )
                                for n in FIVE_GROUPS
                            ]
                            if all(units for units, _ in paired):
                                d, lo, hi = five_mean([units for units, _ in paired], seed=31)
                                m.pairs[view, other][g] = (d, lo, hi, sum(count for _, count in paired))
            out.append(m)
    return out


def unanswerable_measures(panel, scope):
    """Unanswerable questions (`answerable = 0` in graded.csv), reported apart from the main answerable numbers
    (E1, 21 December 2026): rightly declined (reader supplied passages and model refused; a silent/no-passage reader
    gets no credit) and answered although the file does not hold the answer."""
    grade = answers_grade()
    every = graded_index(panel)
    arms = sorted({a for a, s, g, n in every if s == scope and g == "answerable" and n == "no"})
    if not arms:
        return []
    source = f"{panel}/graded.csv over this page's files, unanswerable questions (answerable = 0)"
    declined = Measure(
        f"answers_{scope}_unanswerable_declined",
        f"Refused when the file does not hold the answer ({scope} search)",
        "share",
        source=source,
        note=(
            "Questions whose file does not hold the answer (answerable = 0 in graded.csv), reported apart from the "
            "main answerable numbers. Rightly declined: the reader supplied passages (passages > 0, rule != 'no "
            "passage') and the model refused; a reader that supplied no passage gets no credit."
        ),
        ranked=False,
    )
    answered = Measure(
        f"answers_{scope}_unanswerable_answered",
        f"Answered although the file does not hold the answer ({scope} search)",
        "share",
        higher=False,
        source=source,
        note=(
            "Questions whose file does not hold the answer (answerable = 0 in graded.csv) where the model still gave "
            "an answer (outcome = 'wrong'). Lower is better; remaining questions had no passage sent or an invalid "
            "reply."
        ),
        ranked=False,
    )
    for a in arms:
        mine = every[a, scope, "answerable", "no"]
        dec_rows = [{**r, "_v": grade.unanswerable_declined(r)} for r in mine]
        ans_rows = [{**r, "_v": int(r.get("outcome") == "wrong")} for r in mine]
        dv, dlo, dhi = grade.bootstrap(dec_rows, "_v")
        av, alo, ahi = grade.bootstrap(ans_rows, "_v")
        dpart = sum(r["_v"] for r in dec_rows)
        apart = sum(r["_v"] for r in ans_rows)
        declined.put(
            a,
            dv,
            text=f"{dv:.1%} ({dpart:,}/{len(mine):,}, {dlo:.1%}–{dhi:.1%})",
            part=dpart,
            whole=len(mine),
        )
        answered.put(
            a,
            av,
            text=f"{av:.1%} ({apart:,}/{len(mine):,}, {alo:.1%}–{ahi:.1%})",
            part=apart,
            whole=len(mine),
        )
    return [declined, answered]


FRESH_READERS = (
    "doctwill",
    "doctwill-ingest",
    "tika",
    "tika-macros",
    "xberg",
    "docling",
    "markitdown",
    "pymupdf4llm",
)


def in_split(sha, split):
    """Whether a file named by its SHA-256 is of a page's split; no file from outside the unseen set is of it."""
    return split != "unseen" and (split == "all" or (sha[0] in DEV) == (split == "dev"))


def fresh_files(folder, split):
    """{file: its source row} of a second source folder (dist/fresh), over a page's split."""
    if folder is None:
        return {}
    sources = by_path("speed_run", BASE / "speed/run.py").source_rows(folder)
    return {r["file"]: r for r in sources if in_split(r["sha256"], split)}


def fresh_measures(folder, text_run, split, page=None):
    """Rows for the files of a second source folder (dist/fresh) of the page's split: files giving text, and for
    workbooks the files whose text shows VBA source, per reader of a run.py text run over it, taken through its record.
    Returns (workbook rows, drawing rows, makers)."""
    if folder is None or not text_run:
        return [], [], {}
    runs = [text_run] if isinstance(text_run, Path) else list(text_run)
    latest, where = {}, {}  # a later run's answer for a file stands in the place of an earlier one (--again)
    for run in runs:
        if page is None:
            found = [{"engine": p.stem, **r} for p in sorted((run / "text").glob("*.csv")) for r in rows(p)]
        else:
            found = taken(page, run / "text", "speed/run.py text", own=False)[1]
        for r in found:
            latest[r["engine"], r["file"]] = r
            where[r["engine"], r["file"]] = run
    answered = list(latest.values())
    vba = by_path("facts", HERE / "facts.py").VBA
    chosen = fresh_files(folder, split)
    for f, r in chosen.items():  # outside the corpus, a file's maker is its source group
        GROUP_OF.setdefault(
            f, f"maker {r.get('maker') or f}"
        )  # its maker: makers.jsonl, which holds the fresh files
    families = {
        "workbooks": [f for f, r in chosen.items() if r["format"] not in DRAWINGS],
        "drawings": [f for f, r in chosen.items() if r["format"] in DRAWINGS],
    }
    makers = {k: len({chosen[f].get("maker") or f for f in v}) for k, v in families.items()}
    source = f"run.py text over {folder} ({', '.join(f'{run}/text' for run in runs)})"
    out = {"workbooks": [], "drawings": []}
    for family, files in families.items():
        if not files:
            continue
        label = "Fresh macro workbooks" if family == "workbooks" else "Fresh drawings"
        read = Measure(f"fresh_{family}_read", f"{label}: files giving text", "share", source=source)
        shows = Measure(
            f"fresh_{family}_vba",
            f"{label}: files whose text shows VBA source",
            "share",
            source=source,
            note="A VBA procedure declaration (Sub, Function, Property) on its own line. DocTwill ingest() gives "
            "procedures as records, which this test does not count; the presence tests on the corpus show them.",
        )
        for engine in FRESH_READERS:
            found = {r["file"]: r for r in answered if r["engine"] == engine and r["file"] in set(files)}
            if not found:
                continue  # a reader of PDF files only, before other files
            ok = [f for f in files if found.get(f, {}).get("status") == "ok"]
            read.put(engine, len(ok) / len(files), len(ok), len(files))
            if family == "workbooks":
                with_vba = sum(
                    bool(
                        vba.search(
                            (where[engine, f] / "text" / engine / (f + ".txt")).read_text(encoding="utf-8")
                        )
                    )
                    for f in ok
                )
                shows.put(engine, with_vba / len(files), with_vba, len(files))
        out[family] += [read, *([shows] if family == "workbooks" else [])]
    return out["workbooks"], out["drawings"], makers


def program_measures(folder, page=None):
    """What each source of text gives of the XLSM files' program at all (facts.py presence tests), over the page's
    files: with a page, facts.py's folder is taken through its record and its rows per file are counted over the
    split."""
    if folder is None or not (folder / "presence.csv").exists():
        return []
    keep = None
    if page is not None:
        keep = {r["file"] for r in taken(page, folder, "facts.py", reader="source")[1]}
    totals = defaultdict(lambda: [0, 0])
    per_file = defaultdict(dict)  # (source, test) -> file -> facts present
    wholes = defaultdict(dict)  # (source, test) -> file -> facts
    for r in rows(folder / "presence.csv"):
        if keep is not None and r["file"] not in keep:
            continue
        totals[r["source"], r["test"]][0] += int(r["present"])
        totals[r["source"], r["test"]][1] += int(r["facts"])
        per_file[r["source"], r["test"]][r["file"]] = int(r["present"])
        wholes[r["source"], r["test"]][r["file"]] = int(r["facts"])
    capability = defaultdict(Counter)
    with_vba = defaultdict(dict)  # source -> file -> 1 where its text shows VBA source
    for r in rows(folder / "capability-files.csv"):
        if keep is None or r["file"] in keep:
            capability[r["source"]].update(
                files=1, with_text=int(r["with_text"]), with_vba=int(r["with_vba"])
            )
            with_vba[r["source"]][r["file"]] = int(r["with_vba"])
    about = json.loads((folder / "facts.json").read_text()) if (folder / "facts.json").exists() else {}
    used = "; ".join(f"{k}: {v}" for k, v in about.items())
    source = f"facts.py over the facet bank rag-0.2.0.dev8 ({folder}{'; ' + used if used else ''})"
    out = []
    m = Measure(
        "xlsm_vba_source", "XLSM, in any form: files whose text shows VBA source", "count", source=source
    )
    for e in PROGRAM_SOURCES:
        c = capability.get(e)
        if e == "pymupdf4llm":
            m.put(e, None, text="not given")
        elif c:
            m.put(e, int(c["with_vba"]), whole=int(c["files"]))
            m.per_file[e] = with_vba[e]
    out.append(m)
    for test, label in PROGRAM:
        m = Measure(
            f"xlsm_any_{test}",
            f"XLSM, in any form: {label}",
            "share",
            source=source,
            note="A plain presence test.",
        )
        for e in PROGRAM_SOURCES:
            got, want = totals.get((e, test), (0, 0))
            if e == "pymupdf4llm":
                m.put(e, None, text="not given")
            elif want:
                m.put(e, got / want, got, want)
                m.per_file[e] = per_file[e, test]
                m.per_whole[e] = wholes[e, test]
        out.append(m)
    return out


@functools.cache
def timing(speed, page=None):
    """A timing run over the page's files, (engines, summaries, plan): each reader's times per file from its own passes
    (report.py's load_run), never from a partial report. With a page, the report is taken through its record, and the
    page keeps the files of its split."""
    if speed is None or not (speed / "plan.json").exists() or not (speed / "files").is_dir():
        return None
    whole_run(speed)
    report = by_path("speed_report", BASE / "speed/report.py")
    plan = json.loads((speed / "plan.json").read_text())
    engines, summaries = report.load_run(speed, plan["timeout_s"])
    if page is not None:
        keep = {r["file"] for r in taken(page, speed / "report", "speed/report.py")[1]}
        engines = {e: {f: x for f, x in files.items() if f in keep} for e, files in engines.items()}
        engines = {e: files for e, files in engines.items() if files}
    return engines, summaries, plan


def whole_run(speed):
    """Refuse the times of a timing report that report.py made with --partial: a pass of it did not time every file."""
    about = speed / "report/report.json"
    if about.exists() and json.loads(about.read_text()).get("partial"):
        raise SystemExit(f"The timing report of {speed} is partial: a pass did not time every file")


def format_speed_measures(timed, formats, label="", prefix="", ranked=True, source="the timing run"):
    """Time and peak memory per file of each format, for every reader timed on it, from the timing run's times per
    file (timing()) over the page's files, by report.py's own rule for a format's row."""
    if timed is None:
        return []
    engines = timed[0]
    report = by_path("speed_report", BASE / "speed/report.py")
    void = report.memory_void(
        timed[2]
    )  # a Linux run before the peaks were counted once: no memory value counts
    chosen = [{k: "" if v is None else str(v) for k, v in r.items()} for r in report.format_rows(engines)]
    chosen = [r for r in chosen if r["format"] in formats]
    out = []
    for fmt in formats:
        mine = {r["engine"]: r for r in chosen if r["format"] == fmt}
        if not mine:
            continue
        where = f": {fmt.upper()}" + (f", {label}" if label else "")
        m = Measure(
            f"{prefix}speed_median_{fmt}",
            "Median time per file read" + where,
            "ms",
            higher=False,
            source=source,
            ranked=ranked,
        )
        t = Measure(
            f"{prefix}speed_total_{fmt}",
            "Time for every file, failures counted" + where,
            "s",
            higher=False,
            source=source,
            ranked=ranked,
        )
        k = Measure(
            f"{prefix}memory_peak_{fmt}",
            "Memory of the warm process while it reads, median" + where,
            "MiB",
            higher=False,
            source=source,
            note="The resident size of the reader's warm process at its highest during the call, with what it holds "
            "before (models, a runtime), plus the highest resident size of the processes that the call starts, "
            "sampled from outside: two peaks that need not fall at the same moment, so an upper limit. Beside it, "
            "the rise during the call. Memory on the graphics card is not in it: it is given apart. A call that was "
            "killed is left out.",
            ranked=ranked,
        )
        if void:
            k.note = f"Void, so no value is shown: {void}. " + k.note
        for e in mine:
            got = {f: x for f, x in engines.get(e, {}).items() if x["format"] == fmt}
            if got:
                m.per_file[e] = {f: 1000 * x["s"] for f, x in got.items() if x["status"] == "ok"}
                t.per_file[e] = {f: x["s"] for f, x in got.items()}
                k.per_file[e] = {f: x["peak_mib"] for f, x in got.items() if x["peak_mib"]}
        for e, r in mine.items():
            read, files = int(r["read"]), int(r["files"])
            median_ms = num(r["median_ms_read"])
            m.put(
                e,
                median_ms if read else None,
                text=None if median_ms is None else f"{median_ms:,.1f} ms ({read}/{files} read)",
            )
            total = num(r["total_s_all_files"])
            if read:
                t.put(e, total, whole=files)
            else:  # a reader that read no file is not ranked, however quick its failures were
                t.put(e, None, text=None if total is None else f"{total:,.1f} s, no file read")
            peak, rise, card = (
                num(r.get(c)) for c in ("peak_mib_median", "rise_mib_median", "gpu_peak_mib_median")
            )
            said = None if peak is None or rise is None else f"{peak:,.0f} MiB, rise {rise:,.1f} MiB"
            if said and card:
                said += f"; graphics card {card:,.0f} MiB"
            k.put(e, peak, text="void" if void else said)
        m.paired = paired_medians(m.per_file)
        k.stat = "median"
        out += [m, t, k]
    return out


def paired_medians(per_file):
    """{(view, other): (DocTwill's median, the other's, files)} over the files that both read, from {reader: {file:
    ms}} of the files each read."""
    import statistics

    found = {}
    for view in DOCTWILL_VIEWS:
        ours = per_file.get(view)
        if not ours:
            continue
        for other, theirs in per_file.items():
            both = sorted(set(ours) & set(theirs))
            if other not in DOCTWILL_VIEWS and both:
                found[view, other] = (
                    statistics.median(ours[f] for f in both),
                    statistics.median(theirs[f] for f in both),
                    len(both),
                )
    return found


def speed_measures(timed, source="the timing run"):
    """Time and memory over all formats together, from the times per file over the page's files (shown, not ranked),
    by report.py's own rule for a reader's row."""
    if timed is None:
        return []
    report = by_path("speed_report", BASE / "speed/report.py")
    engines = {r["engine"]: r for r in report.engine_rows(*timed)}
    void = report.memory_void(timed[2])
    out = []
    m = Measure(
        "speed_total",
        "Time for every file given, failures counted, all formats together",
        "s",
        higher=False,
        source=source,
        ranked=False,
    )
    for e, r in engines.items():
        m.put(e, num(r.get("total_s_all_files")), whole=num(r.get("files")))
    out.append(m)
    m = Measure(
        "speed_median",
        "Median time per file read, all formats together",
        "ms",
        higher=False,
        source=source,
        ranked=False,
    )
    for e, r in engines.items():
        m.put(
            e,
            num(r.get("median_ms_read")),
            text=f"{num(r.get('median_ms_read')):,.1f} ms ({r['read']}/{r['files']} read)",
        )
    out.append(m)
    m = Measure(
        "memory_peak",
        "Memory of the warm process while it reads, median over files, all formats together",
        "MiB",
        higher=False,
        source=source,
        ranked=False,
    )
    if void:
        m.note = f"Void, so no value is shown: {void}."
    for e, r in engines.items():
        peak, rise = num(r.get("median_peak_mib")), num(r.get("median_rise_mib"))
        said = None if peak is None or rise is None else f"{peak:,.0f} MiB, rise {rise:,.1f} MiB"
        m.put(e, peak, text="void" if void else said)
    out.append(m)
    return out


AS_INSTALLED = {  # decided on 17 December 2026: wall time is as installed for every reader, and stays so
    "markitdown": "as installed: its own pool of threads sets its affinity to all cores, and its processor time is "
    "as installed too",
}


def threads_line(timed):
    """The threads of every reader as the timing run recorded its settings, in one sentence; empty without them."""
    if timed is None:
        return ""
    said = []
    for e, summaries in timed[1].items():
        value = str(
            ((summaries[0].get("settings") or {}).get("threads") if summaries else None) or ""
        ).strip()
        if value:
            value = value + " threads" if value.isdigit() else value
            if e in AS_INSTALLED and "as installed" not in value:  # a run recorded before the note
                value += f", so {AS_INSTALLED[e]}"
            said.append(f"{NAMES.get(e, e)}: {value}")
    return f"Threads, as the timing run set them: {'; '.join(said)}." if said else ""


def independent_measures(folder, page=None):
    """olmOCR-bench by its own scorer: the overall score and every category, in the order of its scores.csv. Its pages
    are not files of the corpus, so the page cannot split them: shown, with the pages they are, and no claim
    (CONDITIONS.md promises none). With a page, the folder is taken through its record."""
    if folder is None or not (folder / "scores.csv").exists():
        return []
    split = json.loads((folder / "split.json").read_text())
    table = rows(folder / "scores.csv")
    if page is not None:
        record = page.take(folder, "olmocr_bench.py", own=False)
        page.named(folder, record, {r["reader"] for r in table})
    source = f"{folder}/scores.csv, olmOCR-bench data {split.get('data_revision', '')[:12]}, its own scorer unchanged"
    note = (
        f"olmOCR-bench's own {split['split']} pages, not files of this corpus: shown, no claim. No reader uses OCR; "
        "see benchmarks/independent."
    )
    m = Measure(
        "olmocr_overall",
        f"olmOCR-bench, overall ({split['pages']} pages)",
        "share",
        source=source,
        note=note,
        ranked=False,
    )
    for r in table:
        if r["overall"] not in ("", None):
            m.put(
                r["reader"],
                float(r["overall"]) / 100,
                text=f"{float(r['overall']):.1f}% ± {float(r['half_width']):.1f}",
            )
    m.files = f"olmOCR-bench's own {split['split']} pages"
    out = [m]
    for column in [c.removesuffix(" tests") for c in (table[0] if table else {}) if c.endswith(" tests")]:
        m = Measure(
            f"olmocr_{column.lower()}",
            f"olmOCR-bench: {column}",
            "share",
            source=source,
            note=note,
            ranked=False,
        )
        for r in table:
            if r.get(column) not in ("", None):
                m.put(
                    r["reader"],
                    float(r[column]) / 100,
                    text=f"{float(r[column]):.1f}% of {r[column + ' tests']} tests",
                )
        m.files = f"olmOCR-bench's own {split['split']} pages"
        out.append(m)
    return out


# ------------------------------------------------------------------------------------------------ page


def by_family(per_format):
    """{family: {format: row}} from each format's rows, a row's family being its key without the format."""
    out = defaultdict(dict)
    for fmt, found in per_format.items():
        for m in found:
            out[m.key.removesuffix(f"_{fmt}")][fmt] = m
    return out


def mean_row(family, per_format):
    """The plain mean over the five formats of each reader's value, for a reader measured on all five; a count with
    its denominator counts as its share. None unless every one of the five has the row, or for times and memory."""
    if any(fmt not in per_format for fmt in FIVE) or per_format[FIVE[0]].unit not in ("share", "count"):
        return None
    first = per_format[FIVE[0]]
    name = first.label.rsplit(": ", 1)[0]
    unlike = [
        f"{fmt.upper()} {per_format[fmt].label.rsplit(': ', 1)[0].lower()}"
        for fmt in FIVE
        if per_format[fmt].label.rsplit(": ", 1)[0] != name
    ]
    m = Measure(
        f"{family}_five",
        name + ": mean of the five formats",
        "share",
        source="the five rows above it",
        note="The plain mean of the five formats' values; each format counts once, whatever its number of files."
        + (f" Its rows are not all alike: {', '.join(unlike)}." if unlike else ""),
        ranked=all(per_format[fmt].ranked for fmt in FIVE),
    )
    for e in {e for x in per_format.values() for e in x.cells}:
        shares = []
        for fmt in FIVE:
            c = per_format[fmt].cells.get(e)
            if c is None or c["value"] is None or (per_format[fmt].unit == "count" and not c["whole"]):
                break
            shares.append(c["value"] / c["whole"] if per_format[fmt].unit == "count" else c["value"])
        else:
            m.put(e, sum(shares) / len(shares))
            if all(e in per_format[fmt].per_file for fmt in FIVE):  # the five formats' files, each once
                m.per_file[e] = {f: v for fmt in FIVE for f, v in per_format[fmt].per_file[e].items()}
    return m


def five_table_rows(per_format):
    """The rows of the five formats' table: for each family, its row of each of the five, then their mean."""
    families = by_family({fmt: per_format.get(fmt, []) for fmt in FIVE})
    order = [x for f in FAMILIES for x in (f, *(f"{f}_{origin}" for origin, _ in ORIGINS))]
    out = []
    for family in [*order, *(f for f in families if f not in order)]:
        found = families.get(family, {})
        out += [found[fmt] for fmt in FIVE if fmt in found]
        mean = mean_row(family, found)
        if mean is not None:
            out.append(mean)
    return out


def proof_lines(proofs):
    """What each proof of the judge found, per grader: agreement, and for every reader the interval of its difference,
    with its direction where the interval leaves out zero. A positive difference means the grader raised that reader's
    score over the labels more, or lowered it less, than all readers': it favoured it. `proofs`: "NAME=PATH" or a bare
    PATH (named by its folder)."""
    lines = []
    for item in proofs:
        name, _, path = str(item).rpartition("=")
        name = name or Path(path).parent.name
        out = json.loads(Path(path).expanduser().read_text())  # the page's proof line writes ~/ inside quotes
        agreement = ", ".join(
            f"{grader} {m['agreement']:.1%} ({m['agreement_low']:.1%}–{m['agreement_high']:.1%})"
            for grader, m in out["graders"].items()
        )
        lines.append(
            f"- {name} (`{tilde(str(path))}`): threshold {out['threshold']}; agreement with the labels: {agreement}; "
            f"main number: {out['main']}."
        )
        for grader, m in out["graders"].items():
            said = []
            for reader, u in sorted(m["unequal"].items(), key=lambda kv: NAMES.get(kv[0], kv[0])):
                n = m["per_reader"].get(reader, {}).get("replies", 0)
                span = f"{100 * u['low']:+.1f} to {100 * u['high']:+.1f} points, {n} replies"
                if u["unequal"]:
                    way = "favoured" if u["low"] > 0 else "disfavoured"
                    said.append(f"{way} {NAMES.get(reader, reader)} ({span})")
                else:
                    said.append(f"no difference found for {NAMES.get(reader, reader)} ({span})")
            lines.append(f"  - {grader}: " + "; ".join(said) + ".")
    return lines


def plural(n, word):
    return f"{n} {word}" if n == 1 else f"{n} {word}s"


SPLIT_NAMES = {"dev": "development files", "held": "held-out files", "unseen": "files of the unseen set"}
OLD_MISSING = []  # the formats of the old retrieval block of which the recorded texts hold no Docling text
HELD_ROWS = {}  # key -> the row over the held-out files (claims.json of --held): under each row of the final page
UNSEEN_NOT_READ = (
    "The unseen set has not been read. A claim needs a difference above zero on the held-out files with an interval "
    "that leaves out zero, over all files and on the unseen set, so the final page makes no claim yet."
)
NO_HELD_PAGE = "The page of the held-out files (--held) is not given: the final page claims only from it."
WITHHELD = {  # why a lead of DocTwill on the held-out files gives no claim
    "judge": "the judge did not grade it",
    "few": "too few questions for a claim on the held-out files",
    "few_files": f"too few files for a claim on the held-out files (it needs {ENOUGH_FILES})",
    "interval": "its interval on the held-out files does not leave out zero",
    "unclear": "no clear lead on the held-out files: worse on more files than better",
    "all": "not above zero over all files",
    "unseen": "not above zero on the unseen set",
    "absent": "no unseen files: the row is not on the unseen page",
    "few_unseen": f"too few files for a claim on the unseen set (it needs {UNSEEN_FILES} files from {UNSEEN_MAKERS} "
    "makers)",
    "few_makers": f"too few makers (it needs {ENOUGH_MAKERS} makers of the held-out and the unseen files together)",
    "one_maker": f"one maker has more than {ONE_MAKER:.0%} of the files, and the mean over makers does not lead as well",
    "joined": "the mean over the groups of one name or registered domain (reading A) goes the other way, or cannot be "
    "made, on the held-out, the unseen or all files",
    "few_unseen_questions": f"too few questions for a claim on the unseen set (it needs {ENOUGH_QUESTIONS} questions "
    f"from {ENOUGH_UNITS} makers)",
    "unseen_no_claim": "the unseen page gives the row no claim",
    "words": "not ahead over the files with words as well, on each of the three pages",
}
UNPROVEN = "same direction, not proven on its own"


def pair_table(row):
    """{(view, other): {grader: (difference, low, high, count)}} of a row of a page's claims.json."""
    out = defaultdict(dict)
    for x in row.get("differences", []):
        out[x["view"], x["other"]][x["grader"]] = (x["difference"], x["low"], x["high"], x["count"])
    return out


def oriented(higher, d, low=None, high=None):
    """A difference and its interval turned so that above zero is better for the DocTwill view."""
    if higher:
        return d, low, high
    return -d, None if high is None else -high, None if low is None else -low


def verdict(
    unit, higher, graders, held, every, unseen, unclear, too_few, shown=(True, True, True), floors=None
):
    """The one rule of a claim (CONDITIONS.md, 17 December 2026): for a DocTwill view against another reader, the
    difference is above zero on the held-out files with an interval that leaves out zero, above zero over all files
    and above zero on the unseen set, under each grader of the row. None where a claim stands, "behind" where the view
    is not ahead on the held-out files (a row, no claim to withhold), else the key of WITHHELD. `shown`: whether the
    view is ahead in the table of each page (held-out, all, unseen) at the precision shown, as best() compares; a lead
    that the table shows as a tie is none. `floors`: for a row that is not an answer row, floor_of() of the pair on
    the held-out page, on the unseen set and over all files: at least ENOUGH_FILES held-out files, UNSEEN_FILES unseen
    files from UNSEEN_MAKERS makers, ENOUGH_MAKERS makers of the held-out and unseen files together, and on each of the
    three, where one maker has more than ONE_MAKER of the files, the mean over makers above zero as well."""
    if any(g not in held for g in graders):
        return "judge"
    if not shown[0] or not all(above(unit, oriented(higher, held[g][0])[0]) for g in graders):
        return "behind"
    if too_few:
        return "few"
    if floors is not None and floors[0]["files"] < ENOUGH_FILES:
        return "few_files"
    if not all((low := oriented(higher, *held[g][:3])[1]) is not None and low > 0 for g in graders):
        return "interval"
    if unclear:
        return "unclear"
    if (
        every is None
        or not shown[1]
        or not all(g in every and above(unit, oriented(higher, every[g][0])[0]) for g in graders)
    ):
        return "all"
    if unseen is None:
        return "absent"
    if not shown[2] or not all(
        g in unseen and above(unit, oriented(higher, unseen[g][0])[0]) for g in graders
    ):
        return "unseen"
    if floors is not None:
        held_floor, unseen_floor = floors[:2]
        if unseen_floor["files"] < UNSEEN_FILES or len(unseen_floor["makers"]) < UNSEEN_MAKERS:
            return "few_unseen"
        if len(set(held_floor["makers"]) | set(unseen_floor["makers"])) < ENOUGH_MAKERS:
            return "few_makers"
        if not all(led_over_makers(unit, higher, floor) for floor in floors):
            return "one_maker"
    return None


def joined_holds(unit, higher, means):
    """The hurdle of reading A (decided on 17 December 2026, before any held-out score): the means over the groups of
    one name or registered domain on the held-out, the unseen and all files are all there, and none is below zero for
    the DocTwill view at the precision shown. Checked after every other rule: it only takes claims away."""
    return all(x is not None and not above(unit, -oriented(higher, x)[0]) for x in means)


def led_over_makers(unit, higher, floor):
    """The rule of one maker on a page: where one maker has more than ONE_MAKER of the pair's files, the difference
    over makers is above zero for the DocTwill view as well (at the precision shown)."""
    if not floor["makers"] or max(floor["makers"].values()) <= ONE_MAKER * floor["files"]:
        return True
    x = floor.get("over_makers")
    return x is not None and above(unit, oriented(higher, x)[0])


def largest_maker(rows):
    """format -> the share of its held-out files that its largest maker made (makers.py's rows)."""
    by = defaultdict(Counter)
    for r in rows:
        if r["split"] == "held":
            by[r["format"]][r["maker"]] += 1
    return {fmt: max(c.values()) / sum(c.values()) for fmt, c in by.items()}


def portals(rows):
    """format -> (makers, the registered domains, projects or buckets that they are fetched from) of the unseen
    files (makers.py's rows)."""
    by = defaultdict(lambda: (set(), set()))
    for r in rows:
        if r["split"] == "unseen":
            by[r["format"]][0].add(r["maker"])
            by[r["format"]][1].update(r.get("address") or ())
    return {fmt: (len(makers), len(fetched)) for fmt, (makers, fetched) in by.items()}


def witness_note(split, record=None):
    """The lines on the unseen set's witnesses (CONDITIONS.md), on the page of the unseen set and on the final page,
    with the counts of their trial on development copies from its record (checks.json)."""
    if split not in ("all", "unseen"):
        return []
    w = (record or json.loads(CHECKS.read_text()))["unseen_witnesses"]
    pdf, others = w["pdf"], w["other_formats"]
    every = all(same == tried for same, tried in others.values())
    layout = (
        f" and another layout for {pdf['other']:,}, within {pdf['largest_token_share']:.1%} of the tokens"
        if pdf["other"]
        else ""
    )
    empty = []
    for fmt, statuses in sorted(w.get("witnesses", {}).items()):
        n, files = statuses.get("empty", 0), sum(statuses.values())
        if n:
            one = n == 1
            empty.append(
                f" {n:,} {fmt.upper()} file{'' if one else 's'} of {files:,} {'has' if one else 'have'} an empty "
                f"witness: {'it counts' if one else 'they count'} in Files that give text and in no share row, for "
                f"every reader, so the {fmt.upper()} share rows read {files - n:,} of {files:,} files."
            )
    return [
        f"The unseen set's witnesses were made on {w['date']} by the main corpus's rule, before any text of DocTwill "
        "on the set existed (CONDITIONS.md): comparison/references.py unchanged, with no build of DocTwill and none of "
        f"the compared readers taking part. Its PDF witnesses come from {w['poppler']}, which gives the study's witness "
        f"for {pdf['same']:,} of {pdf['tried']:,} development PDFs{layout}; every reader is scored against the same "
        "witness. "
        + ", ".join(f.upper() for f in others)
        + (" give the study's witness on every development copy tried." if every else " were tried as well.")
        + "".join(empty),
        "",
    ]


def portals_line(counts):
    """The page's sentence on where the unseen files come from: both counts per format, and what they mean."""
    told = "; ".join(
        f"{f.upper()} {counts[f][0]} makers, fetched from {counts[f][1]} domains"
        for f in FIVE_FORMATS
        if f in counts
    )
    return (
        f"The unseen files name their makers but come from few portals ({told}): a maker is who wrote or published "
        "a file, not a portal that only hands it out, so the floor counts makers, and no claim stands where the mean "
        "over the groups of one name or registered domain goes the other way."
    )


NOT_FINAL = (
    "These are rows of this page, not claims: a claim is made on the final page only, where the difference is above "
    "zero on the held-out files with an interval that leaves out zero, over all files and on the unseen set, and where "
    f"the floor on makers holds: {ENOUGH_FILES} held-out files, {ENOUGH_MAKERS} makers of the held-out and unseen files "
    f"together, {UNSEEN_FILES} unseen files from {UNSEEN_MAKERS} makers, and where one maker has more than "
    f"{ONE_MAKER:.0%} of the files, on the held-out, the unseen or all files, the mean over makers ahead as well "
    "([CONDITIONS.md](CONDITIONS.md))."
)  # the note of a page that is not the final one


def one_maker_line(shares):
    """The page's sentence on the largest maker of each of the five formats' held-out files."""
    five = [f for f in FIVE_FORMATS if f in shares]
    told = ", ".join(f"{f.upper()} {shares[f]:.0%}" for f in five)
    if five and all(shares[f] > 1 / 3 for f in five):
        return (
            f"Over a third of the held-out files of each of the five formats come from one maker ({told}), so both "
            "means, over files and over makers, stand beside each claim."
        )
    return f"The largest maker's share of the held-out files: {told}. Both means, over files and over makers, stand beside each claim."


def shown_ahead(row, view, other):
    """Whether the DocTwill view is ahead of the other reader in a row of a page (claims.json form) at the precision
    that the page shows, as best() compares: a difference too small for the page to show is zero (CONDITIONS.md)."""
    probe = Measure("", "", row["unit"], row["higher_is_better"])
    a, b = ((row["cells"].get(e) or {}).get("value") for e in (view, other))
    if a is None or b is None:
        return False
    x, y = probe.shown(a), probe.shown(b)
    return x > y if probe.higher else x < y


def as_row(m):
    """A row of this page in the form of a row of claims.json, as far as the claims read it."""
    return {"unit": m.unit, "higher_is_better": m.higher, "cells": m.cells}


def floor_of(row, view, other):
    """The files of a pair in a row of a page, their makers ({maker: files}), the difference over makers and over the
    groups of reading A; no files where the row or the pair is missing."""
    for x in (row or {}).get("differences", []):
        if x["view"] == view and x["other"] == other:
            return {
                "files": x["count"] or 0,
                "makers": x.get("makers") or {},
                "over_makers": x.get("over_makers"),
                "over_joined": x.get("over_joined"),
            }
    return {"files": 0, "makers": {}, "over_makers": None, "over_joined": None}


def floor_here(m, view, other):
    """floor_of() of a pair of this page's own row: over all files, on the final page."""
    return {
        "files": len(common_files(m, view, other)),
        "makers": maker_counts(m, view, other) or {},
        "over_makers": over_makers(m, view, other),
        "over_joined": over_joined(m, view, other),
    }


def counted(unit, pair, floor):
    """The count beside a claim: the mean over makers beside the one over files, the files and their makers; or an
    answer row's questions."""
    if floor is not None:
        over = floor.get("over_makers")
        mean = f"over makers {amount(unit, over)}, " if over is not None else ""
        return f"{mean}{floor['files']:,} files from {len(floor['makers']):,} makers"
    return f"{max(x[3] or 0 for x in pair.values()):,} questions"


def twin_pages(m, every, held, unseen):
    """The twin over the files with words of a row of words not invented on each page (held-out, all, unseen):
    [(pair table, row) or None]; None where the row has no twin on any page."""
    if "precision" not in m.key or WORDS_TWIN in m.key:
        return None
    key = m.key.replace("precision", WORDS_TWIN, 1)
    mine = next((t for t in every if t.key == key), None)
    if mine is None and key not in held and key not in (unseen or {}):
        return None
    return [
        (pair_table(held[key]), held[key]) if key in held else None,
        (differences(mine, "none", unranked=True), as_row(mine)) if mine is not None else None,
        (pair_table(unseen[key]), unseen[key]) if key in (unseen or {}) else None,
    ]


def ahead_over_words(m, view, other, pages):
    """A claim on a row of words not invented needs the same sign on its twin over the files with words, line by line
    and on each page: the view ahead there too, in the difference and in the table."""
    for found in pages:
        if found is None:
            return False
        table, row = found
        pair = table.get((view, other), {}).get("")
        if (
            pair is None
            or not above(m.unit, oriented(m.higher, pair[0])[0])
            or not shown_ahead(row, view, other)
        ):
            return False
    return True


def amount(unit, d):
    """A difference in the unit of its row."""
    if unit == "share":
        return f"{100 * d:+.1f} points"
    if unit in ("ms", "s"):
        return f"{d:+,.1f} {unit}"
    if unit == "MiB":
        return f"{d:+,.0f} MiB"
    if unit == "count":
        return f"{d:+,.0f}"
    return f"{d:+.4g}"


def said(unit, pair, interval=True):
    """A pair's difference under each grader, with its interval where it has one."""
    parts = []
    for grader, (d, low, high, _) in sorted(pair.items(), key=lambda kv: (kv[0] != "rules", kv[0])):
        text = (f"{grader} " if grader else "") + amount(unit, d)
        if interval and low is not None and high is not None:
            text += f" ({amount(unit, low)} to {amount(unit, high)})"
        parts.append(text)
    return ", ".join(parts)


def final_claims(every, held, unseen):
    """The claims of the final page, made here only, by verdict(): ([lines], {reason: [rows]}). Each claim gives the
    held-out difference with its interval, the difference over all files, and the unseen difference with its interval,
    and says where that interval holds zero. Without the unseen set, none."""
    lines, withheld = [], defaultdict(list)
    if unseen is None:
        return lines, withheld
    for m in every:
        h = held.get(m.key)
        if (
            h is None
            or not h.get("ranked")
            or m.key in HELD
            or h.get("held")
            or h.get("no_claim")
            or m.no_claim
        ):
            continue  # a row that this page or the held-out page gives no claim: listed with its reason
        u_row = unseen.get(m.key)
        hd, md = pair_table(h), differences(m, intervals="none")
        ud = pair_table(u_row) if u_row is not None else None
        twin = twin_pages(m, every, held, unseen)
        mine = as_row(m)
        graders = list(PAIR_KEYS) if m.pairs is not None else [""]
        unclear = {tuple(x) for x in h.get("unclear", [])}
        word = "more than" if m.higher else "less than"
        for view in DOCTWILL_VIEWS:
            for other in sorted({o for v, o in hd if v == view}, key=lambda e: NAMES.get(e, e)):
                floors = (
                    None
                    if m.pairs is not None
                    else (floor_of(h, view, other), floor_of(u_row, view, other), floor_here(m, view, other))
                )
                joined = (
                    floor_of(h, view, other)["over_joined"],
                    floor_of(u_row, view, other)["over_joined"],
                    over_joined(m, view, other),
                )
                shown = (
                    shown_ahead(h, view, other),
                    shown_ahead(mine, view, other),
                    u_row is not None and shown_ahead(u_row, view, other),
                )
                why = verdict(
                    m.unit,
                    m.higher,
                    graders,
                    hd[view, other],
                    md.get((view, other)),
                    None if ud is None else ud.get((view, other)),
                    (view, other) in unclear,
                    h.get("too_few"),
                    shown,
                    floors,
                )
                if why is None and m.pairs is not None and u_row.get("too_few"):
                    why = "few_unseen_questions"
                if why is None and u_row.get("no_claim"):
                    why = "unseen_no_claim"
                if why is None and twin is not None and not ahead_over_words(m, view, other, twin):
                    why = "words"
                if why is None and not joined_holds(m.unit, m.higher, joined):
                    why = "joined"
                pair = f"{h['label']} ({NAMES[view]} against {NAMES.get(other, other)})"
                if why is None:
                    u = ud[view, other]
                    open_ = any((lo := oriented(m.higher, *u[g][:3])[1]) is None or lo <= 0 for g in graders)
                    files = " over files" if floors else ""
                    lines.append(
                        f"- {h['label']}: {NAMES[view]} {word} {NAMES.get(other, other)}. Held-out files: "
                        f"{said(m.unit, hd[view, other])}{files}, "
                        f"{counted(m.unit, hd[view, other], floors and floors[0])}; all files: "
                        f"{said(m.unit, md[view, other], False)}{files}"
                        + (f", {counted(m.unit, None, floors[2])}" if floors else "")
                        + f"; unseen set: {said(m.unit, u)}{files}, "
                        f"{counted(m.unit, u, floors and floors[1])}" + (f", {UNPROVEN}." if open_ else ".")
                    )
                elif why != "behind":
                    withheld[WITHHELD[why]].append(pair)
    return lines, withheld


def own_manifest(split, given, corpus):
    """A page's manifest: the corpus's unless another is given. A page of the unseen set names the unseen set's own,
    never the corpus's: else the corpus would pass as the unseen set."""
    if split == "unseen" and (given is None or identity().sha256(given) == identity().sha256(corpus)):
        raise SystemExit(
            "A page of the unseen set names the unseen set's manifest (--manifest), not the corpus's"
        )
    return given or corpus


def page_identity(path, split, page, files=None, hashes=None):
    """A page's claims.json for the final page, refused unless it is a page of `split` over the same build of
    DocTwill and, for the held-out page, over the same texts, corpus and held-out files; the unseen page over another
    corpus than this page's and none of its files (`hashes`: the SHA-256 of every file of this page's corpus)."""
    found = json.loads(Path(path).read_text())
    made = found.get("identity") or {}
    if found.get("split") != split or made.get("split") != split:
        raise SystemExit(f"{path} is not a page of the {split} files")
    if (made.get("doctwill") or {}) != (page.doctwill or {}):
        raise SystemExit(f"{path} names another build of DocTwill than this page")
    if (made.get("makers") or {}) != MAKERS_RECORD:
        raise SystemExit(
            f"{path} found the files' makers otherwise than this page (makers.py or its sources)"
        )
    if split == "held":
        ident = identity()
        if made.get("corpus") != page.corpus or made.get("texts") != page.texts:
            raise SystemExit(f"{path} was made from another corpus or other texts than this page")
        if made.get("files") != ident.digest(files):
            raise SystemExit(f"{path} is not over every held-out file of this page's corpus")
    if split == "unseen":
        if made.get("corpus") == page.corpus:
            raise SystemExit(f"{path} was made from this page's own corpus, not from the unseen set")
        if not made.get("hashes"):
            raise SystemExit(f"{path} names no SHA-256 of its files")
        shared = set(made["hashes"]) & set(hashes or ())
        if shared:
            raise SystemExit(f"{path} shares {len(shared)} files with this page's corpus")
    return found


def held_twin(d):
    """A row of the held-out page's claims.json, shown under the same row over all files."""
    m = Measure(d["key"], d["label"] + ", held-out files", d["unit"], d["higher_is_better"], ranked=False)
    m.cells = d["cells"]
    return m


def table(measures, engines, names=None):
    names = {**NAMES, **(names or {})}
    lines = [
        "| Measure | " + " | ".join(names.get(e, e) for e in engines) + " |",
        "|---|" + "---:|" * len(engines),
    ]
    for m in measures:
        twin = None if m.files else HELD_ROWS.get(m.key)
        label = (
            f"{m.label}, all files" if twin else f"{m.label}, {m.files}" if m.files and HELD_ROWS else m.label
        )
        lines.append(f"| {label} | " + " | ".join(m.show(e) for e in engines) + " |")
        if twin:
            h = held_twin(twin)
            lines.append(f"| {h.label} | " + " | ".join(h.show(e) for e in engines) + " |")
    return lines


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument(
        "--doctwill", type=Path, required=True, help="read.py run of the build, scored by score.py"
    )
    p.add_argument(
        "--ledger", type=Path, required=True, help="comparison/full.py's folder over the data's texts"
    )
    # The unseen set's page has none of these three: their banks hold none of its files (facets/run.py refuses a
    # bank of other files), and it has no paper and no drawing.
    p.add_argument(
        "--facets", type=Path, help="chunking/rag/facets/run.py's folder (every page but the unseen set's)"
    )
    p.add_argument(
        "--journals", type=Path, help="chunking/rag/journals.py's folder (every page but the unseen set's)"
    )
    p.add_argument(
        "--drawings", type=Path, help="chunking/rag/cad/score.py's folder (every page but the unseen set's)"
    )
    p.add_argument("--split", choices=("dev", "held", "all", "unseen"), default="dev")
    p.add_argument(
        "--held",
        type=Path,
        help="claims.json of the page over the held-out files: the final page claims from it",
    )
    p.add_argument("--unseen", type=Path, help="claims.json of the page over the unseen set")
    p.add_argument("--manifest", type=Path, help="corpus manifest.jsonl")
    p.add_argument(
        "--outputs",
        type=Path,
        help="the other readers' recorded outputs (default: the benchmark's; the unseen page: its data folder's)",
    )
    p.add_argument(
        "--makers",
        type=Path,
        default=Path.home() / "code/doctwill/dist/runs/bench/makers-all",
        help="the folder that benchmarks/claims/makers.py wrote: every file's maker, for the floor of a claim",
    )
    p.add_argument("--speed", type=Path)
    p.add_argument("--answers", type=Path)
    p.add_argument(
        "--docling-variation",
        type=Path,
        help="rivals.py variation of Docling's 30 PDFs read twice: one sentence beside the five formats' table",
    )
    p.add_argument(
        "--without-document",
        type=Path,
        help="the graded panel of panel.py --without-document over the same questions: the share known without a "
        "file, and the main answer table again without those questions",
    )
    p.add_argument(
        "--proofs",
        nargs="*",
        default=[],
        help='judge.py\'s proof.json files, in order, each as "NAME=PATH" or PATH: what each found per reader',
    )
    p.add_argument("--independent", type=Path)
    p.add_argument(
        "--facts", type=Path, help="facts.py score folder: what each reader gives of a workbook's program"
    )
    p.add_argument("--rescore", type=Path, help="rescore.py folder: text measures with one tokenizer for all")
    p.add_argument("--fresh", type=Path, help="a second source folder (dist/fresh): files/ and sources.jsonl")
    p.add_argument(
        "--fresh-text",
        type=Path,
        nargs="*",
        default=[],
        help="run.py text runs over --fresh, in order: a later run's answer for a file stands",
    )
    p.add_argument("--fresh-speed", type=Path, help="run.py files over --fresh, with report.py")
    p.add_argument(
        "--seen",
        nargs="*",
        default=[],
        help='seen.py score folders of the text a person sees, each PATH or "FORMAT,FORMAT=PATH"',
    )
    p.add_argument(
        "--seen-first",
        nargs="*",
        default=[],
        help="the same by the first rule, for the formats whose reference was repaired after its first scores",
    )
    p.add_argument(
        "--seen-bank", type=Path, help="seen_bank.py's folder: the questions whose answer nobody sees"
    )
    p.add_argument(
        "--seen-cut", type=Path, help="cut.json of final/seen_held.sh: how far the held-out references went"
    )
    p.add_argument(
        "--unrecorded-build",
        metavar="REASON",
        help="build a page from a run without DocTwill's commit or build hash: it says why and makes no claim",
    )
    p.add_argument("--out", type=Path, required=True, help="a folder for README.md and claims.json")
    a = p.parse_args()
    lacking = [f"--{x}" for x in ("facets", "journals", "drawings") if getattr(a, x) is None]
    if lacking and a.split != "unseen":
        p.error(f"the following arguments are required: {', '.join(lacking)}")
    import sys

    sys.path.insert(0, str(BASE))
    from local_data import root

    manifest = own_manifest(a.split, a.manifest, root() / "benchmark-0.2.0.dev7/corpus/manifest.jsonl")
    files = split_files(manifest, a.split)
    if (a.held or a.unseen) and a.split != "all":
        raise SystemExit("--held and --unseen go with the final page, --split all")
    PAGE["split"] = a.split
    made, found_makers = makers_rule().load(a.makers)
    MAKER_OF.update((r["file"], r["maker"]) for r in found_makers)
    JOINED_OF.update((r["file"], r["joined"]) for r in found_makers)
    MAKERS_RECORD.update(script=made["script"], makers=made["makers"])
    PAGE["largest_maker"] = largest_maker(found_makers)
    PAGE["portals"] = portals(found_makers)
    GROUP_OF.update(  # a source group, else the maker (the unseen set names makers): the floor of a claim
        (r["file"], r["group"] if r.get("group") else f"maker {r['maker']}")
        for r in jsonl(manifest)
        if r.get("group") or r.get("maker")
    )
    corpus = jsonl(
        root() / "benchmark-0.2.0.dev7/corpus/manifest.jsonl"
    )  # the shares are the corpus's, on every page
    SPLIT.update(split_shares(corpus))
    outputs = a.outputs or root() / "benchmark-0.2.0.dev7/output"
    run_label, missing = build_record(a.doctwill, a.speed)
    if missing and not a.unrecorded_build:
        raise SystemExit(
            f"No page without {'; '.join(missing)} (or give --unrecorded-build with the reason)."
        )
    unrecorded = (
        f"DocTwill's build is not recorded ({'; '.join(missing)}): {a.unrecorded_build}" if missing else ""
    )
    documents, scores = doctwill_run(a.doctwill, files)
    ident = identity()
    page = ident.Page(
        a.split,
        files,
        ident.sha256(manifest),
        ident.texts(outputs),
        ident.build(a.doctwill) if (a.doctwill / "run.json").exists() else None,
    )
    held_page = page_identity(a.held, "held", page, split_files(manifest, "held")) if a.held else None
    unseen_page = (
        page_identity(a.unseen, "unseen", page, hashes={r["sha256"] for r in jsonl(manifest)})
        if a.unseen
        else None
    )
    if held_page is not None:
        HELD_ROWS.update((d["key"], d) for d in held_page["measures"])
    _, ledger = ledger_rows(page, a.ledger)
    timed = timing(a.speed, page)
    speed_source = f"{tilde(str(a.speed))}, times per file over this page's files" if a.speed else ""
    recorded = recorded_text(files, ledger)
    same_texts(set(files), recorded, outputs)
    gives = text_verdicts(files, a.doctwill, recorded, outputs)
    rescored = None
    rescore_record, rescore_rows = taken(page, a.rescore, "rescore.py")
    if a.rescore:
        rescored = {(r["rule"], r["engine"], r["file"]): r for r in rescore_rows if r["file"] in files}
    reference, values = text_values(files, scores, recorded, rescored)
    others_from = others_texts(outputs)
    text_source = (
        f"rescore.py over DocTwill {run_label} and {others_from}, one tokenizer for all"
        if rescored
        else f"DocTwill: {run_label}; others: comparison/results/full-files.csv, by full.py from {others_from}"
    )
    formats = sorted(set(files.values()) - set(DRAWINGS))
    others = sorted(set(formats) - set(FIVE), key=lambda f: (f != FIRST_OTHER, f))
    facet_record, facet_rows = taken(page, a.facets, "facets/run.py")
    facet_rows = facet_rows or []
    facet_rows, scores, widened = shown_rule(facet_rows, scores, files, facet_record, a.doctwill)
    shown_lines = [old_rule_line(facet_rows, scores, files), ""] if widened else []
    value_facts, program_facts, facts_together = facet_measures(
        files, scores, run_label, facet_rows, f"facets/run.py in {tilde(str(a.facets))}"
    )
    retrieval, retrieval_together = retrieval_measures()
    OLD_MISSING[:] = [
        f for f in unrecorded_formats() if any(f in found for found in retrieval.values())
    ]  # the formats of which the recorded texts hold no Docling text
    per_format = defaultdict(list)
    for fmt in formats:
        per_format[fmt] += by_origin(
            text_measures(files, documents, recorded, reference, values, text_source, fmt, gives)
            + [found[fmt] for found in value_facts.values() if fmt in found],
            fmt,
        )
        per_format[fmt] += format_speed_measures(timed, (fmt,), source=speed_source)
        if fmt not in FIVE:  # the five show the old rule in a block of their own
            per_format[fmt] += [found[fmt] for found in retrieval.values() if fmt in found]
    program = program_measures(a.facts, page)
    charts = [m for m in program if m.key == "xlsm_any_chart_range"]
    program = by_origin([m for m in program if m.key != "xlsm_any_chart_range"], "xlsm")
    program_facts = by_origin(program_facts, "xlsm")
    for (
        m
    ) in charts:  # charts stand among the five (CONDITIONS.md): DocTwill load() and the readers as they are
        m.label = "Chart data ranges, in any form: XLSM"
        m.cells = {e: c for e, c in m.cells.items() if e in ENGINES}
    charts = by_origin(charts, "xlsm")
    five = five_table_rows(per_format)
    old_retrieval = five_table_rows(
        {fmt: [found[fmt] for found in retrieval.values() if fmt in found] for fmt in FIVE}
    )
    for m in charts:  # each after the chart data ranges of XLSM of its own files
        origin = next((o for o, _ in ORIGINS if m.key.endswith(f"_{o}")), "")
        target = f"chart_range_{origin}_xlsm" if origin else "chart_range_xlsm"
        five.insert(next((i + 1 for i, x in enumerate(five) if x.key == target), len(five)), m)
    _, papers = taken(page, a.journals, "journals.py")
    papers = papers or []
    five += journal_measures(files, scores, run_label, papers, f"journals.py in {tilde(str(a.journals))}")
    five += independent_measures(a.independent, page)
    other = [m for fmt in others for m in per_format[fmt]]
    together = by_origin(
        text_measures(files, documents, recorded, reference, values, text_source, gives=gives)
        + facts_together
    )
    together += retrieval_together + speed_measures(timed, speed_source)
    if a.answers:  # the panel's record, and a row of every reader for every question's file of the split
        answer_record = page.take(a.answers, "panel.py")
        page.rows(a.answers, answer_record, rows(a.answers / "graded.csv"), "arm")
    answer_files(set(files) | set(fresh_files(a.fresh, a.split)))
    answers = answer_measures(a.answers)
    beyond, beyond_lines = [], []
    if a.without_document:
        if not a.answers:
            raise SystemExit("--without-document goes with --answers")
        page.take(a.without_document, "panel.py", own=False)  # the same questions, of this split
        known, beyond_lines = known_without_document(a.without_document)
        beyond = answers_beyond(a.answers, known, a.out)
    fresh_books, fresh_drawings, fresh_makers = fresh_measures(a.fresh, a.fresh_text, a.split, page)
    fresh_timed = timing(a.fresh_speed, page)
    fresh_formats = (
        sorted({x["format"] for f in fresh_timed[0].values() for x in f.values()}) if fresh_timed else []
    )
    fresh_source = f"{tilde(str(a.fresh_speed))}, times per file" if a.fresh_speed else ""
    fresh_books += format_speed_measures(
        fresh_timed,
        [f for f in fresh_formats if f not in DRAWINGS],
        "fresh macro workbooks",
        "fresh_",
        source=fresh_source,
    )
    fresh_drawings += format_speed_measures(
        fresh_timed,
        [f for f in fresh_formats if f in DRAWINGS],
        "fresh drawings",
        "fresh_",
        source=fresh_source,
    )
    fresh_books += answers["fresh macro workbooks"]
    fresh_drawings += answers["fresh drawings"]
    arms = ["doctwill", "doctwill-ingest", "tika", "xberg", "docling", "markitdown", "pymupdf4llm"]
    drawn, drawing_rows = taken(page, a.drawings, "cad/score.py", reader="reader")
    drawings = drawing_measures(
        files,
        drawing_rows or [],
        f"cad/score.py in {tilde(str(a.drawings))} (DocTwill {(drawn or {}).get('versions', {}).get('doctwill') or '?'})",
    )
    drawing_speed = format_speed_measures(timed, DRAWINGS, source=speed_source)
    for m in drawings + drawing_speed + fresh_drawings:
        m.ranked = False  # drawings are a feature, without a ranking (CONDITIONS.md)
    timed_readers = ["doctwill", "doctwill-ingest", "tika", "xberg", "docling", "markitdown"]
    seen = seen_measures([folder_spec(x) for x in a.seen], [folder_spec(x) for x in a.seen_first], page)
    if "pdf" in seen:  # the PDF text has its block now: its rows of the old reference are held no longer
        for key in [k for k, why in HELD.items() if why == HELD_PDF_TEXT]:
            del HELD[key]
    seen = {fmt: by_origin(found, fmt) for fmt, found in seen.items()}
    seen_rows = [m for fmt in seen for m in seen[fmt]]
    if a.seen_bank:
        seen_bank_taken(page, a.seen_bank)
    bank_lines, bank_rows = bank_seen(a.seen_bank)
    turned = gate_extraction([m for m in five + other + together if EXTRACTION.fullmatch(m.key)], seen)
    draft = a.split != "all"
    lines = [
        "# DocTwill against five other readers: every measure, every file",
        "",
    ]
    if draft:
        lines += [
            (
                f"> **Draft.** DocTwill's column is {run_label}, on the {len(files):,} {SPLIT_NAMES[a.split]} only. The "
                "final page is built from the frozen build over all files of the corpus. Rows marked with their source "
                "come from the frozen benchmark."
            ),
            "",
        ]
    if unrecorded:
        lines += [f"> **No claim on this page.** {unrecorded}.", ""]
    lines += [*texts_source(set(files), documents, outputs), ""]
    asked = {r["file"] for r in rows(a.answers / "graded.csv")} if a.answers else set()
    lines += [*origin_lines(corpus, files, asked), "", *shown_lines]
    if a.split == "all":
        developed = sum(f[0] in DEV for f in files)
        lines += [
            (
                f"> **All files and the held-out files.** {developed:,} of the {len(files):,} files are development "
                f"files, on which DocTwill was developed; {len(files) - developed:,} are held out. Each row is given over "
                "all files and, under it, over the held-out files. A claim comes from the held-out files, and only "
                "where all files and the unseen set have the same sign."
            ),
            "",
        ]
    elif a.split == "held":
        lines += [
            (
                f"> **The held-out files only** ({len(files):,}). This page's claims count only through the final "
                "page, which also asks all files and the unseen set."
            ),
            "",
        ]
    lines += [
        (
            f"{len(files):,} files. Best value of each row in **bold**, whoever it is. Each value comes with its "
            "denominator; failures stay in it."
        ),
        "",
        "## The five formats: PDF, DOCX, PPTX, XLSX, XLSM",
        "",
        FIVE_INTRO,
        "",
        *([CORRECTED, ""] if rescored else []),
        *([] if a.speed else [PENDING_SPEED, ""]),
        PENDING_RETRIEVAL,
        "",
        *table(five, ENGINES),
        "",
        *([variation_line(a.docling_variation), ""] if a.docling_variation else []),
        *(
            [old_retrieval_intro(OLD_MISSING), "", *table(old_retrieval, ENGINES), ""]
            if old_retrieval
            else []
        ),
        *(
            [
                "Answers on answerable questions, for each of the five formats, then their mean, which is the main number:",
                "",
                *table(answers["five"] + answers["five mean"] + answers["unanswerable"], arms),
                "",
            ]
            if answers["five"] or answers["five mean"]
            else [PENDING_ANSWERS, ""]
        ),
        *([*beyond_lines, "", *table(beyond, arms), ""] if beyond_lines else []),
        *(
            [
                (
                    "How the answers were graded: by fixed rules and by TypeSafe (jev-1.14.0), proven against labels by "
                    "a Claude agent, no human. A claim against a reader stands only where the paired interval leaves "
                    "out zero under both graders, on the same questions, and for a format alone only with enough "
                    "questions. What each proof found per reader: its share accepted by the grader less its share "
                    "right by the labels, against that of all readers, with one interval for all readers together. A "
                    "reader is favoured where the interval lies above zero. No number is corrected for it."
                ),
                "",
                *proof_lines(a.proofs),
                "",
            ]
            if a.proofs
            else []
        ),
        *(
            [
                "## The text a person sees",
                "",
                SEEN_INTRO,
                "",
                SEEN_LEFT,
                "",
                *([seen_cut_note(a.seen_cut), ""] if a.seen_cut else []),
                seen_pdf_check(json.loads(CHECKS.read_text())),
                "",
                *table(seen_rows, ENGINES),
                "",
                *(
                    ["Where the old reference and this block put different readers first:", "", *turned, ""]
                    if turned
                    else []
                ),
                *([*bank_lines, "", *table(bank_rows, ENGINES), ""] if bank_lines else []),
            ]
            if seen_rows
            else []
        ),
        "## The program of macro workbooks",
        "",
        PROGRAM_INTRO,
        "",
        (
            "Facts of the frozen bank found by its own checker, which counts formulas and macros only in formula text "
            "or VBA source:"
        ),
        "",
        *table(program_facts, ENGINES),
        "",
        *(
            [
                (
                    "What each reader gives of the program at all: one plain presence test per kind of fact, in any "
                    "form. DocTwill load() is the Markdown text; ingest() gives the passages for retrieval. Tika's "
                    "macro extraction is off by default (OfficeParserConfig.setExtractMacros); it is shown both ways. "
                    "Xberg, Docling and MarkItDown have no setting for formulas or macros."
                ),
                "",
                *table(program, list(PROGRAM_SOURCES), {"doctwill": "DocTwill load()"}),
                "",
            ]
            if program
            else []
        ),
        *([*table(answers["program"], arms), ""] if answers["program"] else []),
        "## Drawings",
        "",
        (
            f"{sum(fmt in DRAWINGS for fmt in files.values())} DWG and DXF files: a feature of DocTwill, shown without "
            "a ranking; what every reader gives stays in the table. The DocTwill native view is the drawing's objects "
            "as records; DocTwill text is the Markdown of load(). Tika has an off-by-default DWG parser "
            "(DWGReadParser) that calls LibreDWG's dwgread program; neither test machine has it and LibreDWG is GPL, "
            "so it was not installed and is not shown."
        ),
        "",
        *table(drawings, [*ENGINES, "doctwill-native"]),
        "",
        *([*table(drawing_speed, timed_readers), ""] if drawing_speed else []),
        *([*table(answers["drawings"], arms), ""] if answers["drawings"] else []),
        *(
            [
                (
                    "Questions about what the drawing does not show on its sheet (a block name, a layer name, an "
                    "attribute or object data), counted apart from every other row:"
                ),
                "",
                *table(answers[HIDDEN], arms),
                "",
            ]
            if answers[HIDDEN]
            else []
        ),
        *(
            [
                "## Files from outside the corpus",
                "",
                (
                    f"Macro workbooks of {plural(fresh_makers.get('workbooks', 0), 'maker')} and drawings of "
                    f"{plural(fresh_makers.get('drawings', 0), 'maker')}, each with a stated open licence, collected "
                    "after the "
                    f"corpus was frozen (`{a.fresh.name}/sources.jsonl`). Every reader reads them under the timing run's "
                    "settings, and the answer panel searches them together with the corpus. Their questions also "
                    "count in the rows of their format above; drawings are not ranked."
                ),
                "",
                *table(fresh_books + fresh_drawings, list(FRESH_READERS)),
                "",
            ]
            if fresh_books or fresh_drawings
            else []
        ),
        "## Other formats",
        "",
        OTHER_INTRO,
        "",
        *table(other, ENGINES),
        "",
        *([*table(answers["other"], arms), ""] if answers["other"] else []),
        "## All formats together",
        "",
        TOGETHER_INTRO,
        "",
        *([*correction_lines(files, rescored, a.rescore, rescore_record["checks"]), ""] if rescored else []),
        *table(together, ENGINES),
        "",
        *([threads_line(timed), ""] if threads_line(timed) else []),
        *([*table(answers["all"], arms), ""] if answers["all"] else []),
        "## Where DocTwill is not the best",
        "",
        SPREAD_NOTE,
        "",
    ]
    every = (
        five
        + seen_rows
        + bank_rows
        + old_retrieval
        + answers["five"]
        + answers["five mean"]
        + answers["unanswerable"]
        + beyond
        + program_facts
        + program
        + answers["program"]
    )
    every += drawings + drawing_speed + answers["drawings"] + answers[HIDDEN] + fresh_books + fresh_drawings
    every += other + answers["other"] + together + answers["all"]
    losses = [line for line in map(loss_line, every) if line]
    if held_page is not None:  # losses are listed for the held-out files and for all files
        held_losses = [d["loss"] for d in held_page["measures"] if d.get("loss")]
        lines += ["On the held-out files:", "", *(held_losses or ["- None."]), "", "Over all files:", ""]
    lines += losses
    if not losses:
        lines.append("- None on this page.")
    lines += held_lines(every)
    final = a.split == "all"
    lines += ["", "## Claims to copy" if final else "## Leads on this page", ""]
    if final and PAGE["largest_maker"]:
        lines += [one_maker_line(PAGE["largest_maker"]), ""]
    if final and PAGE["portals"]:
        lines += [portals_line(PAGE["portals"]), ""]
    lines += witness_note(a.split)
    if not final:
        lines += [NOT_FINAL, ""]
    command = (
        f"python -I benchmarks/claims/build.py --doctwill {a.doctwill} --split {a.split}"
        + (f" --speed {a.speed}" if a.speed else "")
        + (f" --answers {a.answers}" if a.answers else "")
        + (" --proofs " + " ".join(f"'{x}'" for x in a.proofs) if a.proofs else "")
        + (f" --independent {a.independent}" if a.independent else "")
        + (f" --facts {a.facts}" if a.facts else "")
        + (f" --rescore {a.rescore}" if a.rescore else "")
        + (f" --fresh {a.fresh} --fresh-text {' '.join(map(str, a.fresh_text))}" if a.fresh else "")
        + (f" --fresh-speed {a.fresh_speed}" if a.fresh_speed else "")
        + (" --seen " + " ".join(a.seen) if a.seen else "")
        + (" --seen-first " + " ".join(a.seen_first) if a.seen_first else "")
        + (f" --seen-bank {a.seen_bank}" if a.seen_bank else "")
        + (f" --seen-cut {a.seen_cut}" if a.seen_cut else "")
        + (f" --unrecorded-build '{a.unrecorded_build}'" if a.unrecorded_build else "")
        + (f" --held {a.held}" if a.held else "")
        + (f" --unseen {a.unseen}" if a.unseen else "")
    )
    # the mean of the five formats is the main number: its claims come first
    first = answers["five mean"]
    if unrecorded:  # no claim rests on a build that nobody can name
        lines.append(f"- None. {unrecorded}.")
    elif final:  # claims by the one rule: held-out files, all files and the unseen set
        if held_page is None:
            lines.append(f"- None. {NO_HELD_PAGE}")
        else:
            unseen = {d["key"]: d for d in unseen_page["measures"]} if unseen_page else None
            made, withheld = final_claims(every, HELD_ROWS, unseen)
            lines += made or [f"- None. {UNSEEN_NOT_READ}" if unseen is None else "- None."]
            lines += [f"- No claim, as {reason}: {'; '.join(pairs)}." for reason, pairs in withheld.items()]
            lines += ["", CAD_NO_CLAIM]  # after the reasons, which it names
    else:
        lines += [line for line in map(claim_line, first + [m for m in every if m not in first]) if line]
        lines += held_lines(every)
    lines += ["", f"Proof: `{command}`", "", "## Sources", ""]
    for m in every:
        lines.append(f"- {m.label}: {m.source}. {m.note}".rstrip())
    if held_page is not None:
        same_references(held_page, page)
    a.out.mkdir(parents=True, exist_ok=True)
    readme = tilde("\n".join(lines) + "\n")
    (a.out / "README.md").write_text(readme)
    hashes = {r["file"]: r["sha256"] for r in jsonl(manifest)}
    found = claims_json(a.split, files, run_label, page, every, unrecorded, [hashes[f] for f in files])
    (a.out / "claims.json").write_text(tilde(json.dumps(found, indent=1) + "\n"))
    print(readme)


def claims_json(split, files, run_label, page, every, unrecorded, hashes):
    """A page's claims.json: its identity (split, files, corpus, texts, build, the references that it took and, for
    the unseen set, the hashes of its files, so that the final page can see that it shares none) and every row."""
    ident = identity()
    return {
        "split": split,
        "files": len(files),
        "doctwill": run_label,
        "identity": {
            "split": split,
            "files": ident.digest(files),
            "corpus": page.corpus,
            "texts": page.texts,
            "doctwill": page.doctwill,
            "references": {name: found for name, (found, _) in sorted(page.references.items())},
            "makers": dict(MAKERS_RECORD),
            **({"hashes": sorted(hashes)} if split == "unseen" else {}),
        },
        "measures": [
            {
                **m.to_json(),
                "claim": None if unrecorded else claim_line(m),
                "loss": loss_line(m),
                **differences_json(m, {"held": "above", "unseen": "every"}.get(split, "none")),
            }
            for m in every
        ],
    }


def same_references(held, page):
    """The held-out page and the final page are scored against the same references: each name with the same hash."""
    theirs = (held.get("identity") or {}).get("references") or {}
    ours = {name: found for name, (found, _) in page.references.items()}
    differ = sorted(n for n in set(theirs) | set(ours) if theirs.get(n) != ours.get(n))
    if differ:
        raise SystemExit(f"The held-out page names other references than this page: {', '.join(differ)}")


def gain_spread(m, view, other):
    """The spread of a DocTwill view's difference against another reader over the files that both have a value for,
    as words; empty where the row keeps no value per file for either."""
    ours, theirs = m.per_file.get(view), m.per_file.get(other)
    if not ours or not theirs:
        return ""
    found = spreads().between(ours, theirs, GROUP_OF, m.higher)
    return found.text() if found else ""


def spread_words(m, views, others):
    """The words that give each view's spread against each of `others`, or say that the row keeps no value per
    file."""
    if not m.per_file:
        return " No value per file is kept for a spread."
    said = [
        f"{NAMES[v]} against {NAMES.get(o, o)}: {s}"
        for o in others
        for v in views
        if (s := gain_spread(m, v, o))
    ]
    return f" Spread: {'. '.join(said)}." if said else ""


def held_lines(measures):
    """The rows that give no sentence yet, then those that give no claim, each gathered by the reason, after the
    sentences of a section. The rows of the old reference that need the block of the text a person sees are counted,
    not named."""
    why, none = defaultdict(list), defaultdict(list)
    for m in measures:
        if m.key in HELD:
            why[HELD[m.key]].append(m.label)
        elif m.no_claim:
            none[m.no_claim].append(m.label)
    return [f"- Held: {'; '.join(labels)}. {reason}" for reason, labels in why.items()] + [
        (
            f"- No claim: {plural(len(labels), 'row')} of extraction against the old reference. {reason}"
            if reason == NEEDS_SEEN
            else f"- No claim: {'; '.join(labels)}. {reason}"
        )
        for reason, labels in none.items()
    ]


def runner_up(m, leaders, among=None):
    """The next reader after the leaders on the same denominator, by value: among `among` if given."""
    whole = m.cells[leaders[0]]["whole"]
    others = sorted(
        (
            (m.shown(c["value"]), e)
            for e, c in m.cells.items()
            if e not in leaders
            and (among is None or e in among)
            and c["value"] is not None
            and c["whole"] in (None, whole)
        ),
        reverse=m.higher,
    )
    return others[0][1] if others else None


def loss_line(m):
    """A row that another reader leads, with every DocTwill view beside it and the spread of each against the leader;
    where a DocTwill view leads, the loss of another view that a reader is ahead of. "No clear lead" compares the
    leader with the next reader, as for a claim. None when no view is behind, or while the row is held."""
    if m.key in HELD:
        return None
    if m.paired is not None:
        return paired_line(m, losses=True)
    best = m.best()
    if not best:
        return None
    views = [v for v in DOCTWILL_VIEWS if v in m.cells]
    ours = "; ".join(f"{NAMES[v]} {m.show(v)}" for v in views)
    if set(best) & set(DOCTWILL_VIEWS):
        top = runner_up(m, best, [e for e in m.cells if e not in DOCTWILL_VIEWS])
        behind = [
            v for v in views if v not in best and m.cells[v]["value"] is not None and top and m.ahead(top, v)
        ]
        if not behind:
            return None
        names = ", ".join(NAMES[v] for v in behind)
        return f"- {m.label}: {names} behind {NAMES.get(top, top)} {m.show(top)}: {ours}." + spread_words(
            m, behind, [top]
        )
    leaders = f"{', '.join(NAMES.get(e, e) for e in best)} {m.show(best[0])}"
    after = runner_up(m, best)
    if after and unclear(m, best[0], after):
        said = "" if after in DOCTWILL_VIEWS else f"; next: {NAMES.get(after, after)} {m.show(after)}"
        line = f"- {m.label}: no clear lead. {leaders} {basis(m, best[0])}{said}; {ours}."
    else:
        line = f"- {m.label}: {leaders}; {ours}."
    return line + spread_words(m, views, [best[0]])


def pair_line(m):
    """An answer row's claims against each other reader, from the paired differences on the same questions. "More
    than" (or "fewer than") only where the interval leaves out zero under the rules and also under the judge, each on
    the same questions, whichever grader gives the main number; where the two disagree, "no difference shown". Without
    the judge's difference no claim is made, nor for a format with too few questions (CONDITIONS.md). None when the
    row has no pairs."""
    over = "makers" if m.key.endswith("_makers") else "questions"
    parts = []
    for view in DOCTWILL_VIEWS:
        said = []
        others = {o for v, o in m.pairs if v == view and o not in DOCTWILL_VIEWS}
        for other in sorted(others, key=lambda e: NAMES.get(e, e)):
            graders = m.pairs[view, other]
            if "rules" not in graders:
                continue
            shown = ", ".join(
                f"{grader} {100 * d:+.1f} points ({100 * low:+.1f} to {100 * high:+.1f})"
                for grader, (d, low, high, _) in sorted(
                    graders.items(), key=lambda kv: list(PAIR_KEYS).index(kv[0])
                )
            )
            if m.too_few:
                word = "against"
            elif set(graders) != set(PAIR_KEYS):
                word = "no claim, as the judge did not grade it, against"
            elif all(low > 0 for _, low, _, _ in graders.values()):
                word = "more than"
            elif all(high < 0 for _, _, high, _ in graders.values()):
                word = "fewer than"
            else:
                word = "no difference shown against"
            spread = gain_spread(m, view, other)
            shown += f"; {spread}" if spread else ""
            said.append(f"{word} {NAMES.get(other, other)} [{graders['rules'][3]:.0f} {over}: {shown}]")
        if said:
            parts.append(f"{NAMES[view]} {m.show(view)}: " + "; ".join(said))
    if not parts:
        return None
    head = f"- {m.label}: too few questions for a claim ({m.too_few});" if m.too_few else f"- {m.label},"
    return f"{head} each reader paired with DocTwill on the same {over}: " + ". ".join(parts) + "."


def paired_line(m, losses):
    """A row ranked over the files that both readers have (m.paired): a DocTwill view's claim where it is ahead of
    every other reader at the precision shown, or, for `losses`, each reader that is ahead of a view. None where
    there is none."""
    said = []
    for view in DOCTWILL_VIEWS:
        pairs = sorted((o, a, b, n) for (v, o), (a, b, n) in m.paired.items() if v == view)
        if not pairs:
            continue

        def ahead(x, y):
            return m.shown(x) < m.shown(y) if not m.higher else m.shown(x) > m.shown(y)

        def spread(o, view=view):
            found = gain_spread(m, view, o)
            return f"; {found}" if found else ""

        if losses:
            said += [
                f"{NAMES.get(o, o)} {b:,.1f} ms against {NAMES[view]} {a:,.1f} ms over the {n:,} files both read"
                + spread(o)
                for o, a, b, n in pairs
                if ahead(b, a)
            ]
        elif all(ahead(a, b) for _, a, b, _ in pairs):
            # a lead by the median where the view is slower on more files than faster is no clear lead (CONDITIONS.md)
            head = "no clear lead. " if any(unclear(m, view, o) for o, _, _, _ in pairs) else ""
            said.append(
                f"{head}{NAMES[view]} ahead of every other reader over the files both read: "
                + "; ".join(
                    f"{a:,.1f} ms against {NAMES.get(o, o)} {b:,.1f} ms ({n:,} files{spread(o)})"
                    for o, a, b, n in pairs
                )
            )
    return f"- {m.label}: " + "; ".join(said) + "." if said else None


def claim_line(m):
    """A row that a DocTwill view leads, with the next reader measured on the same denominator, or the readers it ties
    with; None otherwise, or while the row is held. An answer row speaks only through its paired differences
    (pair_line)."""
    if m.key in HELD or m.no_claim:
        return None
    if m.pairs is not None:
        return pair_line(m)
    if m.paired is not None:
        return paired_line(m, losses=False)
    best = m.best()
    ours = [e for e in best if e in DOCTWILL_VIEWS]
    if not ours:
        return None
    view = ours[0]
    rivals = [e for e in best if e not in DOCTWILL_VIEWS]
    if rivals:  # a tie is no lead; where the files favour the other reader, the row says "no clear lead" too
        tied = ", ".join(NAMES.get(e, e) for e in rivals)
        head = "no clear lead. " if any(unclear(m, view, e) for e in rivals) else ""
        line = f"- {m.label}: {head}{NAMES[view]} {m.show(view)}, tied with {tied}."
        return line + spread_words(m, [view], rivals)
    whole = m.cells[view]["whole"]
    others = sorted(
        (
            (c["value"], e)
            for e, c in m.cells.items()
            if e not in DOCTWILL_VIEWS and c["value"] is not None and c["whole"] in (None, whole)
        ),
        reverse=m.higher,
    )
    runner = f"; next: {NAMES.get(others[0][1], others[0][1])} {m.show(others[0][1])}" if others else ""
    if others and unclear(m, view, others[0][1]):
        line = f"- {m.label}: no clear lead. {NAMES[view]} {m.show(view)} {basis(m, view)}{runner}."
    else:
        line = f"- {m.label}: {NAMES[view]} {m.show(view)}{runner}."
    return line + (spread_words(m, [view], [others[0][1]]) if others else "")


def basis(m, engine):
    """What a reader's value is: a mean over files, or a total where it counts a part of a whole."""
    return "by the total" if m.cells[engine]["part"] is not None else "by the mean"


def unclear(m, leader, other):
    """True where a lead by the mean is not borne out by the files: the leader does worse than the other reader on
    more files than it does better. The page then writes "no clear lead", for every reader alike."""
    a, b = m.per_file.get(leader), m.per_file.get(other)
    found = spreads().between(a, b, GROUP_OF, m.higher) if a and b else None
    return bool(found) and found.worse > found.better


def tilde(text):
    """Paths below the home folder as ~/..., so the page reads the same on every machine that builds it."""
    return text.replace(str(Path.home()) + "/", "~/")


if __name__ == "__main__":
    main()
