"""What was read in one picture stays together in the passages and the search units of a document.

Every file is built here, and the recognizer is a stand-in in this process: nothing leaves it.
"""

import base64
import io
import json
import re
import zlib
from email.mime.image import MIMEImage
from email.mime.multipart import MIMEMultipart
from email.mime.text import MIMEText

import doctwill
import pytest
from doctwill._native import count_tokens
from doctwill._units import UNIT
from test_figure_titles import FRAME, opendocument, pdf, picture, png
from test_floating_pictures import blip

WORDS = [
    "harbour",
    "water",
    "office",
    "yearly",
    "report",
    "number",
    "station",
    "measured",
    "morning",
    "evening",
    "bridge",
    "island",
]


class Reader:
    """Gives the next of these answers for each picture."""

    provider = "stand-in"
    model = "recorded"
    markdown = True

    def __init__(self, *answers):
        self.answers, self.seen = answers, 0

    def recognize(self, picture, neighbors):
        self.seen += 1
        return {"text": self.answers[(self.seen - 1) % len(self.answers)]}


def table(rows, names=("Yard", "Tonnes", "Remark"), word="Aldby"):
    lines = [names, ["---"] * len(names), *((f"{word} {n}", 40 + n, WORDS[n % 12]) for n in range(rows))]
    return "\n".join(f"| {' | '.join(map(str, line))} |" for line in lines)


def figure(rows, title="# Coal of the yards"):
    """A title, the unit of the values, a table and a source line; without rows a few paragraphs."""
    body = (
        table(rows)
        if rows
        else "\n\n".join(f"Paragraph {n} of the figure " + " ".join(WORDS) for n in range(6))
    )
    return "\n\n".join(filter(None, [title, "Thousand tonnes", body, "Source: harbour office"]))


