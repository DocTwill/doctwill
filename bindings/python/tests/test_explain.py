"""A short reading and a note for the information the selected output omits."""

import io
import json
import warnings

import doctwill
import pytest
from test_macro_passages import control, macro_book, project, vml


def workshop():
    code = """Sub Finish()
RecordCount
End Sub
Sub RecordCount()
Worksheets("Plan").Range("C6").Value = 18
End Sub"""
    lines = ['<row r="1"><c r="A1" t="str"><v>Hours</v></c><c r="B1" t="str"><v>Minutes</v></c></row>']
    for r in range(2, 6):
        lines.append(
            f'<row r="{r}"><c r="A{r}"><v>{r}</v></c><c r="B{r}"><f>A{r}*60</f><v>{r * 60}</v></c></row>'
        )
    return macro_book(
        project(code), rows="".join(lines), controls=vml(control("Button", "Record", macro="[0]!Finish"))
    )


def test_load_and_convert_note_only_the_omitted_inventories(tmp_path):
    path = tmp_path / "shifts.xlsm"
    path.write_bytes(workshop())
    with pytest.warns(doctwill.DocumentWarning, match="2 macros.*4 cells.*--explain") as found:
        doc = doctwill.load(path)
    assert len(found) == 1 and not doc.warnings
    assert not ({"workflows", "formulas"} & doc.metadata.keys())
    with pytest.warns(doctwill.DocumentWarning, match="2 macros.*4 cells.*--explain") as found:
        assert doctwill.convert(path) == doc.content
    assert len(found) == 1 and not issubclass(found[0].category, doctwill.IncompleteWarning)
    with pytest.warns(doctwill.DocumentWarning, match="2 macros") as found:
        doctwill.load_bytes(path.name, path.read_bytes(), include_formulas=True)
    assert "4 cells" not in str(found[0].message)
    with pytest.warns(doctwill.DocumentWarning, match="4 cells") as found:
        doctwill.load(path, include_workflows=True)
    assert "2 macros" not in str(found[0].message)
    with pytest.warns(doctwill.DocumentWarning, match="2 macros") as found:
        doctwill.convert(path, to="xml")
    assert "4 cells" not in str(found[0].message)
    with warnings.catch_warnings():
        warnings.simplefilter("error", doctwill.DocumentWarning)
        full = doctwill.load(path, include_formulas=True, include_workflows=True)
        data = json.loads(doctwill.convert(path, to="json"))
        assert len(data["metadata"]["formulas"]) == len(full.metadata["formulas"]) == 4
    (item,) = doctwill.convert_all([path])
    assert item.status == "ok" and len(item.warnings) == 1 and "2 macros" in item.warnings[0]


def test_workbook_explanation_cites_each_passage_once(tmp_path):
    p = tmp_path / "shifts.xlsm"
    p.write_bytes(workshop())
    chunks = doctwill.convert(p, to="chunks")
    with warnings.catch_warnings():
        warnings.simplefilter("error", doctwill.DocumentWarning)
        text = doctwill.convert(p, to="explain")
        with p.open("rb") as f:
            assert doctwill.convert(f, to="explain") == text
    assert isinstance(text, str) and "RecordCount" in text and "A2*60" in text
    assert "Sub Finish()" not in text and "index_text" not in text
    for c in chunks:
        assert text.count(c["cite"] + "\n" + c["text"]) == 1
    assert len(text.encode()) <= 1.3 * sum(len(c["text"].encode()) for c in chunks)
    raw = doctwill.convert(io.BytesIO(workshop()), to="explain")
    assert "RecordCount" in raw and "A2*60" in raw


def test_hidden_and_plain_cells_do_not_trigger_advice(tmp_path):
    import xlsxwriter

    p = tmp_path / "plain.xlsx"
    with xlsxwriter.Workbook(p) as book:
        sheet = book.add_worksheet("Plan")
        sheet.write_row("A1", ["Part", "Value"])
        sheet.write_row("A2", ["Wheel", 5])
        sheet.write_formula("D2", "=12345+3")
        sheet.set_column("D:D", None, None, {"hidden": True})
        sheet.write_formula("A4", "=99999+1")
        sheet.set_row(3, None, None, {"hidden": True})
        secret = book.add_worksheet("Secret")
        secret.hide()
        secret.write_formula("B2", "=750001+1")
    with warnings.catch_warnings():
        warnings.simplefilter("error", doctwill.DocumentWarning)
        assert doctwill.load(p).content == doctwill.convert(p)
        text = doctwill.convert(p, to="explain")
    assert "Wheel" in text and not any(s in text for s in ("Secret", "12345", "99999", "750001"))


