"""A sign drawn in its own face still belongs to its number on an RTL line."""

import pytest
from test_pdf_numeric_signs import separated


@pytest.mark.parametrize(
    "parts,want",
    [
        (["67", "%"], "67%"),
        (["%", "85"], "85%"),
        (["٤٩", "٪"], "٤٩٪"),
        (["$", "1,340.29"], "$1,340.29"),
        (["€", "743"], "€743"),
        (["₪", "416"], "₪416"),
        (["£", "5", ",", "238", ".", "91"], "£5,238.91"),
    ],
)
def test_a_number_has_its_own_direction(tmp_path, parts, want):
    x = 40
    positions = []
    for part in parts:
        positions.append((b"F" if part[0].isdigit() else b"G", x))
        x += len(part) * 6
    positions.append((b"F", x + 5))
    text = separated(tmp_path, [*parts, "םוכס"], tagged=False, positions=positions)
    assert want in text
    assert text.count(want[0] if not want[0].isdigit() else want[-1]) == 1


def test_a_sign_in_another_column_does_not_change_a_number(tmp_path):
    positions = [(b"G", 40), (b"F", 90), (b"F", 110)]
    text = separated(tmp_path, ["$", "57", "םוכס"], tagged=False, positions=positions)
    assert "$57" not in text


@pytest.mark.parametrize("polarity", ["+", "-"])
def test_signs_shown_apart_do_not_turn_a_number(tmp_path, polarity):
    # The face of the line leaves a blank for the point. The percent sign
    # follows after the next word.
    pieces = ["םוכס", polarity, "7", " ", "5", ".", "שדח", "%"]
    positions = [
        (b"F", 76),
        (b"G", 64),
        (b"F", 46),
        (b"F", 52),
        (b"F", 58),
        (b"G", 52),
        (b"F", 10),
        (b"G", 40),
    ]
    text = separated(tmp_path, pieces, tagged=False, positions=positions)
    assert f"{polarity}7.5%" in text


@pytest.mark.parametrize("tagged", ["line", False])
@pytest.mark.parametrize("unit", ["$", "€", "₪"])
def test_a_unit_shown_with_the_separators_does_not_turn_the_fields(tmp_path, tagged, unit):
    # 1,250.00 beside its unit: the digits with blanks for the separators,
    # then the unit and the separators from another face in one show.
    pieces = ["םוכס", "1", " ", "250", " ", "00", unit, " ", ",", " ", "."]
    digits = [(b"F", 100), (b"F", 46), (b"F", 52), (b"F", 58), (b"F", 76), (b"F", 82)]
    signs = [(b"G", 40), (b"G", 46), (b"G", 52), (b"G", 58), (b"G", 76)]
    text = separated(tmp_path, pieces, tagged=tagged, positions=digits + signs)
    assert "1,250.00" in text
    assert tagged or unit in text


@pytest.mark.parametrize("tagged", ["line", False])
def test_a_blank_under_the_last_field_does_not_turn_the_fields(tmp_path, tagged):
    # The point, a blank under the 4 and the percent sign are one show.
    pieces = ["הדירי", "8", " ", "4", ".", " ", "%"]
    digits = [(b"F", 100), (b"F", 46), (b"F", 52), (b"F", 58)]
    signs = [(b"G", 52), (b"G", 58), (b"G", 64)]
    text = separated(tmp_path, pieces, tagged=tagged, positions=digits + signs)
    assert "8.4" in text
    assert tagged or "%" in text


@pytest.mark.parametrize("tagged", ["line", False])
def test_the_blank_under_the_last_field_can_be_the_only_one(tmp_path, tagged):
    pieces = ["غلبملا", "7", "331", ",", " ", "¥"]
    positions = [(b"F", 100), (b"F", 46), (b"F", 58), (b"G", 52), (b"G", 58), (b"G", 76)]
    text = separated(tmp_path, pieces, tagged=tagged, positions=positions)
    assert "7,331" in text


@pytest.mark.parametrize("tagged", ["line", False])
@pytest.mark.parametrize("sign", [".", ",", ":"])
def test_a_sign_painted_last_into_the_gap_keeps_the_fields(tmp_path, sign, tagged):
    pieces = ["غلبملا", "12", "75", sign]
    positions = [(b"F", 100), (b"F", 46), (b"F", 64), (b"G", 58)]
    assert f"12{sign}75" in separated(tmp_path, pieces, tagged=tagged, positions=positions)


def test_fields_painted_to_the_left_are_not_taken_for_a_decimal_number(tmp_path):
    pieces = ["غلبملا", "75", "12", "."]
    positions = [(b"F", 100), (b"F", 64), (b"F", 46), (b"G", 58)]
    assert "12.75" not in separated(tmp_path, pieces, tagged=False, positions=positions)
