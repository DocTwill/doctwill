"""The programs of this folder on small files made here: what counts neither way, and the shares made from the rows."""

import importlib.util
import io
import struct
import sys
import zipfile
from pathlib import Path

import pytest

HERE = Path(__file__).resolve().parent


def load(name):
    spec = importlib.util.spec_from_file_location(f"words_{name}", HERE / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def package(parts):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w") as z:
        for name, body in parts.items():
            z.writestr(name, body)
    return out.getvalue()


SHEET = (
    '<worksheet><sheetData><row r="1"><c r="A1" s="1"/><c r="B1" t="s"><v>1</v></c><c r="C1"><v>42.5</v></c>'
    '<c r="D1" t="e"><v>#REF!</v></c></row></sheetData>'
    '<hyperlinks><hyperlink ref="A1" location="Totals!A1"/></hyperlinks></worksheet>'
)
BOOK = package(
    {
        "xl/workbook.xml": '<workbook><sheets><sheet name="Budget" sheetId="1"/>'
        '<sheet name="Secret" sheetId="2" state="hidden"/></sheets></workbook>',
        "xl/sharedStrings.xml": "<sst><si/><si><r><t>north</t></r><r><t>wind</t></r></si></sst>",
        "xl/worksheets/sheet1.xml": SHEET,
    }
)


@pytest.fixture
def aside():
    pytest.importorskip("lxml")
    return load("aside")


@pytest.fixture
def inside(tmp_path):
    pytest.importorskip("lxml")
    pytest.importorskip("olefile")
    module = load("inside")
    (tmp_path / "todo").mkdir()
    module.STATE.update(scratch=str(tmp_path))
    return module


def beside(aside, tmp_path, fmt, parts):
    path = tmp_path / f"a.{fmt}"
    path.write_bytes(package(parts))
    return aside.words("\n".join(aside.office(path, fmt)))


def test_a_word_file_names_its_pictures_addresses_and_notes(aside, tmp_path):
    found = beside(
        aside,
        tmp_path,
        "docx",
        {
            "word/document.xml": '<w:p><w:hyperlink r:id="rId7"/><w:hyperlink r:id="rId7"/>'
            '<w:hyperlink w:anchor="_Toc55"/><w:t>visible</w:t></w:p>',
            "word/_rels/document.xml.rels": '<Relationships><Relationship Id="rId7" Target="https://example.org/x"'
            ' TargetMode="External"/><Relationship Id="rId8" Target="media/image3.png"/></Relationships>',
            "word/media/image3.png": b"",
            "word/footer1.xml": "<w:t>Page 12</w:t>",
            "word/footnotes.xml": '<w:footnote w:type="separator" w:id="0"/><w:footnote w:id="1"><w:t>a</w:t></w:footnote>',
        },
    )
    assert found.count("https") == 2  # as often as the text uses the link
    assert {"image", "3", "png", "toc", "55", "12", "footnote", "ref"} <= set(found)
    assert not {"visible", "page"} & set(found)  # words of the pages are none of this


def test_a_deck_names_its_notes_and_charts(aside, tmp_path):
    found = beside(
        aside,
        tmp_path,
        "pptx",
        {
            "ppt/notesSlides/notesSlide1.xml": '<a:fld id="{1}" type="slidenum"><a:rPr/><a:t>7</a:t></a:fld><a:t>said</a:t>',
            "ppt/charts/chart1.xml": "<c:barChart><c:ser><c:v>9</c:v></c:ser></c:barChart>",
        },
    )
    assert {"notes", "7", "chart", "bar", "category", "series"} <= set(found)
    assert not {"said", "9", "pie"} & set(found)


def test_a_workbook_names_the_sheets_that_one_sees(aside, tmp_path):
    path = tmp_path / "a.xlsx"
    path.write_bytes(BOOK)
    found = aside.words("\n".join(aside.office(path, "xlsx")))
    assert "budget" in found and "secret" not in found
    assert found.count("error") == 1 and "totals" in found
    assert "north" not in found and "42" not in found


def test_the_words_of_an_inner_workbook(inside):
    """An empty cell closes itself: it must not take the string of the next cell for a number."""
    ends = inside.collections.Counter()
    found = inside.read(BOOK, 1, ends)
    assert found["northwind"] == 1 and found["budget"] == 1 and found["42"] == 1
    assert found["1"] == 0  # the place of the string in the list is no word
    assert ends["xlsx", "read"] == 1


def test_a_file_in_a_file_in_a_file(inside):
    letter = package({"word/document.xml": "<w:t>deep</w:t>", "word/embeddings/book.xlsx": BOOK})
    found = inside.read(
        package({"ppt/slides/slide1.xml": "<a:t>high</a:t>", "ppt/embeddings/letter.docx": letter}),
        1,
        inside.collections.Counter(),
    )
    assert found["high"] == found["deep"] == found["northwind"] == 1
    assert found["letter"] == found["docx"] == 1  # the names of the files, too


def test_a_file_that_an_object_carries(inside):
    data = b"plain words"
    body = b"\x02\x00memo.txt\x00C:\\in\\memo.txt\x00\x00\x00\x03\x00"
    body += struct.pack("<I", 9) + b"memo.txt\x00" + struct.pack("<I", len(data)) + data
    names, got = inside.native(struct.pack("<I", len(body)) + body)
    assert got == data and names[0] == "memo.txt"


def test_shares_and_leads_from_rows():
    pytest.importorskip("numpy")
    recount = load("recount")
    row = lambda maker, ours, theirs: {  # noqa: E731
        "half": 1, "maker": maker, "expected": 10,
        "doctwill_written": 10, "doctwill_there": ours, "doctwill_found": ours,
        "tika_written": 20 if theirs else 0, "tika_there": theirs, "tika_found": theirs,
    }  # fmt: skip
    found = [row(1, 10, 10), row(2, 8, 12), row(3, 9, 0)]
    mean, together, files = recount.shares(found, "tika", "precision")
    assert (mean, together, files) == (
        pytest.approx(0.55),
        pytest.approx(22 / 40),
        2,
    )  # a file without words has no share
    mean, low, high, word = recount.lead(found, "doctwill", "tika", "precision")
    assert mean == pytest.approx((0.5 + 0.2) / 2) and low <= mean <= high and word == "ahead"
    # F1 is made on each file; a file without words counts with 0 there, and has recall 0
    mean, together, files = recount.shares(found, "tika", "f1")
    one, two = 2 * 0.5 * 1.0 / 1.5, 2 * 0.6 * 1.2 / 1.8
    assert files == 3 and mean == pytest.approx((one + two + 0) / 3)
    assert together == pytest.approx(recount.harmonic(22 / 40, 22 / 30))


def test_the_rows_are_whole():
    recount = load("recount")
    for fmt, files in {"pdf": 26351, "docx": 19818, "pptx": 9189, "xlsx": 14892, "xlsm": 6957}.items():
        found = recount.rows(fmt)
        assert len(found) == files and [r["number"] for r in found] == list(range(1, files + 1))
        for e in recount.readers(found):
            for r in found:
                if r[f"{e}_written"] is not None:
                    assert r[f"{e}_there"] <= r[f"{e}_written"] and r[f"{e}_found"] <= r["expected"]
