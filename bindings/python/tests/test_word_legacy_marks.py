"""List direction, note marks and vertical alignment in legacy Word stories."""

import struct

import doctwill
import pytest
from test_word_6 import DOT, HIDDEN, KINDS, STEP, WINDOWS, look, row, word_6

ACROSS = look(10, 0, after=".", more=bytes([0, 1]))
NOTE = bytes([117, 1])


def cells(mark, i):
    first, second, end = row((0, 2000, 4000), f"drill {i}", f"brush {i}")
    return [(*first, mark), (*second, mark), end]


def read(path, raw):
    path.write_bytes(raw)
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert not any("list labels" in warning for warning in doc.warnings)
    return doc.content, "\n".join(p["text"] for p in item.chunks)


@pytest.mark.parametrize(("magic", "wide"), KINDS)
@pytest.mark.parametrize("across", [False, True])
def test_legacy_tables_count_in_the_direction_stated_by_the_record(tmp_path, magic, wide, across):
    mark = ACROSS if across else STEP
    lines = [*cells(mark, 1), *cells(mark, 2), (0, [("After", b"")], STEP)]
    for text in read(tmp_path / "parts.doc", word_6(lines, magic=magic, wide=wide)):
        assert "1. drill 1" in text and "1. After" in text
        for wanted in (
            ("2. brush 1", "3. drill 2", "4. brush 2")
            if across
            else ("1. brush 1", "2. drill 2", "2. brush 2")
        ):
            assert wanted in text


def test_a_table_cell_with_hidden_text_still_advances_the_count(tmp_path):
    a, b, end = cells(ACROSS, 1)
    a = (0, [("private entry", HIDDEN)], *a[2:])
    lines = [a, b, end, *cells(ACROSS, 2)]
    for text in read(tmp_path / "parts.doc", word_6(lines)):
        assert "private entry" not in text
        assert "2. brush 1" in text and "3. drill 2" in text


def test_a_legacy_footnote_keeps_its_reference_and_its_own_list(tmp_path):
    body = (0, [("See this", b""), ("\2", NOTE), (" first.", b"")], STEP)
    foot = [(0, [("\2", NOTE), (" Prepare", b"")], STEP), (0, [("Mix", b"")], STEP), (0, [("Dry", b"")], DOT)]
    for text in read(tmp_path / "guide.doc", word_6([body, *foot], notes=3)):
        assert "1. See this" in text and "1. Prepare" in text and "2. Mix" in text and "- Dry" in text
    doc = doctwill.load(tmp_path / "guide.doc")
    assert "See this[^1]" in doc.content and "[^1]:" in doc.content


def header_file(mark):
    body = (0, [("Review", b"")], STEP)
    header = [(0, [(label, b"")], mark) for label in ["Print", "Sign"]]
    raw = word_6([body, *header], notes=2)
    # Move the last two paragraphs from the footnote story to the header story.
    start = raw.index(struct.pack("<HH", WINDOWS, 0x65)) + 0x38
    return raw[:start] + bytes(4) + raw[start : start + 4] + raw[start + 8 :]


@pytest.mark.parametrize(
    ("mark", "first", "second"), [(STEP, "1.", "2."), (DOT, "-", "-")], ids=["numbers", "bullets"]
)
def test_the_header_story_has_its_own_numbers_and_bullets(tmp_path, mark, first, second):
    path = tmp_path / "guide.doc"
    markdown, packets = read(path, header_file(mark))
    # A viewer would otherwise continue the preceding body list as 2, 3.
    start = r"1\. Print" if mark == STEP else "- Print"
    assert "1. Review" in markdown and start in markdown and f"{second} Sign" in markdown
    for text in [doctwill.load(path).render("text"), packets]:
        assert f"{first} Print" in text and f"{second} Sign" in text


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_raised_and_lowered_runs_of_old_text(tmp_path, magic, wide):
    lines = [
        (
            0,
            [
                ("Water H", b""),
                ("2", bytes([104, 2])),
                ("O, area in m", b""),
                ("2", bytes([104, 1])),
                (".", b""),
            ],
        )
    ]
    raw = word_6(lines, magic=magic, wide=wide)
    doc = doctwill.load_bytes("water.doc", raw)
    assert "H<sub>2</sub>O" in doc.content and "m<sup>2</sup>" in doc.content