def test_explanation_does_not_relax_limits_or_disclose_macro_source(tmp_path):
    p = tmp_path / "small.xlsm"
    p.write_bytes(workshop())
    with pytest.warns(doctwill.IncompleteWarning):
        partial = doctwill.convert(p, to="explain", limits={"max_output_bytes": 600})
    assert len(partial.encode()) <= 600
    # The body alone fits. Its citation does not.
    with pytest.raises(doctwill.LimitError):
        doctwill.convert(b"z" * 100, to="explain", limits={"max_output_bytes": 100})
    with pytest.raises(ValueError):
        doctwill.convert(p, to="explain", include_macro_source=True)
    with pytest.raises(ValueError, match="one file"):
        list(doctwill.convert_all([p], to="explain"))


def test_a_visible_query_is_counted_and_its_description_can_be_read(tmp_path):
    import xlsxwriter
    from test_workbook_queries import _mashup_xml, _patch_xlsx

    p = tmp_path / "tasks.xlsx"
    with xlsxwriter.Workbook(tmp_path / "empty.xlsx") as book:
        book.add_worksheet("Plan").write("A1", "Jobs")
    m = "section Section1;\nshared OpenJobs = let Hours = 8 in Hours;"
    _patch_xlsx(tmp_path / "empty.xlsx", p, {"customXml/item1.xml": _mashup_xml(m)})
    with pytest.warns(doctwill.DocumentWarning, match="1 query.*--explain"):
        doctwill.convert(p)
    assert "OpenJobs" in doctwill.convert(p, to="explain")


def test_a_cached_read_keeps_advice_out_of_document_json(tmp_path):
    path = tmp_path / "form.xlsm"
    path.write_bytes(workshop())
    cache = tmp_path / "cache"
    for _ in range(2):
        with pytest.warns(doctwill.DocumentWarning, match="2 macros.*4 cells") as notes:
            loaded = doctwill.load(path, cache_dir=cache)
        assert len(notes) == 1
        assert "--explain" not in loaded.render("json")
        assert not loaded.warnings


def test_disclosure_counts_respect_sheet_protection(tmp_path):
    import xlsxwriter

    p = tmp_path / "ledger.xlsx"
    with xlsxwriter.Workbook(p) as b:
        s = b.add_worksheet("Run")
        s.write_formula("A1", "=5*275", None, 1375)
        s.write_formula("B1", "=68221+1", b.add_format({"hidden": True}), 68222)
        s.protect()
    with pytest.warns(doctwill.DocumentWarning, match="formula in 1 cell"):
        doctwill.load(p)
    msg = doctwill.convert(p, to="explain")
    assert "5*275" in msg and "68221" not in msg


def test_explain_skips_a_query_that_only_reads_a_hidden_sheet(tmp_path):
    import xlsxwriter
    from test_workbook_queries import _mashup_xml, _patch_xlsx

    p = tmp_path / "jobs.xlsx"
    with xlsxwriter.Workbook(tmp_path / "source.xlsx") as book:
        book.add_worksheet("Schedule").write("A1", "Job")
        hidden = book.add_worksheet("Internal")
        hidden.hide()
        hidden.write("A1", "Unpublished field")
    code = 'section Section1;\nshared Local = 12;\nshared Omitted = Excel.Workbook(File.Contents("z.xlsx")){[Item="Internal"]}[Data];'
    _patch_xlsx(tmp_path / "source.xlsx", p, {"customXml/item1.xml": _mashup_xml(code)})
    with pytest.warns(doctwill.DocumentWarning, match="1 query"):
        doctwill.load(p)
    text = doctwill.convert(p, to="explain")
    assert "Local" in text
    assert "Omitted" not in text and "Unpublished field" not in text


def test_a_sparse_legacy_sheet_needs_no_column_of_empty_cells_in_every_passage(tmp_path):
    import xlwt

    path = tmp_path / "samples.xls"
    b = xlwt.Workbook()
    s = b.add_sheet("Readings")
    s.write(0, 0, "Device")
    for col in range(1, 181):
        s.write(0, col, f"Instrument {col}")
    for row in range(1, 141):
        s.write(row, 0, f"Sensor {row}")
        s.write(row, 1 + (17 * row) % 180, 10000 + row)
    b.save(str(path))
    data = doctwill.convert(path, to="explain")
    (doc,) = doctwill.ingest(path)
    assert all(str(10000 + row) in data for row in range(1, 141))
    assert len(data.encode()) <= 1.3 * sum(len(c["text"].encode()) for c in doc.chunks)


