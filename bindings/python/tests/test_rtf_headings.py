"""Headings of RTF files that no style names, and styles for headings that serve for text. The files are made here."""

import doctwill
import pytest

TEXT = "The quay was measured in spring, and two of its piles were found to be broken."
MORE = "The harbour master closes the road to the quay on the day before the new piles come in."
STYLES = r"{\stylesheet{\s0 Normal;}{\s1\outlinelevel0 heading 1;}{\s2\outlinelevel1 heading 2;}{\s5 Title;}{\s9 caption;}{\s10 toc 1;}}"
COLORS = r"{\colortbl;\red0\green0\blue0;\red31\green78\blue121;}"


def read(*rows, head=""):
    """Rows are texts, or a look and a text."""
    rows = [("", row) if isinstance(row, str) else row for row in rows]
    body = "".join(rf"\pard\plain {look} {text}\par" for look, text in rows)
    return doctwill.load_bytes("quay.rtf", (r"{\rtf1\ansi " + head + body + "}").encode("ascii"))


def headings(*rows, **options):
    return [line for line in read(*rows, **options).content.split("\n") if line.startswith("#")]


def test_a_title_and_headings_set_apart_by_hand():
    doc = read((r"\qc\b\fs32", "Repair of the quay"), (r"\b", "Survey"), TEXT, (r"\b", "Roads"), MORE)
    assert doc.content.split("\n\n") == ["# Repair of the quay", "## Survey", TEXT, "## Roads", MORE]
    kinds = [(block["kind"], block.get("level")) for block in doc.blocks]
    assert kinds == [("heading", 1), ("heading", 2), ("text", None), ("heading", 2), ("text", None)]


@pytest.mark.parametrize("look", [r"\b", r"\fs32", r"\caps", r"\ul", r"\ulw"])
def test_each_look_that_sets_a_line_apart(look):
    assert headings(MORE, (look, "Piles"), TEXT) == ["# Piles"]
    # It ends with its group, and so it does where the file takes it back.
    off = {r"\fs32": r"\fs24", r"\ulw": r"\ulnone"}.get(look, look + "0")
    assert not headings(MORE, (look + off, "Piles"), TEXT)
    assert not headings(MORE, ("{" + look + " }", "Piles"), TEXT)


@pytest.mark.parametrize("look", [r"\qc", r"\i", r"\cf2"])
def test_a_faint_look_is_one_of_headings_only_if_it_comes_back(look):
    for times in (2, 3):
        rows = [row for name in ("Piles", "Cranes", "Roads")[:times] for row in ((look, name), TEXT)]
        assert len(headings(MORE, *rows, head=COLORS)) == (3 if times == 3 else 0)


def test_black_is_no_color_of_its_own():
    rows = [row for name in ("Piles", "Cranes", "Roads") for row in ((r"\cf1", name), TEXT)]
    assert not headings(MORE, *rows, head=COLORS)


def test_what_a_heading_keeps_and_what_it_loses():
    link = r'{\field{\*\fldinst HYPERLINK "https://example.org/piles"}{\fldrslt Piles}}'
    note = r"\chftn{\footnote\pard\plain \chftn Of wood}"
    doc = read(MORE, (r"\b", link + r" of the {\i old} quay{\super 2}" + note), TEXT)
    assert doc.content.split("\n\n") == [
        MORE,
        "# [Piles](https://example.org/piles) of the old quay<sup>2</sup>[^1]",
        TEXT,
        "[^1]: Of wood",
    ]


def test_numbers_and_entries_of_a_list():
    label = r"{\listtext\pard\plain %s\tab}\ls1"
    rows = [(label % "1." + r"\b", "Survey"), TEXT, (label % "2." + r"\b", "Roads"), TEXT]
    assert headings(MORE, *rows) == ["# 1. Survey", "# 2. Roads"]
    # The points of a list, one below the other
    rows = [(label % f"{n}." + r"\b", name) for n, name in enumerate(["Survey", "Roads", "Piles"], 1)]
    assert not headings(MORE, *rows, TEXT)
    assert headings(
        MORE, (r"\b", "3.1 Wood"), TEXT, (r"\b", "3.2 Iron"), TEXT, (r"\b", "4. Gates"), TEXT
    ) == [
        "## 3.1 Wood",
        "## 3.2 Iron",
        "# 4. Gates",
    ]


def test_a_title_in_two_lines_is_one():
    rows = [(r"\qc\b\fs32", "Repair of the quay"), (r"\qc\b\fs32", "in the northern harbour"), TEXT]
    assert read(*rows).content.split("\n\n") == ["# Repair of the quay in the northern harbour", TEXT]


