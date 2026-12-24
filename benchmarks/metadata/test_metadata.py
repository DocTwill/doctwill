"""The programs of this folder on small files made here: the items of a file, what a text gives of them, its form, and the
shares made from the rows."""

import importlib.util
import sys
import zipfile
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent


def load(name):
    spec = importlib.util.spec_from_file_location(f"metadata_{name}", HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def package(path, parts):
    with zipfile.ZipFile(path, "w") as z:
        for name, body in parts.items():
            z.writestr(name, body)
    return path


LINKS = (
    '<Relationships><Relationship Id="r1" Type="http://x/relationships/hyperlink" Target="https://a.org/q?x=1&amp;y=2"'
    ' TargetMode="External"/><Relationship Id="r2" Type="http://x/relationships/image" Target="media/image1.png"/>'
    "<Relationship Id='r3' TargetMode='External' Target='mailto:a@b.org' Type='http://x/relationships/hyperlink'/>"
    "</Relationships>"
)


def test_items_of_a_word_file(tmp_path):
    items = load("items")
    field = '<w:p><w:r><w:instrText> HYPERLINK "https://c.org/a%20b" </w:instrText></w:r></w:p>'
    place = '<w:p><w:r><w:instrText> HYPERLINK \\l "_Toc1" </w:instrText></w:r></w:p>'
    path = package(
        tmp_path / "a.docx",
        {
            "word/document.xml": f"<w:document>{field}{place}</w:document>",
            "word/_rels/document.xml.rels": LINKS,
            "word/media/image1.png": "x",
            "word/embeddings/Sheet1.xlsx": "x",
        },
    )
    fmt, sha, kinds, error = items.one(("docx", str(path)))
    assert (fmt, sha, error) == ("docx", "a", "")
    assert set(kinds["addresses"]) == {"https://a.org/q?x=1&y=2", "mailto:a@b.org", "https://c.org/a%20b"}
    assert set(kinds["file names"]) == {"image1.png", "Sheet1.xlsx"}


def test_items_of_a_workbook_leave_hidden_sheets_out(tmp_path):
    items = load("items")
    book = (
        '<workbook><sheets><sheet name="Budget &amp; plan" sheetId="1"/><sheet name="Shown" state="visible"/>'
        '<sheet name="Secret" sheetId="2" state="hidden"/><sheet name="Deep" state="veryHidden"/></sheets></workbook>'
    )
    path = package(tmp_path / "b.xlsx", {"xl/workbook.xml": book})
    assert set(items.one(("xlsx", str(path)))[2]["sheet names"]) == {"Budget & plan", "Shown"}


def test_a_file_that_cannot_be_read_is_counted_and_not_lost(tmp_path):
    items = load("items")
    path = tmp_path / "c.docx"
    path.write_bytes(b"no package")
    assert items.one(("docx", str(path)))[2:] == ({}, "BadZipFile")


def test_items_of_a_pdf(tmp_path):
    pymupdf = pytest.importorskip("pymupdf")
    items = load("items")
    doc = pymupdf.open()
    page = doc.new_page()
    page.insert_link(
        {"kind": pymupdf.LINK_URI, "from": pymupdf.Rect(10, 10, 90, 30), "uri": "https://d.org/x"}
    )
    page.add_text_annot((50, 50), "look here")
    page.add_freetext_annot(pymupdf.Rect(10, 100, 200, 140), "painted on the page")
    field = pymupdf.Widget()
    field.field_name, field.rect = "person.name", pymupdf.Rect(10, 200, 200, 220)
    field.field_type = pymupdf.PDF_WIDGET_TYPE_TEXT
    page.add_widget(field)
    doc.set_toc([[1, "First part", 1]])
    doc.save(tmp_path / "d.pdf")
    kinds = items.one(("pdf", str(tmp_path / "d.pdf")))[2]
    assert kinds == {
        "addresses": ["https://d.org/x"],
        "pinned notes": ["look here"],
        "form fields": ["person.name"],
        "bookmarks": ["First part"],
    }


def test_what_the_page_shows_is_text_and_not_metadata():
    count = load("count")
    page = count.row("Write to a@b.org or see www.c.org for the plan")
    links = ["mailto:a@b.org", "http://www.c.org/", "https://c.org/plan/9", "#12"]
    assert count.wanted("addresses", links, page) == [count.row("https://c.org/plan/9")]
    assert count.wanted("sheet names", ["plan", "Budget"], page) == [count.row("Budget")]


def test_an_address_is_found_with_its_blanks_written_either_way():
    count = load("count")
    item = count.row("https://e.org/my report.pdf")
    assert item in count.row("[here](https://e.org/my%20report.pdf)")
    assert item in count.row("see https://e.org/my report.pdf")
    assert item not in count.row("see https://e.org/my other report.pdf")


@pytest.mark.parametrize(
    ("text", "left"),
    [
        ("# Head\n\n| a | b |\n|---|---|\n| **1** | 2 |\n", "Head\na b\n1 2"),
        ('<table><tr><td colspan="2">x &amp; y</td></tr></table>', "x & y"),
        ("![pic](media/image1.png) See [the plan](https://a.org/b).", "See [the plan]."),
        ("Name      Value\n-----  -----\nTotal        5", "Name Value\nTotal 5"),
        (
            "a snake_case word, *leaning*, 2*3 = 6, 5\\_000 \\* and - no list",
            "a snake_case word, leaning, 2*3 = 6, 5_000 * and - no list",
        ),
        ("text\n\nNotes:\n\n- said aloud", "text\nsaid aloud"),
    ],
)
def test_the_form_of_a_text(text, left):
    assert load("count").bare(text) == left


def test_shares_from_a_row():
    recount = load("recount")
    row = {
        "items_addresses": 4,
        "items_bookmarks": 1,
        "items_file-names": None,
        "tika_addresses": 3,
        "tika_bookmarks": 0,
    }
    row |= {"tika_text": 200, "tika_bare": 150, "tika_text_tokens": None}
    assert recount.given(row, "tika", "addresses") == 0.75
    assert recount.given(row, "tika") == 0.6
    assert recount.given(row, "tika", "file-names") is None
    assert recount.given(row, "xberg", "addresses") is None
    assert recount.form(row, "tika", "") == 0.25
    assert recount.form(row, "tika", "_tokens") is None


def test_the_interval_draws_makers_and_not_files():
    recount = load("recount")
    mean, low, high = recount.interval([1.0] * 50 + [0.0], [1] * 50 + [2])
    assert mean == pytest.approx(50 / 51)
    assert (low, high) == (0.0, 1.0)  # two makers: a draw may hold one of them alone
