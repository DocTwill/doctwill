"""A passage shows a heading with its signs, as `load()` does."""

import doctwill
import pytest

COAL = "The depot at Aldby stores coal for the winter, and the yard behind it holds peat."
WOOD = "Wood comes by rail in the autumn and is dried in three barns near the river."


@pytest.mark.parametrize(
    ("name", "text"),
    [
        ("yards.md", f"# Yards\n\n{COAL}\n\n## Depots\n\n{WOOD}\n\n## Barns\n"),
        ("yards.html", f"<h1>Yards</h1><p>{COAL}</p><h2>Depots</h2><p>{WOOD}</p><h2>Barns</h2>"),
    ],
)
def test_a_heading_line_has_the_signs_of_its_level(tmp_path, name, text):
    (tmp_path / name).write_text(text)
    (item,) = doctwill.ingest(tmp_path / name)
    (packet,) = item.chunks
    shown = ["# Yards", COAL, "## Yards › Depots", WOOD, "# Yards", "## Barns"]
    assert packet["text"].split("\n") == shown
    # A heading without text below it is a block of its own.
    assert [packet["text"][slice(*e["span"])] for e in packet["evidence"]] == [COAL, WOOD, "## Barns"]
    # Nobody asks for the signs, so the search does not get them.
    ((index, _),) = item.records()
    assert index.split("\n") == [line.lstrip("# ") for line in shown]
    assert [unit["text"] for unit in packet.units] == [index]
