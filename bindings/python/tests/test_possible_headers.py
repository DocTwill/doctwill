"""All-word table rows can supply context without becoming authoritative headers."""

import string

import doctwill
import pytest
from doctwill._native import count_tokens
from test_header_look import KINDS, write


def records():
    return [
        [f"Etta {first}{last}", f"New {last}{first}"] for first in "AB" for last in string.ascii_uppercase
    ]


def made(path, rows):
    if path.suffix == ".doc":
        from test_table_titles import doc

        path.write_bytes(doc(*([row] for row in rows))[1])
    else:
        write(path, rows)
    return path


@pytest.mark.parametrize("kind", KINDS + ["doc"])
def test_possible_column_names_are_tentative_and_keep_their_first_data_row(tmp_path, kind):
    names = ["Name", "Town"]
    rows = [names, *records()]
    path = made(tmp_path / f"members.{kind}", rows)
    table = doctwill.load(path, include_table_cells=True).tables[0]
    assert table["header_rows"] == [] and table["rows"] == len(rows)
    assert [cell["text"] for cell in table["cells"][:2]] == names
    (item,) = doctwill.ingest(path, chunk_size=80)
    assert len(item.chunks) > 1
    hint = "Row 1 (possible header) · Name | Town"
    assert hint not in item.chunks[0]["text"] and "Name" in item.chunks[0]["text"]
    assert hint in item.chunks[-1]["text"]
    assert not any(e.get("header_rows") for p in item.chunks for e in p["evidence"])
    all_rows = "\n".join(p["text"] for p in item.chunks)
    for first, _ in rows[1:]:
        assert all_rows.count(first) == 1
    for text, packet in item.records():
        assert max(count_tokens(text), count_tokens(packet["text"])) <= 80
    (tight,) = doctwill.ingest(path, chunk_size=20)
    assert all("possible header" not in p["text"] and count_tokens(p["text"]) <= 20 for p in tight.chunks)


@pytest.mark.parametrize(
    "start",
    [
        [["Etta May", "Ulm"], ["Vera Cruz", "Lima"], ["Arne Lee", "Bergen"]],
        [["Name", "Vera"], ["City", "Bonn"], ["Role", "Lead"]],
        [["Name", "City"], ["Address", "Pier"], ["Role", "Lead"]],
        [["Contact:", "Vera"], ["Approved:", "July"], ["Occupation:", "Pilot"]],
        [["Person", "Office"], ["Ava", "Office"], ["Beth", "Office"]],
    ],
)
def test_people_and_forms_do_not_recur_as_names(tmp_path, start):
    path = made(tmp_path / "list.docx", start + records())
    (item,) = doctwill.ingest(path, chunk_size=72)
    text = "\n".join(p["text"] for p in item.chunks)
    assert "possible header" not in text
    assert text.count(start[0][0]) == 1


@pytest.mark.parametrize("names", [["Name", "Role"], ["Nom", "Ville"], ["姓名", "職稱"]])
def test_tentative_names_use_a_pair_of_field_roles(tmp_path, names):
    path = made(tmp_path / "staff.docx", [names, *records()])
    (item,) = doctwill.ingest(path, chunk_size=100)
    assert "possible header" in item.chunks[-1]["text"]
    assert " | ".join(names) in item.chunks[-1]["text"]
