"""The charts of old decks in the text and in the passages, on files made here.

Before 2007 a chart on a slide is an object of another program: Microsoft Graph, which draws those of PowerPoint, or
Excel. The object is a file of its own within the deck, and the slide shows a picture of it. Where the file has the
values they come as those of later decks do, under a caption in a table. Every other object keeps its sign.
"""

import base64
import json
import struct
import zlib

import doctwill
import pytest
from test_hidden_pictures import compound_file, hidden, padded, ppt_holder, ppt_record, shown
from test_hidden_pictures import read as recognized
from test_metafile_text import box as filled
from test_metafile_text import emf, font, run
from test_old_workbooks import BOF, EOF, FORMAT, STOCK, book, drawn, places, rows, text
from test_ppt_outline import CLEAR, chars, header, shape
from test_xls_charts import hidden_column, hidden_row, prices, trend, words
from test_xls_shapes import box

GRAPH, EXCEL = "MSGraph.Chart.8", "Excel.Chart.8"
HIDDEN = 0x0002_0002


class Thing:
    """An object of a deck: the name of its program, its file, and how the slides show it."""

    def __init__(self, program, file, *, icon=False, link=False, packed=True, kind=0):
        self.program, self.file, self.packed, self.kind = program, file, packed, kind
        self.icon, self.link = icon, link

    def entry(self, number, place):
        atom = struct.pack("<6I", 4 if self.icon else 1, int(self.link), number, self.kind, place, 0)
        name = ppt_record(0x0FBA, self.program.encode("utf-16-le"), instance=2)
        kind = 0x0FCE if self.link else 0x0FCC
        return ppt_holder(kind, ppt_record(0x0FCD, bytes(8)), ppt_record(0x0FC3, atom, version=1), name)

    def store(self):
        if not self.packed:
            return ppt_record(0x1011, self.file)
        return ppt_record(0x1011, struct.pack("<I", len(self.file)) + zlib.compress(self.file), instance=1)


def figure(*found, frame=None, data=b"", kind=1):
    """A shape with these properties and its left, top, right and bottom on a slide of 5,760 by 4,320."""
    parts = [ppt_record(0xF00A, struct.pack("<II", 1024, 0x10), instance=kind, version=2)]
    if found:
        table = b"".join(struct.pack("<HI", *one) for one in found)
        parts.append(ppt_record(0xF00B, table, instance=len(found), version=3))
    if frame:
        left, top, right, bottom = frame
        parts.append(ppt_record(0xF010, struct.pack("<4h", top, left, right, bottom)))
    return ppt_holder(0xF004, *parts, *[ppt_holder(0xF011, data)] * bool(data))


def stands(number, flags=None, picture=0, frame=None):
    """A shape that shows an object, counted from one, and its picture."""
    found = [(0x4104, picture)] if picture else []
    found += [(0x03BF, flags)] if flags is not None else []
    return figure(*found, frame=frame, data=ppt_record(0x0BC1, struct.pack("<I", number)), kind=75)