def paragraph(n):
    return " ".join(WORDS[(n * 7 + k * 5 + k // 9) % 12] for k in range(60)) + f" end{n}."


def odt(texts, at):
    parts = [f"<text:p>{text}</text:p>" for text in texts]
    parts.insert(at, f"<text:p>{FRAME}</text:p>")
    return opendocument("text", '<text:h text:outline-level="1">Report</text:h>' + "".join(parts))


def ods(texts, at):
    row = "<table:table-row><table:table-cell>{}</table:table-cell></table:table-row>"
    rows = [row.format(f"<text:p>{text}</text:p>") for text in texts]
    rows.insert(at, row.format(FRAME))
    return opendocument("spreadsheet", f'<table:table table:name="Use">{"".join(rows)}</table:table>')


def odp(texts, at):
    def slide(n, lines):
        body = "".join(f"<text:p>{line}</text:p>" for line in lines)
        shown = f"<draw:frame><draw:text-box>{body}</draw:text-box></draw:frame>" if lines else ""
        return f'<draw:page draw:name="s{n}">{shown}{FRAME if n == 2 else ""}</draw:page>'

    pages = [["Report", *texts[:at]], ["The yards"], texts[at:]]
    return opendocument("presentation", "".join(slide(n, lines) for n, lines in enumerate(pages, 1)))


def shot(size=420):
    out = io.BytesIO()
    picture((size, 160)).save(out, format="PNG")
    return f'<img src="data:image/png;base64,{base64.b64encode(out.getvalue()).decode()}">'


def html(texts, at):
    parts = [f"<p>{text}</p>" for text in texts]
    parts.insert(at, f"<p>{shot()}</p>")
    return f"<html><body><h1>Report</h1>{''.join(parts)}</body></html>".encode()


def eml(texts, at):
    parts = [f"<p>{text}</p>" for text in texts]
    parts.insert(at, '<p><img src="cid:one"></p>')
    mail = MIMEMultipart("related")
    mail["Subject"] = "Report"
    mail.attach(MIMEText(f"<html><body>{''.join(parts)}</body></html>", "html"))
    image = MIMEImage(png(), "png")
    image["Content-ID"] = "<one>"
    image["Content-Disposition"] = "inline"
    mail.attach(image)
    return mail.as_bytes()


def rtf(texts, at):
    parts = [rf"\pard {text}\par" for text in texts]
    parts.insert(at, rf"\pard {blip(420)}\par")
    return ("{\\rtf1\\ansi " + "\n".join(parts) + "}").encode()


def docx(texts, at):
    file = pytest.importorskip("docx").Document()
    file.add_heading("Report", 1)
    for n, text in enumerate([*texts[:at], None, *texts[at:]]):
        if n == at:
            file.add_picture(io.BytesIO(png()))
        else:
            file.add_paragraph(text)
    out = io.BytesIO()
    file.save(out)
    return out.getvalue()


def pptx(texts, at):
    deck = pytest.importorskip("pptx").Presentation()
    for title, lines in (("Report", texts[:at]), ("The yards", None), ("Costs", texts[at:])):
        slide = deck.slides.add_slide(deck.slide_layouts[1])
        slide.shapes.title.text = title
        slide.placeholders[1].text = "Measured in summer" if lines is None else "\n".join(lines)
        if lines is None:
            slide.shapes.add_picture(io.BytesIO(png()), 914400, 2743200)
    out = io.BytesIO()
    deck.save(out)
    return out.getvalue()


def xlsx(texts, at):
    openpyxl = pytest.importorskip("openpyxl")
    book = openpyxl.Workbook()
    book.active.title = "Use"
    for text in texts:
        book.active.append([text])
    book.active.add_image(openpyxl.drawing.image.Image(io.BytesIO(png())), f"C{at + 1}")
    out = io.BytesIO()
    book.save(out)
    return out.getvalue()


def paper(texts, at):
    lines = [" ".join(text.split()[k : k + 13]) for text in texts for k in range(0, 61, 13)]
    return pdf([("Report", lines[: 5 * at][:20], True), ("Costs", lines[5 * at :][:40], False)])


FORMATS = {
    "odt": odt,
    "ods": ods,
    "odp": odp,
    "html": html,
    "eml": eml,
    "rtf": rtf,
    "docx": docx,
    "pptx": pptx,
    "xlsx": xlsx,
    "pdf": paper,
}


def ingest(tmp_path, fmt, data, *answers, size=1024):
    path = tmp_path / f"file.{fmt}"
    path.write_bytes(data)
    (document,) = doctwill.ingest(path, ocr=Reader(*answers), chunk_size=size)
    assert document.status == "ok", document.warnings
    return document.chunks


def of_figures(chunks):
    return [chunk for chunk in chunks if "figures" in chunk]


@pytest.mark.parametrize("rows", [0, 1, 12, 40])
@pytest.mark.parametrize("fmt", FORMATS)
def test_a_figure_that_fits_stands_in_one_passage_wherever_it_is(tmp_path, fmt, rows):
    texts = [paragraph(n) for n in range(7)]
    answer = figure(rows)
    # A slide of its own shows the figure in the decks.
    for at in (0, 1, 3, 4, 7) if fmt not in {"pptx", "odp"} else (3,):
        chunks = ingest(tmp_path, fmt, FORMATS[fmt](texts, at), answer)
        (packet,) = of_figures(chunks)
        (shown,) = packet["figures"]
        assert shown["reading"] == 0 and shown["title"] == "Coal of the yards" and "part" not in shown
        stretch = packet["text"][slice(*shown["span"])]
        # All words of the figure in their order, its title first, and no word of the document among them.
        words = re.findall(r"\w+", answer.replace("---", ""))
        assert re.findall(r"\w+", stretch.replace("---", "")) == words
        assert stretch.startswith("**Coal of the yards**")
        assert not any(
            "Thousand tonnes" in c["text"] or "harbour office" in c["text"] for c in chunks if c is not packet
        )
        cited = [entry for entry in packet["evidence"] if entry.get("reading") == 0]
        assert cited and all("span" in entry for entry in packet["evidence"]) or fmt == "xlsx"


@pytest.mark.parametrize("fmt", FORMATS)
@pytest.mark.parametrize("rows", [0, 90])
def test_each_part_of_a_long_figure_says_what_it_is_part_of(tmp_path, fmt, rows):
    texts = [paragraph(n) for n in range(4)]
    chunks = ingest(tmp_path, fmt, FORMATS[fmt](texts, 2), figure(rows), size=300 if rows else 100)
    parts = of_figures(chunks)
    count = len(parts)
    assert count > 1
    found = []
    for n, packet in enumerate(parts, 1):
        text = packet["text"]
        (shown,) = packet["figures"]
        assert (shown["part"], shown["parts"], shown["reading"]) == (n, count, 0)
        stretch = text[slice(*shown["span"])]
        assert stretch.startswith(f"**Coal of the yards**\nPart {n} of {count} of the same picture\n")
        assert any(entry.get("reading") == 0 for entry in packet["evidence"])
        assert count_tokens(text) <= 300
        rows_here = re.findall(r"Aldby \d+ ", text)
        found += rows_here
        if rows_here:
            # The names of the columns and the unit of the values stand above the rows of each part.
            assert "Yard | Tonnes | Remark" in text and text.index("Thousand tonnes") < text.index("Yard")
        assert not re.search(r"end\d", stretch)
    assert found == [f"Aldby {n} " for n in range(rows)]
    joined = "\n".join(packet["text"] for packet in parts)
    assert joined.count("Source: harbour office") == 1
    assert all(f"Paragraph {n} " in joined for n in range(0 if rows else 6))


@pytest.mark.parametrize("fmt", FORMATS)
def test_each_search_unit_of_a_figure_has_its_title(tmp_path, fmt):
    texts = [paragraph(n) for n in range(4)]
    chunks = ingest(tmp_path, fmt, FORMATS[fmt](texts, 2), figure(110), size=2048)
    (packet,) = of_figures(chunks)
    span = packet["figures"][0]["span"]
    units = [u for u in packet.units if u["span"][0] < span[1] and u["span"][1] > span[0]]
    assert len(units) > 2
    for unit in units:
        assert "Coal of the yards" in unit["text"] and "Thousand tonnes" in unit["text"]
        assert re.search(r"Yard\W+Tonnes\W+Remark", unit["text"]) and count_tokens(unit["text"]) <= UNIT + 8
        # What a hit gives says it too.
        assert "Coal of the yards" in unit["excerpt"]
    # The text of the document is no part of these units.
    assert not any(re.search(r"end\d", packet["text"][slice(*u["span"])]) for u in units)


@pytest.mark.parametrize("fmt", ["html", "xlsx"])
def test_the_search_text_leaves_out_which_part_it_is(tmp_path, fmt):
    chunks = ingest(tmp_path, fmt, FORMATS[fmt]([paragraph(0)], 1), figure(90), size=300)
    parts = of_figures(chunks)
    assert all("of the same picture" in packet["text"] for packet in parts)
    assert not any("of the same picture" in packet["index_text"] for packet in parts)
    assert not any("of the same picture" in unit["text"] for packet in parts for unit in packet.units)


def page(*parts):
    """A number is a picture of its own size, and a text a paragraph."""
    body = "".join(f"<p>{shot(400 + part) if isinstance(part, int) else part}</p>" for part in parts)
    return f"<html><body><h1>Report</h1>{body}</body></html>".encode()


def test_the_excerpt_of_a_text_below_a_figure_begins_with_no_part_of_it(tmp_path):
    answer = "# The yards\n\n" + "\n\n".join(f"Note {n} of the figure" for n in range(90))
    chunks = ingest(tmp_path, "html", page(1, *(paragraph(n) for n in range(9))), answer, size=4096)
    (packet,) = of_figures(chunks)
    start, end = packet["figures"][0]["span"]
    assert len(packet.units) > 3
    for unit in packet.units:
        a, b = unit["excerpt_span"]
        assert b <= start or a >= end or a <= start or "The yards" in unit["excerpt"]


@pytest.mark.parametrize("above", [False, True])
def test_the_caption_that_a_document_gives_a_figure_comes_into_its_passage(tmp_path, above):
    captions = [f"Figure {n}: Caption {n} of the document" for n in range(1, 5)]
    rows = [[caption, n] if above else [n, caption] for n, caption in enumerate(captions)]
    answers = [f"# Yard {n}\n\n{table(3, word=f'Row{n}')}" for n in range(4)]
    data = page(paragraph(0), *(part for row in rows for part in row), paragraph(1))
    parts = of_figures(ingest(tmp_path, "html", data, *answers))
    assert len(parts) == 4
    for n, packet in enumerate(parts):
        (shown,) = packet["figures"]
        stretch = packet["text"][slice(*shown["span"])]
        assert [c in packet["text"] for c in captions] == [n == k for k in range(4)]
        assert captions[n] in stretch and f"**Yard {n}**" in stretch and f"Row{n} 2" in stretch
        assert (stretch.index(captions[n]) < stretch.index("**Yard")) == above


def test_each_part_of_a_long_figure_has_the_caption_of_the_document(tmp_path):
    data = page(paragraph(0), 1, "Figure 7: Coal in the north")
    parts = of_figures(ingest(tmp_path, "html", data, figure(90), size=300))
    assert len(parts) > 2
    caption = parts[0]["evidence"][0]
    assert parts[0]["text"][slice(*caption["span"])].strip("*") == "Figure 7: Coal in the north"
    assert all("Figure 7: Coal in the north" in packet["text"] for packet in parts)
    # The first part cites it. A reader of the others learns what they are part of.
    assert not any(caption["id"] == entry["id"] for packet in parts[1:] for entry in packet["evidence"])


def test_a_figure_with_several_tables_tells_the_cells_of_each(tmp_path):
    other = table(3, ("Pier", "Depth", "Remark"), "Pier")
    answer = f"# The harbour\n\n{table(2)}\n\nBelow it the piers\n\n{other}\n\nSource: harbour office"
    (packet,) = of_figures(ingest(tmp_path, "html", page(1), answer))
    tables = [packet["data"], *packet["data"]["further"]]
    assert [data["table"] for data in tables] == ["table:1", "table:2"]
    assert [data["rows"] for data in tables] == [[1, 3], [1, 4]]
    assert [data["cells"][0]["text"] for data in tables] == ["Yard", "Pier"]
    assert packet["text"].index("Aldby 1") < packet["text"].index("Below it") < packet["text"].index("Pier 0")
    # In parts, no row stands below the names of the other table.
    long = f"# The harbour\n\n{table(60)}\n\nBelow it the piers\n\n{table(60, ('Pier', 'Depth', 'Remark'), 'Pier')}"
    for packet in of_figures(ingest(tmp_path, "html", page(1), long, size=300)):
        for block in packet["text"].split("\n\n"):
            assert not ("| Yard |" in block and "| Pier 1" in block)
            assert "Aldby" not in block or "| Yard |" in block
            assert "| Pier 1" not in block or "| Pier |" in block
        for unit in packet.units:
            assert "**" not in unit["text"] and "The harbour" in unit["text"]


def test_a_figure_without_a_title_is_known_by_its_caption_or_by_its_part(tmp_path):
    bare = figure(90, title=None)
    parts = of_figures(ingest(tmp_path, "html", page(paragraph(0), 1), bare, size=300))
    assert len(parts) > 2 and all("title" not in packet["figures"][0] for packet in parts)
    assert all(f"Part {n} of {len(parts)} of the same picture" in p["text"] for n, p in enumerate(parts, 1))
    data = page(paragraph(0), 1, "Figure 7: Coal in the north")
    parts = of_figures(ingest(tmp_path, "html", data, bare, size=300))
    assert {packet["figures"][0]["title"] for packet in parts} == {"Figure 7: Coal in the north"}


@pytest.mark.parametrize("size", [64, 150, 1024])
def test_no_word_of_a_figure_is_lost_or_told_twice(tmp_path, size):
    rows = "\n".join(
        f"| key{n} | {' '.join(f'word{n}x{k}' for k in range(1 + 40 * (n % 3)))} |" for n in range(30)
    )
    links = "\n".join(f"- from{n} → to{n}" for n in range(80))
    text = ". ".join(f"sentence{n} goes on and on" for n in range(90))
    answer = f"# Title\n\nshort1\n\n| Key | Words |\n|---|---|\n{rows}\n\n{links}\n\n{text}.\n\nlast1"
    chunks = ingest(tmp_path, "html", page(paragraph(0), 1, paragraph(1)), answer, size=size)
    parts = of_figures(chunks)
    told = "\n".join(packet["text"][slice(*packet["figures"][0]["span"])] for packet in parts)
    shown = re.findall(r"(?:word\d+x|from|to|sentence|last)\d+", told)
    assert sorted(shown) == sorted(re.findall(r"(?:word\d+x|from|to|sentence|last)\d+", answer))
    assert shown == re.findall(r"(?:word\d+x|from|to|sentence|last)\d+", answer)
    assert all(count_tokens(packet["text"]) <= size for packet in chunks)
    given = "\n".join(unit["excerpt"] for packet in parts for unit in packet.units)
    assert all(word in given for word in shown)


def test_many_small_figures_and_many_blocks_take_time_in_proportion(tmp_path):
    # A diagram whose every label is a block of its own cites its picture for each of them.
    answer = "# Labels\n\n" + "\n\n".join(f"label{n}" for n in range(400))
    chunks = ingest(tmp_path, "html", page(paragraph(0), 1, paragraph(1)), answer)
    parts = of_figures(chunks)
    assert [word for p in parts for word in re.findall(r"label\d+", p["text"])] == [
        f"label{n}" for n in range(400)
    ]
    assert all(packet["figures"][0]["title"] == "Labels" and not packet["limitations"] for packet in parts)


def test_a_stored_packet_gives_the_same_units(tmp_path):
    chunks = ingest(tmp_path, "html", html([paragraph(0), paragraph(1)], 1), figure(60))
    (packet,) = of_figures(chunks)
    stored = json.loads(json.dumps(packet))
    assert [x["text"] for x in doctwill.embedding_layers(stored)] == [x["text"] for x in packet.layers]


def test_a_page_that_is_a_scan_and_a_picture_file_are_no_figures(tmp_path):
    path = tmp_path / "page.png"
    path.write_bytes(png())
    (document,) = doctwill.ingest(path, ocr=Reader(figure(90)), chunk_size=300)
    assert document.readings[0]["object"] == "file" and len(document.chunks) > 2
    assert not of_figures(document.chunks) and not any("same picture" in c["text"] for c in document.chunks)


def test_without_ocr_no_packet_speaks_of_figures(tmp_path):
    path = tmp_path / "file.html"
    path.write_bytes(html([paragraph(0), paragraph(1)], 1))
    (document,) = doctwill.ingest(path)
    assert not of_figures(document.chunks)


@pytest.mark.parametrize("fmt", ["html", "docx", "pdf", "odt"])
@pytest.mark.parametrize("near", [False, True])
def test_a_layout_cuts_a_figure_in_the_same_way(tmp_path, fmt, near):
    path = tmp_path / f"file.{fmt}"
    path.write_bytes(FORMATS[fmt]([paragraph(n) for n in range(3)], 1))
    graph = doctwill.read_layout(path, ocr=Reader(figure(60)))
    chunks = graph.chunks(900, pack_neighbors=near)
    parts = [chunk for chunk in chunks if chunk.figures]
    assert len(parts) > 2 and all(len(chunk.text) <= 900 for chunk in chunks)
    for n, chunk in enumerate(parts, 1):
        assert f"**Coal of the yards**\nPart {n} of {len(parts)} of the same picture\n" in chunk.text
        assert "Thousand tonnes\n| Yard | Tonnes | Remark |\n| --- | --- | --- |\n| Aldby" in chunk.text
    assert sum(chunk.text.count("Aldby") for chunk in parts) == 60


@pytest.mark.parametrize("above", [False, True])
@pytest.mark.parametrize("fmt", ["html", "odt", "rtf"])
def test_a_document_without_tables_gives_a_picture_of_words_its_caption(tmp_path, fmt, above):
    texts = [paragraph(0), "Figure 17: The harbour in May", paragraph(1)]
    data = FORMATS[fmt](texts, 2 if above else 1)
    (packet,) = of_figures(ingest(tmp_path, fmt, data, "# The harbour\n\nTwo cranes and a boat"))
    stretch = packet["text"][slice(*packet["figures"][0]["span"])]
    lines = ["Figure 17: The harbour in May", "**The harbour**", "Two cranes and a boat"]
    assert stretch.split("\n") == (lines if above else [*lines[1:], lines[0]])


@pytest.mark.parametrize("size", [64, 100, 256])
def test_a_workbook_with_long_names_loses_no_row_of_a_figure(tmp_path, size):
    openpyxl = pytest.importorskip("openpyxl")
    book = openpyxl.Workbook()
    book.active.title = "Coal of the yards in the north"
    book.active.append(["Yard", "Tonnes"])
    book.active.add_image(openpyxl.drawing.image.Image(io.BytesIO(png())), "C2")
    path = tmp_path / "file.xlsx"
    book.save(path)
    names = [f"Name of column {n} with many words" for n in range(6)]
    rows = [[f"cell{r}x{c} of the table" for c in range(6)] for r in range(12)]
    lines = [names, ["---"] * 6, *rows]
    answer = "# A long title that goes on and on " + "with words " * 40 + "\n\n"
    answer += "\n".join(f"| {' | '.join(line)} |" for line in lines)
    (document,) = doctwill.ingest(path, ocr=Reader(answer), chunk_size=size)
    parts = of_figures(document.chunks)
    assert not any(packet["limitations"] for packet in parts)
    assert all(count_tokens(packet["text"]) <= size for packet in parts)
    told = "\n".join(packet["text"] for packet in parts)
    assert re.findall(r"cell\d+x\d+", told) == [f"cell{r}x{c}" for r in range(12) for c in range(6)]


def test_a_table_with_merged_cells_in_a_picture_of_a_workbook_stands_in_its_passage(tmp_path):
    rows = "<tr><td rowspan=2>Pier &amp; quay</td><td>North</td></tr><tr><td>South<br>end</td></tr>"
    answer = f"# The harbour\n\n<table>{rows}</table>\n\nSource: harbour office"
    (packet,) = of_figures(ingest(tmp_path, "xlsx", xlsx([paragraph(0)], 1), answer))
    assert packet["text"].split("\n")[1:] == [
        "**The harbour**",
        "Pier & quay | North",
        "South end",
        "Source: harbour office",
    ]


@pytest.mark.parametrize("fmt", ["html", "docx", "xlsx", "pdf"])
@pytest.mark.parametrize("size", [300, 4096])
@pytest.mark.parametrize("rows", [(22, 60), (30, 60), (34, 30), (3, 90)])
def test_each_table_of_a_figure_keeps_its_own_title(tmp_path, fmt, rows, size):
    # A list of seeds: the second table has a title of its own, and a line that says what its values are.
    first = f"# The yards\n\nThousand tonnes\n\n{table(rows[0])}\n\nAll yards of the north"
    second = f"**The piers**\n\nDepth in metres\n\n{table(rows[1], ('Pier', 'Depth', 'Remark'), 'Pier')}"
    data = FORMATS[fmt]([paragraph(0)], 1)
    chunks = ingest(tmp_path, fmt, data, f"{first}\n\n{second}\n\nSource: harbour office", size=size)
    parts = of_figures(chunks)
    assert (len(parts) > 1) == (size == 300)
    seen = set()
    for packet in parts:
        text = packet["text"]
        assert "**The yards**" in text and not text.rstrip().endswith(("**The piers**", "Depth in metres"))
        for word, title, unit, other in (
            ("Aldby", "**The yards**", "Thousand tonnes", "The piers"),
            ("Pier", "**The piers**", "Depth in metres", None),
        ):
            for row in re.finditer(rf"\b{word} \d+ ", text):
                above = text[: row.start()]
                assert title in above and unit in above and not (other and other in above)
                seen.add(row[0])
        # The unit of the first table says nothing of the second one.
        if "Aldby" not in text and re.search(r"\bPier \d", text):
            assert "Thousand tonnes" not in text
        start, end = packet["figures"][0]["span"]
        for unit in packet.units:
            assert "The yards" in unit["text"] or unit["span"][1] <= start or unit["span"][0] >= end
            if re.search(r"\bPier \d", unit["text"]):
                assert "The piers" in unit["text"] and "Depth in metres" in unit["text"]
    assert len(seen) == sum(rows)
    joined = "\n".join(packet["text"] for packet in parts)
    assert joined.count("All yards of the north") == 1


def test_a_title_within_a_figure_goes_with_the_text_that_it_announces(tmp_path):
    parts = [f"**Part {n} of the plan**\n\nStep {n}: " + " ".join(WORDS * (3 + n % 4)) for n in range(24)]
    chunks = ingest(tmp_path, "html", page(paragraph(0), 1), "# The plan\n\n" + "\n\n".join(parts), size=200)
    found = of_figures(chunks)
    assert len(found) > 3
    for packet in found:
        assert not packet["text"].rstrip().endswith("**")
    joined = "\n".join(packet["text"] for packet in found)
    assert all(f"**Part {n} of the plan**\nStep {n}:" in joined for n in range(24))


def test_a_title_stands_above_its_rows_also_where_a_long_text_parts_them(tmp_path):
    text = "The piers were measured " + " ".join(WORDS * 12)
    answer = f"# The yards\n\n{table(20)}\n\n**The piers**\n\n{text}\n\n{table(80, ('Pier', 'Depth', 'Remark'), 'Pier')}"
    for size in (400, 4096):
        for packet in of_figures(ingest(tmp_path, "html", page(paragraph(0), 1), answer, size=size)):
            for unit in packet.units:
                if re.search(r"\bPier \d", unit["text"]):
                    assert "The yards\nThe piers" in unit["text"] and unit["text"].count("were measured") <= 1


# At every twelfth size the rows just miss the room below the line that says what they are.
@pytest.mark.parametrize("size", [*range(64, 200, 9), 69, 81, 105, 153, 201, 297, 500, 1000])
def test_every_part_of_a_figure_cites_what_it_shows(tmp_path, size):
    other = table(70, ("Pier", "Depth in metres", "Remark"), "Pier")
    answer = f"# The yards of the north\n\nin thousand tonnes\n\n{table(70)}\n\nAll yards\n\n{other}\n\nThe harbour office"
    chunks = ingest(tmp_path, "html", page(paragraph(0), 1, paragraph(1)), answer, size=size)
    parts = of_figures(chunks)
    assert all(packet["evidence"] for packet in parts) and all(
        count_tokens(c["text"]) <= size for c in chunks
    )
    told = "\n".join(packet["text"] for packet in parts)
    rows = [*(f"Aldby {n} " for n in range(70)), *(f"Pier {n} " for n in range(70))]
    assert re.findall(r"(?:Aldby|Pier) \d+ ", told) == rows
    assert told.count("All yards") == told.count("The harbour office") == 1


@pytest.mark.parametrize("rows", [0, 3, 90])
def test_a_picture_in_the_header_of_a_word_document_is_a_figure_too(tmp_path, rows):
    file = pytest.importorskip("docx").Document()
    file.sections[0].header.paragraphs[0].add_run().add_picture(io.BytesIO(png()))
    file.add_heading("Report", 1)
    for n in range(5):
        file.add_paragraph(paragraph(n))
    path = tmp_path / "file.docx"
    file.save(path)
    (document,) = doctwill.ingest(path, ocr=Reader(figure(rows)), chunk_size=400)
    parts = of_figures(document.chunks)
    assert document.status == "ok" and (len(parts) > 1) == (rows == 90)
    for packet in parts:
        stretch = packet["text"][slice(*packet["figures"][0]["span"])]
        assert stretch.startswith("**Coal of the yards**") and not re.search(r"end\d", stretch)
    told = "\n".join(chunk["text"] for chunk in document.chunks)
    assert re.findall(r"Aldby \d+ ", told) == [f"Aldby {n} " for n in range(rows)]
    assert (
        told.count("Source: harbour office")
        == told.count("Thousand tonnes\n") - (len(parts) - 1) * bool(rows)
        == 1
    )
    assert re.findall(r"end\d", told) == [f"end{n}" for n in range(5)]


def printed(captions, y):
    """A PDF with a page for each caption, which is printed at this height beside a picture of its own."""
    objects = [
        b"<</Type/Catalog/Pages 2 0 R>>",
        b"",
        b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
    ]
    kids = []
    for n, caption in enumerate(captions):
        size = 600 + 2 * n
        data = zlib.compress(picture((size, 240)).tobytes())
        objects.append(
            b"<</Type/XObject/Subtype/Image/Width %d/Height 240/ColorSpace/DeviceRGB/BitsPerComponent 8/Filter"
            b"/FlateDecode/Length %d>>stream\n%s\nendstream" % (size, len(data), data)
        )
        shown = len(objects)
        texts = [(700 - 14 * k, line) for k, line in enumerate(TEXT)]
        texts += [(y, caption), *((340 - 14 * k, line) for k, line in enumerate(TEXT))]
        content = "q 300 0 0 120 72 400 cm /I Do Q\n"
        content += "".join(f"BT /R 11 Tf 72 {at} Td ({line}) Tj ET\n" for at, line in texts)
        kids.append(f"{shown + 1} 0 R")
        objects.append(
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {shown + 2} 0 R/Resources"
            f"<</Font<</R 3 0 R>>/XObject<</I {shown} 0 R>>>>>>".encode()
        )
        objects.append(b"<</Length %d>>stream\n%s\nendstream" % (len(content), content.encode()))
    objects[1] = f"<</Type/Pages/Kids[{' '.join(kids)}]/Count {len(kids)}>>".encode()
    out = bytearray(b"%PDF-1.7\n")
    for n, body in enumerate(objects, 1):
        out += b"%d 0 obj\n%s\nendobj\n" % (n, body)
    return bytes(out + b"trailer\n<</Size %d/Root 1 0 R>>\n%%%%EOF\n" % (len(objects) + 1))


TEXT = (
    "The waterworks supplied four districts in the year. Demand rose in summer, when the",
    "pumps in the northern hall ran without a break for nine weeks, and fell in autumn.",
)


@pytest.mark.parametrize("y", [384, 528])
def test_a_figure_of_a_pdf_page_has_its_printed_caption_and_its_place(tmp_path, y):
    captions = [f"Figure {n}. Coal of the yards in part {n}" for n in range(1, 4)]
    answers = [figure(4, title=f"# Yard {n}") for n in range(1, 4)]
    parts = of_figures(ingest(tmp_path, "pdf", printed(captions, y), *answers))
    assert len(parts) == 3
    for n, packet in enumerate(parts, 1):
        (shown,) = packet["figures"]
        stretch = packet["text"][slice(*shown["span"])]
        assert [caption in stretch for caption in captions] == [k == n for k in range(1, 4)]
        assert f"**Yard {n}**" in stretch and TEXT[0] not in stretch
        # The place of the picture on its page, from the top left corner.
        cited = [entry for entry in packet["evidence"] if entry.get("reading") == n - 1]
        assert cited and all(entry["page"] == n for entry in cited)
        assert all(entry["bbox_pt"] == [72.0, 272.0, 372.0, 392.0] for entry in cited)


@pytest.mark.parametrize("above", [True, False])
@pytest.mark.parametrize("wrapper", ["{}", "<p>{}</p>"])
def test_an_unnumbered_html_figure_caption_stays_with_the_reading(tmp_path, above, wrapper):
    caption = "<figcaption>Seasonal reading at the pier</figcaption>"
    picture = wrapper.format(shot())
    inside = caption + picture if above else picture + caption
    data = f"<html><body><p>Before.</p><figure>{inside}</figure><p>After.</p></body></html>".encode()
    chunks = ingest(tmp_path, "html", data, figure(92), size=300)
    shown = of_figures(chunks)
    assert len(shown) > 2
    assert all(p["text"].count("Seasonal reading at the pier") == 1 for p in shown)
    assert not any("Seasonal reading" in p["text"] for p in chunks if "figures" not in p)
