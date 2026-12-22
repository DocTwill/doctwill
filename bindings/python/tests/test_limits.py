"""limits= gives ingest(), convert() and convert_all() the reading limits of Loader by their names."""

import inspect
import json
import tracemalloc
from pathlib import Path

import doctwill
import pytest
from doctwill._convert import LIMITS, _message

xlsxwriter = pytest.importorskip("xlsxwriter")


@pytest.fixture
def workbook(tmp_path):
    path = tmp_path / "parts.xlsx"
    with xlsxwriter.Workbook(path) as book:
        sheet = book.add_worksheet("Parts")
        for row in range(40):
            sheet.write_row(row, 0, [f"P-{row + 1}", row])
    return path


@pytest.fixture
def table(tmp_path):
    path = tmp_path / "parts.csv"
    path.write_text("".join(f"P-{row + 1},{row}\n" for row in range(40)))
    return path


def test_the_names_are_those_of_loader():
    names = {name for name in inspect.signature(doctwill.Loader).parameters if name.startswith("max_")}
    assert names - {"max_video_seconds", "max_video_calls"} == set(LIMITS)
    for name in LIMITS:
        doctwill.Loader(**{name: 1})
    for door in (doctwill.ingest, doctwill.convert, doctwill.convert_all):
        assert list(inspect.signature(door).parameters)[-1] == "limits"


@pytest.mark.parametrize("name", ["workbook", "table"])
def test_every_door_reads_up_to_the_limit_that_it_is_given(name, request, tmp_path):
    path = request.getfixturevalue(name)
    limits = {"max_cells": 21}
    doc = doctwill.load(path, **limits)
    (reached,) = doc.warnings
    assert "max_cells (21) is reached" in reached and "P-9" in doc.content and "P-39" not in doc.content

    (item,) = doctwill.ingest(path, limits=limits)
    told = " ".join(packet["text"] for packet in item.chunks)
    assert item.status == "partial" and any("max_cells (21) is reached" in w for w in item.warnings)
    assert "P-9" in told and "P-39" not in told

    for to in ("markdown", "text", "html", "xml", "json", "chunks"):
        with pytest.warns(doctwill.IncompleteWarning, match=r"max_cells \(21\) is reached"):
            out = doctwill.convert(path, to, limits=limits)
        assert "P-9" in str(out) and "P-39" not in str(out), to
        (item,) = doctwill.convert_all([path], to, limits=limits)
        assert item.status == "partial" and item.output == out, to
        assert "P-39" in str(doctwill.convert(path, to)), to


def test_a_limit_larger_than_any_count_is_none(table):
    assert doctwill.convert(table, limits={"max_cells": 10**30}) == doctwill.convert(table)


def test_the_limit_of_the_text_holds_for_what_is_written(table):
    size = len(doctwill.convert(table, "json"))
    assert size > 2 * len(doctwill.convert(table))
    limits = {"max_output_bytes": size - 1}
    with pytest.raises(doctwill.LimitError, match=rf"exceeded max_output_bytes \({size - 1}\)"):
        doctwill.convert(table, "json", limits=limits)
    (item,) = doctwill.convert_all([table], "json", limits=limits)
    assert item.status == "limit" and item.output is None
    assert json.loads(doctwill.convert(table, "json", limits={"max_output_bytes": size}))["blocks"]


def test_an_error_names_the_limit_that_can_be_raised(table):
    with pytest.raises(doctwill.LimitError) as seen:
        doctwill.convert(table, limits={"max_input_bytes": 100})
    assert str(seen.value) == (
        "parts.csv is beyond a reading limit (exceeded max_input_bytes (100)); "
        "give a larger one, for example limits={'max_input_bytes': 200}."
    )
    # No option raises this one.
    fixed = doctwill.LimitError("exceeded xml_nodes (4000000)")
    assert _message(fixed, "a.odt") == "a.odt is beyond a fixed reading limit (exceeded xml_nodes (4000000))."


@pytest.mark.parametrize(
    "limits, error, words",
    [
        ({"max_block": 5}, ValueError, "Unknown limit 'max_block'. Did you mean 'max_blocks'? Choose from"),
        ({"size": 5}, ValueError, "Unknown limit 'size'. Choose from max_input_bytes, "),
        ({7: 5}, ValueError, "Unknown limit 7. Choose from max_input_bytes, "),
        ({"max_blocks": -1}, ValueError, "limits['max_blocks'] is a whole number of at least 0, not -1."),
        ({"max_blocks": 1.5}, ValueError, "limits['max_blocks'] is a whole number of at least 0, not 1.5."),
        ({"max_blocks": True}, ValueError, "limits['max_blocks'] is a whole number of at least 0, not True."),
        ({"max_blocks": None}, ValueError, "limits['max_blocks'] is a whole number of at least 0, not None."),
        (5, TypeError, "limits is a dictionary such as {'max_blocks': 3000000}, not int."),
        ([("max_blocks", 5)], TypeError, "limits is a dictionary such as {'max_blocks': 3000000}, not list."),
    ],
)
def test_a_wrong_limit_is_refused_before_anything_is_read(limits, error, words):
    missing = Path("no-such-file.csv")
    for call in (
        lambda: list(doctwill.ingest(missing, limits=limits)),
        lambda: doctwill.convert(missing, limits=limits),
        lambda: list(doctwill.convert_all(missing, limits=limits)),
    ):
        with pytest.raises(error) as seen:
            call()
        assert str(seen.value).startswith(words)


def test_a_file_beyond_the_limit_is_not_taken_into_memory(tmp_path):
    path = tmp_path / "long.txt"
    path.write_bytes(b"Pump checked.\n" * 400_000)
    for to in ("text", "chunks"):
        tracemalloc.start()
        try:
            with pytest.raises(doctwill.LimitError, match="max_input_bytes"):
                doctwill.convert(path, to, limits={"max_input_bytes": 1000})
            _, peak = tracemalloc.get_traced_memory()
        finally:
            tracemalloc.stop()
        assert peak < 1_000_000, to
