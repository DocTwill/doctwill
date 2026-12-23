"""Nothing that a workbook hides leaves through any field: no text, no value, no formula, no name.
One rule holds for XLSX, XLS and ODS."""

import io
import json
import re
import struct
import time
import zipfile
import zlib

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def patched(data, changes):
    """The package `data` with texts of its parts replaced. Each has to be there."""
    out = io.BytesIO()
    with (
        zipfile.ZipFile(io.BytesIO(data)) as source,
        zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as target,
    ):
        for item in source.infolist():
            content = source.read(item)
            for old, new in changes.get(item.filename, ()):
                assert old.encode() in content, (item.filename, old)
                content = content.replace(old.encode(), new.encode())
            target.writestr(item, content)
    return out.getvalue()


def picture():
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    head = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)
    body = zlib.compress(b"\0\xff\0\0")
    return io.BytesIO(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", body) + chunk(b"IEND", b"")
    )


OPTIONS = {"include_formulas": True, "include_workflows": True, "include_table_cells": True}


def loaded(path):
    doc = doctwill.load(path, **OPTIONS)
    return [doc.to_dict(), doc.to_agent(), doc.metadata, doc.warnings, doc.tables, doc.chunks()]


def ingested(path):
    (item,) = doctwill.ingest(path)
    assert item.status in {"ok", "partial"}, item.warnings
    return [
        [dict(packet) for packet in item.chunks],
        [repr(packet.units) for packet in item.chunks],
        [text for text, _ in item.records()],
        [
            record.to_dict() if hasattr(record, "to_dict") else repr(record)
            for record in item.layered_records()
        ],
        item.warnings,
    ]


# All that the readers say about a file, with its texts, fields and indexes.
READERS = {
    "load": loaded,
    "ingest": ingested,
    "rows": lambda f: [(c.text, c.sources) for c in doctwill.iter_spreadsheet_chunks(f)],
}
for mode in ("tables", "physical"):
    READERS["read_agent", mode] = lambda f, mode=mode: list(
        doctwill.read_agent(f, include_workflows=True, sheet_mode=mode).chunks()
    )
    READERS["read_layout", mode] = lambda f, mode=mode: doctwill.read_layout(f, sheet_mode=mode).to_dict()


def everything(path, stops=()):
    """What each reader says. Those that `stops` names may stop instead, and say why."""
    said = {}
    for name, read in READERS.items():
        if path.suffix in {".xls", ".ods"} and "physical" in name or path.suffix == ".ods" and name == "rows":
            continue
        try:
            text = json.dumps(read(path), default=repr, ensure_ascii=False)
            # The digits of a checksum are no one's values.
            said[str(name)] = re.sub(r"\b[0-9a-f]{64}\b", "", text)
        except (doctwill.DocumentError, doctwill.WorkbookError) as error:
            assert name in stops, (name, error)
            said[str(name)] = f"stopped: {error}"
    return said


def leaks(path, secrets):
    said = everything(path)
    return sorted((reader, secret) for reader, text in said.items() for secret in secrets if secret in text)


