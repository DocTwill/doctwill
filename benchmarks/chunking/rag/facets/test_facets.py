"""Adversarial small cases. No conversion engine or model is required."""

import csv
import gzip
import hashlib
import json
import zlib

from benchmarks.chunking.rag.facets.evidence import Match
from benchmarks.chunking.rag.facets.probes import Bank, cross_reference, display_options, sheet_qa
from benchmarks.chunking.rag.facets.run import ENGINES, generate, summary


def check(text, fmt="xlsx", **kwargs):
    return Match({k: [(v, "location")] for k, v in kwargs.items()}).run(text, fmt)


def test_nearby_number_cannot_replace_header_or_row_identity():
    tests = {"row_pair": ("Elm", "409"), "header_row_value": ("Elm", "Cost", "409")}
    text = "| Place | Cost | Staff |\n|:---|---:|---:|\n| Elm | 17 | 409 |\n| Oak |409|17|"
    assert check(text, **tests) == {"row_pair": 1, "header_row_value": 0}
    assert check(text.replace("17 | 409", "17 | 4091"), **tests) == {"row_pair": 0, "header_row_value": 0}
    assert check("| Place | Cost |\n\n| Elm | 409 |", **tests)["header_row_value"] == 0


def test_header_window_is_an_independent_constraint():
    facts = {
        name: ("Elm", "Cost", "409") for name in ("header_row_1024", "header_row_4096", "header_row_value")
    }
    text = "|District|Cost|\n|Oak|" + "x" * 1300 + "|\n|Elm|409|"
    assert check(text, **facts) == {"header_row_1024": 0, "header_row_4096": 1, "header_row_value": 1}


def test_scope_and_original_offset_are_required_separately():
    tests = {"cache_offset": ("sales", "Elm", "2", "409"), "cache_display": ("sales", "Elm", "409")}
    assert check("# Sales\n|Elm| |409|", **tests) == {"cache_offset": 1, "cache_display": 1}
    assert check("# Sales\n|Elm|409|", **tests) == {"cache_offset": 0, "cache_display": 1}
    assert check("# Sales\n|Foo|12|\n# Other\n|Elm| |409|", **tests) == {
        "cache_offset": 0,
        "cache_display": 0,
    }
    assert check("|Elm| |409|", **tests) == {"cache_offset": None, "cache_display": None}


def test_raw_vs_source_formatted_numeric_values():
    options = display_options("2351.086", "#,##0.00")
    assert "2,351.09" in options and "2351.08" not in options
    assert "42.5%" in display_options("0.425", "0.0%")
    assert "123" not in display_options("123.1", "General")
    assert "123" not in display_options("00123", "00000")
    tests = {"row_display": ("Elm", "\x1f".join(options)), "row_pair": ("Elm", "2351.086")}
    assert check("|Elm|2,351.09|", **tests) == {"row_display": 1, "row_pair": 0}
    assert check("|Elm|2351.088|", **tests) == {"row_display": 0, "row_pair": 0}


def test_a_scaled_number_a_negative_without_minus_and_a_colour_or_locale_show_as_the_format_shows_them():
    """Decided on 17 December 2026: the scaled form and a negative under a section without a minus count as shown;
    the stored number and the mixed forms stay."""
    assert {"1,235", "1234567"} <= set(display_options("1234567", "#,##0,"))
    assert "1.2" in display_options("1234567", '#,##0.0,,"M"')
    assert "(1,235)" in display_options("-1234567", "#,##0,;(#,##0,)")
    for unsigned in ("#,##0.00;#,##0.00", "#,##0.00;[Red]#,##0.00", "#,##0.00_);#,##0.00_)"):
        assert {"1,234.50", "-1,234.50", "-1234.5"} <= set(display_options("-1234.5", unsigned))
    for signed in (
        "#,##0.00",
        "#,##0.00;-#,##0.00",
        "#,##0.00;\\-#,##0.00",
        "#,##0.00;[Red]-#,##0.00",
        "#,##0.00;;",
    ):
        assert "1,234.50" not in display_options("-1234.5", signed)
    for coloured in ("[Red]#,##0.00", "[$-409]#,##0.00", "[Color10]#,##0.00"):
        assert "1,234.50" in display_options("1234.5", coloured)
    assert "€1,234.50" in display_options("1234.5", "[$€-407]#,##0.00")
    assert "$1,235" not in display_options("1234.5", "[$-409]#,##0.00")
    assert display_options("0.5", "[h]:mm") == ["0.5"]
    assert display_options("150", "[>100]0.0;0") == ["150"]