def test_a_short_citation_already_in_the_passage_is_not_repeated(tmp_path):
    import xlsxwriter

    path = tmp_path / "a_very_long_filename_for_a_short_sheet.xlsx"
    with xlsxwriter.Workbook(path) as book:
        book.add_worksheet("Machine readings").write_row("A1", ["Red", 1])
    (doc,) = doctwill.ingest(path)
    assert len(doc.chunks) == 1
    body = doc.chunks[0]["text"]
    text = doctwill.convert(path, to="explain")
    assert body in text and text.count("Machine readings") == 1
    assert len(text.encode()) <= 1.3 * len(body.encode())
    with pytest.warns(doctwill.DocumentWarning, match="line 1"):
        assert doctwill.convert(b"sample", to="explain") == "sample"


def test_long_workbook_passages_use_the_same_boundaries_as_the_index(tmp_path):
    import xlsxwriter

    file = tmp_path / "shifts.xlsx"
    with xlsxwriter.Workbook(file) as book:
        for name in ["North", "South", "West"]:
            s = book.add_worksheet(name)
            s.write_row("A1", ["Station", "Days", "Hours", "Total"])
            for r in range(1, 331):
                s.write_row(r, 0, [f"Unit {r}", r % 7, 8])
                s.write_formula(r, 3, f"=B{r + 1}*C{r + 1}", None, (r % 7) * 8)
    chunks = doctwill.convert(file, to="chunks")
    assert len(chunks) > 8
    text = doctwill.convert(file, to="explain")
    expected = "\n\n".join(c["cite"] + "\n" + c["text"] for c in chunks)
    assert text == expected
    assert len(text.encode()) <= 1.3 * sum(len(c["text"].encode()) for c in chunks)


@pytest.mark.parametrize("position", ["above", "below", "continued"])
def test_a_caption_beside_prose_belongs_to_the_table_only_once(position):
    from test_table_titles import CAPTION, docx

    prose = "The depot measured hourly demand over the entire year including weekends."
    title = "Table 9"
    detail = "Monthly totals"
    table = [["Region", "Deliveries"], ["North", "7281"]]
    caption = [(title, CAPTION), detail] if position == "continued" else [(title + " " + detail, CAPTION)]
    parts = [prose, table, *caption] if position == "below" else [prose, *caption, table]
    _, data = docx(*parts)
    text = doctwill.convert(data, to="explain")
    for part in (title, detail, prose, "7281"):
        assert text.count(part) == 1
    assert text.index(prose) < text.index("7281")


@pytest.mark.parametrize("position", ["above", "below"])
@pytest.mark.parametrize("kind", ["md", "html"])
def test_the_place_of_a_table_reaches_from_its_first_line_to_its_last(tmp_path, kind, position):
    """A caption below the table opens the passage, so its place comes before those of the rows."""
    prose = "The pumps of the north hall were measured in spring and again in autumn. " * 5
    rows = [("Pump", "Flow", "Place"), *((f"P-{i}", str(300 + i), f"hall {i % 4}") for i in range(1, 12))]
    if kind == "md":
        lines = ["| " + " | ".join(row) + " |" for row in rows]
        lines.insert(1, "|---|---|---|")
        parts, between = ["\n".join(lines), "Table 1. Flow of the pumps"], "\n\n"
        # Two lines of prose, then the table in 13 lines, the caption and the blank line between them.
        place = "lines 3-17"
    else:
        cells = "".join("<tr>" + "".join(f"<td>{cell}</td>" for cell in row) + "</tr>" for row in rows)
        parts, between = [f"<table>{cells}</table>", "<p>Table 1. Flow of the pumps</p>"], ""
        prose = f"<p>{prose}</p>"
        # A table is one item here, and each of its rows counts for the number of the next.
        place = "items 2-14" if position == "below" else "items 2-3"
    parts = parts if position == "below" else parts[::-1]
    path = tmp_path / f"pumps.{kind}"
    path.write_text(between.join([prose, *parts, prose]), encoding="utf-8")
    text = doctwill.convert(path, to="explain")
    cites = [line for line in text.splitlines() if line.startswith("pumps.")]
    assert cites[1] == f"pumps.{kind}, {place}"
    assert text.count("Table 1. Flow of the pumps") == 1


