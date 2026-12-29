"""Fenced records keep source spans separate, and trusted links inside HTML tables stay clickable."""

import json

import doctwill
import pytest
from test_cad_native import _drawing
from test_office_text import paragraph, run, table, word
from test_pdf_programs import MORE, PROGRAM, WORDS, content


@pytest.mark.parametrize("marker", ["```", "`````", 'print("```")'])
def test_a_literal_tick_line_stays_inside_the_pdf_program(tmp_path, marker):
    lines = (*PROGRAM[:2], marker, *PROGRAM[2:])
    parts = [(WORDS, "Helvetica"), (lines, "Courier"), (MORE, "Helvetica")]
    fence = "`" * (6 if marker.startswith("`````") else 4)
    assert content(tmp_path, parts) == [WORDS, "\n".join([fence, *lines, fence]), MORE]
    page = doctwill.convert(tmp_path / "a.pdf", to="html")
    assert marker in page and page.count("<pre") == 1


def test_json_lines_have_separate_fences_and_parseable_record_spans(tmp_path):
    rows = [{"item": "*pump*"}, {"value": "[note](x) ```"}]
    lines = [json.dumps(row) for row in rows]
    path = tmp_path / "loose.jsonl"
    path.write_text("\n\n".join(lines))
    doc = doctwill.load(path)
    assert doc.content == f"```json\n{lines[0]}\n```\n\n````json\n{lines[1]}\n````"
    encoded = doc.content.encode()
    assert [json.loads(encoded[b["start"] : b["end"]]) for b in doc.blocks] == rows
    assert [b["source"]["first"] for b in doc.blocks] == [1, 3]
    assert [body for _, body in doctwill.Loader().records(path)] == rows
    assert "<em>" not in doc.render("html") and "<a href=" not in doc.render("html")
    assert [json.loads(line) for line in doc.render("text").splitlines() if line] == rows
    cut = doctwill.load(path, max_output_bytes=len(lines[0]) + 13)
    assert cut.content == f"```json\n{lines[0]}\n```" and len(cut.blocks) == 1


def test_drawing_records_own_only_their_data(tmp_path):
    path = _drawing(tmp_path / "drawing.dxf", 5)
    doc = doctwill.load(path)
    raw = doc.content.encode()
    records = [block for block in doc.blocks if block["kind"] == "record"]
    assert records
    for block in records:
        start, end = block["start"], block["end"]
        assert raw[:start].endswith(b"```\n") and raw[end:].startswith(b"\n```")
        assert not raw[start:end].startswith(b"```")
    assert "```" not in doc.render("text")


@pytest.mark.parametrize("ext", ["dxf", "jsonl", "md"])
@pytest.mark.parametrize("count", [1, 16])
def test_literal_picture_names_are_searchable(tmp_path, ext, count):
    from test_cad_lettering import _drawing as lettering

    # These are source strings. They only resemble DocTwill's generated image references.
    refs = [f"![Plan](img-{i:012x}.png)" for i in range(count)]
    path = tmp_path / f"example.{ext}"
    if ext == "dxf":
        lettering(path, refs)
    elif ext == "jsonl":
        path.write_text("\n".join(json.dumps({"name": ref}) for ref in refs))
    else:
        path.write_text("```\n" + "\n".join(refs) + "\n```")
    (doc,) = doctwill.ingest(path)
    assert not doc.images
    items = [(text, p) for text, p in doc.records() if p["kind"] in {"cad", "record", "code"}]
    assert items and all(any(ref in p["text"] for _, p in items) for ref in refs)
    for text, packet in items:
        for ref in refs:
            if ref in packet["text"]:
                assert ref in text and ref in packet.layers[0]["text"]
                assert any(ref in unit["text"] and ref in unit["excerpt"] for unit in packet.units)


