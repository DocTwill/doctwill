"""Workbook inputs and their evidence stay within the documented limits."""

import json
import time
import zipfile

import doctwill
import xlsxwriter
from doctwill._native import count_tokens
from xlsxwriter.utility import xl_col_to_name


def read(path, size=4096):
    (doc,) = doctwill.ingest(path, chunk_size=size)
    assert doc.status in {"ok", "partial"}, doc.warnings
    return doc


def formulas(doc):
    return [p for p in doc.chunks if p["kind"] == "formula"]


def bounded(doc, size):
    for p in doc.chunks:
        assert count_tokens(p["text"]) <= size
        assert count_tokens(p["index_text"]) <= size
        assert count_tokens(json.dumps(dict(p), ensure_ascii=False)) <= max(4096, 8 * size)
        for unit in p.units:
            start, end = unit["excerpt_span"]
            assert start <= unit["span"][0] <= unit["span"][1] <= end
            assert unit["excerpt"][unit["lead"] :] == p["text"][start:end]


def test_a_repeated_large_input_is_cited_with_a_short_preview(tmp_path):
    path = tmp_path / "values.xlsx"
    text = ('早上好"\n' + "word " * 12) * 460
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Notes")
        s.write("A1", text)
        for row in range(3, 20):
            s.write_formula(row, 1, f"=MID($A$1,{row},1)", None, "x")
    doc = read(path, 512)
    items = [i for p in formulas(doc) for f in p["program"]["formulas"] for i in f["inputs"]]
    assert len(items) == 17
    for item in items:
        assert item["range"] == "A1"
        assert len(item.get("value", "")) < 100
    assert all(p["limitations"] and p["program"]["partial"] for p in formulas(doc))
    assert all(text not in str(p["context_nodes"]) for p in formulas(doc))
    bounded(doc, 512)


def test_large_formula_metadata_cannot_overrun_a_short_passage(tmp_path):
    path = tmp_path / "citations.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("数" * 30)
        s.write_row("A1", [str(i) for i in range(75)])
        for r in range(1, 5):
            count = 12 * r
            s.write_formula(r, 0, "=SUM(" + ",".join(f"{xl_col_to_name(i)}1" for i in range(count)) + ")")
        s.write_formula(7, 0, "=A1", None, "鳥" * 9000)
    for size in (64, 512, 1024, 4096):
        doc = read(path, size)
        bounded(doc, size)
        assert any(p["limitations"] for p in formulas(doc))


def test_json_escapes_in_a_cell_count_toward_the_packet_limit(tmp_path):
    path = tmp_path / "escaped.xlsx"
    values = ["a" + ch * 7000 + "b" for ch in ['"', "\\", "\n", "\t", "\x01"]]
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Records")
        s.write_row("A1", ["Name", "Text", "First"], book.add_format({"bold": True}))
        for r, value in enumerate(values, 2):
            s.write_row(r - 1, 0, [f"Line {r}", value])
            s.write_formula(r - 1, 2, f"=LEFT(B{r},1)", None, "a")
    for size in (512, 4096):
        doc = read(path, size)
        bounded(doc, size)
        cells = [c for p in doc.chunks for c in p.get("data", {}).get("cells", [])]
        for r, value in enumerate(values, 2):
            assert "".join(c["value"] for c in cells if c["cell"] == f"B{r}") == value
        assert all(c["value"] == "Text" for c in cells if c["cell"] == "B1")


def test_a_formatted_column_keeps_full_precision_within_the_packet(tmp_path):
    path = tmp_path / "measurements.xlsx"
    value = 0.1234567890123456
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Results")
        rounded = book.add_format({"num_format": "0"})
        s.write_row(0, 0, [f"Trial {i}" for i in range(18)], book.add_format({"bold": True}))
        for row in range(1, 70):
            s.write_row(row, 0, [value] * 18, rounded)
    for size in (512, 4096):
        doc = read(path, size)
        bounded(doc, size)
        cells = [c for p in doc.chunks for c in p.get("data", {}).get("cells", [])]
        assert sum(c.get("shown") == "0" and c["value"] == str(value) for c in cells) == 69 * 18


def test_omitted_inputs_and_names_are_reported(tmp_path):
    path = tmp_path / "lots.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Many")
        s.write_row("A1", [f"Cost {i}" for i in range(100)], book.add_format({"bold": True}))
        s.write_row("A2", list(range(100)))
        s.write_row("A3", list(range(100)))
        s.write_formula("A6", "=" + "+".join(f"SIN({xl_col_to_name(i)}2)^{i}/3" for i in range(100)))
    doc = read(path)
    (p,) = formulas(doc)
    assert p["program"]["partial"]
    assert any("input" in x for x in p["limitations"])
    assert "more" in p["text"]
    bounded(doc, 4096)


