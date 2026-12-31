"""Rows of a worksheet share passages, and each value keeps its sheet, title, column name and address."""

import json
import re

import doctwill
import pytest
from doctwill._native import count_tokens

writer = pytest.importorskip("xlsxwriter")


def rows(doc):
    return [p for p in doc.chunks if p["kind"] == "row"]


def orders(path, count=300):
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet("Orders")
        money = book.add_format({"num_format": "#,##0.00"})
        share = book.add_format({"num_format": "0.0%"})
        day = book.add_format({"num_format": "yyyy-mm-dd"})
        bold = book.add_format({"bold": True})
        sheet.write("A1", "Orders of the northern plant", bold)
        sheet.write_row("A3", ["Article", "Supplier", "Price", "Discount", "Ordered"], bold)
        for i in range(count):
            sheet.write(i + 3, 0, f"Valve type {i}")
            sheet.write(i + 3, 1, f"Maker {i % 7}")
            sheet.write(i + 3, 2, 1000 + i / 4, money)
            sheet.write(i + 3, 3, 0.125, share)
            sheet.write(i + 3, 4, 45000 + i, day)


def test_rows_share_passages_and_stay_bound(tmp_path):
    f = tmp_path / "orders.xlsx"
    orders(f)
    (doc,) = doctwill.ingest(f)
    found = rows(doc)
    assert doc.status == "ok" and 1 < len(found) < 8
    for packet in found:
        first, names = packet["text"].splitlines()[:2]
        # Sheet, place and title, then the column names, in every passage.
        assert first.startswith("Orders!A") and first.endswith("› Orders of the northern plant")
        assert names == "Article | Supplier | Price | Discount | Ordered"
    lines = [line for p in found for line in p["text"].splitlines() if line.startswith("Valve")]
    assert len(lines) == 300 and lines[9] == "Valve type 9 | Maker 2 | 1,002.25 | 12.5% | 2023-03-24"
    cells = {c["cell"]: c for p in found for c in p["data"]["cells"]}
    # The packet has the stored value, and the shown one where that differs.
    assert cells["C13"] == {"cell": "C13", "value": "1002.25", "shown": "1,002.25", "field": "Price"}
    assert cells["D13"]["value"] == "0.125" and cells["D13"]["shown"] == "12.5%"
    assert (
        cells["A303"]["value"] == "Valve type 299" and cells["A1"]["value"] == "Orders of the northern plant"
    )
    places = [p["evidence"][0]["range"] for p in found]
    assert places[0].startswith("A4:E") and places[-1].endswith("E303")


def test_units_cover_a_passage_and_repeat_its_names(tmp_path):
    f = tmp_path / "orders.xlsx"
    orders(f)
    (doc,) = doctwill.ingest(f)
    packet = rows(doc)[0]
    units = packet.units
    assert len(units) > 2
    known = {e["id"] for e in packet["evidence"]}
    end = 0
    for unit in units:
        start, stop = unit["span"]
        assert start <= end + 1 < stop and set(unit["source_ids"]) <= known
        end = stop
        assert count_tokens(unit["text"]) <= 384
        assert unit["text"].startswith("Orders") and "Article | Supplier | Price" in unit["text"]
        # Words and dates are what to search for. The amounts are in the passage.
        for line in unit["text"].splitlines()[2:]:
            name, maker, day = line.split(" | ")
            (row,) = [
                r for r in packet["text"][start:stop].splitlines() if r.startswith(f"{name} | {maker} | ")
            ]
            assert row.endswith(f" | 12.5% | {day}")
    assert end == len(packet["text"])
    # A hit on a later unit gives the sheet and the column names that its index text repeats, then its rows.
    first = units[0]["excerpt_span"]
    assert units[0]["lead"] == 0 and first[0] == 0 and units[0]["excerpt"] == packet["text"][: first[1]]
    for unit in units[1:]:
        names = "\n".join(unit["text"].split("\n")[:2])
        start, stop = unit["excerpt_span"]
        assert start <= unit["span"][0] <= unit["span"][1] <= stop
        assert unit["excerpt"] == f"{names}\n{packet['text'][start:stop]}" and unit["lead"] == len(names) + 1
    (record,) = [r for r in doc.layered_records() if r["chunk_id"] == packet["id"]]
    assert [x["text"] for x in record["layers"] if x["kind"] == "detail"] == [u["text"] for u in units]


@pytest.mark.parametrize("size", [64, 384, 4096])
def test_limits_hold_for_wide_rows_and_long_texts(tmp_path, size):
    f = tmp_path / "wide.xlsx"
    remark = "The pump was opened and cleaned. " * 400
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Survey")
        sheet.write_row(
            0, 0, ["Station", *(f"Reading {i} of the spring survey" for i in range(120)), "Remark"]
        )
        for r in range(1, 6):
            sheet.write_row(
                r, 0, [f"S-{r}", *(r * 1000 + i for i in range(120)), remark if r == 3 else "none"]
            )
    (doc,) = doctwill.ingest(f, chunk_size=size)
    for text, packet in doc.records():
        assert 0 < count_tokens(text) <= size and count_tokens(packet["text"]) <= size
        encoded = json.dumps(packet, ensure_ascii=False, separators=(",", ":"))
        assert count_tokens(encoded) <= max(4096, 8 * size)
        assert packet["kind"] != "row" or all(count_tokens(u["text"]) <= min(384, size) for u in packet.units)
    whole = "".join("".join(p["text"].split()) for p in rows(doc))
    assert whole.count("Thepumpwasopenedandcleaned.") == 400
    cells = [c for p in rows(doc) for c in p["data"]["cells"]]
    assert {c["cell"] for c in cells} >= {"A1", "B2", "DQ6", "DR4"}
    if size == 4096:
        # Nobody can count a hundred columns, so each value has its name.
        assert "Station: S-2 | Reading 0 of the spring survey: 2000 | Reading 1" in whole_text(doc)