def test_docx_anchors_escape_attributes_and_keep_literal_markup_as_data(tmp_path):
    path = tmp_path / "guide.docx"
    title = '<w:tcPr><w:gridSpan w:val="2"/></w:tcPr>' + paragraph("Parts")
    linked = '<w:hyperlink r:id="details">' + run("A [b] *c*") + "</w:hyperlink>"
    literal = run('&lt;a href="javascript:bad">fake&lt;/a>')
    body = table([title], [paragraph(linked), paragraph(literal)])
    path.write_bytes(word(body, links=[("details", "https://example.org/a?x=1&amp;y=2")]))
    doc = doctwill.load(path, include_table_cells=True)
    anchor = '<a href="https://example.org/a?x=1&amp;y=2" rel="noopener noreferrer nofollow">A [b] *c*</a>'
    assert anchor in doc.content
    assert anchor in doc.render("html")
    assert '<a href="javascript:' not in doc.content and '<a href="javascript:' not in doc.render("html")
    assert any(cell["text"] == "A [b] *c*" for cell in doc.tables[0]["cells"])
    assert "A [b] *c* (https://example.org/a?x=1&y=2)" in doc.render("text")


def test_only_marked_links_survive_in_an_html_grid(tmp_path):
    from html.parser import HTMLParser

    class Links(HTMLParser):
        def __init__(self, text):
            super().__init__()
            self.links = []
            self.feed(text)
            self.close()

        def handle_starttag(self, tag, attrs):
            if tag == "a":
                self.links.append(dict(attrs))

    name = "Hydraulic pressure"
    body = (
        "<table><tr><th colspan='2'>Meters</th></tr>"
        "<tr><td><a href='https://example.org/p?x=&quot; onfocus=&quot;run'>"
        f"{name}</a> and <a href='https://example.org/t'>temperature</a></td>"
        "<td>[example](https://example.org/plain) &lt;script&gt;</td></tr>"
        "<tr><td><a href='javascript:alert(1)'>Readings</a></td><td>25</td></tr></table>"
    )
    path = tmp_path / "controls.html"
    path.write_text(body)
    doc = doctwill.load(path)
    for result in (doc.content, doc.render("html")):
        assert "Readings" in result and "[example]" in result and "<script>" not in result
        links = Links(result).links
        assert len(links) == 2 and all(set(link) == {"href", "rel"} for link in links)
        assert links[0]["href"].startswith("https://example.org/p?x=")
        assert links[1]["href"] == "https://example.org/t"


def test_same_table_has_html_anchors_and_searchable_labels(tmp_path):
    from test_pdf_link_cells import rows_of_links

    path = tmp_path / "records.pdf"
    doc = rows_of_links(path, reverse=True)
    (indexed,) = doctwill.ingest(path)
    converted = doctwill.convert(path, "chunks")
    assert [p["text"] for p in converted] == [p["text"] for p in indexed.chunks]
    text = "\n".join(p["text"] for p in converted)
    keys = "\n".join(word for word, _ in indexed.records())
    for n in range(8):
        address = f"https://example.org/file/{n}"
        assert doc.content.count(f'href="{address}"') == 1
        assert text.count(f"[Retrieve]({address})") == 1
    assert "<a " not in keys and "https://" not in keys
    assert keys.count("Retrieve") == 8


def test_literal_cell_markup_cannot_become_a_link(tmp_path):
    path = tmp_path / "safe.html"
    path.write_text(
        "<table><tr><td colspan='2'>Terms</td></tr>"
        "<tr><td>[not a link](https://example.org/plain)</td><td>3</td></tr>"
        "<tr><td>Part</td><td>7</td></tr></table>"
    )
    doc = doctwill.load(path)
    for text in [doc.content, doc.render("html")]:
        assert "[not a link](https://example.org/plain)" in text and "<a href=" not in text


def test_a_long_record_with_backticks_keeps_only_complete_fences():
    rows = [json.dumps({"name": "海港", "text": chr(96) * n}, ensure_ascii=False) for n in [3, 22, 128]]
    data = "\n".join(rows).encode()
    full = doctwill.load_bytes("records.jsonl", data)
    spans = full.content.encode()
    for i, block in enumerate(full.blocks):
        assert spans[block["start"] : block["end"]].decode() == rows[i]
    for end in [1, 2]:
        size = full.blocks[end]["start"] - 2
        part = doctwill.load_bytes("records.jsonl", data, max_output_bytes=size)
        assert len(part.blocks) == end
        assert part.content == spans[: part.blocks[-1]["end"] + rows[end - 1].count(chr(96)) + 2].decode()