def test_no_field_tells_what_a_workbook_hides(tmp_path):
    f = tmp_path / "plan.xlsx"
    with writer.Workbook(f) as book:
        plan = book.add_worksheet("Plan")
        none = book.add_format({"num_format": ";;;"})
        own = book.add_format({"hidden": True})
        day = book.add_format({"num_format": "yyyy-mm-dd"})
        plan.write("A1", "Budget of the northern plant")
        plan.write("D1", "secret-title", none)
        plan.write_row("A3", ["Item", "Quantity", "Price", "Closed", "Total", "Thin", "Share"])
        plan.write("H3", "secret-header", none)
        for r in range(3, 13):
            plan.write(r, 0, f"Pump {r}")
            plan.write(r, 1, r)
            plan.write(r, 2, r * 10)
            plan.write(r, 3, 810000 + r)
            plan.write(r, 5, 820000 + r)
            plan.write(r, 7, r * 7)
            plan.write_formula(r, 4, f"=B{r + 1}*C{r + 1}", None, r * r * 10)
            # The share is there for all to see, and how it comes about is not.
            plan.write_formula(r, 6, f"=E{r + 1}*0.830001", own, r * 3)
        plan.set_column("D:D", None, None, {"hidden": True})
        plan.set_column("F:F", None, None, {"hidden": True})
        plan.set_row(5, None, None, {"hidden": True})
        plan.write("A6", "secret-row")
        plan.set_row(7, None, None, {"hidden": True})
        plan.write("A8", "secret-flat")
        # Cells whose format shows nothing, of each kind, and the formulas that use them.
        for r, value in enumerate(["secret-text", 840001, 840002.5, True, -840003]):
            plan.write(r + 15, 0, f"Rate {r}")
            plan.write(r + 15, 1, value, none)
            plan.write_formula(r + 15, 2, f"=B{r + 16}*2", None, r + 0.5)
        # A format can show other words in the place of a value. A dash for zero tells it.
        words = book.add_format({"num_format": '"***";"***";"none";"closed"'})
        for r, value in enumerate([890001, "secret-word", 0]):
            plan.write(r + 30, 0, f"Grade {r}")
            plan.write(r + 30, 1, value, words)
        plan.write_formula("C31", "=B31*1", words, 890002)
        plan.write("A22", "Rate by rule")
        plan.write_formula("B22", '=IF(C17>0,"secret-rule",1)', none, "secret-result")
        plan.write_formula("C22", "=D13+Closed!A1+Deep!A1+F13", None, 5)
        plan.write("A23", "Rate to come")
        plan.write_formula("B23", "=C17*850001", none, "")
        # A merged area shows its first cell only.
        plan.merge_range("A25:C25", "All prices in euro")
        plan.merge_range("A27:C28", "secret-merged", none)
        plan.write("B25", "secret-covered")
        plan.write_formula("C25", "=B4*860001", None, 861)
        plan.write_comment("A6", "secret-note-in-a-hidden-row")
        for name, hide in (("Closed", "hide"), ("Deep", "very_hidden")):
            sheet = book.add_worksheet(name)
            getattr(sheet, hide)()
            sheet.write("A1", f"secret-sheet-{name}")
            sheet.write("A2", 870001, day)
            sheet.write_formula("A3", "=870002*2", None, 870003)
        book.define_name("Closed_rate", "=880001")
        book.define_name("Shown_rate", "=Plan!$B$4")
        chart = book.add_chart({"type": "column"})
        chart.add_series({"categories": "=Plan!$A$4:$A$13", "values": "=Plan!$B$4:$B$13", "name": "Pumps"})
        plan.insert_chart("J3", chart)
        # A picture and a button that the author hid.
        plan.insert_image("J30", "a.png", {"image_data": picture(), "description": "secret-picture"})
        plan.insert_button("J35", {"macro": "SecretMacro", "caption": "secret-button"})
        plan.insert_button("J38", {"macro": "Recalculate", "caption": "Calculate again"})
        plan.protect()
    sheet = "xl/worksheets/sheet1.xml"
    with zipfile.ZipFile(f) as z:
        xml, vml = z.read(sheet).decode(), z.read("xl/drawings/vmlDrawing1.vml").decode()
    row = next(part for part in xml.split("<row ") if part.startswith('r="8"')).split(">")[0]
    button = next(p for p in vml.split("<v:shape ") if "secret-button" in p).split('style="')[1].split('"')[0]
    f.write_bytes(
        patched(
            f.read_bytes(),
            {
                # Excel hides a row without a height and a column without a width, with or without a flag.
                sheet: [
                    (row, 'r="8" spans="1:8" ht="0" customHeight="1"'),
                    (
                        '<col min="6" max="6" width="0" hidden="1" customWidth="1"/>',
                        '<col min="6" max="6" width="0" customWidth="1"/>',
                    ),
                ],
                "xl/workbook.xml": [('name="Closed_rate"', 'name="Closed_rate" hidden="1"')],
                "xl/drawings/drawing1.xml": [('descr="secret-picture"', 'descr="secret-picture" hidden="1"')],
                "xl/drawings/vmlDrawing1.vml": [(button, button + ";visibility:hidden")],
            },
        )
    )
    numbers = ["81000", "82000", "83000", "84000", "85000", "86000", "87000", "88000", "89000", "861"]
    assert leaks(f, ["secret", "Secret", "Closed_rate", "TRUE", *numbers]) == []
    said = everything(f)
    # What shows is there.
    for word in ("Pump 4", "Budget of the northern plant", "All prices in euro", "Rate by rule"):
        assert word in said["load"] and word in said["ingest"]
    assert "Calculate again" in said["ingest"] and "Shown_rate" in said["load"]
    (item,) = doctwill.ingest(f)
    cells = {c["cell"]: c for packet in item.chunks for c in packet.get("data", {}).get("cells", ())}
    assert [cells[a]["value"] for a in ("B31", "B32", "B33", "C31")] == ["***", "closed", "0", "***"]
    # No place either: not among the cells, not among the merged areas.
    assert (
        not {"D1", "H3", "B16", "B17", "B18", "B19", "B20", "B22", "B23", "B25", "C25", "A27"} & cells.keys()
    )
    merged = [area for packet in item.chunks for area in packet.get("data", {}).get("merged", ())]
    assert "A25:C25" in merged and "A27:C28" not in merged
    hidden = doctwill.load(f, include_formulas=True, include_workflows=True).metadata["hidden_content"]
    assert hidden["sheets"] == 2 and hidden["rows"] == 2 and hidden["columns"] == 2
    # Formulas are left out without a word about their cells, and counted.
    assert hidden["formulas"] == 8 and hidden["shapes"] >= 1


def test_a_format_that_leaves_zeros_blank_hides_no_formula(tmp_path):
    f = tmp_path / "template.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Angebot")
        sheet.write_row("A1", ["Posten", "Menge", "Preis", "Summe", "Rest"])
        some = book.add_format({"num_format": "#,##0.00;-#,##0.00;;@"})
        above = book.add_format({"num_format": "0;;0"})
        none = book.add_format({"num_format": ";;;"})
        for r in range(1, 5):
            sheet.write(r, 0, f"Ventil {r}")
            sheet.write_formula(r, 3, f"=B{r + 1}*C{r + 1}", some, 0)
            sheet.write_formula(r, 4, f"=D{r + 1}-F$9", above, -910001)
            sheet.write_formula(r, 5, f"=D{r + 1}*2", none, 0)
    doc = doctwill.load(f, include_formulas=True)
    told = {formula["cell"]: (formula["formula"], formula["cached"]) for formula in doc.metadata["formulas"]}
    assert told["D3"] == ("=B3*C3", "") and told["E3"] == ("=D3-F$9", "")
    assert set(told) == {f"{c}{r}" for c in "DE" for r in range(2, 6)}
    assert doc.metadata["hidden_content"] == {"cells": 12}
    assert not [reader for reader, text in everything(f).items() if "910001" in text]


def test_no_sheet_is_read_when_the_hidden_cells_cannot_be_named(tmp_path, monkeypatch):
    f = tmp_path / "grades.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Noten")
        sheet.write_row("A1", ["Name", "Note", "Bonus"])
        sheet.write("A2", "Ann")
        sheet.write("B2", 910003, book.add_format({"num_format": ";;;"}))
        sheet.write_formula("C2", "=B2*2", None, 5)

    def fail(source):
        raise doctwill.DocumentError("no list")

    monkeypatch.setattr("doctwill._native.unseen", fail)
    for read in (
        doctwill.read_layout,
        doctwill.read_agent,
        lambda f: list(doctwill.iter_spreadsheet_chunks(f)),
    ):
        with pytest.raises(doctwill.DocumentError, match="no list"):
            read(f)
    (item,) = doctwill.ingest(f)
    assert any("Ann" in packet["text"] for packet in item.chunks)
    assert "910003" not in json.dumps([*item.chunks, item.warnings])


TYPED = [name for name in READERS if name not in ("load", "ingest")]