def deck(*things, slides=None, pictures=()):
    """A deck with these objects, on one slide or on `slides`: the title of each, whether it is hidden, and its
    shapes. A picture is a PNG or an EMF."""
    slides = slides or [("Sales", False, [stands(n) for n in range(1, len(things) + 1)])]
    count = len(slides)
    entries = [
        ppt_record(0x03F3, struct.pack("<IIiII", n + 2, 0, 0, 256 + n, 0), version=0) for n in range(count)
    ]
    objects = [thing.entry(n, count + 1 + n) for n, thing in enumerate(things, 1)]
    blips, store = b"", []
    for picture in pictures:
        kind, blip = 6, ppt_record(0xF01E, bytes(17) + picture, instance=0x6E0)
        if picture[:4] == b"\1\0\0\0":
            head = struct.pack("<I4i2iIBB", len(picture), 0, 0, 320, 160, 0, 0, len(picture), 0xFE, 0xFE)
            kind, blip = 2, ppt_record(0xF01A, bytes(16) + head + picture, instance=0x3D4)
        own = struct.pack("<BB16sHIIIBBBB", kind, kind, bytes(16), 0xFF, len(blip), 1, len(blips), 0, 0, 0, 0)
        store.append(ppt_record(0xF007, own, instance=kind, version=2))
        blips += blip
    document = ppt_holder(
        0x03E8,
        ppt_record(0x03E9, struct.pack("<2i24xH6x", 5760, 4320, 1), version=1),
        ppt_holder(0x040B, ppt_holder(0xF000, ppt_holder(0xF001, *store))),
        ppt_holder(0x0409, ppt_record(0x040A, struct.pack("<I", len(things))), *objects),
        ppt_record(0x0FF0, b"".join(entries), version=0xF),
    )
    parts = [document]
    for title, hide, shapes in slides:
        group = ppt_record(0xF00A, struct.pack("<II", 1024, 1), instance=1, version=2)
        tree = [ppt_holder(0xF004, group), shape(header(0), chars(title)), *shapes]
        drawing = ppt_holder(0x040C, ppt_holder(0xF002, ppt_holder(0xF003, *tree)))
        show = ppt_record(0x03F9, bytes(10) + struct.pack("<H", 4 if hide else 0) + bytes(4))
        parts.append(ppt_holder(0x03EE, ppt_record(0x03EF, bytes(24), version=2), show, drawing))
    parts += [thing.store() for thing in things]
    places, stream = [], b""
    for part in parts:
        places.append(len(stream))
        stream += part
    directory = len(stream)
    stream += ppt_record(0x1772, struct.pack(f"<I{len(places)}I", 1 | len(places) << 20, *places))
    edit = len(stream)
    stream += ppt_record(
        0x0FF5, struct.pack("<IHBBIIIIHH", 256, 0, 0, 3, 0, directory, 1, len(places) + 1, 1, 0)
    )
    user = ppt_record(0x0FF6, struct.pack("<IIIHHBBHI", 0x14, CLEAR, edit, 0, 0x03F4, 3, 0, 0, 8))
    files = {"PowerPoint Document": padded(stream), "Current User": user.ljust(4096, b"\0")}
    if pictures:
        files["Pictures"] = padded(blips)
    return compound_file(files)


def outside(places):
    """What a row or a column of the sheet has to say of those that take part: the first, and the first behind."""
    runs = []
    for place in places:
        if runs and runs[-1][1] == place:
            runs[-1][1] += 1
        else:
            runs.append([place, place + 1])
    return b"".join(struct.pack("<HH", *run) for run in runs)


def graph(table, *, along=True, without=((), ()), formats=(), codes=(), change=list, trends=(), **options):
    """The file of a chart that Microsoft Graph draws from this sheet, by its rows or by its columns. `without` are
    the rows and the columns that somebody has taken out of the chart, and `formats` the numbers of the formats of some
    cells, whose codes are `codes`. `trends` are the lines through the points of its series, and `change` gets the
    records of the chart."""
    formats = dict(formats)
    cells = []
    for r, line in enumerate(table):
        for c, value in enumerate(line):
            place = struct.pack("<HHBH", r, c, 0, formats.get((r, c), 0))
            if isinstance(value, str):
                raw = value.encode("utf-16-le")
                cells.append((0x0004, place + bytes([len(value), 1]) + raw))
            elif value is not None:
                cells.append((0x0003, place + struct.pack("<d", value)))
    count = len(table), max(map(len, table))
    left = [[n for n in range(count[axis]) if n not in without[axis]] for axis in (0, 1)]
    sheet = [
        (0x1052, bytes(4)),
        (0x1033, b""),
        (0x1053, outside(left[0])),
        (0x1054, outside(left[1])),
        (0x1055, bytes([int(along), 0, 0, 0, 0, 1])),
        *cells,
        (0x1034, b""),
    ]
    # The chart has a series for each line, also for those that take no part.
    drawings = []
    for line in range(1, count[0 if along else 1]):
        name = table[line][0] if along else table[0][line]
        sources = [(0, line), (1, line), (2, 0), (3, 0)]
        records = [(0x1003, struct.pack("<6H", 3, 1, 4, 4, 1, 0)), (0x1033, b"")]
        for kind, of in sources:
            records.append((0x1051, struct.pack("<BBHHH", kind, 1, 0, 0, of)))
            if kind == 0:
                records.append((0x100D, b"\0\0" + text(str(name or ""), "<B")))
        records += [(0x1006, struct.pack("<4H", 0xFFFF, line - 1, line - 1, 0)), (0x1034, b"")]
        drawings.append(records)
    begin = (BOF, struct.pack("<4H", 0x0680, 0x8000, 0, 0))
    chart = [begin, *sheet, *drawn(*drawings, *trends, **options)[1:]]
    records = [
        (BOF, struct.pack("<4H", 0x0680, 5, 0, 0)),
        (0x0042, struct.pack("<H", 1200)),
        *[(FORMAT, struct.pack("<H", 164 + n) + text(code)) for n, code in enumerate(codes)],
        (0x003D, bytes(10)),
        (0x0085, struct.pack("<IBBH", 0, 0, 2, 0)),
        (EOF, b""),
        *change(chart),
    ]
    stream = b"".join(struct.pack("<HH", tag, len(body)) + body for tag, body in records)
    return compound_file({"Workbook": stream.ljust(4096, b"\0")})