def test_a_negative_number_under_a_section_of_its_own_shows_with_that_sections_decimals_scale_per_cent_and_sign():
    """Round 5 of the review (17 December 2026): the section for negatives formats the number itself."""
    options = set(display_options("-1.234", "0.00;0.0"))
    assert (
        "1.2" in options and "1.23" not in options and "-1.23" in options
    )  # the own sign under the first section
    assert "1,235" in display_options("-1234567", "#,##0;#,##0,")
    assert "42.5%" in display_options("-0.425", "0.00;0.0%")
    brackets = set(display_options("-1234.567", "0.00;(0.0)"))
    assert "(1234.6)" in brackets and "(1234.57)" not in brackets
    assert "1,234.50-" in display_options("-1234.5", "#,##0.00;#,##0.00-")
    assert "-1,234.5" in display_options("-1234.5", "#,##0.00;[Red]-#,##0.0")
    assert "(€1,234.50)" in display_options("-1234.5", "[$€-407]#,##0.00;([$€-407]#,##0.00)")


def test_span_channel_and_repeated_value_coverage_are_different():
    tests = {
        "grid_anchor": ("1", "1", "pivot"),
        "covered_rectangle": ("1", "1", "2", "2", "pivot"),
        "explicit_span": ("pivot", "2", "2"),
    }
    html = '<table><tr><td rowspan="2" colspan="2">Pivot</td><td>22</td></tr><tr><td>9</td></tr></table>'
    assert check(html, **tests) == dict.fromkeys(tests, 1)
    pipe = "|Pivot|Pivot|22|\n|---|---|---|\n|Pivot|Pivot|9|"
    assert check(pipe, **tests) == {"grid_anchor": 1, "covered_rectangle": 1, "explicit_span": None}
    assert check(pipe.replace("|Pivot|Pivot|9|", "|Pivot| |9|"), **tests)["covered_rectangle"] == 0


def test_stacked_headers_and_vertical_group_keep_both_levels():
    html = """<table><tr><th>Site</th><th>Desk</th><th colspan="2">Jan</th></tr>
    <tr><th></th><th></th><th>Units</th><th>Rate</th></tr>
    <tr><td rowspan="2">East</td><td>A1</td><td>25</td><td>2</td></tr>
    <tr><td>B2</td><td>37</td><td>3</td></tr></table>"""
    facts = {"stacked_header": ("Jan", "Units", "B2", "37"), "vertical_group": ("East", "B2", "37")}
    assert check(html, **facts) == dict.fromkeys(facts, 1)
    assert check(html.replace(">Units<", ">Qty<"), **facts) == {"stacked_header": 0, "vertical_group": 1}


def test_chart_series_categories_remain_aligned_across_serializations():
    fact = {"chart_triplet": ("Price", "Grape", "2.0")}
    assert check("|Fruit|Price|\n|Grape|2|", **fact)["chart_triplet"] == 1
    assert check("Categories: Plum, Grape\n\nPrice: 1, 2", **fact)["chart_triplet"] == 1
    assert check("Price\tPlum\tGrape\t1\t2", **fact)["chart_triplet"] == 1
    assert check("Price, Plum, Grape, 2, 1", **fact)["chart_triplet"] == 0
    assert check("Categories: Plum, Grape\nOther section\nPrice: 1, 2", **fact)["chart_triplet"] == 0


def test_vertical_tab_serialization_and_delimited_files():
    fact = {"header_row_value": ("Elm", "Cost", "409")}
    assert check("\tCity\n\tCost\n\n\tElm\n\t409", "docx", **fact)["header_row_value"] == 1
    assert check('City,Cost\n"Elm",409', "csv", **fact)["header_row_value"] == 1


def test_only_explicit_internal_links_are_cross_sheet():
    assert cross_reference("'Shop A'!D1 + 'Same'!Q2", "Same")
    assert cross_reference("SUM(Costs!$C:$C)", "Sales")
    assert not cross_reference('IF(TRUE,"Costs!E1",Same!A2)', "Same")
    assert not cross_reference("[Other.xlsx]Costs!A1", "Same")


def test_unobservable_is_distinct_from_an_incorrect_program():
    facts = {"module_procedure": ("Payroll", "Sub", "UpdateTotals")}
    assert check("Totals for payroll: 42", **facts)["module_procedure"] is None
    assert check("Payroll: Sub UpdateTotals()", **facts)["module_procedure"] == 1
    assert check("Elsewhere: Sub UpdateTotals()", **facts)["module_procedure"] == 0


def test_bad_source_join_is_not_admitted():
    bank = Bank()
    sheet_qa(
        bank,
        "row_column",
        "at C5 aligns with “Pine” in A6 and falls below “Area” in C1?",
        "8",
        "sheet | 'Data'!C5",
    )
    assert not bank.limited()