def wages(path):
    """Two sheets. The first one hides two columns, a row and what some cells hold."""
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Löhne")
        none = book.add_format({"num_format": ";;;"})
        sheet.write_row("A1", ["Person", "Level", "Wage", "Grade", "Days"])
        for r in range(1, 9):
            sheet.write_row(r, 0, [f"Person {r}", r, 920000 + r, None, r * 3])
            sheet.write(r, 3, 930000 + r, none)
        sheet.set_column("C:C", None, None, {"hidden": True})
        sheet.set_row(4, None, None, {"hidden": True})
        sheet.write("A5", "secret-person")
        sheet.merge_range("A12:C12", "Wages of the year")
        other = book.add_worksheet("Open")
        other.write_row("A1", ["Town", "People"])
        other.write_row("A2", ["Tainan", 1850000])
    return path.read_bytes()


SHEET = "xl/worksheets/sheet1.xml"
SECRETS = ["92000", "93000", "secret"]


@pytest.mark.parametrize(
    "hides",
    [
        ('<col min="3" max="3"', '<col min="x" max="3"'),
        ('<col min="3" max="3"', '<col min="3" max="C"'),
        ('<col min="3" max="3"', "<col"),
        ('<col min="3" max="3"', '<col min="3" max="2"'),
        ('<col min="3" max="3"', '<col min="3" max="99999"'),
        ('<row r="5"', '<row r="five"'),
        ('<row r="5"', '<row r="0"'),
        ('<row r="5"', '<row r="+5"'),
    ],
)
def test_a_sheet_that_does_not_say_what_it_hides_tells_no_cell(tmp_path, hides):
    f = tmp_path / "wages.xlsx"
    f.write_bytes(patched(wages(f), {SHEET: [hides]}))
    said = everything(f, stops=TYPED)
    assert not [(reader, word) for reader, text in said.items() for word in SECRETS if word in text]
    # The other sheet is read, and the loss is named.
    for reader in ("load", "ingest"):
        assert "Tainan" in said[reader] and "Person 1" not in said[reader]
    doc = doctwill.load(f)
    assert doc.metadata["incomplete"] and doc.metadata["sheet_names"] == ["Löhne", "Open"]
    assert any("Löhne" in warning and "does not say which" in warning for warning in doc.warnings)
    (item,) = doctwill.ingest(f)
    assert item.status == "partial" and any("Löhne" in warning for warning in item.warnings)
    for reader in TYPED:
        assert said[str(reader)].startswith("stopped: ")


def test_very_many_entries_that_hide_all_columns_cost_no_more_than_others(tmp_path):
    """No column stands in two entries of a sound file, but a file of 15 KB has room for 100,000 entries."""
    f = tmp_path / "wages.xlsx"
    whole, took = wages(f), []
    for last in (4, 16384):
        entry = f'<col min="4" max="{last}" width="9" hidden="1"/>'
        f.write_bytes(patched(whole, {SHEET: [("<cols>", "<cols>" + 50_000 * entry)]}))
        start = time.process_time()
        doc = doctwill.load(f)
        took.append(time.process_time() - start)
        assert "Tainan" in doc.content and not [word for word in SECRETS if word in doc.content]
    assert any("Löhne" in warning and "does not say which" in warning for warning in doc.warnings)
    assert took[1] < 4 * took[0]


@pytest.mark.parametrize(
    ("change", "lost", "stops"),
    [
        (('<dimension ref="A1:E12"', '<dimension ref="bogus"'), None, ()),
        (('<dimension ref="A1:E12"', "<dimension"), None, ()),
        (('<mergeCell ref="A12:C12"', '<mergeCell ref="A0:ZZZZZ9"'), "merged area", ()),
        (('<c r="B3"><v>2</v>', '<c r="B3" t="s"><v>99999</v>'), "a cell or formula", TYPED),
        (('<c r="B3"><v>2</v>', '<c r="B3" t="n"><v>two</v>'), "a cell or formula", TYPED),
        (('<c r="B3"><v>2</v>', '<c r="B3" t="?"><v>2</v>'), "a cell or formula", TYPED),
        (('<c r="B3"><v>2</v>', '<c r="3B"><v>2</v>'), "a cell or formula", TYPED),
        (('<row r="3"', '<row r="III"'), None, TYPED),
    ],
)
def test_a_hint_or_a_cell_that_cannot_be_read_costs_no_more(tmp_path, change, lost, stops):
    f = tmp_path / "wages.xlsx"
    whole = wages(f)
    before = doctwill.load(f)
    f.write_bytes(patched(whole, {SHEET: [change]}))
    said = everything(f, stops=stops)
    assert not [(reader, word) for reader, text in said.items() for word in SECRETS if word in text]
    for reader in ("load", "ingest"):
        assert all(f"Person {r}" in said[reader] for r in (1, 2, 3, 5, 8)) and "Tainan" in said[reader]
    doc = doctwill.load(f)
    expected = {
        "a cell or formula": before.content.replace("| Person 2 | 2 |", "| Person 2 |  |"),
        # Without its area, the text stands in the first cell only.
        "merged area": before.content.replace(
            '<table>\n<tr><td colspan="2">Wages of the year</td></tr>\n</table>',
            "| Wages of the year |\n| --- |",
        ),
    }
    assert doc.content == expected.get(lost, before.content)
    assert [w for w in doc.warnings if "Löhne" in w] == ([] if lost is None else doc.warnings)
    assert lost is None or len(doc.warnings) == 1 and lost in doc.warnings[0]
    (item,) = doctwill.ingest(f)
    assert item.status == ("ok" if lost is None else "partial")


def shares(path):
    """A workbook whose first shared text stands on a sheet that only a macro can show."""
    with writer.Workbook(path) as book:
        away = book.add_worksheet("Away")
        shown = book.add_worksheet("Shown")
        none = book.add_format({"num_format": ";;;"})
        money = book.add_format({"num_format": "#,##0.00"})
        away.very_hidden()
        shown.activate()
        shown.set_first_sheet()
        away.write("A1", "secret-first")
        shown.write_row("A1", ["Region", "Sales", "Remark"])
        for r, region in enumerate(("North", "South", "West"), 1):
            shown.write(r, 0, region)
            shown.write(r, 1, 1000 + r, money)
            shown.write(r, 2, f"Remark on {region}", money)
        shown.write("D5", "secret-format", none)
    return path.read_bytes()


