"""Tables, underlined headings and the data at the beginning of a Markdown file. Its text never changes."""

import doctwill
import pytest


def load(text):
    doc = doctwill.load_bytes("notes.md", text.encode())
    assert doc.content == text
    return doc


def blocks(doc):
    return [(b["kind"], doc.content[b["start"] : b["end"]]) for b in doc.blocks]


TABLES = [
    ["| Part | Weight |", "| --- | ---: |", "| Seal | 12 g |", "| Shaft | |"],
    ["|Part|Weight|", "|:-|:-:|", "|Seal|12 g|", "|Shaft||"],
    ["Part | Weight", "---- | ------", "Seal | 12 g", "Shaft |"],
    ["Part | Weight |", "-|:-:|", "Seal | 12 g |", "Shaft | - |"],
    ["| Part | Weight", "|---|---", "| Seal | 12 g", "| Shaft | -"],
    ["  | Part | Weight |", "  |---|---|", "  | Seal | 12 g | extra |", "  | Shaft |"],
]


@pytest.mark.parametrize("lines", TABLES)
def test_a_table_has_rows_and_names(lines):
    doc = load("\n".join(["Before", "", *lines, "", "After"]))
    assert blocks(doc) == [
        ("text", "Before"),
        ("table_header", "\n".join(lines[:2]).strip()),
        ("table_row", lines[2].strip()),
        ("table_row", lines[3].strip()),
        ("text", "After"),
    ]
    (table,) = doc.tables
    assert (table["rows"], table["columns"], table["headers"]) == (3, 2, ["Part", "Weight"])
    assert (table["start_block"], table["end_block"]) == (1, 4)
    assert table["source"] == {"type": "lines", "first": 3, "last": 6}
    assert [b["source"]["last"] for b in doc.blocks] == [1, 4, 5, 6, 8]


@pytest.mark.parametrize(
    "text",
    [
        # No line of dashes, another number of cells, code, and a rule under a sentence with a bar
        "| a | b |\n| c | d |",
        "| a | b |\n| --- |\n| c | d |",
        "```\n| a | b |\n| --- | --- |\n```",
        "Either | or\n\n---\n\nText",
        "cat a | grep b\n- c",
    ],
)
def test_other_lines_with_bars_are_no_table(text):
    assert not load(text).tables


@pytest.mark.parametrize("lines", TABLES)
def test_every_way_out_has_the_rows_of_a_table(tmp_path, lines):
    path = tmp_path / "notes.md"
    path.write_text("\n".join(["Before", "", *lines, "", "After"]), encoding="utf-8")
    text = doctwill.convert(path, to="text")
    rows = [line.split("\t")[:2] for line in text.split("\n") if "\t" in line or line == "Shaft"]
    assert [row[0] for row in rows] == ["Part", "Seal", "Shaft"]
    assert [row[1] for row in rows[:2]] == ["Weight", "12 g"]
    for to in ("html", "xml"):
        page = doctwill.convert(path, to=to)
        assert all(f">{cell}<" in page for cell in ("Part", "Weight", "Seal", "12 g", "Shaft")), page


def test_only_the_second_line_of_a_table_is_its_rule():
    doc = load("| Part | Weight |\n| --- | --- |\n| Seal | 12 g |\n| --- | --- |\n| - | - |\n")
    assert doc.tables[0]["rows"] == 4
    assert doc.render("text") == "Part\tWeight\nSeal\t12 g\n---\t---\n-\t-\n"


def test_a_table_ends_where_another_part_begins():
    doc = load("| a |\n| --- |\n| b |\n# Next\n| c |\n| --- |\nText\n\n|  |  |\n|--|--|\n| x | y |")
    assert [(t["rows"], t["headers"], t["header_rows"]) for t in doc.tables] == [
        (2, ["a"], [1]),
        (1, ["c"], [1]),
        (2, [], []),
    ]
    assert [kind for kind, _ in blocks(doc)][2:5] == ["heading", "table_header", "text"]


@pytest.mark.parametrize("bar", ["| ", "", "<b>new</b> "])
@pytest.mark.parametrize("end", ["\n", "\r\n"])
def test_each_passage_of_a_long_table_names_its_columns(tmp_path, bar, end):
    rows = "".join(f"{bar}Part {i} | {i} g | Grade \\| {i % 7}\n" for i in range(600))
    path = tmp_path / "parts.md"
    rule = "| --- | --- | ---" if bar == "| " else "--- | --- | ---"
    text = f"# Pump parts\n\n{bar}Name | Weight | Steel\n{rule}\n{rows}\nAfter\n"
    path.write_bytes(text.replace("\n", end).encode())
    (item,) = doctwill.ingest([path])
    tables = [chunk for chunk in item.chunks if chunk["kind"] == "table"]
    assert len(tables) > 2
    for chunk in tables:
        assert "Name | Weight | Steel" in chunk["text"] and "\r" not in chunk["text"]
        assert "Pump parts" in chunk["text"]
    text = "\n".join(chunk["text"] for chunk in item.chunks)
    assert all(f"Part {i} | {i} g" in text for i in range(600))
    assert "After" in text