def test_damaged_theme_destinations_are_never_body_text():
    for tag in ("themedata", "colorschememapping"):
        for star in ["", r"\*"]:
            data = r"{\rtf1\ansi left{" + star + "\\" + tag + r" 504B0304{\fldrslt secret}11223344}right}"
            assert doctwill.load_bytes("theme.rtf", data.encode()).content == "leftright"
        data = r"{\rtf1\ansi left" + "\\" + tag + " right}"
        assert "right" in doctwill.load_bytes("text.rtf", data.encode()).content


@pytest.mark.parametrize(("magic", "wide"), KINDS)
def test_a_hidden_note_reference_does_not_reappear_or_lend_its_number_to_the_next(tmp_path, magic, wide):
    body = (0, [("Before", b""), ("\2", NOTE + HIDDEN), (" and after", b""), ("\2", NOTE)])
    first = (0, [("\2", NOTE), (" Secret reference text", b"")])
    second = (0, [("\2", NOTE), (" Public reference text", b"")])
    path = tmp_path / "notes.doc"
    path.write_bytes(word_6([body, first, second], magic=magic, wide=wide, notes=2))
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    assert "Secret reference" not in str(doc.to_dict()) + str(item.chunks)
    assert "Before and after[^" in doc.content
    assert "Public reference text" in doc.content
    assert doc.metadata["hidden_content"]


def test_unmatched_or_non_special_note_signs_do_not_make_references():
    body = (0, [("Before", b""), ("\2", b""), (" and after", b"")])
    note = (0, [("\2", NOTE), (" Unnumbered text", b"")])
    for notes in ([note], [note, note]):
        doc = doctwill.load_bytes("notes.doc", word_6([body, *notes], notes=len(notes)))
        assert "[^" not in doc.content and "Unnumbered text" in doc.content


def test_a_deep_theme_destination_is_skipped_at_its_own_depth_only():
    data = (
        r"{\rtf1\ansi before"
        + "{" * 1500
        + r"{\themedata 504B03{\fldrslt secret}0405}"
        + "}" * 1500
        + "after}"
    )
    assert doctwill.load_bytes("theme.rtf", data.encode()).content == "beforeafter"


def test_superscripts_and_references_can_share_a_paragraph():
    body = (0, [("Quantity in m", b""), ("3", bytes([104, 1])), (" daily", b""), ("\2", NOTE)])
    note = (0, [("\2", NOTE), (" Metered", b"")])
    doc = doctwill.load_bytes("notes.doc", word_6([body, note], notes=1))
    assert "m<sup>3</sup> daily[^1]" in doc.content
    assert "Metered" in doc.content


def test_hidden_and_deleted_parts_of_raised_runs_are_never_reinserted():
    from test_word_6 import DELETED

    parts = [
        ("Area", b""),
        (" private", bytes([104, 1]) + HIDDEN),
        (" discarded", DELETED + bytes([104, 2])),
        (" in m", b""),
        ("2", bytes([104, 1])),
    ]
    doc = doctwill.load_bytes("area.doc", word_6([(0, parts)]))
    assert "Area in m<sup>2</sup>" in doc.content
    assert not any(label in str(doc.to_dict()) for label in ("private", "discarded"))


def test_bullets_in_table_cells_are_independent_of_numbering_direction(tmp_path):
    lines = [*cells(DOT, 1), *cells(DOT, 2)]
    for text in read(tmp_path / "points.doc", word_6(lines)):
        assert "- drill 1" in text and "- brush 2" in text


@pytest.mark.parametrize("limit", [64, 128])
def test_a_small_output_budget_does_not_reveal_the_hidden_footnote(limit):
    body = (0, [("Here", b""), ("\2", NOTE + HIDDEN), (" and here", b""), ("\2", NOTE)])
    first, second = [(0, [("\2", NOTE), (label, b"")]) for label in (" SECRET", " Kept")]
    raw = word_6([body, first, second], notes=2)
    doc = doctwill.load_bytes("small.doc", raw, max_output_bytes=limit)
    assert "SECRET" not in str(doc.to_dict())
    assert "Kept" in doc.content and "[^" in doc.content


def test_a_single_complete_row_can_count_across(tmp_path):
    for text in read(tmp_path / "parts.doc", word_6(cells(ACROSS, 1))):
        assert "1. drill 1" in text and "2. brush 1" in text