def test_summary_preserves_failures_and_nonapplicability():
    rows = [
        {"facts": 4, "state": s, "matched": v, "ms": ms}
        for s, v, ms in [
            ("observable", 3, 30),
            ("unobservable", "", 20),
            ("empty", "", 15),
            ("error", "", 5),
            ("not_applicable", "", ""),
        ]
    ]
    s = summary(("demo", "1", "pptx", "public", "row_pair"), rows)
    assert (s["matched"], s["missed"], s["errors"], s["empty"], s["unsupported"], s["unobservable"]) == (
        3,
        1,
        4,
        4,
        4,
        4,
    )
    assert s["observable_recall"] == 0.75 and s["end_to_end_recall"] == 0.1875
    assert s["timed_files"] == 4 and s["successful_median_ms"] == 25


def test_overlay_pairs_only_supplied_rows_and_preserves_prior_exports(tmp_path):
    def export(engine, name, base):
        raw = b"|North|1|"
        (base / engine).mkdir(parents=True, exist_ok=True)
        (base / engine / (name + ".z")).write_bytes(zlib.compress(raw))
        return [engine, "1", name, "docx", "original", "ok", "3", hashlib.sha256(raw).hexdigest()]

    def measurements(path, rows):
        with path.open("w") as f:
            w = csv.writer(f)
            w.writerow(["engine", "version", "file", "format", "group", "status", "ms", "output_sha256"])
            w.writerows(rows)

    names = ["a.docx", "b.docx"]
    bank = tmp_path / "bank.gz"
    with gzip.open(bank, "wt") as f:
        for name in names:
            print(
                json.dumps(
                    {
                        "file": name,
                        "format": "docx",
                        "cohort": "public",
                        "group": "original",
                        "qa": 1,
                        "facets": {"row_pair": [[["north", "1"], "body"]]},
                    }
                ),
                file=f,
            )
    measurements(tmp_path / "frozen.csv", [export(e, n, tmp_path / "output") for e in ENGINES for n in names])
    measurements(tmp_path / "change.csv", [export("new", names[1], tmp_path / "overlay")])
    generate(
        tmp_path,
        bank,
        tmp_path / "frozen.csv",
        tmp_path / "out",
        1,
        tmp_path / "overlay",
        tmp_path / "change.csv",
    )
    with gzip.open(tmp_path / "out/files.csv.gz", "rt") as f:
        result = list(csv.DictReader(f))
    assert len(result) == 7 and all(r["file"] == names[1] and r["matched"] == "1" for r in result)


def test_destination_cell_is_not_evidence_of_owner_cell():
    facts = {"cross_sheet_formula": ("Sales", "D4", "Units!D4")}
    assert check("Sales C3 =Units!D4", **facts)["cross_sheet_formula"] == 0
    assert check("Sales D4 =Units!D4", **facts)["cross_sheet_formula"] == 1


def test_exact_sigfig_case_is_distinct_from_display_equivalence():
    opts = display_options("14.252319687719972", "0.00")
    assert "14.25" in opts and "14.25231968772" in [v.rstrip("0") for v in opts] and "14.26" not in opts


def test_ods_vertical_tab_dump_terminates_at_empty_indented_row():
    text = "\tCity\n\tCost\n\t\n\tElm\n\t409\n\t\n\tPine\n\t865"
    assert check(text, "ods", header_row_value=("Elm", "Cost", "409"))["header_row_value"] == 1
    assert check(text, "ods", row_pair=("Elm", "865"))["row_pair"] == 0


def test_paired_mean_and_speed_use_matched_files():
    from benchmarks.chunking.rag.facets.paired import compare

    cases = {"doctwill": {}, "another": {}}
    for n in range(12):
        cases["doctwill"][n] = {"state": "observable", "facts": "4", "matched": "4", "ms": "3"}
        cases["another"][n] = {"state": "observable", "facts": "4", "matched": "3", "ms": "6"}
    item = next(compare(cases, "doctwill", ("docx", "row_pair")))
    assert item["mean_delta_pp"] == item["lower_95_pp"] == item["upper_95_pp"] == 25
    assert item["wins"] == 12 and item["median_other_over_primary_ms"] == 2


def test_a_label_and_its_value_are_also_counted_with_the_markup_of_every_line_taken_out():
    from benchmarks.chunking.rag.facets.evidence import PLAIN, with_plain

    facets = with_plain({"field_binding": [(["Owner", "Jane Roe"], "l1"), (["Room", "B-12"], "l2")]})
    assert facets[PLAIN] == facets["field_binding"]
    marked = "**Owner:** [Jane Roe](mailto:jane@example.org)\n\n<b>Room</b>: *B-12*\n"
    assert Match(facets).run(marked, "pptx") == {"field_binding": 0, PLAIN: 2}
    plain = "Owner: Jane Roe\nRoom: B-12\n"
    assert Match(facets).run(plain, "pptx") == {"field_binding": 2, PLAIN: 2}
    # a word joined by underscores stays one word: only emphasis is taken out
    assert Match(with_plain({"field_binding": [(["Key", "a"], "l")]})).run("Key: a_b\n", "pptx") == {
        "field_binding": 0,
        PLAIN: 0,
    }
    assert with_plain({"row_pair": []}) == {"row_pair": []}


