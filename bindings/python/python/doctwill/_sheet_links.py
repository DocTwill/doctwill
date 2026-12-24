"""Keep destinations beside the cited cells without turning addresses into search terms."""

from __future__ import annotations

import re
from bisect import bisect_left
from collections import defaultdict
from urllib.parse import unquote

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
    overflow = {}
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
            # A nearly full packet already has an id. Keep a reference by
            # that id alongside the catalog without evicting cited cells.
            overflow[packet["id"]] = indices
    return overflow


def model_text(packet, limit):
    """Keep the complete cited text, then give cell destinations if there is room.

    The suffix belongs only to the model view. Search units and offsets still
    describe the unmodified prefix. Large inventories stay in packet fields.
    """
    text = packet["text"]
    if not (links := packet.get("links")):
        return text
    # One address can be shared by many cells. Group within sheets, keeping
    # first appearance order and never making a range of disjoint positions.
    grouped = defaultdict(dict)
    for link in links:
        address = link.get("address", "")
        cell, sheet = link.get("cell"), link.get("sheet")
        if not (cell and sheet and _CELL.fullmatch(cell) and _external(address)):
            continue
        if not sheet.isprintable() or address == link.get("text", "").strip():
            continue
        grouped[sheet, address][cell] = None
    if not grouped:
        return text
    counter = _TokenCounter()
    room = min(limit // 4, limit - counter(text))
    if room <= 0:
        return text
    lines = []
    for (sheet, address), cells in grouped.items():
        quoted = sheet.replace("'", "''")
        line = f"\n'{quoted}'!{', '.join(cells)}  {address}"
        cost = counter(line)
        if cost <= room:
            lines.append(line)
            room -= cost
            if not room:
                break
    candidate = text + "".join(lines)
    return candidate if lines and counter.fits(candidate, limit) else text


_CELL = re.compile(r"[A-Z]{1,3}[1-9][0-9]{0,6}")
_WEB = re.compile(r"(?:https?|ftps?)://([^/?#]+)(?:[/?#].*)?", re.IGNORECASE)
_CONTACT = re.compile(r"(?:mailto|tel|sms|callto):.+", re.IGNORECASE)
_PARAMETER = re.compile(r"[?#&;]([^?#&;=]*)=")
_ESCAPE = re.compile(r"%[0-9A-Fa-f]{2}")
_SENSITIVE = frozenset(
    (
        "pw",
        "key",
        "pass",
        "passwd",
        "pwd",
        "sig",
        "auth",
        "authorization",
        "bearer",
        "clientid",
        "accesskeyid",
        "keypairid",
        "subscriptionkey",
        "accountkey",
        "sessionid",
    )
)
_SUFFIXES = (
    "password",
    "token",
    "secret",
    "signature",
    "credential",
    "credentials",
    "apikey",
    "accesskey",
    "privatekey",
    "clientkey",
)


def _sensitive(address):
    # Decode separators as well as names. Hand deeply nested escapes to
    # the structured inventory only. Never rewrite the displayed address.
    decoded = address
    for _ in range(2):
        if "%" not in decoded:
            break
        decoded = unquote(decoded)
    if _ESCAPE.search(decoded) or not decoded.isprintable():
        return True
    for name in _PARAMETER.findall(decoded):
        key = "".join(char for char in name.casefold() if char.isalnum())
        if key in _SENSITIVE or key.endswith(_SUFFIXES):
            return True
    web = _WEB.fullmatch(decoded)
    return bool(web and "@" in web[1])


def _external(address):
    # A destination is a single piece of data. Do not emit markup, local
    # paths, URL credentials, control characters or bidirectional overrides.
    if len(address) > 2048 or not address.isprintable() or any(c.isspace() or c in '<>"\\' for c in address):
        return False
    if _sensitive(address):
        return False
    web = _WEB.fullmatch(address)
    return "@" not in web[1] if web else _CONTACT.fullmatch(address) is not None
