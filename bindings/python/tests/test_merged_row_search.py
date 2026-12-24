"""A merged row label and the same site names repeated in each group, under nested column names."""

import re

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill.layers import UNIT
from test_heading_cells import document, html
from test_merged_passages import word
from test_merged_sheets import book
from xlsxwriter.utility import xl_range

ZONES = ("Cedar", "Ash", "Sycamore", "Laurel")
SITES = ("Bow", "Ridge", "Grove", "Spring", "Hill", "Dune")


def stock(path, groups=ZONES, sites=SITES, merged=True):
    rows = [
        ["Zone", "Site", "West", None, None, None, "East", None, None, None],
        [None, None, "High", None, "Low", None, "High", None, "Low", None],
        [None, None, *(["Rate", "Sales"] * 4)],
    ]
    spans = [(1, 1, 3, 1), (1, 2, 3, 1), (1, 3, 1, 4), (1, 7, 1, 4)]
    spans.extend((2, i, 1, 2) for i in range(3, 11, 2))
    for g, group in enumerate(groups):
        if merged:
            spans.append((len(rows) + 1, 1, len(sites), 1))
        for i, site in enumerate(sites):
            start = 50000 + g * 1000 + i * 10
            rows.append([group if not merged or i == 0 else None, site, *range(start, start + 8)])
    if path.suffix == ".xlsx":
        areas = [xl_range(r - 1, c - 1, r + h - 2, c + w - 2) for r, c, h, w in spans]
        book(path, rows, areas, heads=3)
    elif path.suffix == ".docx":
        cells = [[str(x) if x is not None else "" for x in row] for row in rows]
        word(path, cells, [(r - 1, c - 1, r + h - 2, c + w - 2) for r, c, h, w in spans])
    else:
        path.write_bytes(html(rows, spans) if path.suffix == ".html" else document("ods", rows, spans))
    (item,) = doctwill.ingest(path)
    assert item.status == "ok"
    return [p for p in item.chunks if p["kind"] in ("row", "table")]


@pytest.mark.parametrize("extension", ["html", "docx", "ods", "xlsx"])
def test_search_rows_do_not_mix_places_under_different_merged_labels(tmp_path, extension):
    (packet,) = stock(tmp_path / f"stocks.{extension}")
    units = packet.units
    for unit in units:
        start, end = unit["span"]
        left, right = unit["excerpt_span"]
        assert left <= start < end <= right
        assert unit["excerpt"][unit["lead"] :] == packet["text"][left:right]
        assert set(unit["source_ids"]) <= set(unit["excerpt_source_ids"])
        assert count_tokens(unit["text"]) <= UNIT
    for g, group in enumerate(ZONES):
        for i, site in enumerate(SITES):
            # The product names repeat under all four labels. Each pair should identify one hit.
            terms = {group, site, "East", "Low", "Sales"}
            matches = [u for u in units if terms <= set(re.findall(r"\w+", u["text"]))]
            assert len(matches) == 1
            hit = matches[0]
            assert all(other not in hit["text"] for other in ZONES if other != group)
            wanted = str(50000 + g * 1000 + i * 10 + 7)
            stretch = packet["text"][slice(*hit["span"])]
            assert wanted in stretch
            # A single header row carries the whole path from group to leaf.
            assert re.search(r"East(?: / | )Low(?: / | )Sales", hit["excerpt"])


@pytest.mark.parametrize("extension", ["html", "xlsx"])
def test_short_groups_stay_together_and_plain_repeats_do_not_start_groups(tmp_path, extension):
    path = tmp_path / f"stocks.{extension}"
    (small,) = stock(path, ZONES[:2], SITES[:2])
    assert len(small.units) == 1
    (plain,) = stock(path, merged=False)
    assert any(sum(zone in unit["text"] for zone in ZONES) > 1 for unit in plain.units)