TOWNS = [["", "Bolts", "Nuts"], ["North", 2.5, 4], ["South", 0.5, 30]]
TABLE = """| Category | North | South |
| --- | --- | --- |
| Bolts | 2.5 | 0.5 |
| Nuts | 4 | 30 |"""


def window(tab):
    """The settings of the window say which sheet of a workbook is open."""
    return (0x003D, struct.pack("<9H", 0, 0, 100, 100, 0x38, tab, 0, 1, 600))


def excel(tab, *sheets, **options):
    return book(*sheets, more=[window(tab)], tail=places(0), **options)


def ingest(tmp_path, data):
    path = tmp_path / "deck.ppt"
    path.write_bytes(data)
    (given,) = doctwill.ingest(path)
    return given


def told(tmp_path, data):
    """Everything that somebody gets of a deck: the text with what it says about it, and the passages."""
    doc, given = doctwill.load_bytes("deck.ppt", data), ingest(tmp_path, data)
    return json.dumps([doc.to_dict(), [dict(chunk) for chunk in given.chunks]], ensure_ascii=False)


@pytest.mark.parametrize("along", [True, False])
def test_a_chart_of_microsoft_graph_is_a_table_of_its_values(tmp_path, along):
    """The series stand in the rows of its sheet or in the columns."""
    table = TOWNS if along else [list(line) for line in zip(*TOWNS, strict=True)]
    data = deck(Thing(GRAPH, graph(table, along=along, title="Sold in May")))
    doc = doctwill.load_bytes("deck.ppt", data)
    assert doc.content == f"## Sales\n\nColumn chart: Sold in May\n\n{TABLE}"
    (record,) = doc.metadata["charts"]
    assert (record["kind"], record["title"]) == ("column", "Sold in May")
    assert record["source"] == {"type": "slide", "slide": 1}
    assert [(line["name"], line["points"]) for line in record["series"]] == [("North", 2), ("South", 2)]
    (number,) = record["tables"]
    assert doc.tables[number]["headers"] == ["Category", "North", "South"] and not doc.warnings
    # The passage of a chart holds all of it, under the title of its slide.
    (passage,) = [chunk for chunk in ingest(tmp_path, data).chunks if chunk["kind"] == "chart"]
    assert passage["context"][:1] == ["Sales"] and TABLE in passage["text"]


def test_a_chart_reads_as_in_a_later_deck(tmp_path):
    pptx = pytest.importorskip("pptx")
    from pptx.chart.data import CategoryChartData
    from pptx.enum.chart import XL_CHART_TYPE

    new, values = pptx.Presentation(), CategoryChartData()
    values.categories = ["Bolts", "Nuts"]
    values.add_series("North", (2.5, 4))
    values.add_series("South", (0.5, 30))
    slide = new.slides.add_slide(new.slide_layouts[5])
    slide.shapes.title.text = "Sales"
    chart = slide.shapes.add_chart(XL_CHART_TYPE.COLUMN_CLUSTERED, 0, 0, 5_000_000, 3_000_000, values).chart
    chart.has_title = True
    chart.chart_title.text_frame.text = "Sold in May"
    new.save(tmp_path / "deck.pptx")
    old = deck(Thing(GRAPH, graph(TOWNS, title="Sold in May")))
    contents = [doctwill.load_bytes("deck.ppt", old).content, doctwill.load(tmp_path / "deck.pptx").content]
    assert contents[0].lstrip("#") == contents[1].lstrip("#") and TABLE in contents[0]
    (later,) = doctwill.ingest(tmp_path / "deck.pptx")
    passages = [
        [chunk["text"].lstrip("#") for chunk in given.chunks if chunk["kind"] == "chart"]
        for given in (ingest(tmp_path, old), later)
    ]
    assert len(passages[0]) == 1 and passages[0] == passages[1]


