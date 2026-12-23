"""A sheet or a slide is one part of its package, however many entries name it. It is read once."""

import io
import re
import time
import zipfile

import doctwill
import pytest
from test_old_workbooks import book, rows


def repacked(data, edit):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(data)) as old, zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as new:
        for name in old.namelist():
            data = old.read(name)
            new.writestr(name, edit(name, data.decode()) if name.endswith(".xml") else data)
    return out.getvalue()


def workbook(entries, rows=2):
    """Two sheets of cells. `entries` are the name, the state and the part of each entry in the list."""
    openpyxl = pytest.importorskip("openpyxl")
    book = openpyxl.Workbook()
    for number, sheet in enumerate((book.active, book.create_sheet("Other")), 1):
        for row in range(rows):
            sheet.append([f"SEEN{number}", row])
    out = io.BytesIO()
    book.save(out)

    def edit(name, text):
        if name != "xl/workbook.xml":
            return text
        ids = re.findall(r'<sheet [^>]*(r:id="\w+")', text)
        listed = "".join(
            f'<sheet xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" '
            f'name="{title}" sheetId="{number}" state="{state}" {ids[part]}/>'
            for number, (title, state, part) in enumerate(entries, 1)
        )
        return re.sub("<sheets>.*</sheets>", f"<sheets>{listed}</sheets>", text, flags=re.DOTALL)

    return repacked(out.getvalue(), edit)


def test_a_sheet_that_is_named_again_is_read_once():
    data = workbook(
        [("Plan", "visible", 0), ("Copy", "visible", 0), ("Other", "visible", 1), ("More", "visible", 0)]
    )
    document = doctwill.load_bytes("again.xlsx", data)
    assert document.content.count("SEEN1") == document.content.count("SEEN2") == 2
    assert "Plan" in document.content and "Other" in document.content
    assert document.warnings == [
        "Left out 2 sheets, the first of them Copy: their cells are those of a sheet before them."
    ]
    assert document.metadata["incomplete"]
    data = workbook([("Plan", "visible", 0), ("Copy", "visible", 0)])
    assert doctwill.load_bytes("again.xlsx", data).warnings == [
        "Left out sheet Copy: its cells are those of a sheet before it."
    ]


def test_of_two_names_the_one_that_shows_counts():
    data = workbook([("Away", "hidden", 0), ("Plan", "visible", 0), ("Gone", "veryHidden", 0)])
    document = doctwill.load_bytes("again.xlsx", data)
    assert document.content.count("SEEN1") == 2 and "Plan" in document.content
    assert not document.warnings and "Away" not in str(document.to_dict())


def test_two_entries_that_are_the_same_give_one_sheet():
    document = doctwill.load_bytes("again.xlsx", workbook([("Plan", "visible", 0)] * 3))
    assert document.content.count("SEEN1") == 2 and document.content.count("Plan") == 1
    assert len(document.warnings) == 1


def doors(path):
    """What each way to read a workbook tells about its sheets that show."""
    book = []
    for sheet in doctwill.read_workbook(path).sheets:
        if sheet.state == "visible":
            rows = (row for table in sheet.tables for row in table.iter_rows())
            book += [sheet.name, *(str(value) for row in rows for value in row.values)]
    return {
        "load": doctwill.load(path).content,
        "ingest": "\n".join(passage["text"] for item in doctwill.ingest(path) for passage in item.chunks),
        "html": str(doctwill.convert(path, to="html")),
        "book": " ".join(book),
        "agent": "\n".join(packet["text"] for packet in doctwill.read_agent(path).chunks(max_size=2000)),
        "layout": "\n".join(block.text for block in doctwill.read_layout(path).blocks),
    }


@pytest.mark.parametrize("second", ["Plan", "PLAN"])
def test_two_sheets_with_one_name_each_give_their_cells(tmp_path, second):
    path = tmp_path / "one.xlsx"
    path.write_bytes(workbook([("Plan", "visible", 0), (second, "visible", 1), ("Plan_2", "hidden", 0)]))
    for door, text in doors(path).items():
        assert "SEEN1" in text and "SEEN2" in text, door
        assert text.index("SEEN1") < text.rindex(f"{second}_3") < text.rindex("SEEN2"), door
    warning = f"Gave a sheet the name {second}_3, because the workbook gives it none of its own."
    assert doctwill.load(path).warnings == [warning] == list(doctwill.read_workbook(path).warnings)
    assert doctwill.load(path).metadata["sheet_names"] == ["Plan", f"{second}_3"]