def test_the_facts_of_the_other_readers_are_scored_over_a_split_without_a_recorded_doctwill_and_say_what_from(
    tmp_path,
):
    import importlib.util

    spec = importlib.util.spec_from_file_location("bench_identity_f", "benchmarks/identity.py")
    identity = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(identity)
    raw = b"|North|1|"
    # a development file, a held-out one, and a development file whose probe has no facet (it gets no row)
    names = ["0" + "a" * 63 + ".docx", "f" + "b" * 63 + ".docx", "1" + "c" * 63 + ".docx"]
    rows = []
    for engine in ("tika", "pymupdf4llm"):
        (tmp_path / "output" / engine).mkdir(parents=True)
        for name in names:
            ok = engine == "tika"
            if ok:
                (tmp_path / "output" / engine / (name + ".z")).write_bytes(zlib.compress(raw))
            rows.append(
                [
                    engine,
                    "1",
                    name,
                    "docx",
                    "g",
                    "ok" if ok else "not_applicable",
                    "",
                    hashlib.sha256(raw).hexdigest(),
                ]
            )
            (tmp_path / "output" / engine / "worker-0.jsonl").open("a").write(
                json.dumps({"file": name, "status": "ok" if ok else "not_applicable", "sha": ""}) + "\n"
            )
    with (tmp_path / "ledger.csv").open("w") as f:
        w = csv.writer(f)
        w.writerow(["engine", "version", "file", "format", "group", "status", "ms", "output_sha256"])
        w.writerows(r for r in rows if r[2][0] in "0123")  # full.py --split dev
    bank = tmp_path / "bank.gz"
    with gzip.open(bank, "wt") as f:
        for name in names:
            probe = {"file": name, "format": "docx", "cohort": "public", "group": "g", "qa": 1}
            facets = {} if name[0] == "1" else {"row_pair": [[["north", "1"], "body"]]}
            print(json.dumps({**probe, "facets": facets}), file=f)
    generate(tmp_path, bank, tmp_path / "ledger.csv", tmp_path / "out", 1, split="dev")
    with gzip.open(tmp_path / "out/files.csv.gz", "rt") as f:
        result = list(csv.DictReader(f))
    assert sorted((r["engine"], r["file"][0], r["matched"]) for r in result) == [
        ("pymupdf4llm", "0", ""),
        ("tika", "0", "1"),
    ]
    record = json.loads((tmp_path / "out/identity.json").read_text())
    assert (record["scorer"], record["split"], record["rows"]) == ("facets/run.py", "dev", "files.csv.gz")
    assert record["files"] == identity.digest(names[:1])
    assert record["texts"] == identity.texts(tmp_path / "output")
    assert record["references"] == {"bank": identity.sha256(bank)}


def test_with_the_shown_forms_every_reader_is_scored_on_each_cell_as_shown_or_as_stored(tmp_path):
    raw = b"| Item | Amount |\n|---|---|\n| Steel | 1,234.50 |\n"
    name = "0" + "a" * 63 + ".xlsx"
    (tmp_path / "output" / "tika").mkdir(parents=True)
    (tmp_path / "output" / "tika" / (name + ".z")).write_bytes(zlib.compress(raw))
    with (tmp_path / "ledger.csv").open("w") as f:
        w = csv.writer(f)
        w.writerow(["engine", "version", "file", "format", "group", "status", "ms", "output_sha256"])
        w.writerow(["tika", "1", name, "xlsx", "g", "ok", "", hashlib.sha256(raw).hexdigest()])
    fact = [["steel", "amount", "1234.5"], "xl/worksheets/sheet1.xml | 'S'!B2"]
    bank = tmp_path / "bank.gz"
    with gzip.open(bank, "wt") as f:
        probe = {"file": name, "format": "xlsx", "cohort": "public", "group": "g", "qa": 1}
        print(json.dumps({**probe, "facets": {"header_row_value": [fact]}}), file=f)
    shown = tmp_path / "shown.jsonl.gz"
    with gzip.open(shown, "wt") as f:
        print(json.dumps({"file": name, "forms": [["1234.5", "1234.50", "1,234.50"]]}), file=f)
    generate(tmp_path, bank, tmp_path / "ledger.csv", tmp_path / "out", 1, shown=shown)
    with gzip.open(tmp_path / "out/files.csv.gz", "rt") as f:
        found = {r["facet"]: r["matched"] for r in csv.DictReader(f)}
    assert found == {"header_row_value": "0", "header_row_shown": "1"}
    record = json.loads((tmp_path / "out/identity.json").read_text())
    assert set(record["references"]) == {"bank", "shown forms"}