def test_index_text_has_names_and_dates_and_no_amounts(tmp_path):
    f = tmp_path / "ledger.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Grundbuch")
        day = book.add_format({"num_format": "dd.mm.yyyy"})
        mass = book.add_format({"num_format": '0.0 "kg"'})
        names = ["Posten", "Konto", "Jahr", "Tag", "Masse", "Betrag", "Menge", "Fehler"]
        sheet.write_row("A1", names, book.add_format({"bold": True}))
        for r in range(1, 9):
            sheet.write_row(r, 0, [f"Ventil {r}", 400100 + r, 2010 + r])
            sheet.write(r, 3, 45000 + r, day)
            sheet.write(r, 4, r + 0.5, mass)
            sheet.write_row(r, 5, [r * 1234.5, 10**r])
            sheet.write_formula(r, 7, "=1/0", None, "#DIV/0!")
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    line = next(line for line in packet["index_text"].splitlines() if line.startswith("Ventil 4"))
    assert line == "Ventil 4 | 2014 | 19.03.2023 | 4.5 kg"
    # The number of an account looks like an amount. A search by keywords finds it in the text.
    for number in ("400104", "4938"):
        assert number in packet["text"] and number not in packet["index_text"]


@pytest.mark.parametrize("kind", ["xlsx", "xlsm"])
@pytest.mark.parametrize("format_code", ["yyyymmdd", "ddmmyyyy", "yyyy-mm-dd"])
def test_compact_worksheet_dates_distinguish_otherwise_identical_books(tmp_path, kind, format_code):
    from datetime import datetime
    from io import BytesIO

    from test_macro_passages import project

    def dispatch(year, amount):
        path = tmp_path / f"dispatch.{kind}"
        with writer.Workbook(path) as book:
            if kind == "xlsm":
                book.add_vba_project(BytesIO(project("Sub Show()\r\nEnd Sub")), is_stream=True)
            sheet = book.add_worksheet("Dispatch")
            day = book.add_format({"num_format": format_code})
            elapsed = book.add_format({"num_format": "[s]"})
            names = ["Stop", "Carrier", "Shipped", "Charge", "Elapsed"]
            sheet.write_row("A1", names, book.add_format({"bold": True}))
            for r in range(1, 81):
                sheet.write_row(r, 0, [f"Depot {r}", "North Freight"])
                sheet.write_datetime(r, 2, datetime(year, 11, 23), day)
                sheet.write_number(r, 3, amount)
                sheet.write_number(r, 4, 1.5, elapsed)
            sheet.set_row(80, None, None, {"hidden": True})
            sheet.write_datetime(80, 2, datetime(1991, 11, 23), day)
        (doc,) = doctwill.ingest(path)
        packets = rows(doc)
        displayed = format_code.replace("yyyy", str(year)).replace("mm", "11").replace("dd", "23")
        units = [unit for packet in packets for unit in packet.units]
        assert len(units) > 1
        for unit in units:
            assert displayed in unit["excerpt"] and str(amount) in unit["excerpt"]
            assert "1991" not in unit["excerpt"] and "1991" not in unit["text"]
            assert str(amount) not in unit["text"]
            assert "129600" in unit["excerpt"] and "129600" not in unit["text"]
            assert count_tokens(unit["text"]) <= 384
        return [p["index_text"] for p in packets], [u["text"] for u in units], displayed

    passages, target, day = dispatch(2024, 31415926)
    assert (passages, target) == dispatch(2024, 27182818)[:2]
    rest, other, later = dispatch(2025, 31415926)
    assert target != other
    assert all(day in text and later not in text for text in passages + target)
    assert all(later in text and day not in text for text in rest + other)


@pytest.mark.parametrize("date_1904", [False, True])
def test_only_complete_compact_calendar_dates_escape_amount_filtering(tmp_path, date_1904):
    from datetime import datetime

    when = datetime(2024, 11, 23, 12, 34, 56)
    path = tmp_path / "schedule.xlsx"
    with writer.Workbook(path, {"date_1904": date_1904}) as book:
        sheet = book.add_worksheet("Deliveries")
        formats = ["yyyymmdd", "ddmmyyyy", "yymmdd", "yyyymm", "mmdd", "dd", "mm", "hhmmss", "[s]"]
        styles = [book.add_format({"num_format": code}) for code in formats]
        labels = ["Item", "Town", *(f"Field {n}" for n in range(len(styles))), "Amount"]
        sheet.write_row("A1", labels, book.add_format({"bold": True}))
        for r in range(1, 8):
            sheet.write_row(r, 0, [f"Load {r}", "Seattle"])
            for n, style in enumerate(styles, 2):
                sheet.write_datetime(r, n, when, style)
            sheet.write_number(r, len(labels) - 1, 20241124)
    (doc,) = doctwill.ingest(path)
    (packet,) = rows(doc)
    line = next(line for line in packet["text"].splitlines() if line.startswith("Load 1"))
    assert "20241123 | 23112024 | 241123 | 202411 | 1123 | 23 | 11 | 123456" in line
    assert line.endswith(" | 20241124")
    for index in (packet["index_text"], packet.units[0]["text"]):
        assert next(line for line in index.splitlines() if line.startswith("Load 1")) == (
            "Load 1 | Seattle | 20241123 | 23112024 | 241123"
        )


def test_a_date_format_outside_the_calendar_still_shows_an_amount(tmp_path):
    path = tmp_path / "totals.xlsx"
    with writer.Workbook(path) as book:
        sheet = book.add_worksheet()
        day = book.add_format({"num_format": "yyyymmdd"})
        sheet.write_row("A1", ["Line", "Station", "Reading"], book.add_format({"bold": True}))
        for r in range(1, 9):
            sheet.write_row(r, 0, [f"Line {r}", "Terminal"])
            sheet.write_number(r, 2, 41415926, day)
    (doc,) = doctwill.ingest(path)
    (packet,) = rows(doc)
    assert "41415926" in packet["text"]
    assert "41415926" not in packet["index_text"]


def whole_text(doc):
    return "\n".join(p["text"] for p in doc.chunks)


def test_tables_of_a_sheet_stay_apart(tmp_path):
    f = tmp_path / "two.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Plan")
        for column, (name, unit) in {0: ("Crew", "Hours"), 5: ("Crane", "Tons")}.items():
            sheet.write_row(1, column, [name, "Place", unit])
            for r in range(2, 8):
                sheet.write_row(r, column, [f"{name} {r}", "dock", r * 10 + column])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    lines = packet["text"].splitlines()
    assert "Crew | Place | Hours" in lines and "Crane | Place | Tons" in lines
    assert "Crew 3 | dock | 30" in lines and "Crane 3 | dock | 35" in lines
    fields = {c["cell"]: c.get("field") for c in packet["data"]["cells"]}
    assert fields["C4"] == "Hours" and fields["H4"] == "Tons"
    assert [e["range"] for e in packet["evidence"]] == ["A3:C8", "F3:H8"]


