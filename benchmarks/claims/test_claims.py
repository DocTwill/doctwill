"""The claims page ranks fairly, and the presence patterns find VBA and formulas without near misses."""

import hashlib
import importlib.util
import json
import sys
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent


def load(name):
    """This folder's module by its path, under its own name: benchmarks/realworld has a facts.py too."""
    spec = importlib.util.spec_from_file_location(f"claims_{name}", HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


build = load("build")
facts = load("facts")


def test_a_reader_given_fewer_files_is_shown_but_not_ranked():
    m = build.Measure("x", "x", "share")
    m.put("doctwill", 0.90, 900, 1000)
    m.put("tika", 0.85, 850, 1000)
    m.put("pymupdf4llm", 0.97, 97, 100)
    assert m.best() == ["doctwill"]
    assert m.show("doctwill").startswith("**") and not m.show("pymupdf4llm").startswith("**")


def test_nobody_is_best_when_nobody_scores_and_ties_share_the_mark():
    m = build.Measure("x", "x", "share")
    for e in ("doctwill", "tika"):
        m.put(e, 0.0, 0, 58)
    assert m.best() == []
    m.put("doctwill", 0.5, 29, 58)
    m.put("tika", 0.5, 29, 58)
    assert sorted(m.best()) == ["doctwill", "tika"]


def test_lower_is_better_for_time():
    m = build.Measure("t", "t", "s", higher=False)
    m.put("doctwill", 10.0)
    m.put("xberg", 8.0)
    assert m.best() == ["xberg"]


@pytest.mark.parametrize(
    "text",
    [
        "Sub Main()",
        "Private Function Total(a As Long) As Long",
        "  Public Sub Run_Report()",
        "Property Get Name()",
    ],
)
def test_vba_declarations_are_found(text):
    assert facts.VBA.search(text)


@pytest.mark.parametrize("text", ["The sub (total)", "Subtotal(3)", "function of time (s)", "Sub-total: 4"])
def test_vba_near_misses_are_not(text):
    assert not facts.VBA.search(text)


FACETS = {
    "module_procedure": [[["module1", "sub", "facilitylist"], "VBA/Module1 line 3"]],
    "formula_binding": [[["profile summary page", "f73", "b73+d73"], "sheet1 F73"]],
    "cross_sheet_formula": [
        [
            ["profile summary page", "b65", "getpivotdata(\"sum of x\",'pivot selection page'!$a$18)"],
            "sheet1 B65",
        ]
    ],
    "defined_range": [[["n", "simulation!$r$3"], "definedName n"]],
    "chart_range": [[["charts", "a1", "charts!$p$2:$p$7"], "chart1"]],
    "drawing_bounds": [[["controls", "button 1", "c6:d7"], "drawing1"]],
}


@pytest.mark.parametrize(
    ("text", "test", "expected"),
    [
        ('Attribute VB_Name = "Module1"\nSub FacilityList()\nEnd Sub', "procedure_named", 1),
        ("sub Module1.FacilityList · read Pivot Selection Page!B1", "procedure_named", 1),
        ("| Facility | List |", "procedure_named", 0),
        ("| Total | =B73+D73 |", "formula_text", 1),
        ("| Total | 10 |", "formula_text", 0),
        (
            "Profile Summary Page!F73 · Total = 10 ← Profile Summary Page!$B$73, Profile Summary Page!$D$73",
            "formula_inputs",
            1,
        ),
        ("Profile Summary Page!B65 = 7 ← 'Pivot Selection Page'!$A$18", "formula_inputs", 1),
        ("| Total | =B73+D73 |", "formula_inputs", 0),
        ("Profile Summary Page!F73 · Total = 10", "formula_inputs", 0),
        ("n → Simulation!$R$3", "defined_name", 1),
        ("n = 4", "defined_name", 0),
        ("Chart data: Charts!$P$2:$P$7", "chart_range", 1),
        ("Chart data: P2 to P7", "chart_range", 0),
        ("Button 1 → Run", "control_named", 1),
        ("Button 12 → Run", "control_named", 0),
    ],
)
def test_presence_finds_a_fact_in_any_form_and_nothing_else(text, test, expected):
    facts, present = facts_module_presence(text)[test]
    assert present == expected
    assert facts == (2 if test.startswith("formula") else 1)


def facts_module_presence(text):
    return facts.presence(FACETS, text)


def test_an_empty_text_holds_no_fact():
    assert all(present == 0 for _, present in facts.presence(FACETS, "").values())


def test_cells_skip_quoted_strings_and_function_names():
    assert facts.cells("getpivotdata(\"sum of a1\",'pivot'!$a$18)") == ["a18"]
    assert facts.cells("log10(b2)+sum(r24:r28)") == ["b2", "r24", "r28"]


def test_a_claim_names_the_next_reader_on_the_same_denominator():
    m = build.Measure("x", "Words not invented", "share")
    m.put("doctwill", 0.908, 1170, 1288)
    m.put("xberg", 0.892, 1149, 1288)
    m.put("pymupdf4llm", 0.971, 450, 463)
    line = build.claim_line(m)
    assert line.startswith("- Words not invented: DocTwill **")
    assert "next: Xberg" in line and "PyMuPDF4LLM" not in line
    assert build.loss_line(m) is None


def test_a_tie_is_a_tie_and_a_loss_is_listed_with_every_doctwill_view():
    m = build.Measure("x", "Procedures named", "share")
    m.put("doctwill", 0.0, 0, 59)
    m.put("doctwill-ingest", 57 / 59, 57, 59)
    m.put("tika-macros", 57 / 59, 57, 59)
    assert "tied with Tika 3.3.1, macros on" in build.claim_line(m)
    m.put("tika-macros", 58 / 59, 58, 59)
    assert build.claim_line(m) is None
    loss = build.loss_line(m)
    assert "DocTwill 0.0% (0 / 59)" in loss and "DocTwill ingest() 96.6% (57 / 59)" in loss


def test_the_spread_counts_files_and_source_groups_on_each_side():
    spread = build.spreads()
    found = spread.between(
        {"a": 1.0, "b": 0.5, "c": 0.2, "d": 0.7, "e": 1.0},
        {"a": 0.0, "b": 0.5, "c": 0.4, "d": 0.6, "z": 1.0},
        {"a": "papers", "b": "papers", "c": "scans", "d": "scans"},
    )
    assert (found.better, found.worse, found.same) == (2, 1, 1)  # e and z are not read by both
    assert (found.groups_better, found.groups_worse, found.groups_same) == (
        1,
        1,
        0,
    )  # papers +1.0, scans -0.1
    assert found.text() == "files better 2, worse 1, same 1; source groups better 1, worse 1"
    quicker = spread.between({"a": 1.0, "b": 3.0}, {"a": 2.0, "b": 2.0}, {}, higher=False)
    assert (quicker.better, quicker.worse, quicker.groups_same) == (
        1,
        1,
        1,
    )  # no known source: one group, net 0
    assert spread.between({}, {"a": 1.0}, {}) is None


def test_a_claim_and_a_loss_give_the_spread_of_the_gain(monkeypatch):
    monkeypatch.setattr(build, "GROUP_OF", {"a": "papers", "c": "papers", "b": "scans", "d": "scans"})
    m = build.Measure("x", "Words kept", "share")
    m.put("doctwill", 0.9, whole=4)
    m.put("tika", 0.8, whole=4)
    m.per_file = {
        "doctwill": {"a": 1.0, "b": 1.0, "c": 0.7, "d": 0.9},
        "tika": {"a": 0.5, "b": 1.0, "c": 0.8, "d": 0.9},
    }
    assert build.claim_line(m).endswith(
        " Spread: DocTwill against Tika 3.3.1: files better 1, worse 1, same 2; source groups better 1, worse 0."
    )
    m.put("tika", 0.95, whole=4)
    loss = build.loss_line(m)
    assert loss.endswith(
        " Spread: DocTwill against Tika 3.3.1: files better 1, worse 1, same 2; source groups better 1, worse 0."
    )
    m.per_file = {}
    assert build.loss_line(m).endswith(" No value per file is kept for a spread.")


def test_a_held_row_gives_no_claim_and_no_loss_but_says_why():
    rows = []
    for key in ("recall_pdf", "recall_five", "recall_docx"):
        m = build.Measure(key, f"Words kept: {key}", "share")
        m.put("doctwill", 0.9, whole=4)
        m.put("tika", 0.8, whole=4)
        rows.append(m)
    pdf, five, docx = rows
    assert build.claim_line(pdf) is None and build.claim_line(five) is None
    assert build.claim_line(docx).startswith("- Words kept: recall_docx: DocTwill **90.0%**; next: Tika")
    pdf.put("tika", 0.95, whole=4)
    assert build.loss_line(pdf) is None
    held = build.held_lines(rows)
    assert held == [f"- Held: Words kept: recall_pdf; Words kept: recall_five. {build.HELD_PDF_TEXT}"]
    assert pdf.to_json()["held"] == build.HELD_PDF_TEXT and docx.to_json()["held"] == ""


def test_words_not_invented_on_workbooks_is_held_and_their_numbers_are_digits_in_text_cells():
    files = {"a.xlsx": "xlsx", "b.xlsm": "xlsm", "c.docx": "docx"}
    documents = {f: {"status": "ok"} for f in files}
    values = {
        e: {
            f: {
                "recall": 1.0,
                "precision": 0.5,
                "order_recall": 1.0,
                "number_expected": 2,
                "number_matched": 2,
            }
            for f in files
        }
        for e in build.ENGINES
    }
    recorded = {e: {f: {"status": "ok"} for f in files} for e in build.ENGINES[1:]}
    rows = {}
    for fmt in ("xlsx", "xlsm", "docx"):
        rows |= {
            m.key: m
            for m in build.text_measures(files, documents, recorded, set(files), values, "made up", fmt)
        }
    assert rows["numbers_xlsx"].label == "Digits in text cells kept: XLSX"
    assert rows["numbers_xlsm"].label == "Digits in text cells kept: XLSM"
    assert rows["numbers_docx"].label == "Numbers kept: DOCX"
    for key in ("precision_xlsx", "precision_xlsm"):
        rows[key].put("doctwill", 0.9, whole=1)
        assert build.claim_line(rows[key]) is None and build.HELD[key] == build.HELD_SHEET_PRECISION
    rows["precision_docx"].put("doctwill", 0.9, whole=1)
    assert build.claim_line(rows["precision_docx"]) is not None
    per = {fmt: rows.get(f"numbers_{fmt}") or rows["numbers_docx"] for fmt in build.FIVE}
    mean = build.mean_row("numbers", per)
    assert (
        "Its rows are not all alike: XLSX digits in text cells kept, XLSM digits in text cells kept."
        in mean.note
    )


def _seen_folder(path, table):
    """A made-up seen.py score folder: {(format, engine): (words kept, not invented, order, numbers kept, numbers,
    files, {kind: (its words kept, its files), or column: value})}, each file of a reader alike."""
    path.mkdir()
    rows, files = [], []
    for (fmt, engine), (recall, precision, order, matched, expected, count, own) in table.items():
        row = {
            "engine": engine,
            "format": fmt,
            "files": count,
            "recall": recall,
            "precision": precision,
            "order_recall": order,
            "number_matched": matched,
            "number_expected": expected,
            "excused": 0,
        }
        for kind, value in own.items():
            row |= (
                {f"{kind}_files": value[1], f"{kind}_recall": value[0]}
                if isinstance(value, tuple)
                else {kind: value}
            )
        rows.append(row)
        for i in range(count):
            files.append(
                {
                    "file": f"{i}.{fmt}",
                    "format": fmt,
                    "engine": engine,
                    "recall": recall,
                    "precision": precision,
                    "order_recall": order,
                    "number_matched": matched // count,
                    "number_expected": expected // count,
                }
            )
    for name, out in (("formats.csv", rows), ("files.csv", files)):
        fields = list(dict.fromkeys(k for r in out for k in r))
        lines = [",".join(fields)] + [",".join(str(r.get(k, "")) for k in fields) for r in out]
        (path / name).write_text("\n".join(lines) + "\n")
    return path


def test_the_seen_block_gives_both_versions_and_claims_only_where_the_order_of_readers_holds(tmp_path):
    repaired = _seen_folder(
        tmp_path / "repaired",
        {
            ("docx", "doctwill"): (0.99, 0.99, 0.99, 90, 100, 5, {}),
            ("docx", "tika"): (0.98, 0.97, 0.98, 99, 100, 5, {}),
            ("docx", "docling"): (0.97, 0.6, 0.9, 95, 100, 5, {}),
            ("html", "doctwill"): (1.0, 1.0, 1.0, 10, 10, 5, {}),
            ("html", "tika"): (1.0, 0.99, 0.98, 10, 10, 5, {}),
            ("xlsx", "doctwill"): (0.99, 0.95, 0.97, 50, 50, 5, {"charts": (1.0, 2)}),
            ("xlsx", "tika"): (0.9, 0.96, 0.9, 40, 50, 5, {"charts": (0.5, 2)}),
            ("pptx", "doctwill"): (1.0, 0.99, 0.99, 20, 20, 5, {}),
            ("pptx", "tika"): (0.97, 0.95, 0.9, 18, 20, 5, {}),
            ("pdf", "doctwill"): (0.992, 0.99, 0.98, 90, 100, 5, {"unseen_printed": 120}),
            ("pdf", "tika"): (0.989, 0.98, 0.97, 95, 100, 5, {"unseen_printed": 1200}),
        },
    )
    first = _seen_folder(
        tmp_path / "first",
        {
            ("docx", "doctwill"): (0.97, 0.98, 0.95, 85, 100, 5, {}),
            ("docx", "tika"): (0.98, 0.96, 0.97, 99, 100, 5, {}),
            ("docx", "docling"): (0.96, 0.6, 0.9, 95, 100, 5, {}),
            ("html", "doctwill"): (1.0, 1.0, 1.0, 10, 10, 5, {}),
            ("html", "tika"): (1.0, 0.98, 0.97, 10, 10, 5, {}),
            ("pptx", "doctwill"): (0.99, 0.98, 0.98, 20, 20, 5, {}),
            ("pptx", "tika"): (0.96, 0.94, 0.9, 18, 20, 5, {}),
        },
    )
    old_pdf = _seen_folder(
        tmp_path / "old-pdf",
        {
            ("pdf", "doctwill"): (0.984, 0.97, 0.98, 90, 100, 5, {}),
            ("pdf", "tika"): (0.989, 0.96, 0.97, 95, 100, 5, {}),
            ("docx", "doctwill"): (0.5, 0.5, 0.5, 1, 2, 5, {}),
        },
    )
    rows = build.seen_measures([repaired], [first, ({"pdf"}, old_pdf)])
    docx = {m.key: m for m in rows["docx"]}
    assert list(docx) == [
        f"seen_{side}{key}_docx"
        for key in ("recall", "precision", "order_recall", "numbers")
        for side in ("", "first_")
    ]
    assert docx["seen_recall_docx"].label == "Words kept, as a person sees it: DOCX"
    assert docx["seen_first_recall_docx"].label == "Words kept, as a person sees it: DOCX, by the first rule"
    # the order of readers on DOCX differs between the versions: no claim, but a loss still stands
    assert (
        docx["seen_recall_docx"].best() == ["doctwill"] and build.claim_line(docx["seen_recall_docx"]) is None
    )
    assert docx["seen_recall_docx"].no_claim == build.SEEN_ORDER_DIFFERS
    assert build.loss_line(docx["seen_numbers_docx"]).startswith(
        "- Numbers kept, as a person sees it: DOCX: Tika 3.3.1 **99.0% (99 / 100)**; DocTwill 90.0% (90 / 100)."
    )
    for key in ("seen_first_recall_docx", "seen_first_numbers_docx"):
        assert (
            not docx[key].ranked
            and build.claim_line(docx[key]) is None
            and build.loss_line(docx[key]) is None
        )
    held = build.held_lines(rows["docx"])
    labels = "; ".join(
        docx[f"seen_{key}_docx"].label for key in ("recall", "precision", "order_recall", "numbers")
    )
    assert held == [f"- No claim: {labels}. {build.SEEN_ORDER_DIFFERS}"]
    # the same order in both versions: the repaired row claims
    html = {m.key: m for m in rows["html"]}
    assert build.claim_line(html["seen_precision_html"]).startswith(
        "- Words not invented, as a person sees it: HTML: DocTwill **100.0% of 5 files**; next: Tika 3.3.1 99.0%"
    )
    # a format with one version only claims as it stands, with its kinds of their own
    xlsx = {m.key: m for m in rows["xlsx"]}
    assert not any(key.startswith("seen_first_") for key in xlsx)
    assert xlsx["seen_charts_xlsx"].label == "Chart text kept, as a person sees it: XLSX"
    assert build.claim_line(xlsx["seen_charts_xlsx"]).startswith(
        "- Chart text kept, as a person sees it: XLSX: DocTwill"
    )
    assert xlsx["seen_recall_xlsx"].to_json()["no_claim"] == ""
    # DOCX and PPTX carry no claim in this block, by decision, also where the order holds; losses stand
    pptx = {m.key: m for m in rows["pptx"]}
    assert pptx["seen_recall_pptx"].no_claim == build.SEEN_DECIDED
    assert build.claim_line(pptx["seen_recall_pptx"]) is None
    # PDF: the first rule is the old reference, taken from its own folder; the words nobody sees that each reader
    # prints stand last, shown and not ranked
    pdf = {m.key: m for m in rows["pdf"]}
    assert pdf["seen_first_recall_pdf"].show("tika") == "98.9% of 5 files"
    assert pdf["seen_recall_pdf"].no_claim == build.SEEN_ORDER_DIFFERS
    printed = pdf["seen_unseen_printed_pdf"]
    assert list(pdf)[-1] == printed.key and not printed.ranked
    assert printed.label == "Words nobody sees, printed (at most): PDF"
    assert (printed.show("doctwill"), printed.show("tika")) == ("120 words", "1,200 words")
    assert list(rows) == ["pdf", "docx", "pptx", "xlsx", "html"]


def test_an_extraction_claim_needs_the_seen_block_and_a_different_sign_is_said_both_ways():
    old = []
    for fmt, ours, theirs in (("docx", 0.99, 0.98), ("html", 0.9, 0.95), ("pptx", 0.99, 0.5)):
        m = build.Measure(f"recall_{fmt}", f"Words kept (token recall): {fmt.upper()}", "share")
        m.put("doctwill", ours, whole=5, text=f"{ours:.1%} of 5 files")
        m.put("tika", theirs, whole=5, text=f"{theirs:.1%} of 5 files")
        old.append(m)
    seen = {}
    for fmt in ("docx", "html"):
        m = build.Measure(f"seen_recall_{fmt}", f"Words kept, as a person sees it: {fmt.upper()}", "share")
        m.put("doctwill", 1.0, whole=5, text="100.0% of 5 files")
        m.put("tika", 0.97, whole=5, text="97.0% of 5 files")
        seen[fmt] = [m]
    lines = build.gate_extraction(old, seen)
    assert all(m.no_claim == build.NEEDS_SEEN and build.claim_line(m) is None for m in old)
    assert build.loss_line(old[1]).startswith(
        "- Words kept (token recall): HTML: Tika 3.3.1 **95.0% of 5 files**"
    )
    assert lines == [
        (
            "- Words kept, HTML: the old reference puts Tika 3.3.1 first (95.0% of 5 files); the text a person sees "
            "puts DocTwill first (100.0% of 5 files)."
        )
    ]


def test_the_correction_table_shows_old_and_new_side_by_side():
    files = {"a.md": "md", "b.pdf": "pdf"}

    def row(rule, engine, f, recall, matched, expected):
        return {
            "rule": rule,
            "engine": engine,
            "file": f,
            "recall": recall,
            "precision": 1.0,
            "order_recall": 1.0,
            "number_matched": matched,
            "number_expected": expected,
        }

    rescored = {}
    for engine in build.ENGINES:
        if engine == "pymupdf4llm":
            continue
        tika = engine == "tika"
        for r in (
            row("recorded", engine, "a.md", 1.0 if tika else 0.99, 55 if tika else 40, 55),
            row("every", engine, "a.md", 1.0, 40, 40),
            row("recorded", engine, "b.pdf", 0.9, 9, 10),
            row("every", engine, "b.pdf", 0.9, 9, 10),
        ):
            rescored[r["rule"], r["engine"], r["file"]] = r
    lines = build.correction_lines(
        files, rescored, "out", {"recorded_rule_checked": 120, "recorded_rule_differ": 0}
    )
    text = "\n".join(lines)
    assert "The recorded rule gives the ledgers' values: 120 values checked, none differs." in text
    said = build.correction_lines(
        files, rescored, "out", {"recorded_rule_checked": 120, "recorded_rule_differ": 3}
    )
    assert "3 of 120 values checked differ" in "\n".join(said)
    assert "does not say" in "\n".join(
        build.correction_lines(files, rescored, "out")
    )  # nothing typed in its place
    assert "| DocTwill | 94.50% → 95.00% | 100.00% | 100.00% | 49 / 65 → 49 / 50 |" in text
    assert "- md, DocTwill: recall 99.0% → 100.0%, numbers 40/55 → 40/40" in text
    assert "- md, Tika 3.3.1: numbers 55/55 → 40/40" in text
    assert "pdf," not in text


def test_text_values_come_from_the_rescoring_when_given():
    files = {"a.md": "md"}
    rescored = {
        ("every", "doctwill", "a.md"): {
            "recall": "1.0",
            "precision": "0.9",
            "order_recall": "1.0",
            "number_matched": "40",
            "number_expected": "40",
        }
    }
    reference, values = build.text_values(files, {}, {}, rescored)
    assert reference == ["a.md"]
    assert (
        values["doctwill"]["a.md"]["number_expected"] == 40 and values["doctwill"]["a.md"]["precision"] == 0.9
    )


def _summary(path, groups, questions=10, files=12):
    import csv

    fields = [
        "arm",
        "scope",
        "group",
        "name",
        "questions",
        "files",
        "correct",
        "correct_cited",
        "makers",
        "main",
    ]
    fields += ["maker_correct", "maker_correct_low", "maker_correct_high", "maker_cited", "maker_cited_low"]
    fields += ["maker_cited_high", "value_only"]
    with path.open("w", newline="") as f:
        w = csv.DictWriter(f, fields)
        w.writeheader()
        for (group, name), (main, by_arm) in groups.items():
            for arm, (correct, maker) in by_arm.items():
                w.writerow(
                    {"arm": arm, "scope": "known", "group": group, "name": name, "questions": questions}
                    | {"files": files, "correct": correct, "correct_cited": correct, "main": main}
                    | {"makers": 3 if maker != "" else 0, "value_only": 2}
                    | {k: maker for k in fields if k.startswith("maker_")}
                )


def _verdicts(arm, right, judged=True, **more):
    """A made-up graded row of one reader: right or not, by the rules and, where judged, by the judge."""
    row = {"arm": arm, "scope": "known", "correct": int(right), "correct_cited": int(right)}
    if judged:
        row |= {"judge_correct": int(right), "judge_cited": int(right)}
    return row | more


def test_drawings_and_every_question_together_are_shown_but_not_ranked(tmp_path):
    _summary(
        tmp_path / "summary.csv", {("all", "all"): ("questions", {"doctwill": (6, ""), "tika": (5, "")})}
    )
    graded = []
    groups = (  # format, lane, needs, maker, questions doctwill and tika answer right of 10
        ("pdf", "x", "", False, 6, 5),
        ("dwg", "x", "", False, 7, 3),
        ("xlsx", "x", "block", False, 6, 1),
        ("dxf", "fresh", "", False, 6, 1),
        ("xlsm", "fresh", "", True, 4, 8),
    )
    for fmt, lane, needs, makers, ours, theirs in groups:
        for i in range(10):
            q = {"question_id": f"{fmt}-{lane}-{i}", "file": f"{fmt}-{lane}-{i % 5}", "format": fmt}
            q |= {"lane": lane, "type": "direct fact", "needs": needs, "maker": f"m{i % 5}" if makers else ""}
            q |= {"outcome": "correct", "unit_check": "value only" if i == 0 else "", "rule": ""}
            q |= {"evidence_given": "1"}
            graded += [_verdicts("doctwill", i < ours, **q), _verdicts("tika", i < theirs, **q)]
    _graded(tmp_path / "graded.csv", graded)
    rows = build.answer_measures(tmp_path)
    for name in ("all", "drawings", build.HIDDEN, "fresh drawings"):
        assert rows[name] and all(m.best() == [] and build.claim_line(m) is None for m in rows[name])
    assert "answers_known_all_value_only" in [m.key for m in rows["all"]]
    books = {m.key: m for m in rows["fresh macro workbooks"]}
    assert books["answers_known_fresh_macro_workbooks_correct_makers"].best() == [
        "tika"
    ]  # the mean over makers
    assert books["answers_known_fresh_macro_workbooks_correct"].best() == []  # the plain share beside it
    assert all("no human wrote or checked them" in m.note for group in rows.values() for m in group)
    # the page counts the questions of its own files only
    build.answer_files({"pdf-x-0", "pdf-x-1"})
    try:
        (every,) = [m for m in build.answer_measures(tmp_path)["all"] if m.key == "answers_known_all_correct"]
        assert every.cells["doctwill"]["whole"] == 4
    finally:
        build.answer_files(set())


def test_refusals_stand_beside_the_answers_split_by_the_passage(tmp_path):
    _summary(
        tmp_path / "summary.csv", {("all", "all"): ("questions", {"doctwill": (6, ""), "tika": (5, "")})}
    )
    split = {"doctwill": (1, 2, 0), "tika": (3, 1, 1)}  # given, not given, nothing sent
    graded = []
    for arm, (given, missing, nothing) in split.items():
        kinds = ["given"] * given + ["missing"] * missing + ["nothing"] * nothing
        for i in range(6):
            kind = kinds[i] if i < len(kinds) else "answered"
            q = {
                "question_id": f"q{i}",
                "file": f"f{i % 3}",
                "format": "pdf",
                "lane": "x",
                "type": "direct fact",
            }
            q |= {"needs": "", "maker": "", "unit_check": ""}
            q |= {
                "outcome": "correct" if kind == "answered" else "refused",
                "rule": "no passage" if kind == "nothing" else "",
                "evidence_given": "1" if kind == "given" else "0",
            }
            graded.append(_verdicts(arm, kind == "answered", **q))
    _graded(tmp_path / "graded.csv", graded)
    rows = build.answer_measures(tmp_path)["all"]
    keys = [m.key for m in rows]
    assert keys[-3:] == [
        "answers_known_all_refused_given",
        "answers_known_all_refused_missing",
        "answers_known_all_nothing_sent",
    ]
    for m, column in zip(rows[-3:], range(3), strict=True):
        assert not m.ranked and m.best() == []  # shown beside the answers, never a claim
        assert {arm: m.cells[arm]["part"] for arm in split} == {arm: split[arm][column] for arm in split}
    assert "no grader judges them" in rows[-3].note


def test_the_other_formats_open_with_html_and_claim_only_where_both_graders_leave_out_zero(tmp_path):
    arms = {"doctwill": (30, ""), "doctwill-ingest": (20, ""), "tika": (20, ""), "xberg": (20, "")}
    arms |= {"docling": (20, ""), "markitdown": (10, "")}
    _summary(
        tmp_path / "summary.csv",
        {("format", name): ("questions", arms) for name in ("xml", "html", "csv")},
        questions=40,
        files=12,
    )
    # 40 questions over 12 files; each reader right on the first n of them, by the rules and by the judge
    right = {  # reader: (rules, judge, judge for "correct and cited"); None: the judge did not grade it
        "doctwill": (30, 30, 30),
        "doctwill-ingest": (20, 20, 20),
        "tika": (20, 20, 30),  # the judge leaves zero in for "correct and cited"
        "xberg": (20, 30, 30),  # the rules favoured it, the judge not
        "docling": (35, 35, 35),
        "markitdown": (10, None, None),
    }
    graded = []
    for fmt in ("xml", "html", "csv"):
        for i in range(40):
            q = {"question_id": f"{fmt}-{i}", "file": f"{fmt}-{i % 12}", "format": fmt, "lane": "x"}
            q |= {"type": "direct fact", "needs": "", "maker": ""}
            for arm, (rules, judge, cited) in right.items():
                row = {
                    "arm": arm,
                    "scope": "known",
                    "correct": int(i < rules),
                    "correct_cited": int(i < rules),
                }
                if judge is not None:
                    row |= {"judge_correct": int(i < judge), "judge_cited": int(i < cited)}
                graded.append(q | row)
    _graded(tmp_path / "graded.csv", graded)
    (tmp_path / "pairs.csv").write_text("a file the page does not read\n")
    other = build.answer_measures(tmp_path)["other"]
    assert [m.label for m in other[::2]] == [
        "Answers correct (HTML, known search)",
        "Answers correct (CSV, known search)",
        "Answers correct (XML, known search)",
    ]
    correct, cited = other[:2]
    line = build.claim_line(correct)
    assert line.startswith(
        "- Answers correct (HTML, known search), each reader paired with DocTwill on the same"
    )
    assert "more than Tika 3.3.1 [40 questions: rules +25.0 points (" in line
    assert "no difference shown against Xberg 1.5.5" in line
    assert "fewer than Docling 2.159.0" in line
    assert "no claim, as the judge did not grade it, against MarkItDown 0.1.10" in line
    # one DocTwill view is no reader to claim against; each view speaks for itself
    assert "against DocTwill ingest()" not in line and "than DocTwill ingest()" not in line
    assert "DocTwill ingest() 50.0% (20 / 40): fewer than Docling 2.159.0" in line
    assert "no difference shown against Tika 3.3.1" in build.claim_line(cited)
    judged = [
        p
        for p in correct.to_json()["pairs"]
        if (p["view"], p["other"], p["grader"]) == ("doctwill", "tika", "judge")
    ]
    assert [(p["difference"], p["count"]) for p in judged] == [(0.25, 40)]


@pytest.fixture(autouse=True)
def _own_tables(monkeypatch):
    """Each test starts with empty tables of makers and of groups: what one test gives never reaches another."""
    monkeypatch.setattr(build, "MAKER_OF", {})
    monkeypatch.setattr(build, "JOINED_OF", {}, raising=False)


def _graded(path, found):
    """grade.py's graded.csv of the rows `found`; makers.py's table (build.MAKER_OF) gives their files the same
    makers, as it does on a real page."""
    import csv

    build.MAKER_OF.update((r["file"], r.get("maker", "")) for r in found)
    fields = ["arm", "scope", "question_id", "file", "maker", "format", "lane", "type", "answerable", "needs"]
    fields += ["correct", "correct_cited", "judge_correct", "judge_cited"]
    fields += [k for k in dict.fromkeys(k for r in found for k in r) if k not in fields]
    with path.open("w", newline="") as f:
        w = csv.DictWriter(f, fields, restval="")
        w.writeheader()
        w.writerows(found)


def test_the_five_formats_come_first_with_their_mean_and_xlsm_split_by_the_type_of_question(tmp_path):
    _summary(
        tmp_path / "summary.csv", {("all", "all"): ("questions", {"doctwill": (6, ""), "tika": (5, "")})}
    )
    graded = []

    def ask(fmt, files, each, ours, theirs, kind="direct fact", maker=False, needs=""):
        for i in range(files):
            for j in range(each):
                q = {
                    "question_id": f"{fmt}-{kind}-{needs}-{i}-{j}",
                    "file": f"{fmt}-{kind}-{needs}-{i}",
                    "format": fmt,
                }
                q |= {
                    "maker": f"maker {kind} {i}" if maker else "",
                    "lane": "x",
                    "type": kind,
                    "needs": needs,
                }
                for arm, right in (("doctwill", ours), ("tika", theirs)):
                    verdicts = dict.fromkeys(
                        ("correct", "correct_cited", "judge_correct", "judge_cited"), right
                    )
                    graded.append(q | {"arm": arm, "scope": "known"} | verdicts)

    ask("pdf", 10, 3, 1, 0)  # 30 questions from 10 files: enough for a claim
    ask("pdf", 2, 1, 0, 1, needs="block")  # what a drawing does not show: in no row of the five
    ask("docx", 2, 2, 1, 0)  # 4 questions from 2 files: too few
    ask("pptx", 10, 3, 0, 1)
    ask("xlsx", 10, 3, 1, 1)
    ask("xlsm", 10, 3, 1, 0, maker=True)  # values, text, tables and charts
    ask("xlsm", 2, 2, 0, 1, kind="formula", maker=True)  # the program, apart
    ask("xml", 10, 3, 0, 1)  # not one of the five
    _graded(tmp_path / "graded.csv", graded)
    rows = build.answer_measures(tmp_path)
    ranked = [m for m in rows["five"] if m.ranked]
    assert [m.label for m in ranked[::2]] == [
        "Answers correct (PDF, known search)",
        "Answers correct (DOCX, known search)",
        "Answers correct (PPTX, known search)",
        "Answers correct (XLSX, known search)",
        "Answers correct (XLSM: values, text, tables and charts, known search), mean over 10 makers",
    ]
    pdf, docx, pptx, xlsx, xlsm = (build.claim_line(m) for m in ranked[::2])
    assert "more than Tika 3.3.1 [30 questions: rules +100.0 points (+100.0 to +100.0), judge +100.0" in pdf
    assert (
        "judge +100.0 points (+100.0 to +100.0); files better 10, worse 0, same 0; source groups better 1, worse 0]"
        in pdf
    )
    assert docx.startswith(
        "- Answers correct (DOCX, known search): too few questions for a claim (4 questions from 2 files)"
    )
    assert "against Tika 3.3.1 [4 questions" in docx and "more than" not in docx
    assert "fewer than Tika 3.3.1" in pptx and "no difference shown against Tika 3.3.1" in xlsx
    assert "more than Tika 3.3.1 [10 makers" in xlsm
    plain = {m.key: m for m in rows["five"]}["answers_known_xlsm_values_correct"]
    assert (
        plain.cells["doctwill"]["whole"] == 30 and not plain.ranked
    )  # the formula question is not among the values
    (program,) = [m for m in rows["program"] if m.ranked and m.key.endswith("correct_makers")]
    assert program.label == "Answers correct (XLSM: formulas and macros, known search), mean over 2 makers"
    assert "too few questions for a claim (4 questions from 2 makers)" in build.claim_line(program)
    mean = rows["five mean"][0]
    assert mean.label == "Answers correct: mean of the five formats (known search)" and mean.ranked
    assert mean.cells["doctwill"]["value"] == pytest.approx(0.8)  # 1, 1, 0, 1, 1: each format counts once
    assert mean.cells["tika"]["value"] == pytest.approx(0.4)
    assert (
        "more than Tika 3.3.1 [124 questions: rules +40.0 points (+40.0 to +40.0), judge +40.0"
        in build.claim_line(mean)
    )


def test_the_mean_of_the_five_is_not_ranked_without_the_makers_of_the_macro_workbooks(tmp_path):
    _summary(
        tmp_path / "summary.csv", {("all", "all"): ("questions", {"doctwill": (6, ""), "tika": (5, "")})}
    )
    graded = []
    for fmt in build.FIVE:
        for i in range(10):
            for j in range(3):
                q = {"question_id": f"{fmt}-{i}-{j}", "file": f"{fmt}-{i}", "format": fmt, "maker": ""}
                q |= {"lane": "x", "type": "direct fact", "needs": ""}
                for arm, right in (("doctwill", 1), ("tika", 0)):
                    verdicts = dict.fromkeys(
                        ("correct", "correct_cited", "judge_correct", "judge_cited"), right
                    )
                    graded.append(q | {"arm": arm, "scope": "known"} | verdicts)
    _graded(tmp_path / "graded.csv", graded)
    mean = build.answer_measures(tmp_path)["five mean"]
    assert mean and not any(m.ranked or m.pairs for m in mean)
    assert all(build.claim_line(m) is None for m in mean)
    assert "makers of the XLSM files are not known" in mean[0].note


def test_the_five_formats_table_gives_each_family_its_five_rows_then_their_mean():
    per = {}
    for fmt, (ours, theirs) in zip(
        build.FIVE, ((0.9, 0.5), (0.8, 0.6), (0.7, 0.7), (0.6, 0.8), (0.5, 0.4)), strict=True
    ):
        files = build.Measure(f"text_files_{fmt}", f"Files that give text: {fmt.upper()}", "count")
        files.put("doctwill", 10, whole=10)
        files.put("tika", 5, whole=10)
        kept = build.Measure(f"recall_{fmt}", f"Words kept: {fmt.upper()}", "share")
        kept.put("doctwill", ours, whole=10)
        kept.put("tika", theirs, whole=10)
        time = build.Measure(
            f"speed_median_{fmt}", f"Median time per file read: {fmt.upper()}", "ms", higher=False
        )
        time.put("doctwill", 3.0)
        time.put("tika", 9.0)
        per[fmt] = [files, kept, time]
    charts = build.Measure("chart_range_xlsx", "Chart data ranges: XLSX", "share")
    charts.put("doctwill", 1.0, 1, 1)
    per["xlsx"].append(charts)
    rows = build.five_table_rows(per)
    keys = [m.key for m in rows]
    assert keys == [
        *(f"text_files_{fmt}" for fmt in build.FIVE),
        "text_files_five",
        *(f"recall_{fmt}" for fmt in build.FIVE),
        "recall_five",
        "chart_range_xlsx",  # one format has it: no mean
        *(f"speed_median_{fmt}" for fmt in build.FIVE),  # no mean of times
    ]
    by_key = {m.key: m for m in rows}
    mean = by_key["recall_five"]
    assert mean.per_file == {}  # the rows above keep no value per file
    for fmt in build.FIVE:
        per[fmt][1].per_file = {"doctwill": {f"{fmt}-1": 1.0}, "tika": {f"{fmt}-1": 0.5}}
    again = {m.key: m for m in build.five_table_rows(per)}["recall_five"]
    assert again.per_file["tika"] == {f"{fmt}-1": 0.5 for fmt in build.FIVE}
    assert "files better 5, worse 0, same 0" in build.spread_words(again, ["doctwill"], ["tika"])
    assert build.claim_line(again) is None  # words kept on PDF, and so their mean, are held
    assert mean.label == "Words kept: mean of the five formats" and mean.best() == ["doctwill"]
    assert mean.cells["doctwill"]["value"] == pytest.approx(0.7) and mean.cells["tika"][
        "value"
    ] == pytest.approx(0.6)
    assert by_key["text_files_five"].cells["tika"]["value"] == pytest.approx(
        0.5
    )  # a count counts as its share


def test_retrieval_by_the_old_rule_is_named_so_and_never_ranked():
    by_scope, together = build.retrieval_measures()
    rows = [m for found in by_scope.values() for m in found.values()] + together
    assert rows and all("by the old rule" in m.label and not m.ranked and m.best() == [] for m in rows)
    old = build.five_table_rows({fmt: [by_scope["format"][fmt]] for fmt in build.FIVE})
    assert old[-1].key == "old_retrieval_format_five" and not old[-1].ranked and old[-1].best() == []
    assert all(build.loss_line(m) is None and build.claim_line(m) is None for m in old)


def test_text_rows_come_per_format_and_every_file_together_is_not_ranked():
    from collections import defaultdict

    files = {"a": "pdf", "b": "pdf", "c": "docx"}
    documents = {f: {"status": "ok"} for f in files}
    recorded = {
        e: {
            f: {"status": "not_applicable" if e == "pymupdf4llm" and x != "pdf" else "ok"}
            for f, x in files.items()
        }
        for e in build.ENGINES[1:]
    }
    values = defaultdict(dict)
    for e in build.ENGINES:
        for f in ("a", "c"):
            if e != "pymupdf4llm" or files[f] == "pdf":
                values[e][f] = {"recall": 0.5, "precision": 0.9, "order_recall": 0.4}
                values[e][f] |= {"number_matched": 1, "number_expected": 2}
    pdf = build.text_measures(files, documents, recorded, ["a", "c"], values, "test", "pdf")
    docx = build.text_measures(files, documents, recorded, ["a", "c"], values, "test", "docx")
    together = build.text_measures(files, documents, recorded, ["a", "c"], values, "test")
    assert [m.key for m in pdf] == [
        "text_files_pdf",
        "recall_pdf",
        "precision_pdf",
        "precision_words_pdf",
        "order_recall_pdf",
        "numbers_pdf",
    ]
    assert (pdf[0].cells["doctwill"]["value"], pdf[0].cells["doctwill"]["whole"]) == (2, 2) and pdf[
        1
    ].label == ("Words kept (token recall against the independent reference): PDF")
    assert docx[0].show("pymupdf4llm") == "not given"
    twins = [m for m in pdf + docx if m.key.startswith("precision_words")]
    assert twins and not any(m.ranked for m in twins)  # shown beside words not invented
    assert all(m.ranked for m in pdf + docx if m not in twins) and not any(m.ranked for m in together)
    assert (
        together[0].label == "Files that give text, all formats together"
        and together[0].show("doctwill") == "3 / 3"
    )


def test_the_proofs_show_every_reader_with_its_direction_and_interval(tmp_path, monkeypatch):
    import json

    def grader(unequal):
        return {
            "agreement": 0.838,
            "agreement_low": 0.8,
            "agreement_high": 0.871,
            "per_reader": {"xberg": {"replies": 45}, "tika": {"replies": 49}, "docling": {"replies": 24}},
            "unequal": {
                reader: {"low": low, "high": high, "unequal": low > 0 or high < 0}
                for reader, (low, high) in unequal.items()
            },
        }

    path = tmp_path / "first" / "proof.json"
    path.parent.mkdir()
    rules = grader({"xberg": (0.0022, 0.1523), "tika": (-0.061, 0.117), "docling": (-0.2, -0.01)})
    judge = grader({"xberg": (-0.054, 0.068), "tika": (-0.03, 0.05), "docling": (-0.1, 0.1)})
    path.write_text(
        json.dumps({"threshold": 0.1, "main": "rules", "graders": {"rules": rules, "judge": judge}})
    )
    head, by_rules, by_judge = build.proof_lines([f"first proof, before the unit fix={path}"])
    assert head.startswith("- first proof, before the unit fix (`") and head.endswith("main number: rules.")
    assert "rules 83.8% (80.0%–87.1%)" in head
    assert by_rules == (
        "  - rules: disfavoured Docling 2.159.0 (-20.0 to -1.0 points, 24 replies); no difference found for Tika "
        "3.3.1 (-6.1 to +11.7 points, 49 replies); favoured Xberg 1.5.5 (+0.2 to +15.2 points, 45 replies)."
    )
    assert by_judge.count("no difference found for") == 3
    assert "no difference found for Xberg 1.5.5 (-5.4 to +6.8 points, 45 replies)" in by_judge
    assert build.proof_lines([str(path)])[0].startswith("- first (`")
    monkeypatch.setenv("HOME", str(tmp_path))  # the page's proof line writes ~/ inside quotes
    assert build.proof_lines(["first=~/first/proof.json"])[0].startswith("- first (`~/first/proof.json`)")


def test_fresh_rows_count_every_file_of_the_folder(tmp_path):
    folder, run_ = tmp_path / "fresh", tmp_path / "run"
    (folder / "files").mkdir(parents=True)
    for name in ("0a.xlsm", "1b.xlsm", "2c.dxf"):
        (folder / "files" / name).write_bytes(b"x")
    (folder / "sources.jsonl").write_text(
        '{"file": "0a.xlsm", "sha256": "0a", "maker": "A"}\n{"file": "1b.xlsm", "sha256": "1b", "maker": "B"}\n'
        '{"file": "2c.dxf", "sha256": "2c", "maker": "C"}\n{"file": "9d.xlsm", "sha256": "9d", "maker": "D", "bytes": 1}\n'
    )
    (run_ / "text" / "tika-macros").mkdir(parents=True)
    (run_ / "text" / "tika-macros" / "0a.xlsm.txt").write_text("Attribute VB_Name\nSub Refresh()\nEnd Sub\n")
    (run_ / "text" / "tika-macros" / "2c.dxf.txt").write_text("LINE")
    (run_ / "text" / "tika-macros.csv").write_text(
        "file,format,status,ms,chars,sha256,error\n0a.xlsm,xlsm,ok,1,9,x,\n1b.xlsm,xlsm,error,1,,,boom\n2c.dxf,dxf,ok,1,4,y,\n"
    )
    books, drawings, makers = build.fresh_measures(folder, run_, "dev")
    by = {m.key: m for m in books + drawings}
    assert by["fresh_workbooks_read"].cells["tika-macros"]["part"] == 1
    assert by["fresh_workbooks_read"].cells["tika-macros"]["whole"] == 2  # the held-out 9d is not counted
    assert by["fresh_workbooks_vba"].cells["tika-macros"]["value"] == 0.5
    assert by["fresh_drawings_read"].cells["tika-macros"]["value"] == 1.0
    assert makers == {"workbooks": 2, "drawings": 1}
    # a page of the held-out files counts the held-out files only, and the unseen page none of them
    assert list(build.fresh_files(folder, "held")) == ["9d.xlsm"]
    assert build.fresh_files(folder, "unseen") == {} and len(build.fresh_files(folder, "all")) == 4
    (run_ / "text" / "tika-macros.csv").write_text(
        "file,format,status,ms,chars,sha256,error\n9d.xlsm,xlsm,timeout,1,,,\n"
    )
    (held,) = build.fresh_measures(folder, run_, "held")[0][:1]
    assert (held.cells["tika-macros"]["part"], held.cells["tika-macros"]["whole"]) == (0, 1)


def test_fresh_rows_take_each_reader_from_the_runs_that_read_with_it_the_later_answer_standing(tmp_path):
    folder, rivals, docling, again = (tmp_path / n for n in ("fresh", "rivals", "docling", "again"))
    (folder / "files").mkdir(parents=True)
    for name in ("0a.xlsm", "1b.xlsm"):
        (folder / "files" / name).write_bytes(b"x")
    (folder / "sources.jsonl").write_text(
        '{"file": "0a.xlsm", "sha256": "0a", "maker": "A"}\n{"file": "1b.xlsm", "sha256": "1b", "maker": "B"}\n'
    )
    head = "file,format,status,ms,chars,sha256,error\n"
    for run, engine, rows, texts in (
        (
            rivals,
            "tika-macros",
            "0a.xlsm,xlsm,ok,1,9,x,\n1b.xlsm,xlsm,ok,1,4,y,\n",
            {"0a.xlsm": "Sub Go()\n", "1b.xlsm": "x"},
        ),
        (docling, "docling", "0a.xlsm,xlsm,timeout,1,,,\n1b.xlsm,xlsm,ok,1,4,y,\n", {"1b.xlsm": "cells"}),
        (again, "docling", "0a.xlsm,xlsm,ok,1,9,x,\n", {"0a.xlsm": "Sub Again()\n"}),
    ):
        (run / "text" / engine).mkdir(parents=True)
        (run / "text" / f"{engine}.csv").write_text(head + rows)
        for name, text in texts.items():
            (run / "text" / engine / (name + ".txt")).write_text(text)
    books, _, _ = build.fresh_measures(folder, [rivals, docling, again], "dev")
    by = {m.key: m for m in books}
    assert (
        by["fresh_workbooks_read"].cells["docling"]["part"],
        by["fresh_workbooks_read"].cells["docling"]["whole"],
    ) == (2, 2)
    assert by["fresh_workbooks_read"].cells["tika-macros"]["part"] == 2
    assert (
        by["fresh_workbooks_vba"].cells["docling"]["part"] == 1
    )  # the text of the run that read 0a.xlsm last
    assert by["fresh_workbooks_vba"].cells["tika-macros"]["part"] == 1
    assert by["fresh_workbooks_read"].source.count("/text") == 3
    first = build.fresh_measures(folder, [rivals, docling], "dev")[0]
    assert {m.key: m for m in first}["fresh_workbooks_read"].cells["docling"]["part"] == 1


def test_the_page_takes_a_text_run_of_fresh_files_only_with_its_record(tmp_path):
    identity = build.identity()
    folder, run_ = tmp_path / "fresh", tmp_path / "run"
    (folder / "files").mkdir(parents=True)
    (folder / "files" / "0a.xlsm").write_bytes(b"x")
    (folder / "sources.jsonl").write_text('{"file": "0a.xlsm", "sha256": "0a", "maker": "A"}\n')
    (run_ / "text" / "tika").mkdir(parents=True)
    (run_ / "text" / "files.csv").write_text("engine,file,format,status\ntika,0a.xlsm,xlsm,ok\n")
    (run_ / "text" / "tika" / "0a.xlsm.txt").write_text("text")
    page = identity.Page("dev", {"f.pdf": "pdf"}, "corpus", "texts", None)
    with pytest.raises(SystemExit, match="has no identity.json"):
        build.fresh_measures(folder, run_, "dev", page)
    identity.write(run_ / "text", "speed/run.py text", "all", ["0a.xlsm"], corpus="fresh", rows="files.csv")
    (read, _) = build.fresh_measures(folder, run_, "dev", page)[0]
    assert read.cells["tika"]["value"] == 1.0


def _spread_row(key, values, higher=True):
    """A made-up share row: {reader: {file: value}}, the value of a reader its mean over its files."""
    m = build.Measure(key, f"Made-up row {key}", "share", higher=higher)
    for engine, per in values.items():
        value = sum(per.values()) / len(per)
        m.put(engine, value, whole=len(per), text=f"{value:.1%} of {len(per)} files")
        m.per_file[engine] = per
    return m


def test_a_lead_by_the_mean_where_more_files_are_worse_is_no_clear_lead_for_every_reader():
    # DocTwill leads by the mean, by one file, and is worse than the next reader on two
    ours = _spread_row(
        "ours", {"doctwill": {"a": 1.0, "b": 0.9, "c": 0.9}, "tika": {"a": 0.5, "b": 0.95, "c": 0.95}}
    )
    line = build.claim_line(ours)
    assert line.startswith(
        "- Made-up row ours: no clear lead. DocTwill **93.3% of 3 files** by the mean; next: Tika 3.3.1 80.0% of 3 "
        "files. Spread: DocTwill against Tika 3.3.1: files better 1, worse 2, same 0;"
    )
    # another reader leads by the mean, and DocTwill is better than it on more files
    theirs = _spread_row(
        "theirs", {"doctwill": {"a": 0.5, "b": 0.95, "c": 0.95}, "tika": {"a": 1.0, "b": 0.9, "c": 0.9}}
    )
    assert build.loss_line(theirs).startswith(
        "- Made-up row theirs: no clear lead. Tika 3.3.1 **93.3% of 3 files** by the mean; DocTwill 80.0% of 3 files."
    )
    # a lead that the files bear out reads as before
    clear = _spread_row(
        "clear", {"doctwill": {"a": 1.0, "b": 0.9, "c": 0.9}, "tika": {"a": 0.5, "b": 0.8, "c": 0.9}}
    )
    assert build.claim_line(clear).startswith(
        "- Made-up row clear: DocTwill **93.3% of 3 files**; next: Tika 3.3.1 73.3% of 3 files."
    )
    lost = _spread_row(
        "lost", {"doctwill": {"a": 0.5, "b": 0.8, "c": 0.9}, "tika": {"a": 1.0, "b": 0.9, "c": 0.9}}
    )
    assert build.loss_line(lost).startswith(
        "- Made-up row lost: Tika 3.3.1 **93.3% of 3 files**; DocTwill 73.3%"
    )


def test_the_questions_whose_answer_nobody_sees_are_named_and_the_table_rows_shown_with_and_without(tmp_path):
    readers = {
        "doctwill": {"expected": 100, "matched": 90, "expected_without": 80, "matched_without": 75},
        "tika": {"expected": 100, "matched": 95, "expected_without": 80, "matched_without": 76},
    }
    found = {
        "kinds": {
            "bank docx image_occurrences": 6,
            "bank pptx shape_count": 4,
            "bank docx paragraph_quote": 2,
            "bank pptx chart_point": 3,
            "bank xlsx row_column": 5,
            "bank xlsm row_lookup": 2,
            "bank xlsx formula": 4,
            "bank xlsm chart_source": 1,
            "bank xlsx cell_value": 6,
            "retrieval xlsx cell_value": 2,
            "panel xlsm panel": 1,
        },
        "table_rows": {"xlsx": {"readers": readers}, "xlsm": {"readers": readers}},
    }
    path = tmp_path / "bank.json"
    path.write_text(json.dumps(found))
    lines, rows = build.bank_seen(path)
    text = "\n".join(lines)
    assert "- DOCX and PPTX: 15 questions of the bank: 10 counts" in text
    assert (
        "2 questions of text and 3 chart points" in text
        and "None of them feeds a number on this page." in text
    )
    assert "7 questions behind the table rows with their header (5 `row_column`, 2 `row_lookup`)" in text
    assert "the sheet shows another text than it stores" in text
    assert "5 questions of formulas, named ranges, VBA and chart data ranges ask by purpose" in text
    assert "6 other questions of the bank feed no number on this page" in text
    assert "- 2 literal probes of retrieval and 1 question of the answer panel" in text
    assert [m.label for m in rows] == [
        "Table rows kept with their header: XLSX, every fact",
        "Table rows kept with their header: XLSX, without the facts of those questions",
        "Table rows kept with their header: XLSM, every fact",
        "Table rows kept with their header: XLSM, without the facts of those questions",
    ]
    assert rows[1].show("doctwill") == "93.8% (75 / 80)" and not any(m.ranked for m in rows)
    assert build.bank_seen(None) == ([], [])


def test_olmocr_bench_shows_its_overall_score_and_every_category(tmp_path):
    categories = ("ArXiv", "Old scans math", "Tables", "Old scans", "Headers & footers", "Multi column")
    categories += ("Long tiny text", "Base")
    head = ["reader", "overall", "half_width"] + [x for c in categories for x in (c, c + " tests")]
    body = [
        ["doctwill", "38.6", "2.3"]
        + [x for c in categories for x in ("91.4" if c == "Base" else "10.0", "9")],
        ["tika", "40.0", "2.2"] + [x for c in categories for x in ("92.0" if c == "Base" else "10.0", "9")],
    ]
    (tmp_path / "scores.csv").write_text("\n".join(",".join(r) for r in [head, *body]) + "\n")
    (tmp_path / "split.json").write_text(json.dumps({"split": "dev", "pages": 10, "data_revision": "abc"}))
    rows = build.independent_measures(tmp_path)
    assert [m.label for m in rows[1:]] == [f"olmOCR-bench: {c}" for c in categories]
    base = rows[-1]
    assert base.show("tika") == "92.0% of 9 tests" and base.show("doctwill") == "91.4% of 9 tests"
    # its pages are not files of the corpus: the page cannot split them, so they give no claim
    assert (
        not any(m.ranked for m in rows) and base.best() == [] and "not files of this corpus" in rows[0].note
    )
    identity = build.identity()
    page = identity.Page("held", {"a.pdf": "pdf"}, "corpus", "texts", None)
    with pytest.raises(SystemExit, match="has no identity.json"):
        build.independent_measures(tmp_path, page)
    identity.write(tmp_path, "olmocr_bench.py", "dev", ["p.pdf"], corpus="olmOCR-bench r", rows="scores.csv")
    with pytest.raises(SystemExit, match="holds the dev files and this page the held files"):
        build.independent_measures(tmp_path, page)


def test_the_program_rows_count_the_files_of_the_page_only(tmp_path):
    identity = build.identity()
    (tmp_path / "presence.csv").write_text(
        "source,file,test,facts,present\ndoctwill,0a.xlsm,procedure_named,4,4\ndoctwill,fb.xlsm,procedure_named,6,0\n"
    )
    (tmp_path / "capability-files.csv").write_text(
        "source,file,with_text,with_vba\ndoctwill,0a.xlsm,1,1\ndoctwill,fb.xlsm,1,0\n"
    )
    page = identity.Page("dev", {"0a.xlsm": "xlsm"}, "corpus", "texts", None)
    identity.write(
        tmp_path, "facts.py", "all", ["0a.xlsm", "fb.xlsm"], corpus="corpus", rows="capability-files.csv"
    )
    shown = {m.key: m for m in build.program_measures(tmp_path, page)}
    assert shown["xlsm_vba_source"].cells["doctwill"]["value"] == 1
    assert shown["xlsm_vba_source"].cells["doctwill"]["whole"] == 1  # the held-out file is not counted
    procedures = shown["xlsm_any_procedure_named"].cells["doctwill"]
    assert (procedures["value"], procedures["part"], procedures["whole"]) == (1.0, 4, 4)


def test_a_reader_given_none_of_the_files_is_not_given_in_facts_and_drawings(monkeypatch):
    facets = [
        {
            "engine": e,
            "format": "docx",
            "facet": "header_row_value",
            "file": "a.docx",
            "state": s,
            "facts": "4",
            "matched": m,
        }
        for e, s, m in (
            ("doctwill8", "observable", ""),
            ("tika", "observable", "3"),
            ("xberg", "observable", "2"),
            ("docling", "observable", "2"),
            ("markitdown", "observable", "1"),
            ("pymupdf4llm", "not_applicable", "0"),
        )
    ]
    drawings = [
        {
            "reader": r,
            "representation": "text",
            "file": "b.dxf",
            "status": s,
            "questions": "3",
            "literal": n,
            "typed_evidence": n,
            "linked_evidence": n,
        }
        for r, s, n in (
            ("doctwill", "text", "2"),
            ("tika", "text", "1"),
            ("pymupdf4llm", "not_applicable", "0"),
        )
    ]
    by_facet, _, _ = build.facet_measures(
        {"a.docx": "docx"}, {"a.docx": {"facets": {"header_row_value": 4}}}, "x", facets
    )
    row = by_facet["header_row_value"]["docx"]
    assert row.show("pymupdf4llm") == "not given" and row.show("tika") == "75.0% (3 / 4)"
    assert row.cells["doctwill"]["whole"] == 4  # the file's facts counted once, from the first reader's row
    for m in build.drawing_measures({"b.dxf": "dxf"}, drawings):
        assert m.show("pymupdf4llm") == "not given", m.label


def test_a_lead_that_the_precision_shown_cannot_see_is_a_tie():
    m = build.Measure("numbers_xlsm", "Numbers kept: XLSM", "share")
    m.put("doctwill", 1_963_806 / 1_963_807, 1_963_806, 1_963_807)
    m.put("tika", 1_963_717 / 1_963_807, 1_963_717, 1_963_807)
    m.put("xberg", 0.98, 1_924_531, 1_963_807)
    assert m.best() == ["doctwill", "tika"]
    assert build.claim_line(m).startswith(
        "- Numbers kept: XLSM: DocTwill **100.0% (1,963,806 / 1,963,807)**, tied with Tika 3.3.1."
    )
    t = build.Measure("time_pdf", "Median time: PDF", "ms", higher=False)
    t.put("doctwill", 10.04)
    t.put("tika", 10.01)
    assert t.best() == ["doctwill", "tika"]


def test_no_clear_lead_compares_the_leader_with_the_next_reader_for_wins_and_losses():
    lead = {"a": 1.0, "b": 0.95, "c": 0.95, "d": 0.95, "e": 0.9}  # 95.0%
    next_ = {
        "a": 0.8,
        "b": 0.96,
        "c": 0.96,
        "d": 0.96,
        "e": 1.0,
    }  # 93.6%, better than the leader on four files
    far = {"a": 0.6, "b": 0.7, "c": 0.7, "d": 0.7, "e": 0.78}  # 69.6%, worse than both on every file
    theirs = _spread_row("three", {"xberg": lead, "docling": next_, "doctwill": far})
    assert build.loss_line(theirs).startswith(
        "- Made-up row three: no clear lead. Xberg 1.5.5 **95.0% of 5 files** by the mean; next: Docling 2.159.0 "
        "93.6% of 5 files; DocTwill 69.6% of 5 files."
    )
    ours = _spread_row("three", {"doctwill": lead, "docling": next_, "xberg": far})
    assert build.claim_line(ours).startswith(
        "- Made-up row three: no clear lead. DocTwill **95.0% of 5 files** by the mean; next: Docling 2.159.0 93.6%"
    )
    plain = _spread_row("three", {"xberg": lead, "docling": far, "doctwill": next_})
    assert build.loss_line(plain).startswith("- Made-up row three: no clear lead.")
    clear = _spread_row("three", {"xberg": lead, "docling": far, "doctwill": far})
    assert build.loss_line(clear).startswith(
        "- Made-up row three: Xberg 1.5.5 **95.0% of 5 files**; DocTwill 69.6% of 5 files."
    )


def test_a_loss_of_load_is_listed_where_ingest_leads():
    m = build.Measure("retrieval_pdf", "Retrieval: PDF", "share")
    m.put("doctwill", 0.80, 80, 100)
    m.put("doctwill-ingest", 0.95, 95, 100)
    m.put("tika", 0.90, 90, 100)
    assert build.claim_line(m).startswith(
        "- Retrieval: PDF: DocTwill ingest() **95.0% (95 / 100)**; next: Tika"
    )
    assert build.loss_line(m).startswith(
        "- Retrieval: PDF: DocTwill behind Tika 3.3.1 90.0% (90 / 100): DocTwill 80.0% (80 / 100); "
        "DocTwill ingest() **95.0% (95 / 100)**."
    )


def test_words_not_invented_counts_a_failed_file_as_0_and_a_claim_needs_the_lead_over_the_files_with_words(
    tmp_path,
):
    from collections import defaultdict

    files = {"a.docx": "docx", "b.docx": "docx"}
    recorded = {e: {f: {"status": "ok"} for f in files} for e in build.ENGINES[1:]}
    recorded["markitdown"]["b.docx"]["status"] = "error"

    def v(p, reported):
        return {"recall": p, "precision": p, "order_recall": p, "number_matched": 0, "number_expected": 0} | {
            "reported": reported
        }

    values = defaultdict(dict)
    values["doctwill"] = {"a.docx": v(0.98, 100), "b.docx": v(0.98, 100)}
    values["markitdown"] = {"a.docx": v(0.99, 100), "b.docx": v(0.0, 0)}
    found = build.text_measures(
        files, {f: {"status": "ok"} for f in files}, recorded, sorted(files), values, "x", "docx"
    )
    keys = [m.key for m in found]
    assert keys.index("precision_words_docx") == keys.index("precision_docx") + 1
    main, twin = found[keys.index("precision_docx")], found[keys.index("precision_words_docx")]
    assert main.best() == ["doctwill"] and main.note.startswith("A failed file counts as 0")
    assert twin.show("markitdown") == "99.0% of 1 files" and twin.show("doctwill") == "98.0% of 2 files"
    assert build.claim_line(main) is None and main.no_claim == build.BOTH_LEADS
    # the same in the block of the text a person sees
    folder = tmp_path / "seen"
    folder.mkdir()
    head = "engine,format,files,recall,precision,order_recall,number_matched,number_expected,excused"
    (folder / "formats.csv").write_text(
        f"{head}\ndoctwill,xlsx,2,0.9,0.98,0.9,0,0,0\ntika,xlsx,2,0.5,0.495,0.5,0,0,0\n"
    )
    (folder / "files.csv").write_text(
        "file,format,engine,reported,recall,precision,order_recall,number_matched,number_expected\n"
        "a.xlsx,xlsx,doctwill,100,0.9,0.98,0.9,0,0\nb.xlsx,xlsx,doctwill,100,0.9,0.98,0.9,0,0\n"
        "a.xlsx,xlsx,tika,100,1.0,0.99,1.0,0,0\nb.xlsx,xlsx,tika,0,0.0,0.0,0.0,0,0\n"
    )
    seen = {m.key: m for m in build.seen_measures([folder])["xlsx"]}
    main, twin = seen["seen_precision_xlsx"], seen["seen_precision_words_xlsx"]
    assert main.note.startswith("A failed file counts as 0") and twin.show("tika") == "99.0% of 1 files"
    assert build.claim_line(main) is None and main.no_claim == build.BOTH_LEADS


def test_files_that_give_text_follow_the_timing_workers_rule_for_every_reader():
    files = {"a.png": "png", "b.png": "png"}
    recorded = {e: {f: {"status": "ok"} for f in files} for e in build.ENGINES[1:]}
    texts = {
        "doctwill": {"a.png": "[Image 640 × 480]", "b.png": "[Image 10 × 10]\n\nA caption"},
        "docling": {"a.png": "<!-- image -->", "b.png": "<!-- image -->"},
        "markitdown": {"a.png": "ImageSize: 640x480\n", "b.png": "ImageSize: 10x10\n"},
    }
    gives = {e: {f: build.has_text(t) for f, t in per.items()} for e, per in texts.items()}
    row = build.text_measures(
        files, {f: {"status": "ok"} for f in files}, recorded, [], {}, "x", "png", gives
    )[0]
    assert (
        row.show("doctwill") == "**1 / 2**"
        and row.show("docling") == "0 / 2"
        and row.show("markitdown") == "0 / 2"
    )
    assert "placeholder" in row.note


def _speed_folder(path, timings, plan=None):
    """A made-up timing run of XLSX files, one pass: {engine: {file: (status, ms, peak MiB, MiB before)}}, with the
    report that report.py writes for it."""
    import csv

    report = build.by_path("speed_report", build.BASE / "speed/report.py")
    (path / "files").mkdir(parents=True)
    (path / "plan.json").write_text(json.dumps({"timeout_s": 300, **(plan or {})}))
    for engine, per in timings.items():
        (path / "files" / engine).mkdir()
        (path / "files" / engine / "pass1.jsonl").write_text(
            "".join(
                json.dumps(
                    {"file": f, "format": "xlsx", "bytes": 1, "status": s, "ms": ms, "attempt": 1, "sha": "x"}
                    | ({"peak_mib": peak, "before_mib": before} if peak is not None else {})
                )
                + "\n"
                for f, (s, ms, peak, before) in per.items()
            )
        )
    engines, _ = report.load_run(path, 300)
    found = report.format_rows(engines)
    (path / "report").mkdir()
    with (path / "report" / "formats.csv").open("w", newline="") as fp:
        writer = csv.DictWriter(fp, list(found[0]))
        writer.writeheader()
        writer.writerows(found)
    return path


def test_the_median_is_ranked_over_the_files_both_read_and_a_reader_that_read_nothing_is_not_ranked(tmp_path):
    speed = _speed_folder(
        tmp_path / "speed",
        {
            "doctwill": {f: ("ok", 1000.0, 80.0, 79.0) for f in "abcd"},
            "tika": {**{f: ("ok", 500.0, 300.0, 290.0) for f in "abc"}, "d": ("error", 12.0, None, None)},
            "docling": {f: ("crash", 12.0, None, None) for f in "abcd"},
        },
    )
    median, total, memory = build.format_speed_measures(build.timing(speed), ("xlsx",))
    assert median.show("tika") == "500.0 ms (3/4 read)" and median.show("doctwill") == "1,000.0 ms (4/4 read)"
    assert build.claim_line(median) is None
    assert "Tika 3.3.1 500.0 ms against DocTwill 1,000.0 ms over the 3 files both read" in build.loss_line(
        median
    )
    assert "docling" not in total.best() and "no file read" in total.show("docling")
    assert total.cells["docling"]["text"].startswith("1,200.0 s")  # a crash counts as the deadline
    assert memory.label == "Memory of the warm process while it reads, median: XLSX"
    assert memory.show("tika") == "300 MiB, rise 10.0 MiB" and "d" not in memory.per_file["tika"]


def test_the_memory_of_a_linux_run_that_counted_the_worker_twice_is_void_on_the_page_and_its_times_stay(
    tmp_path,
):
    timings = {
        "doctwill": {f: ("ok", 1000.0, 80.0, 79.0) for f in "abcd"},
        "tika": {f: ("ok", 500.0, 300.0, 290.0) for f in "abcd"},
    }
    linux = {"machine": {"os": "Linux-6.17.0-1031-nvidia-aarch64-with-glibc2.39"}}
    before = build.timing(_speed_folder(tmp_path / "before", timings, linux))
    after = build.timing(
        _speed_folder(
            tmp_path / "after",
            timings,
            {**linux, "memory": "run.py's MEMORY_RULE", "memory_version": 3},
        )
    )
    mac = build.timing(
        _speed_folder(tmp_path / "mac", timings, {"machine": {"os": "macOS-26.5-arm64-arm-64bit"}})
    )
    for timed in (before, after, mac):
        median, _, _ = build.format_speed_measures(timed, ("xlsx",))
        assert median.show("tika") == "500.0 ms (4/4 read)"  # the times are not touched
    _, _, memory = build.format_speed_measures(before, ("xlsx",))
    together = build.speed_measures(before)[2]
    for row in (memory, together):
        assert row.show("tika") == "void" and row.show("doctwill") == "void" and not row.best()
        assert row.note.startswith("Void, so no value is shown: on Linux, before 17 December 2026")
    assert not any(memory.per_file.values())
    for timed in (after, mac):
        _, _, memory = build.format_speed_measures(timed, ("xlsx",))
        assert memory.show("tika") == "300 MiB, rise 10.0 MiB" and not memory.note.startswith("Void")


def test_a_page_needs_the_commit_and_the_build_of_doctwill(tmp_path):
    run = tmp_path / "run"
    run.mkdir()
    (run / "run.json").write_text(json.dumps({"commit": "", "version": "0.1.1", "modified": False}))
    _, missing = build.build_record(run, None)
    assert missing == ["the commit of DocTwill's run", "the SHA-256 of its native module"]
    built = {"commit": "abc123456789", "native_sha256": "f" * 64, "version": "0.2"}
    for modified, said in (
        (True, "says that it was"),
        (None, "says nothing of it"),
    ):  # a changed or unknown tree
        (run / "run.json").write_text(json.dumps({**built, "modified": modified}))
        assert build.build_record(run, None)[1] == [f"a tree that was not changed (its run.json {said})"]
    (run / "run.json").write_text(json.dumps({**built, "modified": False}))
    label, missing = build.build_record(run, None)
    assert not missing and "commit abc12345" in label and "native module ffffffff" in label
    speed = tmp_path / "speed"
    speed.mkdir()
    (speed / "plan.json").write_text(
        json.dumps({"builds": {"doctwill": {"commit": "def4567", "wheels": {"w": "1"}}}})
    )
    _, missing = build.build_record(run, speed)
    assert missing == ["one commit for the quality run and the timing run (abc123456789, def4567)"]


def test_the_final_page_shows_each_row_over_all_files_with_its_held_out_row_under_it():
    def row(key, ours, theirs):
        m = build.Measure(key, f"Row {key}", "share")
        m.put("doctwill", ours, round(ours * 100), 100)
        m.put("tika", theirs, round(theirs * 100), 100)
        return m

    held = {m.key: m.to_json() for m in (row("a", 0.9, 0.8),)}
    build.HELD_ROWS.update(held)
    try:
        lines = build.table([row("a", 0.91, 0.8)], ["doctwill", "tika"])
    finally:
        build.HELD_ROWS.clear()
    assert lines[2].startswith("| Row a, all files | **91.0% (91 / 100)** |")
    assert lines[3] == "| Row a, held-out files | 90.0% (90 / 100) | 80.0% (80 / 100) |"


def _numbers_row(key, ours, theirs):
    """A made-up row that counts a part of a whole per file: {file: (matched, expected)} of DocTwill and of Tika."""
    m = build.Measure(key, f"Row {key}", "share")
    for engine, per in (("doctwill", ours), ("tika", theirs)):
        got, want = sum(a for a, _ in per.values()), sum(b for _, b in per.values())
        m.put(engine, got / want, got, want)
        m.per_file[engine] = {f: a for f, (a, _) in per.items()}
        m.per_whole[engine] = {f: b for f, (_, b) in per.items()}
    return m


def _page_row(m, intervals):
    """A row of a page's claims.json, as main() writes it."""
    return {
        **m.to_json(),
        "claim": build.claim_line(m),
        "loss": build.loss_line(m),
        **build.differences_json(m, intervals),
    }


def test_a_row_differs_only_through_values_per_file_that_make_its_value():
    files = {f"f{i}": (9, 10) for i in range(20)}
    m = _numbers_row("n", files, {f: (8, 10) for f in files})
    (pair,) = build.differences(m).values()
    d, low, high, count = pair[""]
    assert (round(d, 6), count) == (0.1, 20) and low == pytest.approx(0.1) and high == pytest.approx(0.1)
    # the same row by the mean of its values per file would be another value: no difference rests on it
    m.per_whole = {}
    m.cells["doctwill"]["value"] = 0.5
    assert build.differences(m) == {}
    # no interval where the view is not ahead, unless asked for every pair
    behind = _numbers_row("b", {f: (8, 10) for f in files}, files)
    assert build.differences(behind)["doctwill", "tika"][""][1:3] == (None, None)
    assert build.differences(behind, "every")["doctwill", "tika"][""][1] == pytest.approx(-0.1)


def test_a_claim_needs_the_held_out_interval_all_files_and_the_unseen_set_and_says_where_unseen_is_open(
    monkeypatch,
):
    files = [f"f{i}" for i in range(30)]
    _makers(monkeypatch, {f: f"group {i % 10}" for i, f in enumerate(files)})
    ahead = {f: (9, 10) for f in files}
    behind = {f: (8, 10) for f in files}
    mixed = {f: (9 if i % 3 else 7, 10) for i, f in enumerate(files)}  # ahead by the total, worse on a third
    held = {
        key: _page_row(_numbers_row(key, ours, behind), "above")
        for key, ours in (("a", ahead), ("b", ahead), ("c", ahead), ("d", behind), ("e", mixed))
    }
    every = [
        _numbers_row("a", ahead, behind),
        _numbers_row("b", behind, ahead),  # not above zero over all files
        _numbers_row("c", ahead, behind),
        _numbers_row("d", ahead, behind),
        _numbers_row("e", ahead, behind),
    ]
    noisy = {f: (10 if i < 4 else 8, 10) for i, f in enumerate(files)}  # ahead on four files only
    unseen = {
        "a": _page_row(_numbers_row("a", noisy, behind), "every"),
        "c": _page_row(_numbers_row("c", behind, ahead), "every"),  # the other sign on the unseen set
        "e": _page_row(_numbers_row("e", ahead, behind), "every"),
    }
    claims, withheld = build.final_claims(every, held, unseen)
    assert len(claims) == 1 and claims[0].startswith(
        "- Row a: DocTwill more than Tika 3.3.1. Held-out files: +10.0 points (+10.0 points to +10.0 points) over files, "
        "over makers +10.0 points, 30 files from 10 makers; all files: +10.0 points over files, over makers +10.0 "
        "points, 30 files from 10 makers; unseen set: +2.7 points ("
    )
    assert " over files, over makers +2.7 points, 30 files from 10 makers" in claims[0]
    assert claims[0].endswith(("30 files from 10 makers, same direction, not proven on its own.", "makers."))
    assert withheld == {
        build.WITHHELD["all"]: ["Row b (DocTwill against Tika 3.3.1)"],
        build.WITHHELD["unseen"]: ["Row c (DocTwill against Tika 3.3.1)"],
        build.WITHHELD["interval"]: ["Row e (DocTwill against Tika 3.3.1)"],
    }  # row d: behind on the held-out files, a loss and no claim to withhold
    assert build.final_claims(every, held, None) == ([], {})


def _asked(m, rights, files=10, questions=40):
    """An answer row's graded questions, as answer_measures() keeps them: question i asks about file f{i % files},
    and reader e answers the questions i < rights[e] right."""
    for arm, right in rights.items():
        vars(m).setdefault("graded", {})[arm] = [
            (f"q{i}", f"f{i % files}", int(i < right)) for i in range(questions)
        ]


def test_an_answer_claim_holds_under_each_grader_and_a_view_claims_by_its_own_difference(monkeypatch):
    _makers(monkeypatch, {f"f{i}": f"maker {i}" for i in range(10)})

    def answer(key, pairs):
        m = build.Measure(key, f"Answers {key}", "share")
        rights = {"doctwill": 24, "doctwill-ingest": 18, "tika": 20}  # as the pairs say
        for arm, right in rights.items():
            m.put(arm, right / 40, right, 40)
        _asked(m, rights)
        m.pairs = pairs
        return m

    both = {"rules": (0.1, 0.02, 0.18, 40), "judge": (0.08, 0.01, 0.15, 40)}
    rules_only = {"rules": (0.1, 0.02, 0.18, 40)}
    load_ahead = {
        ("doctwill", "tika"): both,
        ("doctwill-ingest", "tika"): {k: (-0.05, -0.1, 0.0, 40) for k in both},
    }
    held = {
        "q": _page_row(answer("q", load_ahead), "above"),
        "r": _page_row(answer("r", {("doctwill", "tika"): rules_only}), "above"),
    }
    every = [answer("q", load_ahead), answer("r", {("doctwill", "tika"): rules_only})]
    unseen = {"q": _page_row(answer("q", {("doctwill", "tika"): both}), "every")}
    claims, withheld = build.final_claims(every, held, unseen)
    assert claims == [
        (
            "- Answers q: DocTwill more than Tika 3.3.1. Held-out files: rules +10.0 points (+2.0 points to +18.0 "
            "points), judge +8.0 points (+1.0 points to +15.0 points), 40 questions; all files: rules +10.0 points, "
            "judge +8.0 points; unseen set: rules +10.0 points (+2.0 points to +18.0 points), judge +8.0 points (+1.0 "
            "points to +15.0 points), 40 questions."
        )
    ]  # ingest() is behind: its row claims nothing, whatever load() does
    assert withheld == {build.WITHHELD["judge"]: ["Answers r (DocTwill against Tika 3.3.1)"]}
    # the mean over the groups of reading A of an answer row: per group, its questions' paired differences
    (mine,) = [
        x
        for x in held["q"]["differences"]
        if (x["view"], x["other"], x["grader"]) == ("doctwill", "tika", "rules")
    ]
    assert mine["over_joined"] == pytest.approx(0.1)  # four groups ahead by one question of four, six level
    assert build.over_joined(every[0], "doctwill-ingest", "tika") == pytest.approx(-0.05)
    for x in unseen["q"]["differences"]:
        x["over_joined"] = -0.05  # A goes the other way on the unseen set: no claim
    claims, withheld = build.final_claims(every, held, unseen)
    assert claims == [] and withheld[build.WITHHELD["joined"]] == ["Answers q (DocTwill against Tika 3.3.1)"]


def test_the_final_page_takes_only_a_held_out_page_and_an_unseen_page_of_its_own_build_and_texts(tmp_path):
    identity = build.identity()
    built = {"commit": "c1", "native": "n1", "modified": False}
    page = identity.Page("all", {"0a.pdf": "pdf", "fb.pdf": "pdf"}, "m1", "t1", built)
    held_files = {"fb.pdf": "pdf"}

    def claims(name, split, **change):
        made = {"split": split, "files": identity.digest(held_files), "corpus": "m1", "texts": "t1"}
        made |= {"doctwill": built} | change
        path = tmp_path / f"{name}.json"
        path.write_text(json.dumps({"split": split, "identity": made, "measures": []}))
        return path

    assert build.page_identity(claims("held", "held"), "held", page, held_files)["split"] == "held"
    assert build.page_identity(
        claims("unseen", "unseen", corpus="m9", texts="t9", hashes=["u1"]), "unseen", page
    )
    for name, split, change, why in (
        ("dev", "dev", {}, "not a page of the held files"),
        ("build", "held", {"doctwill": {**built, "commit": "c2"}}, "another build"),
        ("texts", "held", {"texts": "t2"}, "other texts"),
        ("files", "held", {"files": identity.digest(["fb.pdf", "0a.pdf"])}, "every held-out file"),
    ):
        with pytest.raises(SystemExit, match=why):
            build.page_identity(claims(name, split, **change), "held", page, held_files)
    with pytest.raises(SystemExit, match="another build"):
        build.page_identity(
            claims("u2", "unseen", corpus="m9", doctwill={**built, "native": "n2"}, hashes=["u1"]),
            "unseen",
            page,
        )


def test_a_tie_where_the_files_favour_the_other_reader_is_no_clear_lead():
    m = _spread_row(
        "tie", {"doctwill": {"a": 1.0, "b": 0.5, "c": 0.5}, "tika": {"a": 0.0, "b": 1.0, "c": 1.0}}
    )
    m.cells["tika"]["value"] = m.cells["doctwill"]["value"]
    assert build.claim_line(m).startswith("- Made-up row tie: no clear lead. DocTwill")
    assert "tied with Tika 3.3.1" in build.claim_line(m)


def test_the_median_time_row_gives_its_spread_and_says_no_clear_lead_where_the_files_disagree(tmp_path):
    speed = _speed_folder(
        tmp_path / "speed",
        {
            # DocTwill's median is lower, but it is slower on two files of three
            "doctwill": {"a": ("ok", 100.0, 1, 1), "b": ("ok", 100.0, 1, 1), "c": ("ok", 900.0, 1, 1)},
            "tika": {"a": ("ok", 150.0, 1, 1), "b": ("ok", 50.0, 1, 1), "c": ("ok", 120.0, 1, 1)},
        },
    )
    (median,) = [
        m for m in build.format_speed_measures(build.timing(speed), ("xlsx",)) if "Median" in m.label
    ]
    line = build.claim_line(median)
    assert line.startswith("- Median time per file read: XLSX: no clear lead. DocTwill ahead of every other")
    assert "files better 1, worse 2" in line


def test_the_text_a_person_sees_of_pdf_docx_pptx_and_html_goes_with_its_first_version(tmp_path):
    repaired = _seen_folder(tmp_path / "repaired", {("pdf", "doctwill"): (0.99, 0.99, 0.98, 9, 10, 5, {})})
    with pytest.raises(SystemExit, match="goes with its first version"):
        build.seen_measures([repaired])
    books = _seen_folder(tmp_path / "books", {("xlsx", "doctwill"): (0.99, 0.99, 0.98, 9, 10, 5, {})})
    assert build.seen_measures([books])["xlsx"]  # workbooks have one version


def test_the_old_retrieval_gives_docling_no_value_where_the_recorded_texts_hold_none():
    missing = build.unrecorded_formats()
    assert "xls" in missing and "pdf" not in missing
    by_scope, together = build.retrieval_measures()
    assert by_scope["format"]["xls"].show("docling") == "no text recorded"
    assert all(m.show("docling") == "not given" for m in together)
    assert by_scope["format"]["pdf"].cells["docling"]["value"] is not None
    intro = build.old_retrieval_intro(["ods", "xls"])
    assert "no Docling text of 2 formats (ODS, XLS)" in intro and "no 0 stands for them" in intro


def test_the_page_gives_the_threads_that_the_timing_run_recorded_and_no_processor_time_per_second(tmp_path):
    speed = tmp_path / "speed"
    (speed / "files").mkdir(parents=True)
    (speed / "plan.json").write_text(json.dumps({"timeout_s": 300}))
    threads = {
        "doctwill": "PDFs of 2 or more pages on up to 4 threads",
        "tika": "the JVM's own",
        "markitdown": "library default, no setting",  # as an earlier run recorded it
    }
    for engine, (ms, cpu_ms) in {
        "doctwill": (1000, 1500),
        "tika": (2000, 5000),
        "markitdown": (3000, 9000),
    }.items():
        folder = speed / "files" / engine
        folder.mkdir()
        row = {
            "file": "a.xlsx",
            "format": "xlsx",
            "bytes": 1,
            "status": "ok",
            "ms": ms,
            "cpu_ms": cpu_ms,
            "attempt": 1,
        }
        (folder / "pass1.jsonl").write_text(json.dumps(row) + "\n")
        (folder / "pass1.json").write_text(
            json.dumps({"version": "1", "settings": {"threads": threads[engine]}})
        )
    timed = build.timing(speed)
    # a killed call counts the deadline and no processor time: the row would rank nothing true (review, 17 December)
    assert "speed_cpu" not in {x.key for x in build.speed_measures(timed)}
    assert build.threads_line(timed) == (
        "Threads, as the timing run set them: DocTwill: PDFs of 2 or more pages on up to 4 threads; "
        "MarkItDown 0.1.10: library default, no setting, so as installed: its own pool of threads sets its affinity "
        "to all cores, and its processor time is as installed too; Tika 3.3.1: the JVM's own."
    )


def test_no_sentence_of_the_page_has_a_count_typed_into_the_program_and_checks_name_their_files():
    import ast
    import re

    tree = ast.parse((build.BASE / "claims/build.py").read_text())
    typed = [
        n.value
        for n in ast.walk(tree)
        if isinstance(n, ast.Constant)
        and isinstance(n.value, str)
        and re.search(r"\d[\d,]* of (the )?\d", n.value)
    ]
    assert typed == []
    record = json.loads((build.BASE / "claims/checks.json").read_text())
    line = build.seen_pdf_check(record)
    blind = record["seen_pdf_blind"]
    assert f"{blind['seen']['agree']:,} of the {blind['seen']['rule']:,} places" in line
    assert "results on development files" in line


def text_run(folder, answers, engine="docling", limit=300, finished=True, again=(), corpus="corpus"):
    """A run.py text run as it stands when it ended: plan.json, run.json, the CSV with each text's hash and the kept
    texts. `answers`: (file, status, text or None[, lost pages]); `again`: the runs that a second reading reads again.
    Its files join the manifest of the corpus folder `corpus` beside it, which the runs of a test share: the split."""
    import hashlib

    corpus = folder.parent / corpus
    corpus.mkdir(exist_ok=True)
    manifest = corpus / "manifest.jsonl"
    listed = [json.loads(x) for x in manifest.read_text().splitlines()] if manifest.exists() else []
    names = {r["file"] for r in listed}
    listed += [
        {"file": a[0], "format": a[0].rsplit(".", 1)[1], "sha256": "f" * 64, "bytes": 1}
        for a in answers
        if a[0] not in names
    ]
    manifest.write_text("".join(json.dumps(r) + "\n" for r in listed))

    fields = ("file", "format", "status", "ms", "chars", "sha256", "error", "engine_status", "lost_pages")
    (folder / "text" / engine).mkdir(parents=True)
    plan = {
        "environments": {engine: [f"{engine}==2.159.0"]},
        "timeout_s": limit,
        "engines": [engine],
        "files": len(answers),
        "corpus": str(corpus),
        "split": "all",
        "again": [str(r) for r in again],
    }
    (folder / "text/plan.json").write_text(json.dumps(plan))
    if finished:
        (folder / "text/run.json").write_text(json.dumps({"engines": [engine]}))
    lines = [",".join(fields)]
    for name, status, text, *lost in answers:
        sha = ""
        if text is not None:
            (folder / "text" / engine / (name + ".txt")).write_text(text)
            sha = hashlib.sha256(text.encode()).hexdigest()
        part = f"partial_success,{lost[0]}" if lost else ","
        lines.append(f"{name},{name.rsplit('.', 1)[1]},{status},5,0,{sha},,{part}")
    (folder / "text" / f"{engine}.csv").write_text("\n".join(lines) + "\n")
    return folder


def test_the_rivals_texts_are_written_as_recorded_outputs_and_the_last_run_that_answers_counts(tmp_path):
    import hashlib
    import zlib

    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    shared = text_run(
        tmp_path / "shared",
        [
            ("a.pdf", "ok", "Total 12"),
            ("b.pdf", "timeout", None),
            ("c.pdf", "ok", "<!-- image -->"),
            ("d.pdf", "error", None),
        ],
    )
    alone = text_run(tmp_path / "alone", [("b.pdf", "ok", "Read alone 7")], again=[shared])
    out = tmp_path / "out"
    rivals.export(out, [shared, alone])
    got = {r["file"]: r for r in map(json.loads, (out / "docling/worker-0.jsonl").read_text().splitlines())}
    assert {f: r["status"] for f, r in got.items()} == {
        "a.pdf": "ok",
        "b.pdf": "ok",
        "c.pdf": "empty",
        "d.pdf": "error",
    }
    assert got["b.pdf"]["sha"] == hashlib.sha256(b"Read alone 7").hexdigest() and got["d.pdf"]["sha"] == ""
    assert zlib.decompress((out / "docling/a.pdf.z").read_bytes()) == b"Total 12"
    assert got["a.pdf"]["version"] == "2.159.0" and not (out / "docling/d.pdf.z").exists()
    assert {r["ms"] for r in got.values()} == {
        None
    }  # a text run's times are no measurement and reach no ledger


def test_one_data_folder_switches_every_scorer_to_the_new_texts_and_changes_nothing_in_dist(tmp_path):
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    dist = tmp_path / "dist"
    for part in (
        "benchmark-0.2.0.dev7/corpus",
        "benchmark-0.2.0.dev7/output/tika",
        "benchmark-0.2.0.dev7/refs",
        "rag-x",
    ):
        (dist / part).mkdir(parents=True)
    texts = tmp_path / "texts"
    (texts / "tika").mkdir(parents=True)
    data = tmp_path / "data"
    rivals.data_folder(data, texts, dist)
    assert (data / "rag-x").resolve() == (dist / "rag-x").resolve()
    assert (data / "benchmark-0.2.0.dev7/corpus").resolve() == (
        dist / "benchmark-0.2.0.dev7/corpus"
    ).resolve()
    assert (data / "benchmark-0.2.0.dev7/output").resolve() == texts.resolve()
    assert sorted(p.name for p in (dist / "benchmark-0.2.0.dev7").iterdir()) == ["corpus", "output", "refs"]


def test_no_build_of_doctwill_answers_in_any_process_of_the_pool_of_a_witness_forked_or_spawned(tmp_path):
    """final/no_reader.py: the script and every process of its pool, forked or spawned (the way of macOS), get the
    module of which every name stops the run, never a build of DocTwill, also where one is installed."""
    import subprocess

    script = tmp_path / "witness.py"
    script.write_text(
        "import concurrent.futures, json, multiprocessing, os, sys\n"
        "import doctwill\n\n\n"
        "def child(_):\n"
        "    import doctwill\n"
        "    try:\n"
        "        doctwill.load\n"
        "    except SystemExit as stop:\n"
        "        return str(stop)\n"
        "    return 'a build answered'\n\n\n"
        "if __name__ == '__main__':\n"
        "    made = os.path.dirname(os.path.dirname(getattr(doctwill, '__file__', '')))\n"
        "    out = {'args': sys.argv[1:], 'folder': made}\n"
        "    for way in ('fork', 'spawn'):\n"
        "        context = multiprocessing.get_context(way)\n"
        "        with concurrent.futures.ProcessPoolExecutor(1, mp_context=context) as pool:\n"
        "            out[way] = list(pool.map(child, [0]))[0]\n"
        "    try:\n"
        "        doctwill.ingest\n"
        "    except SystemExit as stop:\n"
        "        out['main'] = str(stop)\n"
        "    print(json.dumps(out))\n"
    )
    guard = HERE.parent / "final" / "no_reader.py"
    done = subprocess.run(
        [sys.executable, "-I", str(guard), str(script), "x", "--jobs", "2"],
        check=False,
        capture_output=True,
        text=True,
        cwd=tmp_path,
        timeout=120,
    )
    assert done.returncode == 0, done.stderr[-2000:]
    out = json.loads(done.stdout.strip().splitlines()[-1])
    folder = Path(out.pop("folder"))
    stop = "doctwill.load was used: a build of DocTwill took part in a witness"
    assert out == {
        "args": ["x", "--jobs", "2"],
        "fork": stop,
        "spawn": stop,
        "main": "doctwill.ingest was used: a build of DocTwill took part in a witness",
    }
    assert folder.name.startswith("no-reader-")  # the module's own folder, removed at exit
    assert not folder.exists()


def test_a_data_folder_of_another_set_of_files_takes_its_corpus_and_references_and_no_jats(tmp_path):
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    dist = tmp_path / "dist"
    for part in ("corpus", "output/tika", "refs", "jats", "bank"):
        (dist / "benchmark-0.2.0.dev7" / part).mkdir(parents=True)
    (dist / "benchmark-0.2.0.dev7/jats/j.xml").write_text("x")
    texts, corpus, refs = tmp_path / "texts", tmp_path / "corpus", tmp_path / "refs"
    for folder in (texts, corpus, refs):
        folder.mkdir()
    data = rivals.data_folder(tmp_path / "data", texts, dist, corpus, refs)
    bench = data / "benchmark-0.2.0.dev7"
    assert (bench / "corpus").resolve() == corpus.resolve() and (bench / "refs").resolve() == refs.resolve()
    assert (bench / "output").resolve() == texts.resolve()
    assert (bench / "bank").resolve() == (dist / "benchmark-0.2.0.dev7/bank").resolve()
    assert (
        (bench / "jats").is_dir()
        and not (bench / "jats").is_symlink()
        and not list((bench / "jats").iterdir())
    )
    assert sorted(p.name for p in (dist / "benchmark-0.2.0.dev7").iterdir()) == [
        "bank",
        "corpus",
        "jats",
        "output",
        "refs",
    ]
    with pytest.raises(SystemExit, match="both its corpus and its references"):
        rivals.data_folder(tmp_path / "data2", texts, dist, corpus, None)
    with pytest.raises(SystemExit, match="use a new folder"):
        rivals.data_folder(data, texts, dist, refs, refs)


def test_a_corpus_folder_of_other_files_links_each_checked_file_with_a_manifest_of_the_corpus_form(tmp_path):
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    sources = tmp_path / "unseen"
    (sources / "files").mkdir(parents=True)
    rows = []
    for body, ext, extra in (
        (b"one", "pdf", {"maker": "m1"}),
        (b"two", "xlsx", {"group": "g2", "maker": "m2"}),
    ):
        sha = hashlib.sha256(body).hexdigest()
        (sources / "files" / f"{sha}.{ext}").write_bytes(body)
        rows.append({"file": f"{sha}.{ext}", "sha256": sha, "format": ext, **extra})
    (sources / "sources.jsonl").write_text("".join(json.dumps(r) + "\n" for r in rows))
    out = tmp_path / "corpus"
    assert rivals.corpus_folder(out, sources) == {"pdf": 1, "xlsx": 1}
    manifest = [json.loads(s) for s in (out / "manifest.jsonl").read_text().splitlines()]
    assert [list(r) for r in manifest] == [["bytes", "file", "format", "group", "sha256"]] * 2
    assert {r["file"]: r["group"] for r in manifest} == {rows[0]["file"]: "m1", rows[1]["file"]: "g2"}
    assert [r["file"] for r in manifest] == sorted(r["file"] for r in rows)
    assert all(
        (out / "files" / r["file"]).resolve() == (sources / "files" / r["file"]).resolve() for r in rows
    )
    assert manifest[0]["bytes"] == 3
    (sources / "files" / rows[0]["file"]).write_bytes(b"changed")
    with pytest.raises(SystemExit, match="has not the SHA-256"):
        rivals.corpus_folder(tmp_path / "corpus2", sources)
    (sources / "files" / rows[0]["file"]).write_bytes(b"one")
    (sources / "sources.jsonl").write_text(json.dumps({**rows[0], "maker": ""}) + "\n")
    with pytest.raises(SystemExit, match="neither its group nor its maker"):
        rivals.corpus_folder(tmp_path / "corpus3", sources)


def test_the_page_names_the_source_of_the_other_readers_texts_and_the_files_each_lost_to_the_time_limit(
    tmp_path,
):
    out = tmp_path / "output"
    for engine, answers in {
        "tika": [("a.pdf", "ok"), ("b.pdf", "ok")],
        "docling": [("a.pdf", "timeout"), ("z.pdf", "timeout")],
    }.items():
        (out / engine).mkdir(parents=True)
        (out / engine / "worker-0.jsonl").write_text(
            "".join(json.dumps({"file": f, "status": s}) + "\n" for f, s in answers)
        )
    documents = {"a.pdf": {"ms": "1200"}, "b.pdf": {"ms": "301000"}}
    assert build.texts_source({"a.pdf", "b.pdf"}, documents, out) == [build.OLD_TEXTS]
    run = tmp_path / "run"
    (run / "text").mkdir(parents=True)
    (run / "text/plan.json").write_text(json.dumps({"timeout_s": 300}))
    (out / "export.json").write_text(json.dumps({"runs": [str(run)]}))
    assert build.texts_source({"a.pdf", "b.pdf"}, documents, out) == [
        build.NEW_TEXTS,
        (
            "Time limit: 300 s per file for every other reader. Files lost to it: Tika 3.3.1 0, Docling 2.159.0 1. "
            "DocTwill's run has no limit; 1 of its files took longer."
        ),
        (
            "Docling 2.159.0 ran with its default settings, beside other work on a shared graphics card: no time of "
            "it is quoted. Its texts do not depend on a time limit: 1 file ended at a limit beside other work (time, "
            "memory or a crash) or with pages lost, and was read again with no other Docling process; only that "
            "answer counts: a.pdf (time limit, then time limit)."
        ),
    ]


def test_full_py_scores_what_the_export_writes_only_over_its_split_and_writes_its_identity(tmp_path):
    import csv
    import hashlib
    import os
    import subprocess
    import zlib

    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    data, refs, jats, dest = (tmp_path / x for x in ("data", "refs", "jats", "dest"))
    for folder in (data, refs, jats):
        folder.mkdir(parents=True)
    text = "Total revenue 1200 in 2025"
    raw = text.encode()
    count = subprocess.run(  # the tokenizer of full.py, on its own module path
        [
            sys.executable,
            "-I",
            "-c",
            "import sys; sys.path[:0] = sys.argv[1:4]; from evaluate import tokens; print(len(tokens(sys.argv[4], False)))",
            *(str(build.BASE / x) for x in ("comparison", "engines", "domains/scientific")),
            text,
        ],
        capture_output=True,
        text=True,
        check=True,
        env={**os.environ, "CORPUS": str(build.BASE)},  # as full.py sets it
    ).stdout.strip()
    files = {"0a.pdf": "0" + "a" * 63, "1b.pdf": "1" + "b" * 63, "fc.pdf": "f" + "c" * 63}
    (data / "manifest.jsonl").write_text(
        "".join(
            json.dumps({"file": f, "sha256": s, "format": "pdf", "group": "g"}) + "\n"
            for f, s in files.items()
        )
    )
    lines = ["file,reference,expected,hash"]
    for f in files:
        (refs / (f + ".z")).write_bytes(zlib.compress(raw))
        lines.append(f"{f},ok,{count},{hashlib.sha256(raw).hexdigest()}")
    (refs / "references.csv").write_text("\n".join(lines) + "\n")
    run_folder = text_run(
        tmp_path / "tika-run",
        [("0a.pdf", "ok", text), ("1b.pdf", "crash", None), ("fc.pdf", "ok", text)],
        engine="tika",
    )
    results = tmp_path / "results"
    rivals.export(results, [run_folder])  # its records carry "ms": null
    (results / "tika/fc.pdf.z").write_bytes(b"a held-out text, which the development split never opens")
    run = [
        sys.executable,
        "-I",
        str(build.BASE / "comparison/full.py"),
        *map(str, (data, results, refs, jats, dest)),
    ]
    run += ["--engines", "tika", "--jobs", "1"]
    assert (
        subprocess.run(run, capture_output=True, check=False).returncode != 0
    )  # every file: the held-out one too
    done = subprocess.run([*run, "--split", "dev"], capture_output=True, text=True, check=False)
    assert done.returncode == 0, done.stderr
    rows = list(csv.DictReader((dest / "full-files.csv").open()))
    assert [(r["file"], r["status"], r["recall"], r["ms"]) for r in rows] == [
        ("0a.pdf", "ok", "1.0", ""),
        ("1b.pdf", "crash", "0.0", ""),
    ]
    every = [r for r in csv.DictReader((dest / "full-summary.csv").open()) if r["cohort"] == "all"]
    assert [(r["inputs"], r["failed"]) for r in every] == [("2", "1")]
    record = json.loads((dest / "identity.json").read_text())
    ident = build.identity()
    assert (record["scorer"], record["split"], record["rows"]) == ("full.py", "dev", "full-files.csv")
    assert record["files"] == ident.digest(["0a.pdf", "1b.pdf"]) and record["texts"] == ident.texts(results)
    assert record["corpus"] == ident.sha256(data / "manifest.jsonl")
    assert record["references"] == {"references.csv": ident.sha256(refs / "references.csv")}
    # Every file of a corpus that holds no paper, as the unseen set: no paper is missing (the development trial of the
    # final scripts found full.py asking for the frozen corpus's 849 there).
    (results / "tika/fc.pdf.z").write_bytes(zlib.compress(raw))
    whole = subprocess.run([*run, "--split", "all"], capture_output=True, text=True, check=False)
    assert whole.returncode == 0, whole.stderr


def test_the_page_refuses_a_ledger_that_was_not_made_from_the_outputs_it_reads(tmp_path):
    out = tmp_path / "output"
    (out / "tika").mkdir(parents=True)
    (out / "tika/worker-0.jsonl").write_text(
        json.dumps({"file": "a.pdf", "status": "ok", "sha": "new"})
        + "\n"
        + json.dumps({"file": "b.pdf", "status": "error", "sha": None})
        + "\n"
    )
    ledger = {
        "tika": {
            "a.pdf": {"output_sha256": "new"},
            "b.pdf": {"output_sha256": ""},
            "z.pdf": {"output_sha256": "x"},
        }
    }
    build.same_texts({"a.pdf", "b.pdf"}, ledger, out)  # z.pdf lies outside the split
    ledger["tika"]["a.pdf"]["output_sha256"] = "old"
    with pytest.raises(SystemExit, match="full.py"):
        build.same_texts({"a.pdf", "b.pdf"}, ledger, out)


def test_the_export_names_the_version_of_every_reader():
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    assert rivals.version({"environments": {"tika": []}}, "tika") == "4.3.0"
    assert rivals.version({"environments": {"xberg": ["psutil==7.2.2", "xberg==1.5.5"]}}, "xberg") == "1.5.5"


def test_the_source_of_a_text_row_names_whose_texts_of_the_other_readers_it_scores(tmp_path):
    (tmp_path / "output").mkdir()
    assert build.others_texts(tmp_path / "output") == "the recorded outputs (old)"
    (tmp_path / "output/export.json").write_text("{}")
    assert build.others_texts(tmp_path / "output") == "the other readers' texts of rivals.py"


def test_the_page_takes_no_time_from_a_partial_timing_report(tmp_path):
    (tmp_path / "report").mkdir()
    (tmp_path / "report/engines.csv").write_text("engine,files,read\ntika,1,1\n")
    (tmp_path / "report/formats.csv").write_text("format,engine,files,read\npdf,tika,1,1\n")
    (tmp_path / "report/report.json").write_text(json.dumps({"partial": True}))
    (tmp_path / "files").mkdir()
    (tmp_path / "plan.json").write_text(json.dumps({"timeout_s": 300}))
    with pytest.raises(SystemExit, match="partial"):
        build.timing(tmp_path)


def test_the_page_times_only_its_own_files_and_takes_a_timing_run_only_with_its_record(tmp_path):
    identity = build.identity()
    speed = _speed_folder(
        tmp_path / "speed",
        {
            "doctwill": {"0a.xlsx": ("ok", 100.0, 80.0, 79.0), "fb.xlsx": ("ok", 900.0, 80.0, 79.0)},
            "tika": {"0a.xlsx": ("ok", 300.0, 80.0, 79.0), "fb.xlsx": ("ok", 300.0, 80.0, 79.0)},
        },
    )
    files = {"0a.xlsx": "xlsx", "fb.xlsx": "xlsx"}
    page = identity.Page("dev", {"0a.xlsx": "xlsx"}, "corpus", "texts", None)
    with pytest.raises(SystemExit, match="has no identity.json"):
        build.timing(speed, page)
    report = build.by_path("speed_report", build.BASE / "speed/report.py")
    engines, _ = report.load_run(speed, 300)
    report.write_csv(speed / "report/files.csv", report.file_rows(engines))
    identity.write(speed / "report", "speed/report.py", "all", list(files), corpus="corpus", rows="files.csv")
    (median,) = [
        m for m in build.format_speed_measures(build.timing(speed, page), ("xlsx",)) if "Median" in m.label
    ]
    assert median.show("doctwill") == "100.0 ms (1/1 read)" and median.show("tika") == "300.0 ms (1/1 read)"
    held = identity.Page("held", {"fb.xlsx": "xlsx"}, "corpus", "texts", None)
    identity.write(speed / "report", "speed/report.py", "dev", list(files), corpus="corpus", rows="files.csv")
    with pytest.raises(SystemExit, match="holds the dev files"):
        build.timing(speed, held)


def test_labels_with_their_value_are_shown_with_the_markup_kept_and_taken_out_and_only_where_the_ledger_has_both(
    monkeypatch,
):
    def ledger(facets):
        return [
            {
                "engine": e,
                "format": "pptx",
                "facet": facet,
                "file": "a.pptx",
                "state": "observable",
                "facts": "4",
                "matched": m,
            }
            for facet in facets
            for e, m in (
                ("doctwill8", ""),
                ("tika", "4"),
                ("xberg", "3"),
                ("docling", "3"),
                ("markitdown", "4"),
            )
        ] + [
            {
                "engine": "pymupdf4llm",
                "format": "pptx",
                "facet": facet,
                "file": "a.pptx",
                "state": "not_applicable",
                "facts": "4",
                "matched": "0",
            }
            for facet in facets
        ]

    scores = {"a.pptx": {"facets": {"field_binding": 2, "field_binding_plain": 4}}}
    both = ledger(["field_binding", "field_binding_plain"])
    by_facet, _, _ = build.facet_measures({"a.pptx": "pptx"}, scores, "x", both)
    kept, plain = by_facet["field_binding"]["pptx"], by_facet["field_binding_plain"]["pptx"]
    assert kept.show("doctwill") == "50.0% (2 / 4)" and kept.show("tika") == "**100.0% (4 / 4)**"
    assert plain.show("doctwill") == "**100.0% (4 / 4)**" and "taken out" in plain.label
    assert kept.best() == ["tika", "markitdown"] and plain.best() == ["doctwill", "tika", "markitdown"]
    old = ledger(["field_binding"])
    by_facet, _, _ = build.facet_measures({"a.pptx": "pptx"}, scores, "x", old)
    assert "pptx" in by_facet["field_binding"] and "pptx" not in by_facet["field_binding_plain"]


def test_what_the_model_answers_without_a_document_is_counted_and_the_main_table_is_given_again_without_it(
    tmp_path,
):
    panel, alone, out = tmp_path / "panel", tmp_path / "alone", tmp_path / "out"
    panel.mkdir()
    alone.mkdir()
    _summary(panel / "summary.csv", {("all", "all"): ("questions", {"doctwill": (6, ""), "tika": (5, "")})})
    verdicts = ("correct", "correct_cited", "judge_correct", "judge_cited")
    graded, none = [], []
    for fmt in build.FIVE:
        for i in range(5):
            q = {"question_id": f"{fmt}-{i}", "file": f"{fmt}-{i}", "format": fmt, "maker": ""}
            q |= {"lane": "x", "type": "direct fact", "needs": "", "answerable": int(i != 4)}
            for arm, right in (("doctwill", 1), ("tika", int(i == 0))):
                graded.append(q | {"arm": arm, "scope": "known"} | dict.fromkeys(verdicts, right))
            # right without a document: the first question, and the one without an answer (無法判定 is right there)
            none.append(q | {"arm": "none", "scope": "none"} | dict.fromkeys(verdicts, int(i in (0, 4))))
    _graded(panel / "graded.csv", graded)
    _graded(alone / "graded.csv", none)
    known, lines = build.known_without_document(alone)
    assert known == {
        f"{fmt}-0" for fmt in build.FIVE
    }  # a question without an answer is not known without a file
    assert "5 of the 20 questions that have an answer (25.0%)" in lines[0]
    beyond = build.answers_beyond(panel, known, out)
    pdf = {m.key: m for m in beyond}["beyond_no_document_answers_known_pdf_correct"]
    assert pdf.cells["doctwill"]["whole"] == 3 and pdf.cells["tika"]["value"] == 0
    assert pdf.label.endswith("without the 5 questions answered right without a document")
    assert str(out) in pdf.source and (out / "answers-beyond-no-document/graded.csv").exists()
    assert {m.key for m in beyond}.isdisjoint(m.key for m in build.answer_measures(panel)["five"])


def test_e1_main_answers_count_answerable_only_and_unanswerable_stand_apart(tmp_path):
    """E1 (21 December 2026): main answer rows count only answerable=1 questions; unanswerable=0 questions are
    reported apart as rightly declined (never crediting silent/no-passage readers) and wrongly answered."""
    panel = tmp_path / "panel"
    panel.mkdir()
    _summary(
        panel / "summary.csv", {("all", "all"): ("questions", {"doctwill": (5, ""), "pymupdf4llm": (1, "")})}
    )
    verdicts = ("correct", "correct_cited")
    graded = []
    for fmt in build.FIVE:
        # 2 answerable questions + 1 unanswerable question per format
        for i in range(2):
            q = {"question_id": f"{fmt}-a{i}", "file": f"{fmt}-{i}", "format": fmt, "maker": f"m{i}"}
            q |= {"lane": "x", "type": "direct fact", "needs": "", "answerable": 1}
            graded.append(
                q
                | {"arm": "doctwill", "scope": "known", "outcome": "correct", "rule": "exact", "passages": 3}
                | dict.fromkeys(verdicts, 1)
            )
            pdf_ok = int(fmt == "pdf")
            graded.append(
                q
                | {
                    "arm": "pymupdf4llm",
                    "scope": "known",
                    "outcome": "correct" if pdf_ok else "refused",
                    "rule": "exact" if pdf_ok else "no passage",
                    "passages": 3 if pdf_ok else 0,
                }
                | dict.fromkeys(verdicts, pdf_ok)
            )
        uq = {"question_id": f"{fmt}-u0", "file": f"{fmt}-u0", "format": fmt, "maker": "mu"}
        uq |= {"lane": "x", "type": "direct fact", "needs": "", "answerable": 0}
        # DocTwill supplied passages: declined on 4 formats, wrongly answered on 1 (docx)
        dt_wrong = fmt == "docx"
        graded.append(
            uq
            | {
                "arm": "doctwill",
                "scope": "known",
                "outcome": "wrong" if dt_wrong else "correct",
                "rule": "no answer",
                "passages": 3,
            }
            | dict.fromkeys(verdicts, int(not dt_wrong))
        )
        # PyMuPDF4LLM supplied passages only on pdf (declined); on 4 Office formats it sent no passage yet graded.csv
        # still carries outcome='correct', rule='no passage', correct=1 (graded rows are never edited).
        is_pdf = fmt == "pdf"
        graded.append(
            uq
            | {
                "arm": "pymupdf4llm",
                "scope": "known",
                "outcome": "correct",
                "rule": "no answer" if is_pdf else "no passage",
                "passages": 3 if is_pdf else 0,
            }
            | dict.fromkeys(verdicts, 1)
        )
    _graded(panel / "graded.csv", graded)
    measures = build.answer_measures(panel)
    five = {m.key: m for m in measures["five"]}
    mean = {m.key: m for m in measures["five mean"]}
    unans = {m.key: m for m in measures["unanswerable"]}

    # Main format rows and five mean count ONLY answerable questions (2 per format, 10 total).
    assert five["answers_known_docx_correct"].cells["doctwill"]["whole"] == 2
    assert five["answers_known_docx_correct"].cells["pymupdf4llm"]["value"] == 0.0
    assert mean["answers_known_five_correct"].cells["doctwill"]["value"] == pytest.approx(1.0)
    assert mean["answers_known_five_correct"].cells["pymupdf4llm"]["value"] == pytest.approx(0.2)

    # Unanswerable questions stand apart: silent/no-passage readers get NO credit for rightly declined.
    dec = unans["answers_known_unanswerable_declined"]
    ans = unans["answers_known_unanswerable_answered"]
    assert not dec.ranked and not ans.ranked
    assert dec.cells["doctwill"]["part"] == 4 and dec.cells["doctwill"]["whole"] == 5
    assert ans.cells["doctwill"]["part"] == 1 and ans.cells["doctwill"]["whole"] == 5
    assert dec.cells["pymupdf4llm"]["part"] == 1 and dec.cells["pymupdf4llm"]["whole"] == 5
    assert ans.cells["pymupdf4llm"]["part"] == 0 and ans.cells["pymupdf4llm"]["whole"] == 5


def test_the_page_says_how_docling_ran_and_lists_every_file_that_ended_at_the_time_limit(tmp_path):
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    a, b, c = (("ab" * 32) + ".pdf", ("cd" * 32) + ".pdf", ("ef" * 32) + ".pdf")
    shared = text_run(tmp_path / "shared", [(a, "timeout", None), (b, "ok", "Total 12"), (c, "memory", None)])
    alone = text_run(tmp_path / "alone", [(a, "ok", "Total 12"), (c, "timeout", None)], again=[shared])
    out = tmp_path / "outputs"
    rivals.export(out, [shared, alone])
    again = json.loads((out / "export.json").read_text())["read_again"]["docling"]
    assert again == {a: {"first": "timeout", "final": "ok"}, c: {"first": "memory", "final": "timeout"}}
    lines = build.texts_source({a, b, c}, {}, out)
    (docling,) = [x for x in lines if x.startswith("Docling")]
    assert "with its default settings" in docling and "no time of it is quoted" in docling
    assert "2 files ended at a limit" in docling and "abababababab (time limit, then text)" in docling
    assert "efefefefefef (memory, then time limit)" in docling
    assert "cdcdcdcdcdcd" not in docling
    assert not [x for x in build.texts_source({b}, {}, out) if x.startswith("Docling") and "ended at" in x]


def test_the_variation_of_docling_from_read_to_read_is_counted_and_said_beside_its_pdf_row(tmp_path):
    import csv
    import zlib

    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    texts = {
        "first": {"a.pdf": "x\ny\nz\n", "b.pdf": "p\nq\n", "c.pdf": "m\n"},
        "second": {"a.pdf": "x\nY\nz\nw\n", "b.pdf": "p\nq\n", "c.pdf": "m\n"},
    }
    scores = {
        "first": {"a.pdf": 0.5, "b.pdf": 0.9, "c.pdf": 0.7},
        "second": {"a.pdf": 0.6, "b.pdf": 0.9, "c.pdf": 0.7},
    }
    for read in ("first", "second"):
        folder = tmp_path / read / "docling"
        folder.mkdir(parents=True)
        records = []
        for name, text in texts[read].items():
            (folder / (name + ".z")).write_bytes(zlib.compress(text.encode()))
            records.append({"file": name, "status": "ok", "sha": "s"})
        (folder / "worker-0.jsonl").write_text("".join(json.dumps(r) + "\n" for r in records))
        with (tmp_path / f"{read}.csv").open("w", newline="") as f:
            w = csv.DictWriter(f, ["engine", "file", "recall", "precision", "order_recall"])
            w.writeheader()
            for name, v in scores[read].items():
                w.writerow(
                    {"engine": "docling", "file": name, "recall": v, "precision": v, "order_recall": v}
                )
            w.writerow({"engine": "tika", "file": "a.pdf", "recall": 0, "precision": 0, "order_recall": 0})
    found = rivals.variation(
        tmp_path / "first", tmp_path / "second", tmp_path / "first.csv", tmp_path / "second.csv"
    )
    assert found["files"] == 3 and found["differ"] == 1 and found["lines"] == 3  # one changed, one added
    assert found["scores"]["recall"] == {"mean": pytest.approx(10 / 3), "max": pytest.approx(10.0)}
    (tmp_path / "variation.json").write_text(json.dumps(found))
    line = build.variation_line(tmp_path / "variation.json")
    assert "batches by what is waiting at that moment" in line and "1 of 3 PDFs" in line
    assert "3 lines" in line and "3.3 points on average and 10.0 at most" in line


def test_the_export_carries_docling_s_lost_pages_and_stops_on_a_lost_text_a_changed_text_or_an_unfinished_run(
    tmp_path,
):
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    a, b = ("ab" * 32) + ".pdf", ("cd" * 32) + ".pdf"
    shared = text_run(tmp_path / "shared", [(a, "ok", "Total 12"), (b, "ok", "Part 3", "2")])
    out = tmp_path / "out"
    rivals.export(out, [shared])
    got = {r["file"]: r for r in map(json.loads, (out / "docling/worker-0.jsonl").read_text().splitlines())}
    assert (got[b]["engine_status"], got[b]["lost_pages"]) == ("partial_success", 2)
    assert "lost_pages" not in got[a]
    about = json.loads((out / "export.json").read_text())
    assert about["read_again"]["docling"] == {b: {"first": "partial", "final": "partial"}}
    (docling,) = [x for x in build.texts_source({a, b}, {}, out) if x.startswith("Docling")]
    assert "cdcdcdcdcdcd (pages lost, then pages lost)" in docling
    assert "1 file kept a text with 2 pages lost" in docling
    alone = text_run(tmp_path / "alone", [(b, "ok", "Part 3 whole")], again=[shared])
    rivals.export(tmp_path / "out2", [shared, alone])
    (docling,) = [x for x in build.texts_source({a, b}, {}, tmp_path / "out2") if x.startswith("Docling")]
    assert "cdcdcdcdcdcd (pages lost, then text)" in docling
    assert "kept a text with" not in docling

    lost = text_run(tmp_path / "lost", [(a, "ok", "Total 12"), (b, "ok", "Part 3")])
    (lost / "text/docling" / (a + ".txt")).unlink()
    with pytest.raises(SystemExit, match="lost the text"):
        rivals.export(tmp_path / "o3", [lost])
    changed = text_run(tmp_path / "changed", [(a, "ok", "Total 12"), (b, "ok", "Part 3")])
    (changed / "text/docling" / (a + ".txt")).write_text("Total 13")
    with pytest.raises(SystemExit, match="hash"):
        rivals.export(tmp_path / "o4", [changed])
    unfinished = text_run(
        tmp_path / "unfinished", [(a, "ok", "Total 12"), (b, "ok", "Part 3")], finished=False
    )
    with pytest.raises(SystemExit, match="did not end"):
        rivals.export(tmp_path / "o5", [unfinished])


def test_the_program_of_the_workbooks_is_kept_per_file_with_the_record_of_its_texts_and_build(
    tmp_path, monkeypatch
):
    import csv
    import gzip
    import types
    import zlib

    identity = build.identity()
    name = "0" + "a" * 63 + ".xlsm"
    corpus = tmp_path / "benchmark-0.2.0.dev7/corpus"
    corpus.mkdir(parents=True)
    (corpus / "manifest.jsonl").write_text(json.dumps({"file": name, "format": "xlsm"}) + "\n")
    for engine in facts.RECORDED:
        folder = corpus.parent / "output" / engine
        folder.mkdir(parents=True)
        (folder / "worker-0.jsonl").write_text(json.dumps({"file": name, "status": "ok", "sha": "s"}) + "\n")
    (corpus.parent / "output/tika" / (name + ".z")).write_bytes(zlib.compress(b"Sub Macro1()\nEnd Sub\n"))
    (tmp_path / "rag-0.2.0.dev8").mkdir()
    with gzip.open(tmp_path / "rag-0.2.0.dev8/facets-bank.jsonl.gz", "wt") as f:
        facets = {
            "row_pair": [[["north", "1"], "body"]],
            "module_procedure": [[["module1", "sub", "macro1"], "x"]],
        }
        f.write(json.dumps({"file": name, "facets": facets}) + "\n")
    run = tmp_path / "run"
    (run / "text").mkdir(parents=True)
    (run / "run.json").write_text(json.dumps({"commit": "c", "native_sha256": "n", "modified": False}))
    (run / "text" / (name + ".z")).write_bytes(zlib.compress(b"Total 4"))
    monkeypatch.setenv("DOCTWILL_DATA", str(tmp_path))
    # The development and the held-out files were ingested each into a folder of their own.
    ingests = [tmp_path / "ingest-held", tmp_path / "ingest-dev"]
    for folder in ingests:
        (folder / "ingest/packets").mkdir(parents=True)
        (folder / "ingest/run.json").write_text(json.dumps({"commit": "c"}))
    packet = json.dumps({"text": "Sub Macro1()"}).encode()
    (ingests[1] / "ingest/packets" / (name + ".z")).write_bytes(zlib.compress(packet))
    a = types.SimpleNamespace(out=tmp_path / "out", formats=["xlsm"], split="dev", run=run, ingest=ingests)
    facts.score(a, corpus)
    with (a.out / "capability-files.csv").open() as f:
        found = {(r["source"], r["with_text"], r["with_vba"]) for r in csv.DictReader(f)}
    assert ("tika", "1", "1") in found and ("doctwill", "1", "0") in found and ("xberg", "0", "0") in found
    assert ("doctwill-ingest", "1", "1") in found
    assert (
        json.loads((a.out / "facts.json").read_text())["ingest()"] == "ingest-held and ingest-dev, commit c"
    )
    record = json.loads((a.out / "identity.json").read_text())
    assert (record["scorer"], record["split"], record["rows"]) == ("facts.py", "dev", "capability-files.csv")
    assert record["texts"] == identity.texts(corpus.parent / "output")
    assert record["doctwill"] == {"commit": "c", "native": "n", "modified": False}
    (ingests[0] / "ingest/run.json").write_text(json.dumps({"commit": "another"}))
    with pytest.raises(SystemExit, match="different commits"):
        facts.score(a, corpus)


def test_a_format_with_more_than_a_tenth_of_generated_test_files_has_each_row_in_two_lines(monkeypatch):
    monkeypatch.setattr(
        build, "GROUP_OF", {"g1.pdf": "earlier-grids", "g2.pdf": "matched", "p1.pdf": "papers"}
    )
    monkeypatch.setattr(build, "SPLIT", {"pdf": 0.5, "xls": 0.1, "": 0.3})
    files = {"g1.pdf": (1, 10), "g2.pdf": (3, 10), "p1.pdf": (9, 10)}
    m = _numbers_row("numbers_pdf", files, {f: (5, 10) for f in files})
    m.label = "Numbers kept: PDF"
    shares = build.Measure("recall_pdf", "Words kept: PDF", "share")
    for engine, per in (
        ("doctwill", {"g1.pdf": 1.0, "p1.pdf": 0.5}),
        ("tika", {"g1.pdf": 0.0, "p1.pdf": 0.75}),
    ):
        value = sum(per.values()) / len(per)
        shares.put(engine, value, whole=len(per), text=f"{value:.1%} of {len(per):,} files")
        shares.per_file[engine] = per
    times = build.Measure("speed_median_pdf", "Median time per file read: PDF", "ms", higher=False)
    times.paired = {}
    people, made, recall_people, recall_made, kept = build.by_origin([m, shares, times], "pdf")
    assert (people.key, people.label) == ("numbers_people_pdf", "Numbers kept, files that people made: PDF")
    assert (made.key, made.label) == ("numbers_generated_pdf", "Numbers kept, generated test files: PDF")
    assert people.show("doctwill") == "**90.0% (9 / 10)**" and people.show("tika") == "50.0% (5 / 10)"
    assert made.show("doctwill") == "20.0% (4 / 20)" and made.show("tika") == "**50.0% (10 / 20)**"
    assert made.per_file["doctwill"] == {"g1.pdf": 1, "g2.pdf": 3} and made.per_whole["tika"] == {
        "g1.pdf": 10,
        "g2.pdf": 10,
    }
    assert (
        recall_people.show("tika") == "**75.0% of 1 files**"
        and recall_made.show("doctwill") == "**100.0% of 1 files**"
    )
    assert kept is times  # times are given over all their files
    # the sum of both is no line of its own; a format at a tenth or less keeps its rows whole
    assert build.by_origin([m], "xls") == [m]
    # a row whose values per file do not make its values stays whole, not ranked
    m.cells["doctwill"]["value"] = 0.99
    (whole,) = build.by_origin([m], "pdf")
    assert whole is m and not m.ranked and build.NOT_SPLIT in m.note
    # a side without files gives no line
    only = _numbers_row("numbers_pdf", {"g1.pdf": (1, 10)}, {"g1.pdf": (2, 10)})
    assert [x.key for x in build.by_origin([only], "pdf")] == ["numbers_generated_pdf"]


def test_the_split_keeps_each_family_with_its_mean_its_held_rows_and_its_gate():
    rows = {}
    for origin in ("", "_people", "_generated"):
        for fmt in build.FIVE:
            m = build.Measure(f"recall{origin}_{fmt}", f"Words kept{origin}: {fmt.upper()}", "share")
            m.put("doctwill", 0.5)
            rows.setdefault(fmt, []).append(m)
    keys = [m.key for m in build.five_table_rows(rows)]
    assert keys[6:13] == [
        *(f"recall_people_{f}" for f in build.FIVE),
        "recall_people_five",
        "recall_generated_pdf",
    ]
    assert build.HELD["recall_people_pdf"] == build.HELD["recall_generated_five"] == build.HELD_PDF_TEXT
    assert build.HELD["precision_generated_xlsx"] == build.HELD_SHEET_PRECISION
    assert build.EXTRACTION.fullmatch("numbers_people_pdf") and build.EXTRACTION.fullmatch(
        "recall_generated_five"
    )


def test_the_page_says_which_files_are_generated_test_files_by_their_record_of_origin(monkeypatch):
    cases = [
        *(
            {"file": f"g{i}.docx", "sha256": f"g{i}", "format": "docx", "group": "earlier-grids"}
            for i in range(6)
        ),
        *({"file": f"m{i}.png", "sha256": f"m{i}", "format": "png", "group": "scans"} for i in range(4)),
        {"file": "c.pps", "sha256": "c", "format": "pps", "group": "converted"},
        *(
            {"file": f"p{i}.docx", "sha256": f"p{i}", "format": "docx", "group": "government"}
            for i in range(9)
        ),
    ]
    monkeypatch.setattr(build, "GROUP_OF", {r["file"]: r["group"] for r in cases})
    shares = build.split_shares(cases)
    assert shares == {"docx": 0.4, "": 0.3, "png": 0.0, "pps": 0.0}
    monkeypatch.setattr(build, "SPLIT", shares)
    (line,) = build.origin_lines(cases, {"g0.docx": "docx", "p0.docx": "docx"}, {"p1.docx", "x.xlsm"})
    assert line.endswith(
        "Answers and times are given over all their files; 0 of the answer panel's 2 files are generated test files."
    )
    assert "6 of the corpus's 20 files, 6 earlier-grids (" in line
    assert "The other 14 count as files that people made" in line
    assert (
        "5 files that a program converted from a person's file (4 scans, 4 photographs in 1 image formats, and 1 PPS)"
        in line
    )
    assert "1 of this page's 2 files are generated test files" in line
    assert "(DOCX), and over all formats together (30% of the files)" in line
    assert "never by its name or its text" in line and "their sum is not shown and leads nowhere" in line


def test_the_old_retrieval_says_that_it_pools_generated_test_files_and_leads_nowhere():
    intro = build.old_retrieval_intro([])
    assert "pools the questions of generated test files with those of files that people made" in intro
    assert "it gives no claim and no loss" in intro


def test_the_table_rows_of_the_workbooks_count_cells_as_shown_or_stored_and_the_old_rule_is_said_once(
    tmp_path,
):
    files = {"a.xls": "xls", "b.ods": "ods", "c.csv": "csv"}

    def row(engine, file, facet, matched, facts=2):
        state = "observable" if engine != "pymupdf4llm" else "not_applicable"
        fmt = files[file]
        return {
            "engine": engine,
            "file": file,
            "format": fmt,
            "facet": facet,
            "facts": facts,
            "matched": matched,
            "state": state,
        }

    ledger = [
        row("tika", "a.xls", "header_row_value", 2),
        row("tika", "a.xls", "header_row_shown", 2),
        row("docling", "a.xls", "header_row_value", 2),
        row("docling", "a.xls", "header_row_shown", 2),
        row("tika", "b.ods", "header_row_value", 0),
        row("tika", "b.ods", "header_row_shown", 1),
        row("docling", "b.ods", "header_row_value", 1),
        row("docling", "b.ods", "header_row_shown", 1),
        row("pymupdf4llm", "a.xls", "header_row_value", ""),
        row("pymupdf4llm", "a.xls", "header_row_shown", ""),
        row("tika", "c.csv", "header_row_value", 1),
        row("docling", "c.csv", "header_row_value", 1),
    ]
    scores = {
        "a.xls": {"facets": {"header_row_value": 0, "header_row_shown": 2}},
        "b.ods": {"facets": {"header_row_value": 1, "header_row_shown": 2}},
        "c.csv": {"facets": {"header_row_value": 2}},
    }
    with pytest.raises(SystemExit, match="the same --shown"):
        build.shown_rule([r for r in ledger if r["facet"] != "header_row_shown"], scores, files)
    record = {"references": {"shown forms": "f" * 64}}
    run = tmp_path / "run"
    run.mkdir()
    (run / "shown.json").write_text(json.dumps({"shown forms": "e" * 64}))
    with pytest.raises(SystemExit, match="other shown forms"):
        build.shown_rule(ledger, scores, files, record, run)
    (run / "shown.json").write_text(json.dumps({"shown forms": "f" * 64}))
    new, rescored, widened = build.shown_rule(ledger, scores, files, record, run)
    assert widened and rescored["a.xls"]["facets"] == {"header_row_stored": 0, "header_row_value": 2}
    assert rescored["c.csv"]["facets"] == {"header_row_value": 2}  # CSV keeps its one rule
    value_facts, _, _ = build.facet_measures(files, rescored, "run", new)
    rows = value_facts["header_row_value"]
    assert rows["xls"].show("doctwill") == "**100.0% (2 / 2)**" and rows["ods"].cells["doctwill"]["part"] == 2
    assert rows["ods"].cells["tika"]["part"] == 1 and rows["csv"].cells["doctwill"]["part"] == 2
    line = build.old_rule_line(new, rescored, files)
    assert line.startswith(
        "**Table rows with their header in the workbook formats: cells as shown or as stored.**"
    )
    assert (
        "By the old one: XLS, 2 facts: DocTwill 0, Tika 3.3.1 2, Docling 2.159.0 2; ODS, 2 facts: DocTwill 1, "
        in line
    )
    assert "PyMuPDF4LLM" not in line and "CSV" not in line
    unchanged = [r for r in ledger if r["facet"] != "header_row_shown"]
    plain = {f: {"facets": {"header_row_value": s["facets"]["header_row_value"]}} for f, s in scores.items()}
    assert build.shown_rule(unchanged, plain, files) == (unchanged, plain, False)


ROW_A = "Row a (DocTwill against Tika 3.3.1)"


def _makers(monkeypatch, makers, joined=None):
    """Every file's maker (the floor of a claim), its group of reading A (the hurdle; the maker unless given) and,
    the same as its maker, its source group (the spreads)."""
    monkeypatch.setattr(build, "MAKER_OF", dict(makers))
    monkeypatch.setattr(build, "JOINED_OF", dict(makers if joined is None else joined), raising=False)
    monkeypatch.setattr(build, "GROUP_OF", dict(makers))


def _three_pages(held_files, unseen_files, every_files=None):
    """Row a, DocTwill 90% against Tika 80% on every file, on the final page and in a held-out and an unseen page."""

    def row(files):
        return _numbers_row("a", {f: (9, 10) for f in files}, {f: (8, 10) for f in files})

    every = row(every_files or held_files)
    return [every], {"a": _page_row(row(held_files), "above")}, {"a": _page_row(row(unseen_files), "every")}


def test_a_row_that_any_of_its_three_pages_gives_no_claim_claims_nothing(monkeypatch):
    files = [f"f{i}" for i in range(30)]
    _makers(monkeypatch, {f: f"group {i % 10}" for i, f in enumerate(files)})
    every, held, unseen = _three_pages(files, files)
    assert len(build.final_claims(every, held, unseen)[0]) == 1
    every[0].no_claim = build.SEEN_ORDER_DIFFERS  # over all files only: the page lists it with its reason
    assert build.final_claims(every, held, unseen) == ([], {})
    every, held, unseen = _three_pages(files, files)
    unseen["a"]["no_claim"] = build.SEEN_ORDER_DIFFERS
    assert build.final_claims(every, held, unseen) == ([], {build.WITHHELD["unseen_no_claim"]: [ROW_A]})


def test_a_claim_needs_thirty_held_out_files_ten_makers_with_the_unseen_files_and_ten_unseen_files_from_five(
    monkeypatch,
):
    """The floor on makers (decided on 17 December 2026, before any held-out score): 30 held-out files, 10 makers of
    the held-out and the unseen files together, and on the unseen set alone 10 files from 5 makers."""
    held = [f"h{i}" for i in range(30)]
    unseen = [f"u{i}" for i in range(10)]
    four = [f"v{i}" for i in range(10)]
    held4 = [f"k{i}" for i in range(30)]
    shared = [f"w{i}" for i in range(10)]
    _makers(
        monkeypatch,
        {f: f"maker {i % 6}" for i, f in enumerate(held)}
        | {f: f"unseen maker {i % 5}" for i, f in enumerate(unseen)}
        | {f: f"unseen maker {i % 4}" for i, f in enumerate(four)}
        | {f: f"held maker {i % 4}" for i, f in enumerate(held4)}
        | {f: f"maker {i % 5}" for i, f in enumerate(shared)},  # makers of the held-out files as well
    )
    claims, withheld = build.final_claims(*_three_pages(held, unseen))
    assert withheld == {} and len(claims) == 1
    assert (
        "+10.0 points) over files, over makers +10.0 points, 30 files from 6 makers; all files:" in claims[0]
    )
    assert claims[0].endswith("over makers +10.0 points, 10 files from 5 makers.")
    assert build.final_claims(*_three_pages(held[:29], unseen)) == (
        [],
        {build.WITHHELD["few_files"]: [ROW_A]},
    )
    for few in (unseen[:9], four):  # 9 unseen files; 10 unseen files from 4 makers
        assert build.final_claims(*_three_pages(held, few)) == ([], {build.WITHHELD["few_unseen"]: [ROW_A]})
    for held_files, unseen_files in (
        (held4, unseen),
        (held, shared),
    ):  # 4 + 5 makers; 6 makers, 5 of them again
        assert build.final_claims(*_three_pages(held_files, unseen_files)) == (
            [],
            {build.WITHHELD["few_makers"]: [ROW_A]},
        )
    assert build.WITHHELD["few_makers"].startswith("too few makers")
    assert build.WITHHELD["absent"].startswith("no unseen files")


def test_where_one_maker_has_over_a_fifth_of_the_files_the_mean_over_makers_must_lead_as_well(monkeypatch):
    big, small, unseen = (
        [f"b{i}" for i in range(15)],
        [f"s{i}" for i in range(15)],
        [f"u{i}" for i in range(10)],
    )
    _makers(
        monkeypatch,
        {f: "big maker" for f in big}
        | {f: f"small maker {i}" for i, f in enumerate(small)}
        | {f: f"unseen maker {i}" for i, f in enumerate(unseen)},
    )

    def pages(
        small_ours,
    ):  # the big maker's files: +50 points each; the 15 small makers': small_ours against 5
        def row(files):
            ours = {f: (10, 10) if f in big else (small_ours, 10) if f in small else (9, 10) for f in files}
            theirs = {f: (5, 10) if f in big or f in small else (8, 10) for f in files}
            return _numbers_row("a", ours, theirs)

        return (
            [row(big + small)],
            {"a": _page_row(row(big + small), "above")},
            {"a": _page_row(row(unseen), "every")},
        )

    # +20 points over the files, -6.25 over the makers: half the files are one maker's
    assert build.final_claims(*pages(4)) == ([], {build.WITHHELD["one_maker"]: [ROW_A]})
    claims, withheld = build.final_claims(*pages(6))  # +30 over files, +12.5 over makers
    assert (
        withheld == {}
        and "+30.0 points" in claims[0]
        and "over makers +12.5 points, 30 files from 16 makers" in claims[0]
    )


def test_answers_on_the_unseen_set_need_thirty_questions_from_ten_makers(monkeypatch):
    _makers(monkeypatch, {f"f{i}": f"maker {i}" for i in range(10)})

    def answer(n, too_few=""):
        m = build.Measure("answers_global_xlsm_correct", "Correct answers: XLSM", "share")
        m.put("doctwill", 0.8)
        m.put("tika", 0.6)
        _asked(m, {"doctwill": 32, "tika": 24})
        m.pairs = {("doctwill", "tika"): {g: (0.2, 0.1, 0.3, n) for g in build.PAIR_KEYS}}
        m.too_few = too_few
        return m

    every, held = [answer(160)], {"answers_global_xlsm_correct": _page_row(answer(120), "above")}
    few = {"answers_global_xlsm_correct": _page_row(answer(8, "8 questions from 3 makers"), "every")}
    assert build.final_claims(every, held, few) == (
        [],
        {build.WITHHELD["few_unseen_questions"]: ["Correct answers: XLSM (DocTwill against Tika 3.3.1)"]},
    )
    enough = {"answers_global_xlsm_correct": _page_row(answer(40), "every")}
    claims, withheld = build.final_claims(every, held, enough)
    assert withheld == {} and len(claims) == 1 and claims[0].endswith("40 questions.")


def test_the_page_stops_where_graded_csv_gives_a_file_another_maker_than_makers_py(tmp_path, monkeypatch):
    """Round 5 of the review (17 December 2026): the page takes an answer row's maker from graded.csv
    only where it is the file's maker in makers.py's table."""
    found = [
        {"arm": arm, "scope": "global", "question_id": "q1", "file": "a.pdf", "maker": "m1", "format": "pdf"}
        | {"lane": "docs", "type": "direct fact", "answerable": "1", "needs": "", "correct": "1"}
        for arm in ("doctwill", "tika")
    ]
    _graded(tmp_path / "graded.csv", found)
    assert build.graded_index(tmp_path)  # graded with the table's makers
    for makers, why in (
        ({"a.pdf": "m2"}, "row 1 gives its file another maker than makers.py's table"),
        ({}, "a.pdf has no maker in makers.jsonl"),
    ):
        _makers(monkeypatch, makers)
        build.graded_index.cache_clear()  # read once per page, after main() has the table
        with pytest.raises(SystemExit, match=why):
            build.graded_index(tmp_path)


def test_the_rule_of_one_maker_holds_over_all_files_as_well(monkeypatch):
    """Round 5 (17 December 2026, before any held-out score): the rule of one maker is a third floor,
    over all files, beside the held-out page and the unseen set."""
    held, unseen, big = (
        [f"h{i}" for i in range(30)],
        [f"u{i}" for i in range(10)],
        [f"b{i}" for i in range(40)],
    )
    makers = {f: f"maker {i % 10}" for i, f in enumerate(held)} | {f: "big" for f in big}
    makers |= {f: f"unseen maker {i % 5}" for i, f in enumerate(unseen)}
    _makers(monkeypatch, makers)
    _, held_rows, unseen_rows = _three_pages(held, unseen)
    # over all files: behind by 20 points on each maker's files but one's, ahead by 100 on its 40 files
    ours = {f: (7, 10) for f in held} | {f: (10, 10) for f in big}
    theirs = {f: (9, 10) for f in held} | {f: (0, 10) for f in big}
    every = [_numbers_row("a", ours, theirs)]
    assert build.final_claims(every, held_rows, unseen_rows) == ([], {build.WITHHELD["one_maker"]: [ROW_A]})
    # the groups of reading A, here one group that agrees with the files, never give a claim that a floor withholds
    _makers(monkeypatch, makers, {f: "one" for f in makers})
    assert build.final_claims(every, held_rows, unseen_rows) == ([], {build.WITHHELD["one_maker"]: [ROW_A]})


def test_the_groups_of_reading_a_take_a_claim_away_where_their_mean_goes_the_other_way(monkeypatch):
    """Reading A (decided on 17 December 2026, before any held-out score): one group per name or registered domain,
    joined. Its mean over the groups on the held-out, the unseen and all files is a hurdle: where it goes the other
    way, or cannot be made, there is no claim."""
    held, unseen = [f"h{i}" for i in range(30)], [f"u{i}" for i in range(10)]
    makers = {f: f"maker {i % 10}" for i, f in enumerate(held)}
    makers |= {f: f"unseen maker {i % 5}" for i, f in enumerate(unseen)}
    # ahead by 10 points on the files of nine makers, behind by 20 on maker 0's: +7 over files and over makers
    ours = {f: (7 if i % 10 == 0 else 10, 10) for i, f in enumerate(held)}

    def pages():
        row = _numbers_row("a", ours, {f: (9, 10) for f in held})
        same = _numbers_row("a", {f: (9, 10) for f in unseen}, {f: (8, 10) for f in unseen})
        return [row], {"a": _page_row(row, "above")}, {"a": _page_row(same, "every")}

    _makers(monkeypatch, makers)  # A as B: the claim stands
    claims, withheld = build.final_claims(*pages())
    assert withheld == {} and len(claims) == 1
    # A joins the nine makers into one group, maker 0 stays alone: (+10 - 20) / 2 = -5 points
    joined = {f: m if f in unseen else ("alone" if m == "maker 0" else "nine") for f, m in makers.items()}
    _makers(monkeypatch, makers, joined)
    assert build.final_claims(*pages()) == ([], {build.WITHHELD["joined"]: [ROW_A]})
    # a page written before the rule has no mean over A's groups: no claim either
    _makers(monkeypatch, makers)
    every, held_rows, unseen_rows = pages()
    for x in held_rows["a"]["differences"]:
        del x["over_joined"]
    assert build.final_claims(every, held_rows, unseen_rows) == ([], {build.WITHHELD["joined"]: [ROW_A]})


def test_a_file_without_a_maker_stops_the_page(monkeypatch):
    """Round 5: no file is of an "unknown" maker; one that makers.jsonl does not name stops the page."""
    files = {f"f{i}": (9, 10) for i in range(3)}
    m = _numbers_row("a", files, {f: (8, 10) for f in files})
    _makers(monkeypatch, {"f0": "a", "f1": "b"})
    with pytest.raises(SystemExit, match="f2 has no maker in makers.jsonl"):
        build.maker_counts(m, "doctwill", "tika")
    _makers(monkeypatch, dict.fromkeys(files, "a"), {"f0": "a"})
    with pytest.raises(SystemExit, match="f1 has no maker in makers.jsonl"):
        build.differences_json(m, "above")


def test_the_unseen_and_final_pages_say_how_the_unseen_witnesses_were_made_from_their_record():
    for split in ("all", "unseen"):
        note = build.witness_note(split)[0]
        assert "the study's own Poppler, pdftotext 26.08.0" in note and "40 of 40 development PDFs;" in note
        assert "same witness" in note and "no build of DocTwill" in note and "every development copy" in note
        assert "another layout" not in note
        assert (
            "1 XLSM file of 40 has an empty witness: it counts in Files that give text and in no share row, for "
            "every reader, so the XLSM share rows read 39 of 40 files." in note
        )
    assert build.witness_note("held") == [] and build.witness_note("dev") == []
    record = json.loads(build.CHECKS.read_text())
    record["unseen_witnesses"]["pdf"].update(same=31, other=9, largest_token_share=0.005)
    record["unseen_witnesses"]["other_formats"]["xlsm"] = [31, 32]
    record["unseen_witnesses"]["witnesses"].update(pdf={"ok": 38, "empty": 2}, xlsm={"ok": 40})
    note = build.witness_note("all", record)[0]
    assert "31 of 40 development PDFs and another layout for 9, within 0.5% of the tokens" in note
    assert "every development copy" not in note
    assert "2 PDF files of 40 have an empty witness: they count in" in note and "read 38 of 40 files" in note
    assert "XLSM file" not in note


def test_the_final_page_says_that_the_unseen_files_come_from_few_portals():
    rows = [
        {
            "file": f"u{i}",
            "format": "pdf",
            "split": "unseen",
            "maker": f"m{i}",
            "address": [f"domain:p{i % 3}.org"],
        }
        for i in range(40)
    ]
    rows += [{"file": "h0", "format": "pdf", "split": "held", "maker": "x", "address": ["domain:x.org"]}]
    rows += [
        {
            "file": f"d{i}",
            "format": "docx",
            "split": "unseen",
            "maker": f"m{i}",
            "address": [f"domain:d{i}.org"],
        }
        for i in range(20)
    ]
    counts = build.portals(rows)
    assert counts == {"pdf": (40, 3), "docx": (20, 20)}
    line = build.portals_line(counts)
    assert line.startswith(
        "The unseen files name their makers but come from few portals (PDF 40 makers, fetched from 3 domains; DOCX 20 "
        "makers, fetched from 20 domains): "
    )


def test_a_page_that_is_not_final_names_the_floor_on_makers():
    assert (
        "the floor on makers holds: 30 held-out files, 10 makers of the held-out and unseen files together, 10 unseen "
        "files from 5 makers, and where one maker has more than 20% of the files, on the held-out, the unseen or all "
        "files, the mean over makers ahead as well" in build.NOT_FINAL
    )


def test_the_page_names_how_its_makers_were_found_and_refuses_a_page_that_found_them_otherwise(
    tmp_path, monkeypatch
):
    import types

    monkeypatch.setattr(build, "MAKERS_RECORD", {"script": "a" * 64, "makers": "b" * 64})
    path = tmp_path / "claims.json"
    other = {
        "split": "held",
        "identity": {"split": "held", "makers": {"script": "a" * 64, "makers": "c" * 64}},
    }
    path.write_text(json.dumps(other))
    with pytest.raises(SystemExit, match="found the files' makers otherwise than this page"):
        build.page_identity(path, "held", types.SimpleNamespace(doctwill=None, corpus="c", texts="t"))
    shares = {"pdf": 0.43, "docx": 0.58, "pptx": 0.65, "xlsx": 0.41, "xlsm": 0.39}
    assert build.one_maker_line(shares) == (
        "Over a third of the held-out files of each of the five formats come from one maker (PDF 43%, DOCX 58%, "
        "PPTX 65%, XLSX 41%, XLSM 39%), so both means, over files and over makers, stand beside each claim."
    )
    rows = [{"split": "held", "format": "pdf", "maker": x} for x in "aab"] + [
        {"split": "unseen", "format": "pdf", "maker": "c"}
    ]
    assert build.largest_maker(rows) == {"pdf": pytest.approx(2 / 3)}
    assert build.CAD_NO_CLAIM == (
        'CAD (DWG, DXF) has its own block with its numbers; it carries no "better than" sentence, for the reasons '
        "above."
    )


def test_a_lead_that_the_table_shows_as_a_tie_gives_no_claim(monkeypatch):
    files = [f"f{i}" for i in range(200)]
    _makers(monkeypatch, {f: f"group {i % 20}" for i, f in enumerate(files)})

    def row():
        return _numbers_row("a", {f: (99345, 100000) for f in files}, {f: (99255, 100000) for f in files})

    tie = row()
    assert tie.show("doctwill").startswith("**99.3%") and tie.show("tika").startswith("**99.3%")
    assert build.final_claims([tie], {"a": _page_row(row(), "above")}, {"a": _page_row(row(), "every")}) == (
        [],
        {},
    )


def test_a_claim_on_words_not_invented_needs_doctwill_ahead_over_the_files_with_words_on_every_page(
    monkeypatch,
):
    files = [f"f{i:03d}" for i in range(100)]
    _makers(monkeypatch, {f: f"group {i % 20}" for i, f in enumerate(files)})

    def rows(tika_with_words):  # Tika writes words on 40 files and fails the others, which count as 0
        main = build.Measure("precision_docx", "Words not invented: DOCX", "share")  # XLSX is held back
        for engine, per in (
            ("doctwill", {f: 0.95 for f in files}),
            ("tika", {f: tika_with_words if i < 40 else 0.0 for i, f in enumerate(files)}),
        ):
            main.per_file[engine] = per
            main.put(engine, sum(per.values()) / len(per), whole=len(per))
        return main, build.words_only(main, {}, "Words not invented, over the files with words: DOCX")

    def pages(every, held, unseen):
        return (
            list(rows(every)),
            {m.key: _page_row(m, "above") for m in rows(held)},
            {m.key: _page_row(m, "every") for m in rows(unseen)},
        )

    pair = "Words not invented: DOCX (DocTwill against Tika 3.3.1)"
    claims, withheld = build.final_claims(*pages(0.90, 0.90, 0.90))  # ahead over the files with words too
    assert len(claims) == 1 and withheld == {}
    for case in ((0.99, 0.90, 0.90), (0.90, 0.99, 0.90), (0.90, 0.90, 0.99)):  # behind there on one page
        assert build.final_claims(*pages(*case)) == ([], {build.WITHHELD["words"]: [pair]})


def test_the_ledger_of_the_switch_has_no_rows_of_doctwill_and_the_page_takes_it(tmp_path):
    import csv

    identity = build.identity()

    page = identity.Page("dev", {"0a.pdf": "pdf"}, "corpus", "texts", None)
    with open(tmp_path / "full-files.csv", "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=["engine", "file", "state"])
        w.writeheader()
        w.writerows({"engine": e, "file": "0a.pdf", "state": "observable"} for e in build.ENGINES[1:])
    identity.write(tmp_path, "full.py", "dev", ["0a.pdf"], corpus="corpus", rows="full-files.csv")
    _, rows = build.ledger_rows(page, tmp_path)
    assert {r["engine"] for r in rows} == set(build.ENGINES[1:])


def test_an_unseen_page_names_its_own_manifest_and_the_final_page_refuses_one_of_its_own_corpus_or_files(
    tmp_path,
):
    identity = build.identity()
    corpus, copy, unseen = tmp_path / "manifest.jsonl", tmp_path / "copy.jsonl", tmp_path / "unseen.jsonl"
    corpus.write_text('{"file": "0a.pdf", "sha256": "aa"}\n')
    copy.write_text(corpus.read_text())
    unseen.write_text('{"file": "u.pdf", "sha256": "bb"}\n')
    for given in (None, copy):  # the corpus itself, under its own name or another
        with pytest.raises(SystemExit, match="names the unseen set's manifest"):
            build.own_manifest("unseen", given, corpus)
    assert (
        build.own_manifest("unseen", unseen, corpus) == unseen
        and build.own_manifest("all", None, corpus) == corpus
    )
    final = identity.Page("all", {"0a.pdf": "pdf"}, identity.sha256(corpus), "t1", None)

    def unseen_page(manifest, hashes):
        page = identity.Page("unseen", {"u.pdf": "pdf"}, identity.sha256(manifest), "t2", None)
        path = tmp_path / "claims.json"
        path.write_text(
            json.dumps(build.claims_json("unseen", {"u.pdf": "pdf"}, "run", page, [], "", hashes))
        )
        return path

    assert (
        build.page_identity(unseen_page(unseen, ["bb"]), "unseen", final, hashes={"aa"})["split"] == "unseen"
    )
    with pytest.raises(SystemExit, match="made from this page's own corpus"):
        build.page_identity(unseen_page(corpus, ["bb"]), "unseen", final, hashes={"aa"})
    with pytest.raises(SystemExit, match="shares 1 files with this page's corpus"):
        build.page_identity(unseen_page(unseen, ["aa", "bb"]), "unseen", final, hashes={"aa"})


def test_the_page_writes_its_identity_and_the_held_out_page_names_the_same_references_as_the_final_page():
    identity = build.identity()

    def page(split, bank):
        found = identity.Page(split, {"0a.pdf": "pdf"}, "c", "t", None)
        found.references = {"bank": (bank, "folder")}
        return found

    held = build.claims_json("held", {"0a.pdf": "pdf"}, "run", page("held", "h1"), [], "", ["aa"])
    assert held["identity"]["references"] == {"bank": "h1"} and "hashes" not in held["identity"]
    build.same_references(held, page("all", "h1"))
    with pytest.raises(SystemExit, match="other references than this page: bank"):
        build.same_references(held, page("all", "h2"))


def test_a_row_that_the_page_cannot_split_has_no_held_out_twin_and_names_its_own_files(monkeypatch):
    frozen = build.Measure("old_retrieval_x_pdf", "Retrieval by the old rule: PDF", "share", ranked=False)
    frozen.put("doctwill", 0.71, 71, 100)
    frozen.put("tika", 0.64, 64, 100)
    frozen.files = "the frozen study's own questions"
    split = build.Measure("recall_pdf", "Words kept: PDF", "share")
    split.put("doctwill", 0.9, 9, 10)
    split.put("tika", 0.8, 8, 10)
    monkeypatch.setattr(build, "HELD_ROWS", {m.key: m.to_json() for m in (frozen, split)})
    lines = build.table([frozen, split], ["doctwill", "tika"])
    assert lines[2:] == [
        "| Retrieval by the old rule: PDF, the frozen study's own questions | 71.0% (71 / 100) | 64.0% (64 / 100) |",
        "| Words kept: PDF, all files | **90.0% (9 / 10)** | 80.0% (8 / 10) |",
        "| Words kept: PDF, held-out files | 90.0% (9 / 10) | 80.0% (8 / 10) |",
    ]


def test_the_export_refuses_a_reader_whose_first_readings_do_not_read_each_file_of_the_split_once(tmp_path):
    """Docling reads in two kinds of lanes, Office and model (PDF and pictures): one left out of the switch took all of
    its PDFs out of its denominator, with no word. Round 5 of the review (17 December 2026): checked by
    files, not by sums: the first readings of each reader read each file of the split exactly once."""
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    tika = text_run(
        tmp_path / "tika", [(f, "ok", "Total 12") for f in ("a.pdf", "b.png", "c.docx", "d.xlsx")], "tika"
    )
    office = text_run(tmp_path / "office", [("c.docx", "ok", "Total 12"), ("d.xlsx", "ok", "Total 12")])
    model = text_run(tmp_path / "model", [("a.pdf", "ok", "Total 12"), ("b.png", "timeout", None)])
    again = text_run(tmp_path / "again", [("b.png", "ok", "Total 12")], again=[model])
    rivals.export(tmp_path / "out", [tika, office, model, again])
    got = (tmp_path / "out/docling/worker-0.jsonl").read_text().splitlines()
    assert sorted(json.loads(r)["file"] for r in got) == ["a.pdf", "b.png", "c.docx", "d.xlsx"]
    with pytest.raises(
        SystemExit, match="docling read 0 files twice, leave out 2 files of the split and read 0 "
    ):
        rivals.export(tmp_path / "out-1", [tika, office, again])
    with pytest.raises(SystemExit, match="docling read 2 files twice, leave out 0 files"):
        rivals.export(tmp_path / "out-2", [tika, office, model, model])
    # two lanes whose sums are right, but that read one file twice and leave another out
    twice = text_run(tmp_path / "twice", [("c.docx", "ok", "Total 12"), ("a.pdf", "ok", "Total 12")])
    with pytest.raises(SystemExit, match="docling read 1 files twice, leave out 1 files"):
        rivals.export(tmp_path / "out-4", [tika, twice, model])
    # a reader of PDF only reads the PDFs of the split
    pdf = text_run(tmp_path / "pdf", [("a.pdf", "ok", "Total 12")], "pymupdf4llm")
    rivals.export(tmp_path / "out-5", [tika, office, model, pdf])
    assert (tmp_path / "out-5/pymupdf4llm/a.pdf.z").exists()
    # a file of the split that every reader left out
    with (tmp_path / "corpus/manifest.jsonl").open("a") as f:
        f.write(json.dumps({"file": "e.xlsx", "format": "xlsx", "sha256": "f" * 64, "bytes": 1}) + "\n")
    with pytest.raises(SystemExit, match="docling read 0 files twice, leave out 1 files of the split"):
        rivals.export(tmp_path / "out-6", [tika, office, model])
    other = text_run(tmp_path / "other", [("e.pdf", "ok", "Total 12")], corpus="fresh")
    with pytest.raises(SystemExit, match="2 corpora or splits"):
        rivals.export(tmp_path / "out-3", [tika, office, model, other])


def test_the_answers_say_how_the_frozen_grader_is_run():
    """One sentence on the page says why grade_frozen.py exists (decided on 17 December 2026)."""
    assert "run by grade_frozen.py, which checks its hash" in build.QUESTIONS
    assert (build.BASE / "answers/grade_frozen.py").exists()


def test_the_page_names_how_far_the_references_of_the_held_out_files_went_in_their_seeded_order(tmp_path):
    cut = tmp_path / "cut.json"
    cut.write_text(
        json.dumps(
            {
                "order": "w",
                "formats": {"pdf": {"finished": 1200, "files": 1546}, "xlsm": {"finished": 89, "files": 89}},
            }
        )
    )
    note = build.seen_cut_note(cut)
    assert "`w`" in note and "PDF 1,200 of 1,546, XLSM 89 of 89 held-out files" in note


def test_the_export_reads_no_reader_from_run_py_s_files_csv_beside_the_readers_csvs(tmp_path):
    """run.py text writes text/files.csv, every reader's answers together, beside each reader's CSV: the
    development trial of the final scripts found the export taking it for a reader named "files"."""
    rivals = build.by_path("claims_rivals", build.BASE / "claims/rivals.py")
    run = text_run(tmp_path / "run", [("a.pdf", "ok", "Total 12"), ("b.pdf", "ok", "Total 7")], engine="tika")
    (run / "text/files.csv").write_text("engine,file,status\ntika,a.pdf,ok\ntika,b.pdf,ok\n")
    rivals.export(tmp_path / "out", [run])
    assert sorted(p.name for p in (tmp_path / "out").iterdir() if p.is_dir()) == ["tika"]


def test_the_pages_of_the_held_out_files_and_of_all_files_take_the_study_of_text_nobody_sees_on_development_files(
    tmp_path,
):
    """seen_bank.py studies the development files, as its block on every page and CONDITIONS say. The final run builds
    the pages of the held-out files and of all files with it, and they refused its record ("holds the dev files and
    this page the held files"). A record of another split is refused, and every other scorer keeps the rule."""
    identity = build.identity()
    files = {"0a.xlsx": "xlsx", "fb.xlsx": "xlsx"}
    study = tmp_path / "seen-bank"
    identity.write(
        study,
        "seen_bank.py",
        "dev",
        ["0a.xlsx"],
        corpus="corpus",
        texts="texts",
        rows="bank.json",
        checks={"files_whose_count_differs": 0},
    )
    for split in ("dev", "held", "all"):
        build.seen_bank_taken(identity.Page(split, files, "corpus", "texts", None), study)
    other = tmp_path / "seen-bank-held"
    identity.write(
        other, "seen_bank.py", "held", ["fb.xlsx"], corpus="corpus", texts="texts", rows="bank.json"
    )
    with pytest.raises(SystemExit, match="it studies the dev files"):
        build.seen_bank_taken(identity.Page("all", files, "corpus", "texts", None), other)
    differs = tmp_path / "seen-bank-differs"
    identity.write(
        differs,
        "seen_bank.py",
        "dev",
        ["0a.xlsx"],
        corpus="corpus",
        texts="texts",
        rows="bank.json",
        checks={"files_whose_count_differs": 2},
    )
    with pytest.raises(SystemExit, match="counted the table rows of 2 files otherwise"):
        build.seen_bank_taken(identity.Page("held", files, "corpus", "texts", None), differs)
    facts_folder = tmp_path / "facts"
    identity.write(facts_folder, "facts.py", "dev", ["0a.xlsx"], corpus="corpus", texts="texts", rows="x.csv")
    with pytest.raises(SystemExit, match="holds the dev files and this page the held files"):
        identity.Page("held", files, "corpus", "texts", None).take(facts_folder, "facts.py")
