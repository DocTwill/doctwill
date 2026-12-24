"""Keep destinations beside the cited cells without turning addresses into search terms."""

from __future__ import annotations

from bisect import bisect_left
from collections import defaultdict

from ._index import tables_of
from ._native import _TokenCounter


def _legacy(table, entries, slices):
    """The one-based, table-local coordinates cited in an XLS or ODS packet."""
    if cells := table.get("cells"):
        positions = {(cell["row"], cell["column"]) for cell in cells}
        first, last = min(positions)[0], max(positions)[0]
        slices = [((first, last), None)]
    elif bounds := table.get("rows"):
        positions = None
        slices = slices or [(bounds, None)]
    else:
        return
    for (first, last), columns in slices:
        start = bisect_left(entries, (first,))
        end = bisect_left(entries, (last + 1,), start)
        for row, col, index in entries[start:end]:
            if positions is not None and (row, col) not in positions:
                continue
            if columns is None or any(left <= col <= right for left, right in columns):
                yield index


def attach(packets, links, budget, slices=None):
    """Use coordinates to distinguish destinations with the same visible label.

    In very dense packets the positions in metadata["links"] stand in for
    the full entries. They count from zero, like the references to readings.
    """
    if not links:
        return
    by_cell = defaultdict(dict)
    by_table = defaultdict(list)
    for index, link in enumerate(links):
        if "table_index" in link:
            table = by_table[f"table:{link['table_index'] + 1}"]
            table.append((link["row"], link["column"], index))
        elif "cell" in link:
            by_cell[link["sheet"]][link["cell"]] = index

    for entries in by_table.values():
        entries.sort()
    counter = _TokenCounter()
    for packet in packets:
        data = packet.get("data")
        if not isinstance(data, dict):
            continue
        found = []
        if by_cell and (sheet := by_cell.get(data.get("sheet"))):
            found = [sheet[c["cell"]] for c in data.get("cells", ()) if c.get("cell") in sheet]
        if by_table:
            tables = {table.get("table"): table for table in tables_of(packet)}
            for key, table in tables.items():
                if entries := by_table.get(key):
                    spans = slices.get((packet["id"], key)) if slices else None
                    found.extend(_legacy(table, entries, spans))
            # A small table can serve as a caption to the next table. Only
            # carry its links where it is cited and its words are present.
            caption = None
            for source in packet.get("evidence", ()):
                if "table_index" in source and "last_row" not in source:
                    key = f"table:{source['table_index'] + 1}"
                    if key not in tables and (entries := by_table.get(key)):
                        # A title can put the lines of one cell on a single line.
                        if caption is None:
                            caption = " ".join(packet["text"].split())
                        for _, _, index in entries:
                            label = " ".join(links[index]["text"].split())
                            if label and label in caption:
                                found.append(index)
        if not found:
            continue
        indices = list(dict.fromkeys(found))
        packet["links"] = [links[i].copy() for i in indices]
        # A sparse link should not require re-encoding every cell in
        # the packet. Only use the shorter proof for native worksheet rows.
        cells = data.get("cells")
        if (
            by_cell
            and cells
            and tuple(data) == ("sheet", "cells")
            and len(cells) >= 128
            and len(indices) * 4 <= len(cells)
        ):
            charge = counter.cell_bound(cells)
            if charge is not None and charge < budget:
                brief = {**packet, "data": {**data, "cells": []}}
                if counter.fits_json(brief, budget - charge):
                    continue
        if counter.fits_json(packet, budget):
            continue
        del packet["links"]
        packet["link_refs"] = indices
        if not counter.fits_json(packet, budget):
            del packet["link_refs"]