def test_cells_captions_and_the_entries_of_contents_are_none():
    cell = r"\trowd\cellx3000\cellx6000 \pard\intbl\b Piles\cell\pard\intbl 12\cell\row "
    doc = doctwill.load_bytes(
        "quay.rtf", (r"{\rtf1\ansi \pard " + TEXT + r"\par " + cell + r"\pard " + MORE + r"\par}").encode()
    )
    assert "#" not in doc.content
    assert not headings(TEXT, (r"\s9\b", "The old quay"), MORE, (r"\s10\b", "Survey"), MORE, head=STYLES)


def test_the_style_for_the_title_of_a_document():
    rows = [(r"\s5", "Repair of the quay"), "Third part", TEXT, (r"\b", "Roads"), MORE]
    assert headings(*rows, head=STYLES) == ["# Repair of the quay", "## Roads"]
    # The lines of a form in that style
    assert not headings(*[(r"\s5", f"Pile {number}") for number in range(5)], TEXT, head=STYLES)


def test_a_box_beside_the_text_is_not_between_a_heading_and_its_text():
    box = r"{\shp{\*\shpinst{\shptxt \pard\plain Beside the quay\par}}}"
    doc = read(MORE, (r"\b", "Piles" + box), TEXT)
    assert doc.content.split("\n\n") == [MORE, "# Piles", "Beside the quay", TEXT]


def test_very_long_paragraphs():
    long = " ".join([TEXT, MORE] * 20)
    assert headings(MORE, (r"\b", "Piles"), long, (r"\s1", long), (r"\s1", "Roads"), TEXT, head=STYLES) == [
        "# Piles",
        "# Roads",
    ]


def test_hidden_lines_are_not_there():
    doc = read(
        MORE, (r"\b\v", "LEAK"), (r"\b", r"Sur{\v LEAK}vey"), (r"\v", "LEAK " + TEXT), (r"\b", "Roads"), TEXT
    )
    assert "LEAK" not in doc.content
    # Nothing that shows stands below `Survey` but the next heading.
    assert doc.content.split("\n\n")[-2:] == ["# Roads", TEXT]


def test_a_style_for_headings_that_serves_for_text():
    clause = " ".join([TEXT[:-1], "and", MORE[0].lower() + MORE[1:]])
    rows = [(r"\s1", "Rules"), (r"\s2", "4. " + clause), (r"\s2", "5. " + clause), (r"\s1", "Roads"), TEXT]
    assert read(*rows, head=STYLES).content.split("\n\n") == [
        "# Rules",
        "4. " + clause,
        "5. " + clause,
        "# Roads",
        TEXT,
    ]
    # A title can be long, and it can end with a stop.
    long = " ".join(TEXT[:-1].split() + MORE[:-1].split()[:20])
    assert headings((r"\s1", long), TEXT, (r"\s1", "Roads."), MORE, head=STYLES) == ["# " + long, "# Roads."]


def test_a_file_that_states_its_headings_gives_the_level_of_the_others():
    rows = [
        (r"\s1\b\fs32", "Quay"),
        TEXT,
        (r"\b", "Piles"),
        TEXT,
        (r"\s1\b\fs32", "Roads"),
        TEXT,
        (r"\b", "Gates"),
        MORE,
    ]
    assert headings(*rows, head=STYLES) == ["# Quay", "## Piles", "# Roads", "## Gates"]


def test_a_line_that_looks_like_the_headings_of_the_file_has_their_level():
    rows = [
        (r"\s1\b\fs32", "Quay"),
        (r"\s2\b\cf2", "Piles"),
        (r"\b\cf2", "Cranes"),
        (r"\b\fs32\cf1", "Roads"),
        (r"\b", "Gates"),
    ]
    rows = [part for row in rows for part in (row, TEXT)]
    found = headings(*rows, head=STYLES + COLORS)
    # `Gates` is as loud as those of level 2.
    assert found == ["# Quay", "## Piles", "## Cranes", "# Roads", "## Gates"]
    # The title of the document is none of its headings, whatever else looks like it.
    look = r"\b\fs32"
    rows = [(r"\s5" + look, "Rules"), (look, "Quay"), TEXT, (look, "Roads"), MORE]
    assert headings(*rows, head=STYLES) == ["# Rules", "## Quay", "## Roads"]


def test_numbers_that_follow_each_other_have_one_level():
    large, small = r"\b\fs32", r"\b"
    rows = [(r"\b\fs40", "Rules")]
    for name, look in [
        ("Article 1", large),
        ("Article 2", small),
        ("Article 4", small),
        ("Article 5", large),
    ]:
        rows += [(look, name), TEXT]
    found = headings(*rows)
    assert found[0] == "# Rules" and len(found) == 5
    assert len({line.count("#") for line in found[1:]}) == 1