@pytest.mark.parametrize("along", [True, False])
def test_what_is_taken_out_of_a_chart_is_not_told(tmp_path, along):
    """It stays on the sheet, greyed out. The slide does not show it."""
    table = [
        ["", "Bolts", "secret part", "Nuts"],
        ["North", 2.5, 777123, 4],
        ["secret town", 888456, 888457, 888458],
        ["South", 0.5, 777124, 30],
    ]
    without = ((2,), (2,))
    if not along:
        table = [list(line) for line in zip(*table, strict=True)]
    words = told(tmp_path, deck(Thing(GRAPH, graph(table, along=along, without=without))))
    assert "| Bolts | 2.5 | 0.5 |" in words and "| Nuts | 4 | 30 |" in words
    assert not any(secret in words for secret in ("secret", "777123", "777124", "888456", "888457", "888458"))


def test_the_names_of_a_sheet_that_takes_no_part_are_not_told(tmp_path):
    table = [["", "secret", "secret too"], ["North", 2.5, 4], ["South", 0.5, 30]]
    data = deck(Thing(GRAPH, graph(table, without=((0,), ()))))
    words = told(tmp_path, data)
    assert "| Point | North | South |" in words and "| 1 | 2.5 | 0.5 |" in words and "secret" not in words


def test_numbers_and_dates_name_series_and_categories():
    """They read as the cells show them. A series without a name gets a number."""
    table = [["", 39083, 39114], [1998, 0.5, 0.25], [None, 7, 8]]
    formats = {(0, 1): 164, (0, 2): 164, (1, 1): 9, (1, 2): 9}
    data = deck(Thing(GRAPH, graph(table, formats=formats, codes=["yyyy\\-mm\\-dd"])))
    doc = doctwill.load_bytes("deck.ppt", data)
    head, _, first, second = doc.content.split("\n\n")[-1].split("\n")
    assert head == "| Category | 1998 | Series2 |"
    assert (first, second) == ("| 2007-01-01 | 50% | 7 |", "| 2007-02-01 | 25% | 8 |")


def test_microsoft_graph_does_not_title_a_chart_by_its_only_series():
    doc = doctwill.load_bytes("deck.ppt", deck(Thing(GRAPH, graph(TOWNS[:2]))))
    assert doc.content == (
        "## Sales\n\nColumn chart\n\n| Category | North |\n| --- | --- |\n| Bolts | 2.5 |\n| Nuts | 4 |"
    )


def test_a_line_of_the_sheet_without_a_name_and_values_is_no_series():
    table = [*TOWNS, [None, None, None], ["West", None, None]]
    doc = doctwill.load_bytes("deck.ppt", deck(Thing(GRAPH, graph(table))))
    assert "| Category | North | South | West |" in doc.content


def test_a_chart_of_excel_shows_the_sheet_that_is_open(tmp_path):
    """With the values of the cells, and without what the workbook hides."""
    table = [["Part", "Price", "Count"], ["Bolt", 2.5, 4], ["secret part", 777123, 888456], ["Nut", 0.5, 30]]
    chart = prices(last=3, title="Stock in May")
    note = box(1, "Bolts sell best")
    chart[-1:] = [*note, chart[-1]]
    sheets = [("Lager", 0, [hidden_row(2), *rows(table)]), ("Bild", 0, chart)]
    data = deck(Thing(EXCEL, excel(1, *sheets)))
    doc = doctwill.load_bytes("deck.ppt", data)
    drawing = "| Category | Price | Count |\n| --- | --- | --- |\n| Bolt | 2.5 | 4 |\n| Nut | 0.5 | 30 |"
    assert doc.content == f"## Sales\n\nColumn chart: Stock in May\n\n{drawing}\n\nBolts sell best"
    words = told(tmp_path, data)
    assert not any(secret in words for secret in ("secret", "777123", "888456")) and not doc.warnings
    # A series from a hidden column is not drawn.
    lines = [hidden_column(2), *rows([["Part", "Price", "x"], *STOCK[1:]])]
    words = told(tmp_path, deck(Thing(EXCEL, excel(1, ("Lager", 0, lines), ("Bild", 0, prices())))))
    assert "| Nut | 0.5 |" in words and "Count" not in words