def test_cut_chains_are_reported_for_breadth_and_depth(tmp_path):
    path = tmp_path / "chain.xlsx"
    with xlsxwriter.Workbook(path) as book:
        for i in range(9):
            s = book.add_worksheet(f"Data{i}")
            s.write_formula("A1", f"=Data{i - 1}!A1+1" if i else "=2*3")
        s = book.add_worksheet("Top")
        s.write_formula("A1", "=" + "+".join(f"Data{i}!A1" for i in range(8)))
    doc = read(path)
    by_sheet = {p["context"][0]: p for p in formulas(doc)}
    for sheet in ("Data5", "Top"):
        assert by_sheet[sheet]["program"]["partial"]
        assert any("step" in x for x in by_sheet[sheet]["limitations"])
    assert not by_sheet["Data2"]["program"]["partial"]


def augment(path, extra):
    with zipfile.ZipFile(path) as z:
        parts = {name: z.read(name) for name in z.namelist()}
    extra(parts)
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for part, body in parts.items():
            z.writestr(part, body)


def test_many_links_to_a_single_part_do_not_exhaust_the_package_budget(tmp_path):
    path = tmp_path / "references.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Data")
        s.write_formula("A1", "=[101]Values!D2")
        book.add_worksheet("More").write_comment("A1", "Visible note")

    def extra(parts):
        refs = b"<externalReferences>" + b'<externalReference r:id="item"/>' * 101 + b"</externalReferences>"
        parts["xl/workbook.xml"] = parts["xl/workbook.xml"].replace(b"</sheets>", b"</sheets>" + refs)
        rels = "xl/_rels/workbook.xml.rels"
        rt = b"http://schemas.openxmlformats.org/officeDocument/2006/relationships"
        item = b'<Relationship Id="item" Type="' + rt + b'/externalLink" Target="externalLinks/source.xml"/>'
        parts[rels] = parts[rels].replace(b"</Relationships>", item + b"</Relationships>")
        parts["xl/externalLinks/source.xml"] = b"<externalLink/>"
        parts["xl/externalLinks/_rels/source.xml.rels"] = (
            b'<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            + b" " * 1_000_000
            + b'<Relationship Id="x" Type="'
            + rt
            + b'/externalLinkPath" Target="Rates.xlsx" TargetMode="External"/></Relationships>'
        )

    augment(path, extra)
    doc = read(path)
    assert doc.status == "ok"
    assert "Rates.xlsx" in formulas(doc)[0]["text"]
    assert any("Visible note" in p["text"] for p in doc.chunks)


def cost(path):
    times = []
    for _ in range(3):
        start = time.process_time()
        doc = read(path)
        times.append(time.process_time() - start)
        assert formulas(doc)
    return min(times)


def test_hidden_sheets_do_not_multiply_reference_work(tmp_path):
    def make(count):
        path = tmp_path / f"references{count}.xlsx"
        with xlsxwriter.Workbook(path) as book:
            s = book.add_worksheet("Data")
            for r in range(1, count + 1):
                s.write_formula(r, 0, "=" + "+".join([f"Data!B{r}"] * 60) + f"+{r}")

        def extra(parts):
            tabs = b"".join(
                f'<sheet name="Hidden tab {i}" sheetId="{i + 2}" state="hidden" r:id="rId1"/>'.encode()
                for i in range(count * 20)
            )
            parts["xl/workbook.xml"] = parts["xl/workbook.xml"].replace(b"</sheets>", tabs + b"</sheets>")

        augment(path, extra)
        return path

    small = cost(make(24))
    large = cost(make(96))
    assert large < 9 * small


def test_long_runs_of_text_before_formulas_are_not_rescanned(tmp_path):
    def make(n):
        path = tmp_path / f"wide{n}.xlsx"
        with xlsxwriter.Workbook(path) as book:
            s = book.add_worksheet("Form")
            for row in range(5):
                s.write_row(row, 0, ["unit"] * (n * 40) + [5] + ["unit"] * (n * 40))
                for i in range(n):
                    s.write_formula(row, 80 * n + i, f"={100 * row + i}*2", None, 2)
        return path

    small = cost(make(9))
    large = cost(make(36))
    assert large < 9 * small