NOTE = "Source: meter readings, as of 2024-06-30"


@pytest.mark.parametrize(
    "above",
    [
        [["Costs by site"], [NOTE], ["Unit: MWh"]],
        [["Costs by site"], ["Unit: MWh"], []],
        [["Table 7", "Costs by site"]],
        [["Costs by site"], ["Table 7", "Rent and energy"]],
    ],
)
@pytest.mark.parametrize("loud", [True, False])
def test_notes_in_plain_type_do_not_part_a_title_from_its_table(tmp_path, above, loud):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Data"), book.add_format({"bold": True})
        for r, cells in enumerate(above):
            sheet.write_row(r, 0, cells, bold if loud and r == 0 else None)
        sheet.write_row(len(above), 0, ["Site", "Water", "Fuel", "Travel"], bold)
        for i in range(600):
            sheet.write_row(len(above) + 1 + i, 0, [f"Site {i}", i + 0.5, 2 * i, 3 * i])
    (doc,) = doctwill.ingest(f)
    assert len(rows(doc)) > 1
    # Whoever finds a unit reads what the table is about, and so does the index
    for unit in (unit for packet in rows(doc) for unit in packet.units):
        for text in (unit["text"], unit["excerpt"]):
            top = text[: text.index("Site | Water | Fuel | Travel")]
            assert all(cell in top for cells in above for cell in cells), text[:300]


def test_long_notes_above_a_table_come_once_and_whole(tmp_path):
    f, words = tmp_path / "t.xlsx", [f"word{n}" for n in range(150)]
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Data"), book.add_format({"bold": True})
        sheet.write(0, 0, "Costs by site", bold)
        sheet.write(1, 0, " ".join(words))
        sheet.write_row(2, 0, ["Site", "Water", "Fuel", "Travel"], bold)
        for i in range(200):
            sheet.write_row(3 + i, 0, [f"Site {i}", i + 0.5, 2 * i, 3 * i])
    (doc,) = doctwill.ingest(f)
    found = " ".join(packet["text"] for packet in doc.chunks).split()
    # The heading of the table has only the first few of them
    assert [found.count(word) for word in words[50:]] == [1] * 100 and set(words) <= set(found)


def test_long_column_names_stand_in_every_unit_in_a_shorter_form(tmp_path):
    f, kinds = tmp_path / "t.xlsx", ("Plan in Millionen Euro", "Ist in Millionen Euro")
    names = ["Gemeinde", *(f"Haushaltsjahr {year} / {kind}" for year in range(2014, 2024) for kind in kinds)]
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Haushalt"), book.add_format({"bold": True})
        sheet.write(0, 0, "Ausgaben der Gemeinden", bold)
        sheet.write_row(1, 0, names, bold)
        for i in range(200):
            sheet.write_row(2 + i, 0, [f"Gemeinde {i}", *(i * k + 0.5 for k in range(20))])
    (doc,) = doctwill.ingest(f)
    found = [unit for packet in rows(doc) for unit in packet.units if "\nGemeinde 1" in unit["text"]]
    assert len(found) > 3
    short = "Gemeinde | Haushaltsjahr 2014 / Plan in Millionen Euro | … Ist in Millionen Euro | … 2015 / Plan"
    for unit in found:
        assert short in unit["text"] and count_tokens(unit["text"]) <= 384
        # A reader of the excerpt sees the title and the name of every column, in full or in short
        lines = unit["excerpt"].split("\n")
        (line,) = [line for line in lines if line.startswith("Gemeinde | Haushaltsjahr 2014 / Plan")]
        assert line.count(" | ") == 20 and "Ausgaben der Gemeinden" in unit["excerpt"]
    # The names in full are found as well, once
    whole = " | ".join(names)
    assert sum(whole in unit["text"] for packet in rows(doc) for unit in packet.units) == 1


@pytest.mark.parametrize("above", [[], [["Costs by site"]], [["Client:", "Acme"], ["Order:", 4711]]])
@pytest.mark.parametrize("names", ["years", "months", "words"])
def test_names_in_plain_type_stand_in_every_unit(tmp_path, names, above):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, month = book.add_worksheet("Data"), book.add_format({"num_format": "mmm yyyy"})
        for r, cells in enumerate(above):
            sheet.write_row(r, 0, cells)
        top = len(above)
        sheet.write(top, 0, "Site")
        for c in range(3):
            value = {"years": 2021 + c, "months": 45292 + 31 * c, "words": ("Rent", "Wages", "Water")[c]}
            sheet.write(top, c + 1, value[names], month if names == "months" else None)
        for i in range(200):
            sheet.write_row(top + 1 + i, 0, [f"Site {i}", i + 0.5, 20 * i, 30 * i])
    line = {
        "years": "Site | 2021 | 2022 | 2023",
        "months": "Site | Jan 2024 | Feb 2024 | Mar 2024",
        "words": "Site | Rent | Wages | Water",
    }[names]
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units if "Site 1" in unit["text"]]
    assert len(units) > 2
    for unit in units:
        assert line in unit["text"] and line in unit["excerpt"], unit["text"][:200]
    if above and len(above[0]) == 1:
        assert all("Costs by site" in unit["text"] for unit in units)


@pytest.mark.parametrize("values", ["texts", "words"])
def test_names_above_texts_stand_in_every_unit(tmp_path, values):
    # Numbers and dates that a program has stored as texts, and words below an empty corner
    f, plain = tmp_path / "t.xlsx", values == "words"
    with writer.Workbook(f, {"strings_to_numbers": False}) as book:
        sheet = book.add_worksheet("Data")
        sheet.write_row(0, 0, [None if plain else "Person", "Card", "Issued", "Order"])
        for i in range(400):
            row = ["yes", "no", "absent"] if plain else [f"{1000 + i}", f"{i % 28 + 1:02}-08-2013", f"{i}.5"]
            sheet.write_row(1 + i, 0, [f"Person {i}", *row])
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units]
    assert len(units) > 2
    for unit in units:
        assert "| Card | Issued | Order" in unit["text"], unit["text"][:300]