@pytest.mark.parametrize("place", ["x", "-1", "+1", "1.0", " ", "", "99999999999999999999999", "<!-- -->1"])
def test_a_shared_text_without_its_place_is_not_the_first_one(tmp_path, place):
    f = tmp_path / "shares.xlsx"
    whole = shares(f)
    assert doctwill.load(f).content.count("Remark on") == 3
    part = "xl/worksheets/sheet2.xml"
    cell = re.search(r'<c r="C3"[^>]*><v>(\d+)</v>', zipfile.ZipFile(f).read(part).decode())
    f.write_bytes(patched(whole, {part: [(cell[0], cell[0].replace(f">{cell[1]}<", f">{place}<"))]}))
    said = everything(f, stops=TYPED)
    assert not [(reader, word) for reader, text in said.items() for word in ("secret-",) if word in text]
    doc = doctwill.load(f)
    if place == "<!-- -->1":
        # Another place, and one that can be read.
        assert "| South | 1,002.00 | Region |" in doc.content and not doc.warnings
        return
    assert "| South | 1,002.00 |  |" in doc.content and "Remark on West" in doc.content
    lost = ["Left out a cell or formula of sheet Shown that cannot be read."]
    assert doc.warnings == (lost if place.strip() else [])


@pytest.mark.parametrize("number", ["1.5e400", "-1e999", "inf", "NaN", "Infinity"])
@pytest.mark.parametrize("kind", ["", ' t="n"'])
def test_what_is_no_number_is_no_value(tmp_path, number, kind):
    f = tmp_path / "shares.xlsx"
    whole = shares(f)
    part = "xl/worksheets/sheet2.xml"
    cell = re.search(r'<c r="B3"( s="\d+")><v>1002</v>', zipfile.ZipFile(f).read(part).decode())
    f.write_bytes(patched(whole, {part: [(cell[0], f'<c r="B3"{cell[1]}{kind}><v>{number}</v>')]}))
    for doc in (doctwill.load(f), *doctwill.ingest(f)):
        text = doc.content if hasattr(doc, "content") else "\n".join(p["text"] for p in doc.chunks)
        assert not re.search(r"\b(inf|nan|infinity|[\d.]*e\d+)\b", text, re.IGNORECASE), text
        assert "1,001.00" in text and "1,003.00" in text and "Remark on South" in text
        assert any("cannot be read" in w for w in doc.warnings)


def test_a_cell_whose_format_cannot_be_read_is_left_out(tmp_path):
    f = tmp_path / "shares.xlsx"
    whole = shares(f)
    part = "xl/worksheets/sheet2.xml"
    cell = re.search(r'<c r="D5" s="\d+" t="s">', zipfile.ZipFile(f).read(part).decode())
    for style in ("x", "", "-1"):
        f.write_bytes(patched(whole, {part: [(cell[0], f'<c r="D5" s="{style}" t="s">')]}))
        said = everything(f, stops=TYPED)
        assert not [reader for reader, text in said.items() if "secret-" in text]
        assert "Remark on West" in said["load"] and "cannot be read" in said["ingest"]


@pytest.mark.parametrize("flag", ["-1", "x", "2"])
def test_a_flag_that_does_not_say_whether_something_shows_hides_it(tmp_path, flag):
    f = tmp_path / "flags.xlsx"
    with writer.Workbook(f) as book:
        sheet, other = book.add_worksheet("Shown"), book.add_worksheet("Other")
        other.hide()
        other.write("A1", "secret-sheet")
        sheet.write_row("A1", ["Region", "Sales", "secret-column"])
        sheet.write_row("A2", ["North", 12, "secret-value"])
        sheet.write_row("A3", ["secret-row", 13, "secret-more"])
        sheet.write_row("A4", ["South", 14, "secret-last"])
        sheet.set_row(2, None, None, {"hidden": True})
        sheet.set_column(2, 2, 9, None, {"hidden": True})
        sheet.insert_image("F2", "secret.png", {"image_data": picture(), "description": "secret-picture"})
    whole = f.read_bytes()
    broken = {
        "xl/worksheets/sheet1.xml": [('hidden="1"', f'hidden="{flag}"')],
        "xl/workbook.xml": [('state="hidden"', f'state="{flag}"')],
        "xl/drawings/drawing1.xml": [("<xdr:cNvPr ", f'<xdr:cNvPr hidden="{flag}" ')],
    }
    f.write_bytes(patched(whole, broken))
    said = everything(f)
    assert not [
        (reader, word) for reader, text in said.items() for word in ("secret-", "Other") if word in text
    ]
    doc = doctwill.load(f)
    assert "| North | 12 |\n| South | 14 |" in doc.content and doc.metadata["incomplete"]
    assert doc.metadata["hidden_content"] == {"sheets": 1, "rows": 1, "columns": 1}
    assert any("Left out a sheet" in w for w in doc.warnings)
    assert any("Left out rows or columns of sheet Shown" in w for w in doc.warnings)
    book = doctwill.read_workbook(f)
    assert [sheet.state for sheet in book.sheets] == ["visible", "hidden"]
    assert book.sheets[0].hidden_rows == (3,) and book.sheets[0].hidden_columns == ("C",)
    # What says clearly that it shows is told.
    shown = {
        part: [(old, old.replace(old.split('"')[1], word))]
        for part, word in (("xl/worksheets/sheet1.xml", "false"), ("xl/workbook.xml", "show"))
        for old, _ in broken[part]
    }
    f.write_bytes(patched(whole, shown))
    doc = doctwill.load(f)
    assert all(f"secret-{word}" in doc.content for word in ("sheet", "column", "row", "last"))


def test_rows_that_php_wrote_without_a_flag_value_show(tmp_path):
    """PHP_XLSXWriter 0.36 to 0.38 writes PHP's false as an empty text: hidden="", but "1" for a hidden row."""
    f = tmp_path / "results.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Results")
        for at, row in enumerate(
            [["Rank", "Runner"], [1, "Anna Berg"], [2, "secret-runner"], [3, "Cem Demir"]]
        ):
            sheet.set_row(at, 19)
            sheet.write_row(at, 0, row)
    part = "xl/worksheets/sheet1.xml"
    rows = re.findall(r"<row [^>]*>", zipfile.ZipFile(f).read(part).decode())
    said = 'collapsed="" customFormat="false" customHeight="1" hidden="{}" ht="19" outlineLevel="0"'
    changes = [
        (row, f'<row {said.format("1" if at == 2 else "")} r="{at + 1}">') for at, row in enumerate(rows)
    ]
    f.write_bytes(patched(f.read_bytes(), {part: changes}))
    doc = doctwill.load(f)
    assert "| Rank | Runner |" in doc.content
    assert "| 1 | Anna Berg |\n| 3 | Cem Demir |" in doc.content
    assert not doc.warnings and "incomplete" not in doc.metadata
    assert doc.metadata["hidden_content"] == {"rows": 1}
    assert not [reader for reader, text in everything(f).items() if "secret-" in text]
    assert doctwill.read_workbook(f).sheets[0].hidden_rows == (3,)


