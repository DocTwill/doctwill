"""A whole hidden step takes no number. A hidden run in a step does not hide that step."""

import struct

import doctwill
import pytest
from test_word_binary import BODY, HIDDEN, word_97


def doc(before, hidden, after):
    # A single-level list starting at 1, with the number followed by a period.
    definition = struct.pack("<HI4x9HH", 1, 53, *([0xFFF] * 9), 1)
    level = struct.pack("<I2xB21xH", 1, 1, 2) + "\0.".encode("utf-16-le")
    override = struct.pack("<II12xI", 1, 53, 0xFFFFFFFF)
    tables = [(0x2E2, definition + level), (0x2EA, override)]
    mark = struct.pack("<HHHB", 0x460B, 1, 0x260A, 0)
    runs = [(before, b""), (hidden, HIDDEN), (after, b"")]
    return word_97({BODY: runs}, tables=tables, marks=[(0, mark)] * 4, wide=True)


def step(number, text, *, list_id=1, level=0):
    return rf"\pard\plain{{\listtext\pard\plain {number}.\tab}}\ls{list_id}\ilvl{level} {text}\par "


def rtf(*steps):
    return (r"{\rtf1\ansi " + "".join(steps) + "}").encode()


@pytest.mark.parametrize(
    "suffix, data",
    [
        ("doc", doc("Open\r", "LEAK\r", "Rinse\rClose\r")),
        # Some writers put the mark before the hidden words in the same hidden run.
        ("doc", doc("Open", "\rLEAK", "\rRinse\rClose\r")),
        ("rtf", rtf(step(1, "Open"), step(2, r"\v LEAK"), step(3, "Rinse"), step(4, "Close"))),
    ],
    ids=["doc-end", "doc-start", "rtf"],
)
def test_a_hidden_item_and_its_mark_do_not_count(tmp_path, suffix, data):
    path = tmp_path / f"steps.{suffix}"
    path.write_bytes(data)
    loaded = doctwill.load(path)
    expected = "1. Open\n2. Rinse\n3. Close"
    assert loaded.content == expected
    assert loaded.metadata["hidden_content"] == {"text": 1}
    (item,) = doctwill.ingest(path)
    assert [chunk["text"] for chunk in item.chunks] == [expected]


def test_a_hidden_run_by_itself_does_not_change_the_count():
    for data, suffix in [
        (doc("Open", "\rLEAK", "Turn\rRinse\rClose\r"), "doc"),
        (rtf(step(1, "Open"), step(2, r"{\v LEAK}Turn"), step(3, "Rinse"), step(4, "Close")), "rtf"),
    ]:
        assert doctwill.load_bytes("steps." + suffix, data).content == "1. Open\n2. Turn\n3. Rinse\n4. Close"
    # The words are hidden, the mark is visible. The following item keeps its number.
    for data, suffix in [
        (doc("Open\r", "LEAK", "\rRinse\rClose\r"), "doc"),
        (rtf(step(1, "Open"), step(2, r"{\v LEAK}"), step(3, "Rinse"), step(4, "Close")), "rtf"),
    ]:
        text = doctwill.load_bytes("steps." + suffix, data).content.replace("\\", "")
        assert [line for line in text.splitlines() if line][-2:] == ["3. Rinse", "4. Close"]
        assert "LEAK" not in text


def test_a_hidden_rtf_number_only_changes_its_own_sequence():
    data = rtf(
        step(7, "Open"),
        step(8, r"\v LEAK"),
        step(9, r"\v LEAK"),
        step(10, "Other", list_id=2),
        step(10, "Inner", level=1),
        step(10, "Rinse"),
        step(11, "Close"),
        step(1, "Restart"),
        step(2, "End"),
    )
    text = doctwill.load_bytes("steps.rtf", data).content.replace("\\", "")
    assert [line.strip() for line in text.splitlines() if line] == [
        "7. Open",
        "10. Other",
        "10. Inner",
        "8. Rinse",
        "9. Close",
        "1. Restart",
        "2. End",
    ]


@pytest.mark.parametrize(
    "before, after, expected",
    [
        ("2", "2", "2"),  # Already corrected by the writer.
        ("2", "8", "8"),  # A deliberate jump.
        ("09", "10", "09"),  # Keep the padding across a change of width.
        ("2", "B", "B"),  # A different kind of label.
    ],
)
def test_cached_rtf_numbers_follow_the_label_format(before, after, expected):
    data = rtf(step(before, r"\v LEAK"), step(after, "Open"))
    text = doctwill.load_bytes("steps.rtf", data).content.replace("\\", "")
    assert text == f"{expected}. Open"