SIGN = "<!-- picture: Embedded Microsoft Excel chart -->"


def test_a_workbook_that_shows_no_chart_keeps_its_sign(tmp_path):
    """The slide shows the cells of the sheet that is open, or nothing that can be told apart from them."""
    sheets = [("Lager", 0, rows(STOCK)), ("Bild", 0, prices(title="Stock"))]
    hidden = [sheets[0], ("Bild", 1, prices(title="Stock"))]
    for data in (excel(0, *sheets), excel(1, *hidden), excel(7, *sheets), book(*sheets, tail=places(0))):
        doc = doctwill.load_bytes("deck.ppt", deck(Thing(EXCEL, data, kind=14)))
        assert "Stock" not in doc.content and "Bolt" not in doc.content and "charts" not in doc.metadata
        assert doc.content == f"## Sales\n\n{SIGN}"


def test_other_objects_keep_their_sign():
    """A chart that shows as an icon, one of another file, one of another program, and damaged ones."""
    file = graph(TOWNS, title="Sold in May")
    cut = compound_file({"Workbook": bytes(4096)})
    others = [
        Thing(GRAPH, file, icon=True),
        Thing(GRAPH, file, link=True),
        Thing("Word.Document.8", file),
        Thing(GRAPH, b"no file"),
        Thing(GRAPH, cut),
        Thing(GRAPH, graph([[""]])),
        Thing(GRAPH, graph(TOWNS[:1])),
    ]
    for thing in others:
        doc = doctwill.load_bytes("deck.ppt", deck(thing))
        assert doc.content.startswith("## Sales\n\n<!-- picture: "), doc.content
        assert "Bolts" not in doc.content and "charts" not in doc.metadata
    broken = deck(Thing(GRAPH, file)).replace(zlib.compress(file)[:40], bytes(40))
    assert "Bolts" not in doctwill.load_bytes("deck.ppt", broken).content


@pytest.mark.parametrize("packed", [True, False])
def test_an_object_can_stand_unpacked(packed):
    data = deck(Thing(GRAPH, graph(TOWNS), packed=packed))
    assert TABLE in doctwill.load_bytes("deck.ppt", data).content


def test_a_chart_that_does_not_show_is_not_told(tmp_path):
    secret = Thing(GRAPH, graph([["", "secret"], ["hush", 777123]], title="secret chart"))
    data = deck(secret, slides=[("Sales", False, [stands(1, flags=HIDDEN)])])
    assert not any(word in told(tmp_path, data) for word in ("secret", "hush", "777123"))
    slides = [("Sales", False, []), ("Zu", True, [stands(1)])]
    words = told(tmp_path, deck(secret, slides=slides))
    assert not any(word in words for word in ("secret", "hush", "777123")) and '"slides": 1' in words


WHOLE, SLIDE = (500, 1000, 3000, 3500), (0, 0, 5760, 4320)
FILLED, BARE = (0x01BF, 0x0010_0010), (0x01BF, 0x0010_0000)
HOLDER = ppt_record(0x0BC3, struct.pack("<iBBH", 1, 14, 0, 0))


@pytest.mark.parametrize(
    ("frame", "above", "seen"),
    [
        (WHOLE, [], True),
        # In part beside the slide, wholly beside it, and without a size
        ((5000, 1000, 8000, 3500), [], True),
        ((5760, 1000, 8000, 3500), [], False),
        ((-3000, 1000, 0, 3500), [], False),
        ((500, 4320, 3000, 6000), [], False),
        ((500, 1000, 500, 1000), [], False),
        # Below a filled box, one that does not say so, and a picture
        (WHOLE, [figure(FILLED, frame=WHOLE)], False),
        (WHOLE, [figure(frame=SLIDE)], False),
        (WHOLE, [figure((0x4104, 1), BARE, frame=SLIDE, kind=75)], False),
        # Below a box over a part of it, one that lets see through, one that is hidden, and what holds text
        (WHOLE, [figure(FILLED, frame=(501, 1000, 3000, 3500))], True),
        (WHOLE, [figure(BARE, frame=SLIDE)], True),
        (WHOLE, [figure(FILLED, (0x0182, 0x8000), frame=SLIDE)], True),
        (WHOLE, [figure(FILLED, (0x03BF, HIDDEN), frame=SLIDE)], True),
        (WHOLE, [figure(frame=SLIDE, data=HOLDER)], True),
    ],
)
def test_a_chart_that_nobody_sees_on_its_slide_keeps_its_sign(tmp_path, frame, above, seen):
    data = deck(Thing(GRAPH, graph(TOWNS)), slides=[("Sales", False, [stands(1, frame=frame), *above])])
    words = told(tmp_path, data)
    assert ("Bolts" in words) == ("Column chart" in words) == seen
    assert ("Embedded" in words) != seen
    # What stands behind it hides nothing.
    data = deck(Thing(GRAPH, graph(TOWNS)), slides=[("Sales", False, [*above, stands(1, frame=WHOLE)])])
    assert TABLE in doctwill.load_bytes("deck.ppt", data).content


