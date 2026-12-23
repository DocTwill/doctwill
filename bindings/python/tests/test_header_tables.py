"""The table in a header or footer of a Word document stands in the passage of the text there, in rows like any other."""

import doctwill
from test_word_margins import docx, p, sect


def cell(text, more=""):
    return f"<w:tc><w:tcPr>{more}</w:tcPr>{p(text)}</w:tc>"


def table(*rows):
    return f"<w:tbl>{''.join(f'<w:tr>{row}</w:tr>' for row in rows)}</w:tbl>"


QUAY = p("The quay is closed in winter.")
# A label over two rows, and names that the file marks as a header
PLAN = table(
    cell("Harbour plan", '<w:vMerge w:val="restart"/>') + cell("Status") + cell("Draft"),
    cell("", "<w:vMerge/>") + cell("Edition") + cell("4 May"),
)
NAMES = table(
    "<w:trPr><w:tblHeader/></w:trPr>" + cell("Office") + cell("Phone"),
    cell("Bergen") + cell("5521"),
)


def passages(tmp_path, *parts, body=QUAY, **options):
    """The passages of a document with one header, and with a footer where `parts` has two."""
    kinds = ["header", "footer"][: len(parts)]
    refs = [(kind, "default", kind) for kind in kinds]
    path = docx(tmp_path / "plan.docx", body + sect(*refs, last=True), dict(zip(kinds, zip(kinds, parts))))
    (item,) = doctwill.ingest(path, **options)
    return item.chunks


def test_merged_cells_of_a_page_header_are_rows_of_its_passage(tmp_path):
    (only,) = passages(tmp_path, p("Port of Bergen") + PLAN, NAMES)
    assert only["text"].split("\n") == [
        "Port of Bergen",
        "| Harbour plan | Status | Draft |",
        "| Harbour plan | Edition | 4 May |",
        "The quay is closed in winter.",
        "| Office | Phone |",
        "| --- | --- |",
        "| Bergen | 5521 |",
    ]


def test_an_empty_line_parts_two_tables_of_a_page_header(tmp_path):
    (only,) = passages(tmp_path, NAMES + PLAN)
    assert "| Bergen | 5521 |\n\n| Harbour plan | Status | Draft |\n" in only["text"]


def test_a_passage_begins_with_no_empty_line(tmp_path):
    long = p("The quay is closed in winter. " * 12)
    found = [passage["text"] for passage in passages(tmp_path, NAMES + PLAN + PLAN, body=long, chunk_size=30)]
    assert "\n".join(found).count("| Harbour plan | Edition | 4 May |") == 2
    assert len(found) > 3 and not any(text.startswith("\n") for text in found)


def test_a_table_without_text_leaves_no_trace(tmp_path):
    (only,) = passages(tmp_path, table(cell("") + cell(""), cell("") + cell("")))
    assert only["text"] == "The quay is closed in winter."


def test_a_long_table_of_a_page_header_repeats_its_names(tmp_path):
    rows = [cell(f"Office {n}") + cell(f"Phone {n:04}") for n in range(120)]
    long = NAMES.replace("</w:tbl>", "".join(f"<w:tr>{row}</w:tr>" for row in rows) + "</w:tbl>")
    found = passages(tmp_path, long, chunk_size=400)
    assert len(found) > 2
    for passage in found:
        assert passage["text"].startswith("| Office | Phone |\n| --- | --- |\n| ")
    text = "\n".join(passage["text"] for passage in found)
    assert all(text.count(f"| Phone {n:04} |") == 1 for n in range(120))
    assert text.endswith("The quay is closed in winter.")