@pytest.mark.parametrize("margins", [("header",), ("footer",), ("header", "footer")])
def test_the_header_or_footer_of_a_page_does_not_name_the_place_of_its_text(tmp_path, margins):
    """They are read with the paragraphs of their section, before the first or behind the last."""
    from test_word_margins import docx, p, sect

    words = "The pumps of the north hall were measured in spring and again in autumn. " * 3
    refs = [(kind, "default", kind[0] + "1") for kind in margins]
    parts = {kind[0] + "1": (kind, p(f"The {kind} of the plant")) for kind in margins}
    path = docx(tmp_path / "pumps.docx", p(words) * 4 + sect(*refs, last=True), parts)
    lines = doctwill.convert(path, to="explain").splitlines()
    assert [line for line in lines if line.startswith("pumps.docx")] == ["pumps.docx, items 1-4"]
    for kind in margins:
        assert lines.count(f"The {kind} of the plant") == 1


def test_the_note_of_a_drawing_has_no_codes_of_its_format(tmp_path):
    """Its record holds the words with their codes and as the drawing shows them."""
    ezdxf = pytest.importorskip("ezdxf")
    drawing, path = ezdxf.new(), tmp_path / "plant.dxf"
    model = drawing.modelspace()
    model.add_mtext("{\\LNOTES:}\\P1. Test every line at full pressure", dxfattribs={"layer": "NOTE"})
    model.add_text("Pump room", dxfattribs={"layer": "NOTE"})
    drawing.saveas(path)
    text = doctwill.convert(path, to="explain")
    assert "shown=NOTES:\n1. Test every line at full pressure" in text
    assert "\\P" not in text and "\\L" not in text
    # A record with one form of its text keeps it.
    assert "text=Pump room" in text


def test_the_same_text_at_two_source_positions_is_not_a_duplicate():
    from test_table_titles import CAPTION, docx

    words = "The temperature was measured in the same room before and after each stage."
    _, data = docx(words, ("Table 5: Readings", CAPTION), [["Day", "Max"], ["Monday", "35"]], words)
    text = doctwill.convert(data, to="explain")
    assert text.count(words) == 2 and text.count("Table 5: Readings") == 1


def charge_sheet(path, *, entries=None, hidden=(), first=1, offset=0, merged_title=False, merged_label=False):
    """A filled table followed by calculations without row labels."""
    import xlsxwriter
    from xlsxwriter.utility import xl_col_to_name

    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Loads")
        if merged_title:
            sheet.merge_range(first - 2, offset, first - 2, offset + 4, "Route charges")
        x, y, z = (xl_col_to_name(offset + i) for i in (1, 2, 3))
        sheet.write_row(first - 1, offset, ["Stop", "Units", "Minutes", "Extra", "Delivery fee"])
        if merged_label:
            sheet.merge_range(first, offset, first + 1, offset, "Twin stops")
        for number in range(first + 1, first + 9):
            if merged_label and number <= first + 2:
                sheet.write_row(number - 1, offset + 1, [number, 8, 4])
            else:
                sheet.write_row(number - 1, offset, [f"Stop {number}", number, 8, 4])
            sheet.write_formula(
                number - 1, offset + 4, f"={x}{number}*{y}{number}+{z}{number}", None, number * 8 + 4
            )
        if entries is None:
            entries = [0] * 15
        for number, fee in enumerate(entries, first + 9):
            if fee is None:
                continue
            sheet.write_formula(number - 1, offset + 4, f"={x}{number}*{y}{number}+{z}{number}", None, fee)
            if number in hidden:
                sheet.set_row(number - 1, None, None, {"hidden": True})


def calculation_sheet(path, *, start=1, total=5, title="Tariffs", single=False):
    """A set of distinct, disjoint formula ranges in a single table."""
    import xlsxwriter
    from xlsxwriter.utility import xl_col_to_name

    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet(title)
        headers = [f"{label} {i + 1}" for i in range(total) for label in ("Boxes", "Rate")]
        sheet.write_row(start - 1, 0, headers)
        for number in range(start + 1, start + 7):
            for j in range(total):
                sheet.write(number - 1, 2 * j, number)
                if single and j == 1 and number > start + 1:
                    sheet.write(number - 1, 2 * j + 1, number + 20)
                    continue
                x = xl_col_to_name(2 * j)
                sheet.write_formula(number - 1, 2 * j + 1, f"={x}{number}+{j + 3}", None, number + j + 3)


def test_explain_compacts_consecutive_visible_rows_only_in_the_short_reading(tmp_path):
    path = tmp_path / "deliveries.xlsx"
    charge_sheet(path)
    text = doctwill.convert(path, to="explain")
    assert text.splitlines().count("rows 10-24: Delivery fee: 0") == 1
    assert text.count("Delivery fee: 0") == 1
    assert "Stop 9" in text
    chunks = doctwill.convert(path, to="chunks")
    (item,) = doctwill.ingest(path)
    for packets in [chunks, item.chunks]:
        body = "\n".join(packet["text"] for packet in packets)
        assert body.splitlines().count("Delivery fee: 0") == 15
        assert "rows 10-24:" not in body