def test_an_empty_state_of_a_sheet_and_an_empty_flag_of_a_column_hide_nothing(tmp_path):
    """Excel 16 shows both. A word that is no state or flag still hides."""
    f = tmp_path / "plan.xlsx"
    with writer.Workbook(f) as book:
        for name in ("First", "Second", "Third"):
            sheet = book.add_worksheet(name)
            sheet.write_row("A1", [f"left of {name}", f"right of {name}"])
            sheet.set_column(1, 1, 30)
        sheet.hide()
    whole = f.read_bytes()
    main = zipfile.ZipFile(f).read("xl/workbook.xml").decode()
    (second,) = re.findall(r'<sheet name="Second"', main)
    (column,) = re.findall(r"<col [^>]*/>", zipfile.ZipFile(f).read("xl/worksheets/sheet1.xml").decode())
    for word, shows in (("", True), ("gone", False)):
        changes = {
            "xl/workbook.xml": [(second, f'{second} state="{word}"')],
            "xl/worksheets/sheet1.xml": [(column, column.replace("<col ", f'<col hidden="{word}" '))],
        }
        f.write_bytes(patched(whole, changes))
        doc = doctwill.load(f)
        assert ("left of Second" in doc.content) == shows == ("right of First" in doc.content), word
        assert "left of First" in doc.content and "Third" not in doc.content
        lost = [w for w in doc.warnings if w.startswith("Left out")]
        assert len(lost) == (0 if shows else 2) and ("incomplete" in doc.metadata) != shows, doc.warnings
        hidden = doc.metadata["hidden_content"]
        assert hidden == ({"sheets": 1} if shows else {"sheets": 2, "columns": 1})


@pytest.mark.parametrize("ending", ["xlsx", "xls"])
@pytest.mark.parametrize("formula", [False, True])
def test_a_column_without_an_entry_hides_where_the_usual_width_is_none(
    tmp_path, monkeypatch, ending, formula
):
    """Excel gives such a column the usual width of the sheet, and a column without a width does not show."""
    names = ["Person", "Town", "LEAK-first", "Level", "LEAK-last"]
    rows = [names, *([f"Person {r}", f"Town {r}", f"LEAK{r}", f"SEEN{r}", 920000 + r] for r in range(1, 6))]
    f = tmp_path / f"people.{ending}"

    def save(width):
        if ending == "xlsx":
            with writer.Workbook(f) as book:
                sheet = book.add_worksheet("People")
                sheet.set_column(0, 1, 12)
                sheet.set_column(3, 3, 12)
                for at, row in enumerate(rows):
                    sheet.write_row(at, 0, row)
                if formula:
                    sheet.write_formula("A9", "=1+1", None, 2)
            usual = [("<sheetFormatPr ", f'<sheetFormatPr defaultColWidth="{width}" ')]
            f.write_bytes(patched(f.read_bytes(), {"xl/worksheets/sheet1.xml": usual}))
            return
        xlwt = pytest.importorskip("xlwt")
        book = xlwt.Workbook()
        sheet = book.add_sheet("People")
        for c in (0, 1, 3):
            sheet.col(c).width = 3000
        for at, row in enumerate(rows):
            for c, value in enumerate(row):
                sheet.write(at, c, value)
        if formula:
            sheet.write(8, 0, xlwt.Formula("1+1"))
        # STANDARDWIDTH stands behind the cells, before the end of the sheet.
        whole = xlwt.Worksheet.get_biff_data
        with monkeypatch.context() as patch:
            usual = struct.pack("<HHH", 0x99, 2, width)
            patch.setattr(xlwt.Worksheet, "get_biff_data", lambda s: whole(s)[:-4] + usual + whole(s)[-4:])
            book.save(str(f))

    save(0)
    assert leaks(f, ["LEAK", "92000"]) == []
    said = everything(f)
    for reader in ("load", "ingest", "rows"):
        assert "Town 5" in said[reader] and "SEEN5" in said[reader], reader
    assert doctwill.load(f).metadata["hidden_content"] == {"columns": 2}
    if not (ending == "xls" and formula):
        assert doctwill.read_workbook(f).sheets[0].hidden_columns == ("C", "E")
    # Any other width shows.
    save(9)
    assert "LEAK5" in doctwill.load(f).content and "hidden_content" not in doctwill.load(f).metadata


def test_places_count_from_behind_a_byte_order_mark(tmp_path):
    f = tmp_path / "wages.xlsx"
    changes = [
        ("<?xml", "\ufeff<?xml"),
        ('<dimension ref="A1:E12"', '<dimension ref="A:E"'),
        ('<c r="B3"><v>2</v>', '<c r="B3" t="s"><v>99999</v>'),
    ]
    f.write_bytes(patched(wages(f), {SHEET: changes}))
    doc = doctwill.load(f)
    assert "| Person 2 |  |  | 6 |" in doc.content and "| Person 8 | 8 |  | 24 |" in doc.content
    # One cell is lost. The area without rows was only a hint, and a note says so.
    assert [w for w in doc.warnings if "dimension hint" not in w] == [
        "Left out a cell or formula of sheet Löhne that cannot be read."
    ]