def test_very_many_objects_below_very_many_boxes_keep_their_signs():
    """To compare each with each would take very long."""
    boxes = [figure(FILLED, frame=(0, 0, 9, 9))]
    for count in (1000, 1100):
        slides = [("Sales", False, [stands(1, frame=WHOLE)] * count + boxes * count)]
        doc = doctwill.load_bytes("deck.ppt", deck(Thing(GRAPH, graph(TOWNS)), slides=slides))
        assert ("Bolts" in doc.content) == (count == 1000)


def test_each_slide_tells_the_charts_that_it_shows():
    """One object can stand on several slides, and several on one, each at its place."""
    things = [Thing(GRAPH, graph(TOWNS, title="First")), Thing(GRAPH, graph(TOWNS, title="Second"))]
    slides = [("One", False, [stands(1), stands(2)]), ("Two", False, [stands(1)])]
    doc = doctwill.load_bytes("deck.ppt", deck(*things, slides=slides))
    captions = [part for part in doc.content.split("\n\n") if part[0] != "|"]
    assert captions == [
        "## One",
        "Column chart: First",
        "Column chart: Second",
        "## Two",
        "Column chart: First",
    ]
    assert [chart["source"]["slide"] for chart in doc.metadata["charts"]] == [1, 1, 2]


def test_the_picture_of_a_chart_says_nothing_more():
    """Its text is not told beside the table, and no recognizer reads it. Who asks for the pictures gets it."""
    slides = [("Sales", False, [stands(1, picture=1)])]
    data = deck(Thing(GRAPH, graph(TOWNS)), slides=slides, pictures=[shown(1)])
    plain = doctwill.load_bytes("deck.ppt", data)
    assert plain.content == f"## Sales\n\nColumn chart\n\n{TABLE}" and not plain.images
    doc = doctwill.load_bytes("deck.ppt", data, extract_images=True)
    assert [base64.b64decode(image["data"])[:4] for image in doc.images] == [b"\x89PNG"]
    assert doc.content.startswith(plain.content) and "Embedded" not in doc.content
    for options in ({}, {"extract_images": True}):
        doc, reader = recognized("deck.ppt", data, **options)
        assert not reader.seen and len(doc.images) == len(options) and TABLE in doc.content
    # Another picture of the slide is read.
    slides = [("Sales", False, [stands(1, picture=1), stands(2, picture=2)])]
    things = [Thing(GRAPH, graph(TOWNS)), Thing("Word.Document.8", b"")]
    doc, reader = recognized("deck.ppt", deck(*things, slides=slides, pictures=[hidden(1), shown(1)]))
    assert reader.seen == ["SHOWN"] and TABLE in doc.content


def fitted(*more):
    """A picture of a chart with an equation. The programs draw each exponent as a run of its own."""
    return emf(
        font(1, 20),
        run(20, 20, "y = 0.5x"),
        font(2, 14),
        run(100, 17, "2"),
        font(3, 20),
        run(110, 20, " + 1"),
        run(20, 50, "R"),
        font(4, 14),
        run(30, 47, "2"),
        font(5, 20),
        run(40, 50, " = 0.97"),
        run(20, 100, "Bolts"),
        *more,
    )