@pytest.mark.parametrize("hidden", [0, 1])
def test_a_hidden_sheet_with_the_name_of_another_stays_out(tmp_path, hidden):
    path = tmp_path / "one.xlsx"
    states = ["hidden" if number == hidden else "visible" for number in range(2)]
    path.write_bytes(workbook([("Plan", state, number) for number, state in enumerate(states)]))
    shown, away = f"SEEN{2 - hidden}", f"SEEN{hidden + 1}"
    for door, text in doors(path).items():
        assert shown in text and "Plan" in text, door
        assert away not in text and "Plan_2" not in text, door
    # Its name would only say that it is there.
    assert not doctwill.load(path).warnings
    assert [(sheet.name, sheet.state) for sheet in doctwill.read_workbook(path).sheets] == [
        ("Plan_2" if state == "hidden" else "Plan", state) for state in states
    ]


@pytest.mark.parametrize("states", [(0, 0), (0, 1), (1, 0)])
def test_sheets_of_an_old_workbook_with_one_name_stay_apart(tmp_path, states):
    path = tmp_path / "one.xls"
    path.write_bytes(
        book(*[("Plan", state, rows([[f"SEEN{n}", n]] * 2)) for n, state in enumerate(states, 1)])
    )
    for door, text in doors(path).items():
        for number, state in enumerate(states, 1):
            assert (f"SEEN{number}" in text) == (not state), door


def test_a_large_sheet_with_a_thousand_names_takes_no_longer(tmp_path):
    path = tmp_path / "again.xlsx"
    path.write_bytes(workbook([(f"S{number}", "visible", 0) for number in range(1000)], 20_000))
    start = time.process_time()
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and "SEEN1" in item.chunks[0]["text"]
    assert time.process_time() - start < 20


def deck(slides, shapes=0):
    """A deck whose list names the first slide after each of the others too."""
    pptx = pytest.importorskip("pptx")
    show = pptx.Presentation()
    for number in range(1, slides + 1):
        slide = show.slides.add_slide(show.slide_layouts[5])
        slide.shapes.title.text = f"SEEN{number}"
        slide.shapes.title.left = 12700 * number
    out = io.BytesIO()
    show.save(out)
    shape = (
        '<p:sp><p:nvSpPr><p:cNvPr id="{0}" name="s"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr><a:xfrm>'
        '<a:off x="1" y="1"/><a:ext cx="9" cy="9"/></a:xfrm></p:spPr></p:sp>'
    )

    def edit(name, text):
        if name == "ppt/slides/slide1.xml":
            return text.replace(
                "</p:spTree>", "".join(map(shape.format, range(9, 9 + shapes))) + "</p:spTree>"
            )
        if name != "ppt/presentation.xml":
            return text
        listed = re.findall(r"<p:sldId [^>]*>", text)
        if len(listed) == 1:
            listed *= 1000
        else:
            listed = [entry for own in listed for entry in (own, listed[0])]
        return re.sub(
            "<p:sldIdLst>.*</p:sldIdLst>",
            f"<p:sldIdLst>{''.join(listed)}</p:sldIdLst>",
            text,
            flags=re.DOTALL,
        )

    return repacked(out.getvalue(), edit)


def test_slides_keep_their_places_behind_one_that_is_named_again(tmp_path):
    path = tmp_path / "again.pptx"
    path.write_bytes(deck(3))
    (item,) = doctwill.ingest(path)
    places = {}
    for passage in item.chunks:
        for source in passage["evidence"]:
            if source.get("bbox_pt"):
                places[source["slide"]] = source["bbox_pt"][0]
    assert places == {1: 1.0, 2: 2.0, 3: 3.0}
    assert "".join(passage["text"] for passage in item.chunks).count("SEEN") == 3


def test_a_large_slide_with_a_thousand_names_takes_no_longer(tmp_path):
    path = tmp_path / "again.pptx"
    path.write_bytes(deck(1, 10_000))
    start = time.process_time()
    (item,) = doctwill.ingest(path)
    assert item.status == "partial" and "SEEN1" in item.chunks[0]["text"]
    assert time.process_time() - start < 10