def test_old_workbooks_hide_the_same(tmp_path):
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    sheet = book.add_sheet("Löhne", cell_overwrite_ok=True)
    none, words = (xlwt.easyxf(num_format_str=code) for code in (";;;", '"***";"***";"none";"closed"'))
    for c, name in enumerate(["Person", "Level", "Wage", "Grade", "Rank", "Days"]):
        sheet.write(0, c, name)
    for r in range(1, 9):
        for c, value in enumerate([f"Person {r}", r, 920000 + r]):
            sheet.write(r, c, value)
        sheet.write(r, 3, 930000 + r, none)
        sheet.write(r, 4, 940000 + r, words)
        sheet.write(r, 5, r * 3)
    sheet.col(2).hidden = True
    sheet.row(4).hidden = True
    sheet.write(10, 0, "secret-remark", none)
    sheet.write(10, 1, "secret-rank", words)
    # A merged area shows its first cell only.
    sheet.merge(12, 12, 0, 2)
    for c, text in enumerate(["Wages of the year", "secret-covered"]):
        sheet.write(12, c, text)
    back = book.add_sheet("Back")
    back.write(0, 0, "secret-sheet")
    back.visibility = 1
    f = tmp_path / "wages.xls"
    book.save(str(f))
    said = everything(f)
    assert not [
        (reader, word) for reader, text in said.items() for word in [*SECRETS, "94000"] if word in text
    ]
    for reader, text in said.items():
        assert "Person 3" in text and "Wages of the year" in text, reader
    assert "***" in said["load"] and "***" in said["ingest"]


@pytest.mark.parametrize(("ending", "formula"), [("xlsx", False), ("xls", False), ("xls", True)])
def test_general_for_texts_shows_them_and_nothing_or_other_words_hide_them(tmp_path, ending, formula):
    codes = {
        "SEEN1": "0;-0;0;General",
        "SEEN2": "#,##0;[Red]-#,##0;0;[Blue]General",
        "SEEN3": "0;-0;0;@",
        "SEEN4": "0;-0;0",
        "LEAK1": "0;-0;0;",
        "LEAK2": ";;;",
        "LEAK3": '0;-0;0;"closed"',
        "LEAK4": "General;-General;General;",
    }
    f = tmp_path / f"texts.{ending}"
    if ending == "xlsx":
        with writer.Workbook(f) as book:
            sheet = book.add_worksheet("Texts")
            for r, (word, code) in enumerate(codes.items()):
                sheet.write(r, 0, f"Item {r}")
                sheet.write(r, 1, word, book.add_format({"num_format": code}))
    else:
        xlwt = pytest.importorskip("xlwt")
        book = xlwt.Workbook()
        sheet = book.add_sheet("Texts")
        for r, (word, code) in enumerate(codes.items()):
            sheet.write(r, 0, f"Item {r}")
            sheet.write(r, 1, word, xlwt.easyxf(num_format_str=code))
        if formula:
            book.add_sheet("Sums").write(0, 0, xlwt.Formula("1+1"))
        book.save(str(f))
    said = everything(f)
    assert not [reader for reader, text in said.items() if "LEAK" in text]
    for reader in ("load", "ingest", "rows"):
        assert [word for word in codes if word in said[reader]] == ["SEEN1", "SEEN2", "SEEN3", "SEEN4"]


