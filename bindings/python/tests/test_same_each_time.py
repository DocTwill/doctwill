"""An index has to be the same each time it is built, and a citation may not depend on chance. Maps and
sets have another order in each run, so nothing that a reader says may come from that order."""

import hashlib
import io
import json
import os
import struct
import subprocess
import sys
import zlib
from pathlib import Path

import doctwill
import pytest

writer = pytest.importorskip("xlsxwriter")


def picture(red):
    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    head = struct.pack(">IIBBBBB", 1, 1, 8, 2, 0, 0, 0)
    body = zlib.compress(bytes([0, red, 0, 0]))
    return io.BytesIO(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", body) + chunk(b"IEND", b"")
    )


def workbook(path):
    """What a workbook can hold more than once, close together: Excel tables, filters, charts, pictures,
    buttons, comments, names, and sheets that say they have the same code name."""
    with writer.Workbook(path) as book:
        sheets = [book.add_worksheet(name) for name in ("Verfahren", "Preise", "Mengen", "Orte", "Stand")]
        for sheet in sheets:
            sheet.set_vba_name("Tabelle1")
        method, prices, amounts, places, _ = sheets
        method.write("A1", "Erhebung der Preise")
        # Three Excel tables with lines of text between them, all in the first rows of one region.
        for n, (top, columns) in enumerate([(3, 4), (8, 3), (12, 2)]):
            names = [{"header": f"Gruppe {n}{c}"} for c in range(columns)]
            rows = [[f"Wert {n}{r}{c}" for c in range(columns)] for r in range(2)]
            method.add_table(
                top, 0, top + 2, columns - 1, {"columns": names, "data": rows, "name": f"Tafel_{n}"}
            )
            method.write(top + 3, 0, f"Quelle {n}: die Meldungen der Betriebe")
            method.write(top + 3, 1, "Amt")
        for n in range(4):
            names = [{"header": f"{word} {n}"} for word in ("Ort", "Preis", "Menge")]
            rows = [[f"Ort {r}", r * 1.5, r * n] for r in range(1, 5)]
            place = (1, 6 + n * 4, 5, 8 + n * 4)
            prices.add_table(*place, {"columns": names, "data": rows, "name": f"Preise_{n}"})
        for r in range(1, 30):
            amounts.write_row(r, 0, [f"Posten {r}", r, r * 2.25])
            amounts.write_formula(r, 3, f"=B{r + 1}*C{r + 1}+Preise!H3", None, r * r * 2.25)
        amounts.write_row("A1", ["Posten", "Menge", "Preis", "Summe"])
        amounts.autofilter("A1:D30")
        for n in range(4):
            chart = book.add_chart({"type": "column"})
            series = f"=Mengen!${'BCDB'[n]}$2:${'BCDB'[n]}$9"
            chart.add_series({"categories": "=Mengen!$A$2:$A$9", "values": series, "name": f"Reihe {n}"})
            chart.set_title({"name": f"Bild {n}"})
            places.insert_chart(1 + 16 * (n // 2), 9 * (n % 2), chart)
            places.insert_image(
                40, n * 2, f"{n}.png", {"image_data": picture(n), "description": f"Karte {n}"}
            )
            places.insert_button(45, n * 2, {"macro": f"Schritt{n}", "caption": f"Schritt {n}"})
            places.write_comment(50 + n, n, f"Hinweis {n}")
            places.write(50 + n, n, f"Ort {n}")
            book.define_name(f"Satz_{n}", f"=Mengen!$B${n + 2}")
    return path


def said(path):
    """A checksum over all that the readers say."""
    options = {"include_formulas": True, "include_workflows": True, "include_table_cells": True}
    doc = doctwill.load(path, **options)
    (item,) = doctwill.ingest(path)
    everything = [
        [doc.to_dict(), doc.to_agent(), doc.chunks()],
        [[dict(packet), repr(packet.units)] for packet in item.chunks],
        [item.warnings, item.status, [text for text, _ in item.records()]],
        [repr(record) for record in item.layered_records()],
        doctwill.read_layout(path).to_dict(),
        list(doctwill.read_agent(path, include_workflows=True).chunks()),
        [(chunk.text, chunk.sources) for chunk in doctwill.iter_spreadsheet_chunks(path)],
    ]
    text = json.dumps(everything, default=repr, ensure_ascii=False)
    return hashlib.sha256(text.encode()).hexdigest()


def test_a_workbook_reads_the_same_each_time(tmp_path):
    f = workbook(tmp_path / "preise.xlsx")
    first = said(f)
    assert {said(f) for _ in range(12)} == {first}
    # Python gives its sets another order in each process.
    here = Path(__file__)
    code = f"import sys; sys.path.insert(0, sys.argv[1]); import {here.stem} as t; print(t.said(sys.argv[2]))"
    for seed in ("1", "2", "3"):
        run = [sys.executable, "-c", code, str(here.parent), str(f)]
        env = {**os.environ, "PYTHONHASHSEED": seed}
        assert (
            subprocess.run(run, env=env, capture_output=True, text=True, check=True).stdout.strip() == first
        )


def test_the_upper_of_two_excel_tables_names_the_columns(tmp_path):
    f = workbook(tmp_path / "preise.xlsx")
    (item,) = doctwill.ingest(f)
    places = [ref for packet in item.chunks for ref in packet["evidence"] if ref.get("sheet") == "Verfahren"]
    tables = {ref["table"]: ref["header_rows"] for ref in places if "table" in ref}
    assert tables and all(rows == [4] for rows in tables.values()), tables
    names = doctwill.load(f, include_workflows=True).metadata["workflows"]["code_names"]
    assert names == {"Tabelle1": "Verfahren"}