def test_explain_numbers_individual_unlabelled_rows_in_a_shifted_table(tmp_path):
    path = tmp_path / "shifted.xlsx"
    charge_sheet(path, first=20, offset=2, entries=[6, 9, 1, 1, 1, 5])
    text = doctwill.convert(path, to="explain")
    assert "row 29: Delivery fee: 6" in text
    assert "row 30: Delivery fee: 9" in text
    assert "rows 31-33: Delivery fee: 1" in text
    assert "row 34: Delivery fee: 5" in text
    assert "row 28: Stop 28" not in text


def test_explain_breaks_a_run_at_empty_and_hidden_rows(tmp_path):
    path = tmp_path / "gaps.xlsx"
    charge_sheet(path, entries=[0, 0, 0, None, 0, 0, 0, 971234, 0, 0, 0], hidden=[17])
    text = doctwill.convert(path, to="explain")
    assert "971234" not in text
    # The blank row starts a separate one-column block without a header.
    assert "rows 10-12: Delivery fee: 0" in text
    assert "rows 14-16: 0" in text and "rows 18-20: 0" in text
    assert "rows 10-20" not in text and "rows 14-20" not in text


@pytest.mark.parametrize(
    ("settings", "location"),
    [
        ({}, "Tariffs, B2:B7,D2:D7,F2:F7,H2:H7,J2:J7"),
        ({"single": True}, "Tariffs, B2:B7,D2,F2:F7,H2:H7,J2:J7"),
        ({"total": 16}, "Tariffs, B2:AF7"),
        ({"title": "Quarterly tariffs", "start": 10003}, "Quarterly tariffs, B10004:J10009"),
        (
            {"title": "分區運價表", "total": 12},
            "分區運價表, B2:B7,D2:D7,F2:F7,H2:H7,J2:J7,L2:L7,N2:N7,P2:P7,R2:R7,T2:T7,V2:V7,X2:X7",
        ),
    ],
)
def test_explain_keeps_every_formula_location_or_uses_its_enclosing_range(tmp_path, settings, location):
    path = tmp_path / "fees.xlsx"
    calculation_sheet(path, **settings)
    text = doctwill.convert(path, to="explain")
    assert location + "\n" in text
    assert len(location) <= 80 and not any(line.endswith("…") for line in text.splitlines())


def test_explain_a_merged_title_does_not_hide_the_row_numbers_below_it(tmp_path):
    path = tmp_path / "routes.xlsx"
    charge_sheet(path, first=2, merged_title=True)
    text = doctwill.convert(path, to="explain")
    assert "Route charges" in text
    assert text.splitlines().count("rows 11-25: Delivery fee: 0") == 1


def test_explain_a_merged_first_column_is_an_inherited_label(tmp_path):
    import xlsxwriter

    path = tmp_path / "centres.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Routes")
        s.write_row("A1", ["Region", "Position", "Stops"])
        s.merge_range("A2:A4", "North")
        for row in range(2, 5):
            s.write_row(row - 1, 1, [f"Site {row}", 10 + row])
    text = doctwill.convert(path, to="explain")
    assert all(f"Site {row}" in text for row in range(2, 5))
    assert "row 3:" not in text and "row 4:" not in text


def test_explain_a_merged_label_stops_before_the_unlabelled_rows(tmp_path):
    path = tmp_path / "shared.xlsx"
    charge_sheet(path, entries=[8, 8, 8, 9], merged_label=True)
    text = doctwill.convert(path, to="explain")
    assert "Twin stops" in text and "row 3:" not in text
    assert "rows 10-12: Delivery fee: 8" in text and "row 13: Delivery fee: 9" in text


def test_explain_repeated_full_rows_stop_at_a_changed_value(tmp_path):
    import xlsxwriter

    path = tmp_path / "stops.xlsx"
    with xlsxwriter.Workbook(path) as book:
        s = book.add_worksheet("Service")
        s.write_row("A1", ["Name", "Stops"])
        for row, visits in enumerate([8, 8, 14, 8], 1):
            s.write_row(row, 0, ["South", visits])
    text = doctwill.convert(path, to="explain")
    assert "rows 2-3: South: 8" in text
    assert "South: 14" in text and text.count("South: 8") == 2
    assert "rows 2-5:" not in text