@pytest.mark.parametrize("names", ["years", "days", "texts"])
def test_years_and_days_above_words_stand_in_every_unit(tmp_path, names):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, day = book.add_worksheet("Data"), book.add_format({"num_format": "d mmm"})
        sheet.write("A1", "Rota")
        sheet.write("A3", "Name")
        for c in range(4):
            value = {"years": 2021 + c, "days": 45691 + c, "texts": f"0{c + 1}/02/2025"}[names]
            sheet.write(2, c + 1, value, day if names == "days" else None)
        for i in range(300):
            sheet.write_row(
                3 + i, 0, [f"Person {i}", *(["Early", "Late", "Off"][(i + c) % 3] for c in range(4))]
            )
    line = {
        "years": "Name | 2021 | 2022 | 2023 | 2024",
        "days": "Name | 3 Feb | 4 Feb | 5 Feb | 6 Feb",
        "texts": "Name | 01/02/2025 | 02/02/2025 | 03/02/2025 | 04/02/2025",
    }[names]
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units if "Person" in unit["text"]]
    assert len(units) > 2
    for unit in units:
        assert line in unit["text"] and "Rota" in unit["text"], unit["text"][:300]


@pytest.mark.parametrize("title", [None, "Energy"])
@pytest.mark.parametrize("blank", [1, 3])
def test_tables_below_each_other_beside_a_longer_one_keep_their_names(tmp_path, blank, title):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Data")

        def table(row, column, label, names):
            sheet.write_row(row, column, names)
            for i in range(120):
                sheet.write_row(row + 1 + i, column, [f"{label} {i}", i + 0.5, 3 * i])
            return row + 121

        for part in range(3):
            table(121 * part, 0, "Left", ["Site", "Rent", "Wages"] if part == 0 else ["Left", 7, 8])
        row = table(0, 4, "Upper", ["Depot", "Water", "Audit"]) + blank
        if title:
            sheet.write(row, 4, title)
        table(row + bool(title), 4, "Lower", ["Plant", "Repairs", "Taxes"])
    (doc,) = doctwill.ingest(f)
    units = [unit["text"] for packet in rows(doc) for unit in packet.units]
    for label, names in (("Upper", "Depot | Water | Audit"), ("Lower", "Plant | Repairs | Taxes")):
        found = [text for text in units if label in text]
        assert len(found) > 1
        for text in found:
            assert names in text and ("Upper" in text) != ("Lower" in text), text[:300]
            assert not title or (title in text) == (label == "Lower"), text[:300]