def test_a_converted_workbook_hides_the_same(tmp_path, monkeypatch):
    """Old workbooks with formulas are written as new ones first. What that gives is asked the same."""
    from doctwill.workbook import reader

    data = wages(tmp_path / "converted.xlsx")
    monkeypatch.setattr(reader, "_read_biff", lambda *_: None)
    monkeypatch.setattr(reader, "_packaged", lambda *_: (io.BytesIO(data), ()))
    f = tmp_path / "wages.xls"
    f.write_bytes(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" + bytes(600))
    text = READERS["rows"](f)
    assert "Person 3" in str(text)
    assert not [word for word in SECRETS if word in str(text)]


def test_formulas_hide_on_protected_sheets_only(tmp_path):
    for protect in (False, True):
        f = tmp_path / f"{protect}.xlsx"
        with writer.Workbook(f) as book:
            sheet = book.add_worksheet("Rates")
            sheet.write_row("A1", ["Item", "Cost", "Price"])
            own = book.add_format({"hidden": True})
            for r in range(1, 6):
                sheet.write_row(r, 0, [f"Pump {r}", r * 10])
                sheet.write_formula(r, 2, f"=B{r + 1}*1.75", own, r * 17.5)
            if protect:
                sheet.protect()
        (item,) = doctwill.ingest(f)
        said = json.dumps([dict(packet) for packet in item.chunks])
        assert "17.5" in said and ("1.75" in said) is not protect
        doc = doctwill.load(f, include_formulas=True)
        assert len(doc.metadata["formulas"]) == (0 if protect else 5)
        assert doc.metadata.get("hidden_content") == ({"formulas": 5} if protect else None)


# ---------------------------------------------------------------- legacy workbooks


def legacy(path, *, flat=False, formula=False):
    """A workbook of the old format with a secret in each kind of hiding. One with a formula takes another way
    through the reader of typed tables."""
    xlwt = pytest.importorskip("xlwt")
    book = xlwt.Workbook()
    plan = book.add_sheet("Ablesung", cell_overwrite_ok=True)
    none, words, note, dash, share = (
        xlwt.easyxf(num_format_str=code)
        for code in (";;;", '"***";"***";"none";"closed"', '"see note 1"', '0;-0;"-"', "0.0%")
    )
    for c, name in enumerate(
        ["Zähler", "Stand", "Leer", "Maske", "Notiz", "Schmal", "Weg", "Rest", "Anteil"]
    ):
        plan.write(2, c, name)
    for r in range(3, 13):
        plan.write(r, 0, f"Haus {r}")
        plan.write(r, 1, r * 10)
        plan.write(r, 2, 810000 + r, none)
        plan.write(r, 3, 820000 + r, words)
        plan.write(r, 4, 830000 + r, note)
        plan.write(r, 5, 840000 + r)
        plan.write(r, 6, 850000 + r)
        plan.write(r, 7, 0, dash)
        plan.write(r, 8, r / 1000, share)
    plan.col(5).width = 0
    plan.col(6).hidden = True
    plan.write(5, 0, "secret-row")
    plan.row(5).hidden = True
    plan.write(14, 0, "Bemerkung")
    plan.write(14, 1, "secret-text", none)
    plan.write(15, 0, "Stufe")
    plan.write(15, 1, "secret-word", words)
    plan.write(16, 0, "Freigabe")
    plan.write(16, 1, True, none)
    plan.write_merge(18, 19, 0, 2, "Alle Werte in kWh")
    plan.write(18, 1, "secret-covered")
    plan.write(19, 2, 860001)
    if flat:
        # No program writes a row of height zero. LibreOffice takes it for the usual height.
        plan.row(4).height = 0
        plan.row(4).height_mismatch = True
    closed = book.add_sheet("Zu")
    closed.write(0, 0, "secret-sheet")
    closed.visibility = 1
    if formula:
        book.add_sheet("Rechnung").write(0, 0, xlwt.Formula("1+1"))
    book.save(str(path))


@pytest.mark.parametrize("formula", [False, True])
def test_no_field_tells_what_a_legacy_workbook_hides(tmp_path, formula):
    f = tmp_path / "ablesung.xls"
    legacy(f, formula=formula)
    secrets = ["secret", "81000", "82000", "83000", "84000", "85000", "86000", "81001", "82001", "TRUE"]
    assert leaks(f, secrets) == []
    said = everything(f)
    for reader in ("load", "ingest", "rows"):
        for word in ("Haus 4", "Haus 12", "Bemerkung", "Stufe"):
            assert word in said[reader], (reader, word)
    assert "Alle Werte in kWh" in said["load"] and "Alle Werte in kWh" in said["ingest"]
    doc = doctwill.load(f, include_table_cells=True)
    # 10 rows, of which one is hidden, with an empty cell each. A text, a truth value, and two below a merge.
    assert doc.metadata["hidden_content"] == {"sheets": 1, "rows": 1, "columns": 2, "cells": 13}
    cells = {c["text"]: c.get("value") for table in doc.tables for c in table["cells"]}
    assert cells["***"] is None and cells["see note 1"] is None and cells["closed"] is None
    assert cells["-"] == "0" and cells["1.2%"] == "0.012"
    assert not [name for table in doc.tables for name in table["headers"] if "secret" in name]
    assert [w for w in doc.warnings if "behind" in w] == [
        "Omitted 2 stored values behind worksheet merges on sheet Ablesung."
    ]


def test_a_row_without_a_height_shows_in_a_legacy_workbook(tmp_path):
    f = tmp_path / "flach.xls"
    legacy(f, flat=True)
    said = everything(f)
    assert all("Haus 4" in said[reader] for reader in ("load", "ingest", "rows"))


# ---------------------------------------------------------------- OpenDocument


ODF = " ".join(
    f'xmlns:{prefix}="urn:oasis:names:tc:opendocument:xmlns:{name}:1.0"'
    for prefix, name in [
        ("office", "office"),
        ("style", "style"),
        ("text", "text"),
        ("table", "table"),
        ("number", "datastyle"),
    ]
)


def opened(path, rows, *, styles="", common="", columns="", table="", more=""):
    """An OpenDocument spreadsheet with these parts of its XML."""
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("mimetype", "application/vnd.oasis.opendocument.spreadsheet")
        z.writestr(
            "content.xml",
            f"<office:document-content {ODF}><office:automatic-styles>{styles}</office:automatic-styles>"
            f'<office:body><office:spreadsheet><table:table table:name="Relevé" {table}>{columns}{rows}'
            f"</table:table>{more}</office:spreadsheet></office:body></office:document-content>",
        )
        z.writestr(
            "styles.xml",
            f"<office:document-styles {ODF}><office:styles>{common}</office:styles></office:document-styles>",
        )


def field(value, style="", text=None, tag="table-cell", more=""):
    """A cell. `text` is what the file says that it shows, and False where it says nothing."""
    style = f'table:style-name="{style}"' if style else ""
    if isinstance(value, str):
        kind = f'office:value-type="string" office:string-value="{value}"'
    else:
        kind = f'office:value-type="float" office:value="{value}"'
    shown = value if text is None else text
    inside = "" if shown is False else f"<text:p>{shown}</text:p>"
    return f"<table:{tag} {style} {kind} {more}>{inside}</table:{tag}>"


def line(*cells, more=""):
    return f"<table:table-row {more}>{''.join(cells)}</table:table-row>"


def pattern(name, *sections, text=None):
    """A number format as LibreOffice writes it: a style for each section, chosen by a condition."""
    parts, maps = [], []
    for i, (condition, shows) in enumerate(sections):
        parts.append(f'<number:number-style style:name="{name}P{i}">{shows}</number:number-style>')
        maps.append(f'<style:map style:condition="{condition}" style:apply-style-name="{name}P{i}"/>')
    tag = "number-style" if text is None else "text-style"
    last = text if text is not None else '<number:number number:min-integer-digits="1"/>'
    own = f'<number:{tag} style:name="{name}">{last}{"".join(maps)}</number:{tag}>'
    return "".join(parts) + own


def cell_style(name, data="", protect=""):
    data = f'style:data-style-name="{data}"' if data else ""
    inside = f'<style:table-cell-properties style:cell-protect="{protect}"/>' if protect else ""
    return f'<style:style style:name="{name}" style:family="table-cell" {data}>{inside}</style:style>'


WORDS = "<number:text>{}</number:text>".format
PATTERNS = (
    pattern(
        "N1",
        ("value()&gt;0", WORDS("")),
        ("value()&lt;0", WORDS("")),
        ("value()=0", WORDS("")),
        text=WORDS(""),
    )
    + pattern("N2", ("value()&gt;0", WORDS("***")), ("value()&lt;0", WORDS("***")), text=WORDS("clos"))
    + f'<number:number-style style:name="N3">{WORDS("voir note 1")}</number:number-style>'
    + pattern("N4", ("value()=0", WORDS("-")))
)


@pytest.mark.parametrize("shared", [False, True])
def test_no_field_tells_what_an_opendocument_sheet_hides(tmp_path, shared):
    f = tmp_path / "releve.ods"
    own = (
        cell_style("none", "N1")
        + cell_style("stars", "N2")
        + cell_style("note", "N3")
        + cell_style("dash", "N4")
        + cell_style("secret", protect="hidden-and-protected")
        + cell_style("formula", protect="protected formula-hidden")
        + '<style:style style:name="gone" style:family="table">'
        '<style:table-properties table:display="false"/></style:style>'
    )
    names = ["Compteur", "Vide", "Masque", "Note", "Rien", "Secret", "Caché", "Tiret", "Calcul"]
    rows = [line(field("Relevé du nord")), line(), line(*map(field, names))]
    for r in range(3, 13):
        cells = [
            field(f"Maison {r}" if r != 5 else "secret-row"),
            field(810000 + r, "none", text=""),
            field(820000 + r, "stars", text="***"),
            field(830000 + r, "note", text="voir note 1"),
            # Files can leave the text of a cell to the reader.
            field(840000 + r, ["none", "stars", "note"][r % 3], text=False),
            field(850000 + r, "secret"),
            field(860000 + r),
            field(0, "dash", text="-"),
            field(r * 7, "formula", more='table:formula="of:=870001*[.A1]"'),
        ]
        rows.append(line(*cells, more='table:visibility="collapse"' if r == 5 else ""))
    rows += [
        line(),
        line(field("Remarque"), field("secret-text", "none", text="")),
        line(field("Niveau"), field("secret-word", "stars", text="clos")),
        line(field("Avis"), field("secret-mute", "none", text=False), field("secret-all", "secret")),
        line(),
        line(
            field("Toutes les valeurs en kWh", more='table:number-columns-spanned="3"'),
            field("secret-covered", tag="covered-table-cell"),
            field(880001, tag="covered-table-cell"),
        ),
    ]
    columns = (
        '<table:table-column table:number-columns-repeated="6"/><table:table-column table:visibility="collapse"/>'
        '<table:table-column table:number-columns-repeated="2"/>'
    )
    opened(
        f,
        "".join(rows),
        styles="" if shared else own + PATTERNS,
        common=own.replace('"gone"', '"other"') + PATTERNS if shared else "",
        columns=columns,
        table='table:protected="true"',
        more=f'<table:table table:name="Fermé" table:display="false">{line(field("secret-sheet"))}</table:table>',
    )
    numbers = ["81000", "82000", "83000", "84000", "85000", "86000", "87000", "88000"]
    numbers += [n[:4] + "1" for n in numbers]
    assert leaks(f, ["secret", *numbers]) == []
    said = everything(f)
    for word in ("Maison 4", "Maison 12", "Toutes les valeurs en kWh", "voir note 1", "***", "Niveau", "84"):
        assert word in said["load"] and word in said["ingest"], word
    doc = doctwill.load(f, include_table_cells=True)
    # Nine rows show. Three cells in each hide their value, and five more below.
    assert doc.metadata["hidden_content"] == {"sheets": 1, "rows": 1, "columns": 1, "cells": 9 * 3 + 5}
    cells = {c["text"]: c.get("value") for table in doc.tables for c in table["cells"]}
    assert cells["***"] is None and cells["voir note 1"] is None and cells["clos"] is None
    assert cells["-"] == "0"
    assert [w for w in doc.warnings if "behind" in w] == [
        "Omitted 2 stored values behind worksheet merges on sheet Relevé."
    ]


def test_cells_hide_everything_on_protected_opendocument_sheets_only(tmp_path):
    styles = (
        cell_style("all", protect="hidden-and-protected")
        + cell_style("formula", protect="formula-hidden")
        + '<style:style style:name="heir" style:family="table-cell" style:parent-style-name="all"/>'
    )
    rows = line(field("Pompe"), field("Débit")) + "".join(
        line(field(f"P{r}"), field(4000 + r, ["all", "formula", "heir"][r % 3])) for r in range(6)
    )
    for protected in ("true", "false"):
        f = tmp_path / f"{protected}.ods"
        opened(f, rows, styles=styles, table=f'table:protected="{protected}"')
        doc = doctwill.load(f)
        shown = [n for n in range(6) if f"{4000 + n}" in doc.content]
        assert shown == ([1, 4] if protected == "true" else [0, 1, 2, 3, 4, 5])
        hidden = doc.metadata.get("hidden_content")
        assert hidden == ({"cells": 4} if protected == "true" else None)


def test_a_cell_without_a_text_shows_its_value_where_the_format_does(tmp_path):
    f = tmp_path / "sans.ods"
    sizes = pattern("N5", ("value()&gt;=1000", WORDS("grand")), ("value()&lt;0", "<number:number/>"))
    styles = (
        cell_style("size", "N5") + cell_style("lost", "N99") + PATTERNS + sizes + cell_style("text", "N3")
    )
    rows = line(field("Article"), field("Taille")) + "".join(
        line(field(f"A{i}"), field(value, style, text=False))
        for i, (value, style) in enumerate(
            [(1234, "size"), (999, "size"), (-5, "size"), (71, "lost"), (72, ""), ("tel quel", "text")]
        )
    )
    opened(f, rows, styles=styles)
    doc = doctwill.load(f)
    assert "1234" not in doc.content and doc.metadata["hidden_content"] == {"cells": 1}
    for shown in ("999", "-5", "71", "72", "tel quel"):
        assert shown in doc.content


def test_values_beside_the_text_come_from_formats_that_show_them(tmp_path):
    f = tmp_path / "valeurs.ods"
    day = '<number:date-style style:name="D1"><number:month number:style="long"/></number:date-style>'
    mute = f'<number:date-style style:name="D2">{WORDS("2e trimestre")}</number:date-style>'
    styles = (
        PATTERNS
        + cell_style("note", "N3")
        + day
        + mute
        + cell_style("month", "D1")
        + cell_style("quarter", "D2")
    )
    date = 'office:value-type="date" office:date-value="2031-05-17"'
    rows = line(field("Article"), field("Part"), field("Note"), field("Mois"), field("Trimestre")) + "".join(
        line(
            field(f"A{r}"),
            field(0.12345 + r, text=f"{100 * r + 12.3:.1f} %"),
            field(45670 + r, "note", text="voir note 1"),
            f'<table:table-cell table:style-name="month" {date}><text:p>mai</text:p></table:table-cell>',
            f'<table:table-cell table:style-name="quarter" {date}><text:p>2e trimestre</text:p></table:table-cell>',
        )
        for r in range(3)
    )
    opened(f, rows, styles=styles)
    (table,) = doctwill.load(f, include_table_cells=True).tables
    values = {(c["row"], c["column"]): c.get("value") for c in table["cells"] if c["row"] == 2}
    assert values == {(2, 1): None, (2, 2): "0.12345", (2, 3): None, (2, 4): "2031-05-17", (2, 5): None}