def test_names_can_lack_the_bars_that_the_line_below_has(tmp_path):
    path = tmp_path / "parts.md"
    path.write_text("Name | Weight\n|-----|-----|\n| Seal | 12 g |\n| Shaft | 840 g |\n", encoding="utf-8")
    (item,) = doctwill.ingest([path])
    (chunk,) = item.chunks
    assert chunk["text"].splitlines()[0].strip("| ") == "Name | Weight"
    assert "| Shaft | 840 g |" in chunk["text"]


def test_the_search_text_of_a_tight_table_has_no_bars(tmp_path):
    path = tmp_path / "parts.md"
    rows = "".join(f"Part {i}|{i} g|Grade {i % 7}\n" for i in range(9))
    path.write_text(f"Name|Weight|Steel\n:--|--:|---\n{rows}", encoding="utf-8")
    (item,) = doctwill.ingest([path])
    (chunk,) = item.chunks
    assert chunk["text"].endswith("Part 8|8 g|Grade 1")
    assert chunk["index_text"].splitlines()[0] == "Name  Weight  Steel"
    assert all(f"Part {i}  {i} g  Grade {i % 7}" in chunk["index_text"] for i in range(9))


def test_underlined_headings():
    text = "Pump\n====\n\nIntro\nof two lines\n---\n\nCare of the pump\n---\nOil it.\n\n- entry\n---\n\n1. entry\n---\n\nRest"
    doc = load(text)
    assert [
        (b["level"], doc.content[b["start"] : b["end"]]) for b in doc.blocks if b["kind"] == "heading"
    ] == [
        (1, "Pump"),
        (2, "Care of the pump"),
    ]
    assert doc.metadata["header_count"] == 2
    assert ("text", "====") not in blocks(doc)


def test_underlined_headings_stand_above_their_passages(tmp_path):
    path = tmp_path / "pump.md"
    path.write_text(
        "Pump manual\n===\n\nCare\n---\n\n" + "Oil the shaft of the pump. " * 400, encoding="utf-8"
    )
    (item,) = doctwill.ingest([path], chunk_size=512)
    assert len(item.chunks) > 1
    assert all(chunk["text"].startswith("Pump manual") and "Care" in chunk["text"] for chunk in item.chunks)
    assert not any("===" in chunk["text"] or "---" in chunk["text"] for chunk in item.chunks)


@pytest.mark.parametrize(
    ("front", "properties"),
    [
        (
            '---\ntitle: "The \\"big\\" pump"\n# comment\nauthor: Kim\ndate: 2026-01-02\nweight: 10\n---',
            {"title": 'The "big" pump', "author": "Kim", "created": "2026-01-02"},
        ),
        (
            "---\ntitle: 'Kim''s pump' \ndescription: A pump # so far\ntags: [a, b]\n...",
            {"title": "Kim's pump", "description": "A pump"},
        ),
        ('+++\ntitle = "Pump"\n+++', {"title": "Pump"}),
        ("---\nnested:\n  title: No\ntitle: >\n  Folded\n---", None),
        # Not at the beginning of the file, or without an end
        ("Text\n\n---\ntitle: No\n\n---", None),
        ("---\ntitle: No\n", None),
    ],
)
def test_what_a_file_says_about_itself(front, properties):
    doc = load(f"{front}\n\n# Care\n\nOil the shaft.")
    assert doc.metadata.get("properties") == properties
    assert [text for kind, text in blocks(doc) if kind == "heading"] == ["# Care"]


def test_the_title_of_a_file_stands_on_its_passages(tmp_path):
    path = tmp_path / "pump.md"
    path.write_text(
        "---\ntitle: Pump manual\n---\n\n## Care\n\n" + "Oil the shaft every week. " * 400, encoding="utf-8"
    )
    (item,) = doctwill.ingest([path], chunk_size=512)
    units = [text for text, _ in item.records()]
    assert len(units) > 1 and all("Pump manual" in text for text in units)


def test_a_row_can_begin_with_a_sign_of_another_block(tmp_path):
    path = tmp_path / "notes.md"
    rows = ["`a | b` | code", "~5 | about", "#5 | number", "``x`` | code"]
    ends = ["# Title | x", "> quote | x", "``` a | x", "~~~ a | x"]
    for end in ends:
        text = "\n".join(["Sign | Sense", "--- | ---", *rows, end])
        doc = load(text)
        (table,) = doc.tables
        assert table["rows"] == 5 and [b["kind"] for b in doc.blocks].count("table_row") == 4
    path.write_text(text, encoding="utf-8")
    page = doctwill.convert(path, to="html")
    assert all(f"<td>{cell}</td>" in page for cell in ("~5", "about", "#5", "number", "<code>x</code>"))