def test_rows_below_blank_ones_beside_a_longer_table_keep_the_names_above(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, day = book.add_worksheet("Data"), book.add_format({"num_format": "yyyy-mm-dd"})
        sheet.write_row("A1", ["Site", "Rent", "Wages", None, "Released", "Reason", "Amount"])
        for i in range(40):
            sheet.write_row(1 + i, 0, [f"Site {i}", i + 0.5, 3 * i])
        for row in (3, 12, 21, 30):
            # The first date of each group is stored as a text, and its amount is missing.
            sheet.write_row(row, 4, ["16/05/2016", f"refused {row}"])
            for i in range(1, 5):
                sheet.write(row + i, 4, 42522 + i, day)
                sheet.write_row(row + i, 5, [f"replaced {row + i}", 10 * i])
    (table,) = [t for t in doctwill.load(f, include_table_cells=True).tables if "E" in t["range"]]
    assert table["header_rows"] == [1] and table["range"].endswith("35"), table["range"]
    (doc,) = doctwill.ingest(f)
    (text,) = [packet["text"] for packet in rows(doc) if "refused 3" in packet["text"]]
    (part,) = [part for part in text.split("\n\n") if "Released" in part]
    assert part.count("Released") == 1 or part.count("Released: ") == part.count("Reason: "), part
    assert part.count("refused") == 4 and part.count("replaced") == 16, part


def test_what_is_merged_over_a_blank_row_holds_its_table_together(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Data")
        for i in range(12):
            sheet.write_row(i, 0, [f"Left {i}", i + 0.5, 3 * i])
        sheet.write_row("E1", ["Area", "Site", "Rent"])
        sheet.merge_range("E2:E8", "North")
        for i, cells in enumerate(
            [["Ulm", 5], ["Jena", 6], [], ["Depot", "Costs"], ["Hof", 7], ["Celle", 8]]
        ):
            sheet.write_row(1 + i, 5, cells)
    (doc,) = doctwill.ingest(f)
    (text,) = [packet["text"] for packet in rows(doc) if "Ulm" in packet["text"]]
    assert "North" in text and "Celle" in text


def test_stacked_header_and_merged_labels(tmp_path):
    f = tmp_path / "merged.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Sales")
        bold = book.add_format({"bold": True})
        sheet.write("A1", "Region", bold)
        sheet.write("B1", "Shop", bold)
        sheet.merge_range("C1:D1", "Net sales", bold)
        sheet.write_row("C2", ["Spring", "Autumn"], bold)
        sheet.merge_range("A3:A6", "North")
        for r in range(2, 6):
            sheet.write_row(r, 1, [f"Shop {r}", r * 100 + 7, r * 200 + 9])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    # A merged label speaks for each of its rows, and the group above a column is part of its name.
    assert "North | Shop 5 | 507 | 1009" in packet["text"].splitlines()
    fields = {c["cell"]: c.get("field") for c in packet["data"]["cells"]}
    assert fields["D6"] == "Net sales Autumn"
    assert packet["data"]["merged"] == ["C1:D1", "A3:A6"]


@pytest.mark.parametrize("deep", [4, 11])
def test_a_row_in_which_the_label_of_a_group_begins_names_no_columns(tmp_path, deep):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, loud = book.add_worksheet("Work"), book.add_format({"bold": True, "bg_color": "#DDEEFF"})
        # The first row of each group is filled as names are.
        for top, place in ((0, "Harbour"), (deep, "Quay")):
            sheet.merge_range(top, 0, top + deep - 1, 0, place, loud)
            sheet.write(top, 1, f"Paint the {place}", loud)
            sheet.write(top + deep - 2, 1, f"Sweep the {place}")
            sheet.write_row(top + deep - 1, 1, [f"Wash the {place}", None, 12])
        sheet.write_row(2 * deep, 0, ["Depot", "Order coal"])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    work = ["Paint", "Sweep", "Wash"]
    lines = [f"{place} | {what} the {place}" for place in ("Harbour", "Quay") for what in work]
    text = packet["text"].replace(" | 12", "").splitlines()
    assert text[1:] == [*lines, "Depot | Order coal"]
    assert "header_rows" not in packet["evidence"][0]
    assert not any("field" in cell for cell in packet["data"]["cells"])


@pytest.mark.parametrize("look", [{}, {"bold": True}])
def test_a_question_above_its_answers_names_no_columns(tmp_path, look):
    f = tmp_path / "t.xlsx"
    lines = []
    with writer.Workbook(f) as book:
        sheet, look = book.add_worksheet("Work"), book.add_format(look)
        for q, what in enumerate(["paint", "sweep", "mend", "count"]):
            sheet.merge_range(4 * q, 0, 4 * q + 3, 0, f"{q + 1}.")
            sheet.merge_range(4 * q, 1, 4 * q, 2, f"Who can {what} the sheds?", look)
            lines.append(f"{q + 1}. | Who can {what} the sheds? | ←")
            for k, who in enumerate(["Anna", "Bela", "Carl"]):
                sheet.write_row(4 * q + k + 1, 1, ["ABC"[k], f"{who} can {what} them"])
                lines.append(f"{q + 1}. | {'ABC'[k]} | {who} can {what} them")
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    assert packet["text"].splitlines()[1:] == lines
    assert "header_rows" not in packet["evidence"][0]


@pytest.mark.parametrize("high, wide", [(2, 1), (3, 1), (3, 4)])
def test_names_in_several_rows_stay_names_where_they_look_like_the_values(tmp_path, high, wide):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        sheet.merge_range(0, 0, high - 1, wide - 1, "V0101")
        sheet.merge_range(0, wide, 0, wide + 1, "V0102")
        for r in range(1, high):
            sheet.write_row(r, wide, [f"V0{r + 1}03", f"V0{r + 1}04"])
        for r in range(high, high + 9):
            sheet.write_row(r, 0, [f"V{r + 1:02}{c + 1:02}" for c in range(wide + 2)])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    assert packet["evidence"][0]["header_rows"] == list(range(1, high + 1))


def ask(sheet, top, number, form, answers):
    """Writes a question with its number at the left and its answers below, and returns the texts of both."""
    question = f"Which rope of shed s{top} holds the boat?"
    if form == "down":
        sheet.merge_range(top, 0, top + answers, 0, number)
    else:
        sheet.write(top, 0, number)
    if form == "alone":
        sheet.write(top, 1, question)
    else:
        sheet.merge_range(top, 1, top, 2, question)
    said = [f"The rope r{top + k} of the yard" for k in range(answers)]
    for k, answer in enumerate(said):
        sheet.write_row(top + k + 1, 1, ["ABCDE"[k % 5], answer])
    return question, said


@pytest.mark.parametrize("form", ["down", "across", "alone"])
def test_the_first_of_many_questions_names_no_columns(tmp_path, form):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        asked = [ask(sheet, 6 * q, f"{q + 1}.", form, 5) for q in range(60)]
        first, _ = asked[0]
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    found = rows(doc)
    assert len(found) > 3
    assert not any("header_rows" in packet["evidence"][0] for packet in found)
    assert ["shed s0 " in packet["text"] for packet in found] == [True] + [False] * (len(found) - 1), first


@pytest.mark.parametrize("number", ["{}.", 7])
@pytest.mark.parametrize("form", ["down", "across", "alone"])
def test_a_question_stays_with_its_answers_where_a_sheet_is_cut(tmp_path, form, number):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        numbers = [number.format(q) if isinstance(number, str) else number + q for q in range(120)]
        asked = [ask(sheet, 6 * q, name, form, 5) for q, name in enumerate(numbers)]
    (doc,) = doctwill.ingest(f, chunk_size=2000)
    found = rows(doc)
    passages, excerpts = [p["text"] for p in found], [u["excerpt"] for p in found for u in p.units]
    assert len(passages) > 3
    for question, said in asked:
        (part,) = [text for text in passages if question in text]
        assert all(answer in part for answer in said)
        # An excerpt can show lines from around its unit.
        assert any(question in text and all(answer in text for answer in said) for text in excerpts)


@pytest.mark.parametrize("number", ["7.", 7])
@pytest.mark.parametrize("form", ["down", "across", "alone"])
def test_each_part_of_a_question_with_many_answers_says_the_question(tmp_path, form, number):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        question, said = ask(sheet, 0, number, form, 400)
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    found = rows(doc)
    assert len(found) > 3 and found[-1]["text"].endswith(said[-1])
    for packet in found:
        assert f"{number} | {question}" in packet["text"]
        assert all(f"{number} | {question}" in unit["text"] for unit in packet.units)


def test_answers_stand_below_their_own_question_where_a_topic_has_several(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        for topic in range(12):
            top = 4 * 13 * topic
            sheet.merge_range(top, 0, top + 4 * 13 - 1, 0, f"Topic {topic}")
            for q in range(4):
                first = top + 13 * q
                sheet.merge_range(first, 1, first, 2, f"Question {topic}{q}: which rope holds the boat?")
                sheet.write(first, 3, "to be read aloud")
                for k in range(12):
                    answer = (
                        f"Answer {topic}{q}, the rope r{k} of the yard, "
                        + "with the long knot at its end " * 5
                    )
                    sheet.write_row(first + k + 1, 1, ["ABCDE"[k % 5], answer])
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    seen = 0
    for packet in rows(doc):
        for text in (packet["text"], *(unit["text"] for unit in packet.units)):
            asked = None
            for line in re.split(r"\n| › ", text):
                if found := re.search(r"Question (\d+):", line):
                    asked = found[1]
                    assert f"Topic {asked[0]}" in text
                elif found := re.search(r"Answer (\d+),", line):
                    assert asked == found[1], text
                    seen += 1
        assert all(unit["text"].splitlines()[0].count("Topic") <= 1 for unit in packet.units)
    assert seen > 500


@pytest.mark.parametrize("form", ["merged", "alone", "first"])
def test_an_excerpt_shows_no_row_of_a_sheet_below_the_label_of_another_group(tmp_path, form):
    """Labels over all columns, labels alone in their row, and labels beside an amount above rows without one."""
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Boats")
        bold = book.add_format({"bold": True})
        left = int(form == "first")
        sheet.write_row(0, 0, ["Shed", "Boat", "Length", "Price", "Year"][1 - left :], bold)
        for g in range(60):
            top = 10 * g + 1
            if form == "merged":
                sheet.merge_range(top, 0, top, 3, f"Shed {g}")
            else:
                sheet.write_row(top, 0, [f"Shed {g}", None, 7000 + g][: 1 + 2 * left], bold)
            for k in range(9):
                sheet.write_row(top + k + 1, left, [f"boat {g}-{k} of oak", 9 + k, 100 * g + k, 1990 + k])
    seen = 0
    for size in (800, 1500, 3000):
        (doc,) = doctwill.ingest(f, chunk_size=size)
        for unit in (unit for packet in rows(doc) for unit in packet.units):
            shed = None
            for line in unit["excerpt"].splitlines():
                if label := re.search(r"Shed (\d+)", line):
                    shed = label[1]
                elif boat := re.search(r"boat (\d+)-", line):
                    assert shed == boat[1], unit["excerpt"]
                    seen += 1
    assert seen > 1500


def test_a_record_says_nothing_about_the_ones_below_it(tmp_path):
    """Also where these lack their first value, and have another one that it lacks."""
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        for r in range(600):
            key, more = "C" if r % 2 else None, r * 10 + 1 if r % 4 else None
            sheet.write_row(
                r, 0, [f"A{r}" if r % 40 == 0 else None, key, f"Substance {r} of the list", r + 1000, more]
            )
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    found = rows(doc)
    assert len(found) > 3
    text = "\n".join(packet["text"] for packet in found)
    assert [text.count(f"Substance {r} of") for r in range(600)] == [1] * 600


def test_a_whole_stands_above_each_part_of_the_rows_about_its_parts(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        for n in range(6):
            sheet.write_row(101 * n, 0, [f"Road {n}", f"from the quay {n} to the gate", 1000 + n])
            for k in range(100):
                sheet.write_row(101 * n + k + 1, 3, [f"Field {n}-{k} of the harbour", 9000 + k])
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    found = rows(doc)
    assert len(found) > 8
    for packet in found:
        n = re.search(r"Field (\d+)-", packet["text"])[1]
        whole = packet["text"].index(f"Road {n} | from the quay {n} to the gate | {1000 + int(n)}")
        assert whole < packet["text"].index(f"Field {n}-")


def test_a_missing_number_at_the_left_makes_no_group(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        sheet.write_row(0, 0, ["Weight", "Yard", "Depth"], book.add_format({"bold": True}))
        for r in range(1, 600):
            sheet.write_row(r, 0, [None if r % 3 else 1000 + r, f"Yard y{r}", r])
    (doc,) = doctwill.ingest(f, chunk_size=1000)
    found = rows(doc)
    assert len(found) > 3
    heads = {packet["text"].splitlines()[0].partition(" › ")[2] for packet in found}
    assert heads == {""}


def test_a_line_between_blank_ones_keeps_the_label_merged_down_beside_it(tmp_path):
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Work"), book.add_format({"bold": True})
        sheet.write_row("A1", ["Place", "Work", "Day"], bold)
        sheet.merge_range("A2:A8", "Harbour")
        sheet.write_row("B2", ["Paint the sheds", "Monday"])
        sheet.write_row("B5", ["Count the ropes"])
        sheet.write_row("B8", ["Mend the nets", "Friday"])
        sheet.write_row("A9", ["Quay", "Sweep the quay", "Tuesday"])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    assert "Harbour | Count the ropes" in packet["text"].splitlines()


def test_cells_of_a_block_without_names_keep_their_places(tmp_path):
    f = tmp_path / "plain.xlsx"
    budget = [
        ["63-00", "Money from funds", 0, 948, None, 948],
        ["63-01", "- received", None, 948, None, 948],
        ["69-00", "Taxes", 18, None, None, 18],
        ["69-05", "other", None, None, 7, 7],
        [None, "open", None, None, 3, None],
    ]
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Plain")
        for r, row in enumerate(budget):
            sheet.write_row(r, 0, row)
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    lines = packet["text"].splitlines()[1:]
    for line, row in zip(lines, budget, strict=True):
        cells = [cell.strip() for cell in line.split("|")]
        assert cells + [""] * (6 - len(cells)) == ["" if v is None else str(v) for v in row]
    assert lines[1] == "63-01 | - received | | 948 | | 948"


def test_a_form_shows_its_few_cells_without_empty_ones(tmp_path):
    f = tmp_path / "form.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Form")
        sheet.merge_range("A1:J1", "Order of the northern plant")
        for r, row in enumerate(
            [{0: "Name", 3: "Ada"}, {0: "Town", 3: "Oslo", 5: "Zip", 9: 517}, {2: "Mail"}]
        ):
            for column, value in row.items():
                sheet.write(r + 1, column, value)
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    assert packet["text"].splitlines()[1:] == ["Name | Ada", "Town | Oslo | Zip | 517", "Mail"]


def test_names_beside_a_taller_one_are_no_new_table(tmp_path):
    # Three lines of names. The first names reach down beside the others, and only the last line is all bold.
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Cases"), book.add_format({"bold": True})
        sheet.merge_range("A1:A3", "Offence")
        sheet.merge_range("B1:C1", "Cases")
        sheet.merge_range("D1:F1", "Persons")
        sheet.merge_range("B2:B3", "2023")
        sheet.merge_range("C2:C3", "2024", bold)
        sheet.merge_range("D2:D3", "2023")
        sheet.merge_range("E2:F2", "2024", bold)
        sheet.write_row("E3", ["Men", "Women"], bold)
        for i in range(200):
            sheet.write_row(3 + i, 0, [f"Theft {i}", 7 * i, 8 * i, 9 * i, 5 * i, 4 * i])
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units]
    names = "Offence | Cases 2023 | Cases 2024 | Persons 2023 | Persons 2024 Men | Persons 2024 Women"
    assert len(units) > 2 and all(names in unit["text"] and names in unit["excerpt"] for unit in units)


@pytest.mark.parametrize("bold", [True, False])
def test_an_empty_row_beside_a_taller_name_parts_no_names(tmp_path, bold):
    # Below the lines of names one row is empty beside names that reach down into it. Then the columns are counted.
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Cases")
        look = book.add_format({"bold": bold})
        sheet.write(0, 0, "Persons by site", look)
        sheet.merge_range("A2:A5", "Site", look)
        sheet.merge_range("B2:B5", "Line", look)
        sheet.merge_range("C2:D2", "Persons", look)
        sheet.write_row("C3", ["Met", "Counted"], look)
        sheet.write_row("A6", ["A", "B", 1, 2])
        for i in range(400):
            sheet.write_row(6 + i, 0, [f"Site {i}", i + 1, 7 * i, 8 * i])
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units]
    assert len(units) > 2
    for unit in units:
        assert "Site | Line | Persons Met | Persons Counted" in unit["text"], unit["text"][:300]


@pytest.mark.parametrize("full", [True, False])
def test_the_fields_of_a_form_beside_its_label_are_no_names(tmp_path, full):
    f = tmp_path / "t.xlsx"
    fields = [("File number", "YARD-18"), ("Short name", ""), ("Partners", "one"), ("Language", "English")]
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Form")
        sheet.merge_range("A1:A5", "Call for yards")
        sheet.merge_range("B1:C1" if full else "B1:D1", "Only for the office")
        for r, (field, value) in enumerate(fields, 1):
            sheet.write_row(r, 1, [field, value or "Heron" if full else value])
        sheet.write_row("A6", ["Papers for the bank", "Edition of spring", "second round"])
        sheet.write_row("A7", ["Papers for the town", "Edition of autumn", "first round"])
    (doc,) = doctwill.ingest(f)
    lines = [line for packet in rows(doc) for line in packet["text"].split("\n")]
    assert "Call for yards | File number | YARD-18" in lines
    assert "Call for yards | Language | English" in lines


@pytest.mark.parametrize("days", [False, True])
def test_names_over_several_columns_that_reach_down_are_no_group(tmp_path, days):
    """The label at the left and a name beside it take several columns, as the values below them do. Only what the
    next row divides is a group."""
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        last = 1 + days
        sheet.merge_range(0, 0, last, 1, "Yard")
        sheet.merge_range(0, 2, 0, 5, "Boats in week")
        sheet.merge_range(0, 6, last, 8, "Master")
        sheet.write_row(1, 2, [1, 2, 3, 4])
        if days:
            sheet.write_row(2, 2, ["Mon", "Tue", "Wed", "Thu"])
        crews = [("North", "Berg"), ("South", "Lund"), ("East", "Dahl"), ("West", "Moe")]
        for n, (yard, master) in enumerate(crews):
            sheet.merge_range(last + 1 + n, 0, last + 1 + n, 1, yard)
            sheet.write_row(last + 1 + n, 2, [f"crew {n}", None, None, f"shift {n}"])
            sheet.merge_range(last + 1 + n, 6, last + 1 + n, 8, master)
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    names = ["1 Mon", "2 Tue", "3 Wed", "4 Thu"] if days else ["1", "2", "3", "4"]
    assert packet["text"].splitlines()[1:3] == [
        " | ".join(["Yard", *(f"Boats in week {name}" for name in names), "Master"]),
        "North | crew 0 | | | shift 0 | Berg",
    ]


def test_an_empty_merged_cell_below_names_is_no_text_over_them(tmp_path):
    """A roster that nobody has filled in yet, with a line of totals that has nothing to say about the single days."""
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        sheet.merge_range(0, 0, 1, 0, "Yard")
        sheet.merge_range(0, 1, 0, 4, "Boats in week")
        sheet.merge_range(0, 5, 1, 5, "Boats in all")
        sheet.write_row(1, 1, [1, 2, 3, 4])
        for row, yard in enumerate(["North", "South", "East", "West"], 2):
            sheet.write(row, 0, yard)
            sheet.write(row, 5, 0)
        sheet.write(6, 0, "All yards")
        sheet.merge_range(6, 1, 6, 4, "")
        sheet.write(6, 5, 0)
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    names = " | ".join(["Yard", *(f"Boats in week {n}" for n in range(1, 5)), "Boats in all"])
    assert packet["text"].splitlines()[1:3] == [names, "Yard: North | Boats in all: 0"]


@pytest.mark.parametrize("corner", ["down", "below", "first"])
@pytest.mark.parametrize("parts", [["0.5", "1", "2.5"], ["5%", "10%", "20%"]])
def test_numbers_stored_as_texts_name_columns_of_amounts(tmp_path, parts, corner):
    """A sheet stores what somebody typed as a name as a text, also `5%`, and the amounts below it as numbers."""
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Test")
        if corner == "down":
            sheet.merge_range(0, 0, 1, 0, "Country")
        else:
            sheet.write(int(corner == "below"), 0, "Country")
        sheet.merge_range(0, 1, 0, 3, "Loss at")
        sheet.write_row(1, 1, parts)
        for r in range(8):
            sheet.write_row(2 + r, 0, [f"Land {r}", 7.5 * r + 3, 7.5 * r + 4, 7.5 * r + 5])
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    names = " | ".join(["Country", *(f"Loss at {part}" for part in parts)])
    assert packet["text"].splitlines()[1:3] == [names, "Land 0 | 3 | 4 | 5"]


@pytest.mark.parametrize("deep", [4, 6])
def test_names_of_words_beside_a_label_stand_out_by_their_look(tmp_path, deep):
    f = tmp_path / "t.xlsx"
    boats = [
        ("Heron", "Ann Moe", "at sea"),
        ("Plover", "Ben Oak", "in the yard"),
        ("Teal", "Cleo Ash", "at sea"),
    ]
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Boats"), book.add_format({"bold": True})
        sheet.merge_range(0, 0, deep - 1, 0, "Coast")
        sheet.merge_range("B1:D1", "Boats of the week", bold)
        sheet.write_row("B2", ["Boat", "Captain", "State"], bold)
        for r in range(2, 9):
            sheet.write_row(r, 1, boats[r % 3])
        sheet.merge_range(deep, 0, 8, 0, "Lake")
    (doc,) = doctwill.ingest(f)
    (packet,) = rows(doc)
    assert packet["evidence"][0]["header_rows"] == [1, 2]
    assert "Coast | Heron | Ann Moe | at sea" in packet["text"].split("\n")


def test_hidden_content_stays_out(tmp_path):
    f = tmp_path / "hidden.xlsx"
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Open")
        sheet.write_row("A1", ["Part", "Secret margin", "Stock"])
        for r in range(1, 9):
            sheet.write_row(r, 0, [f"P-{r}", f"margin-{r}", r])
        sheet.set_column("B:B", None, None, {"hidden": True})
        sheet.set_row(4, None, None, {"hidden": True})
        closed = book.add_worksheet("Closed")
        closed.hide()
        closed.write("A1", "never-shown")
    (doc,) = doctwill.ingest(f)
    said = "".join(str(dict(p)) + str(p.units) for p in doc.chunks)
    assert "P-5" in said
    for word in ("margin", "P-4", "never-shown", "Closed"):
        assert word not in said


def test_values_in_the_look_of_the_names_are_no_second_line_of_names(tmp_path):
    # The substances stand in bold type in every row, and the first one has no value
    f = tmp_path / "t.xlsx"
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Air"), book.add_format({"bold": True})
        sheet.write_row(0, 0, ["Score", "Key", "Substance", "Number"], bold)
        for i in range(200):
            if i:
                sheet.write_row(1 + i, 0, [i / 8, "I"])
            sheet.write_row(1 + i, 2, [f"Acid {i}", f"{i}-19-1"], bold)
    (doc,) = doctwill.ingest(f)
    units = [unit for packet in rows(doc) for unit in packet.units]
    assert len(units) > 2
    for unit in units:
        assert "Score | Key | Substance | Number" in unit["text"] and "Substance Acid" not in unit["text"]


def test_no_row_is_lost_where_spaces_of_another_kind_stand_around_the_values(tmp_path):
    # Such a row takes more tokens than its words, most of all beside empty cells.
    f = tmp_path / "register.xlsx"
    names = ["Name", "Number", "Date", "Order", "Order date", "Left out", "Left out on", "Field", "Region"]
    with writer.Workbook(f) as book:
        sheet = book.add_worksheet("Register")
        sheet.write_row(0, 0, names)
        for r in range(1, 601):
            values = [f"Person {r}", f"No {7 * r}", "12.08.2002", None, None, None, None, "1.1; 1.2", "Kyiv"]
            sheet.write_row(r, 0, [value and f"\xa0{value}\xa0" for value in values])
    (doc,) = doctwill.ingest(f)
    packets = rows(doc)
    text = "\n".join(packet["text"] for packet in packets)
    assert len(packets) > 2
    assert [r for r in range(1, 601) if f"Person {r}\xa0" not in text] == []
    assert not any(packet.get("limitations") for packet in packets)


@pytest.mark.parametrize("count", [6, 30])
@pytest.mark.parametrize("last", ["", " in the year before the report"])
def test_long_names_that_begin_alike_keep_what_tells_them_apart(tmp_path, count, last):
    # A table with many columns has the name of its column beside each value, another a line of names.
    f = tmp_path / "report.xlsx"
    group = "Cases that were put on hold by the office since the law asks for it, "
    group += "with those that a court took back and those that came from another region of the land, "
    group += "in all of the months of the year that this report is about"
    own = [f"{word}{n}{last}" for n in range(10) for word in ("absent", "ill", "abroad")][:count]
    with writer.Workbook(f) as book:
        sheet, bold = book.add_worksheet("Cases"), book.add_format({"bold": True})
        sheet.merge_range(0, 0, 1, 0, "Region", bold)
        sheet.merge_range(0, 1, 0, count, group, bold)
        sheet.write_row(1, 1, own, bold)
        for r in range(60):
            sheet.write_row(2 + r, 0, [f"Region {r}", *(1000 * (r + 1) + c for c in range(count))])
    (doc,) = doctwill.ingest(f)
    text = "\n".join(packet["text"] for packet in rows(doc))
    lines = [line.split(" | ") for line in text.split("\n")]
    named = [cells for cells in lines if (": " in cells[-1] if count > 24 else cells[0] == "Region")]
    assert len(named) >= (60 if count > 24 else 1)
    for cells in named:
        names = [cell.rsplit(": ", 1)[0] for cell in cells[1:]]
        assert all(any(word.split(" ")[0] in name for word in own) for name in names), names
        assert all(name.startswith("Cases that were put on") for name in names)
        assert len(set(names)) == len(names) > 2
    assert all(str(1000 * (r + 1) + c) in text for r in range(60) for c in range(count))


def test_status_says_what_is_missing(tmp_path):
    openpyxl = pytest.importorskip("openpyxl")
    book = openpyxl.Workbook()
    book.active.title = "Totals"
    book.active.append(["Item", "Cost"])
    for r in range(2, 6):
        book.active.append([f"Item {r}", r])
    book.active["B7"] = "=SUM(B2:B5)"
    book.create_sheet("Later")
    f = tmp_path / "never-calculated.xlsx"
    book.save(f)
    (doc,) = doctwill.ingest(f)
    assert doc.status == "partial"
    assert "1 formula has no stored result, the first in Totals!B7." in doc.warnings[0]
    # A sheet without a value is still a sheet of this workbook.
    assert doc.chunks[0]["text"].split("\n")[-1] == "Later"


@pytest.mark.parametrize("told", [True, False])
def test_an_empty_sheet_has_a_passage_only_where_no_overview_names_it(tmp_path, told):
    openpyxl = pytest.importorskip("openpyxl")
    book = openpyxl.Workbook()
    book.active.title = "Yards"
    # Names of columns are something that an overview can say. A lone value is not.
    rows = [["Yard", "Peat", "Coal"], ["Borve", 95, 3], ["Ness", 40, 4], ["Uig", 12, 5]]
    for row in rows if told else [[95]]:
        book.active.append(row)
    for name in ("Later", "Notes"):
        book.create_sheet(name)
    book.save(tmp_path / "a.xlsx")
    (doc,) = doctwill.ingest(tmp_path / "a.xlsx")
    kinds = [(p["kind"], [e["sheet"] for e in p["evidence"]]) for p in doc.chunks]
    if told:
        assert kinds == [("workbook", ["Yards", "Later", "Notes"]), ("row", ["Yards"])]
        assert doc.chunks[0]["text"].split("\n\n")[-2:] == ["Later", "Notes"]
    else:
        assert kinds == [("row", ["Yards"]), ("sheet", ["Later"]), ("sheet", ["Notes"])]