def test_the_picture_of_a_chart_says_what_stands_beside_its_trend_line():
    """The file of the chart has no text for an equation that the program computes."""
    equation = "y = 0.5x<sup>2</sup> + 1\n\nR<sup>2</sup> = 0.97"
    line = "Trend line of South: polynomial of order 2"

    def content(shows, *more, titles=("Sales",), beside=()):
        chart = Thing(GRAPH, graph(TOWNS, trends=[trend(2, 0, 2, shows=shows)], kept=beside))
        slides = [(title, False, [stands(1, picture=1)]) for title in titles]
        return doctwill.load_bytes("deck.ppt", deck(chart, slides=slides, pictures=[fitted(*more)])).content

    whole = f"{TABLE}\n\n{line}"
    assert content((1, 1)).endswith(f"{whole}\n\n{equation}")
    # Two slides show the chart.
    assert content((1, 0), titles=("Sales", "Again")).count(equation) == 2
    # Nothing stands beside the line, or the file has the text.
    assert content((0, 0)).endswith(whole)
    assert content((1, 1), beside=words(4, "y = 7x", 2)).endswith(f"{whole}, y = 7x")
    # Something lies over a part of the equation.
    assert content((1, 1), filled(95, 0, 112, 40)).endswith(whole)


def test_charts_without_room_are_left_out_with_a_warning():
    things = [Thing(GRAPH, graph(TOWNS, title=letter * 200)) for letter in "xyz"]
    slides = [("One", False, [stands(1), stands(2)]), ("Two", False, [stands(3)])]
    doc = doctwill.load_bytes("deck.ppt", deck(*things, slides=slides), max_output_bytes=400)
    assert doc.content.count("Column chart") == 1 and "## Two" in doc.content and doc.metadata["incomplete"]
    why = "max_output_bytes (400) is reached"
    assert doc.warnings == [f"Left out 2 charts of slide 1 and those behind it: {why}."]


def test_objects_have_the_limits_of_a_package_and_of_a_workbook():
    """Some bytes of a deck can hold very many. An object without room keeps its sign."""
    large = Thing(GRAPH, graph(TOWNS) + bytes(20_000_000))
    data = deck(large)
    assert len(data) < 100_000 and TABLE in doctwill.load_bytes("deck.ppt", data).content
    doc = doctwill.load_bytes("deck.ppt", data, max_archive_bytes=100_000_000)
    assert "Bolts" not in doc.content and "<!-- picture: " in doc.content and doc.metadata["incomplete"]
    said = "Left out an embedded object of the deck: max_archive_bytes (100000000) is reached."
    assert doc.warnings == [said]
    table = [["", *[f"C{n}" for n in range(500)]], ["North", *range(500)]]
    other = Thing("Word.Document.8", graph(TOWNS))
    slides = [(f"No {n}", False, [stands(n)]) for n in range(1, 7)]
    data = deck(*[Thing(GRAPH, graph(table))] * 5, other, slides=slides)
    assert doctwill.load_bytes("deck.ppt", data).content.count("Column chart") == 5
    doc = doctwill.load_bytes("deck.ppt", data, max_cells=3000)
    told = doc.content.count("Column chart")
    assert 0 < told < 5 and doc.content.count("<!-- picture: ") == 6 - told
    why = f"Left out {5 - told} embedded objects of the deck: max_cells (3000) is reached."
    assert doc.warnings == [why.replace("Left out 1 embedded objects", "Left out an embedded object")]


def test_a_damaged_chart_ends_nothing_and_tells_nothing_hidden():
    table = [
        ["", "Bolts", "secret"],
        ["North", 2.5, 777123],
        ["hush", 888456, 888457],
        ["South", 0.5, 777124],
    ]
    made = []

    def damaged(at, more):
        def change(records):
            made[:] = records
            tag, body = records[at]
            return [*records[:at], *more(tag, body), *records[at + 1 :]]

        return graph(table, without=((2,), (2,)), title="Stock", change=change)

    ways = [
        lambda tag, body: [],
        lambda tag, body: [(tag, body[: len(body) // 2])],
        lambda tag, body: [(tag, body)] * 3,
        lambda tag, body: [(tag, b"\xff" * len(body))],
    ]
    damaged(0, ways[0])
    for at in range(len(made)):
        for way in ways[: 3 if made[at][0] in (0x1053, 0x1054) else 4]:
            data = deck(Thing(GRAPH, damaged(at, way), packed=False))
            said = json.dumps(doctwill.load_bytes("deck.ppt", data).to_dict())
            assert "## Sales" in said
            left = ("secret", "hush", "777123", "777124", "888456", "888457")
            assert not any(word in said for word in left), (at, hex(made[at][0]))
