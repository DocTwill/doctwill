"""A placement tag alone does not suppress the text of a PDF."""

import io
import os
import re
import subprocess
import sys
import time
import unicodedata
import zlib

import doctwill
import pytest
from PIL import Image
from test_pdf_characters import stream, to_unicode
from test_pdf_columns import prose
from test_pdf_gutters import by_rows
from test_pdf_mapping import composite, page
from test_pdf_order import page as sheet
from test_pdf_order import t
from test_pdf_words import page as write_page
from test_pdf_words import text


@pytest.mark.parametrize("tag", [b"/PlacedPDF BMC", b"/PlacedPDF /MC1 BDC", b"/PlacedPDF <<>> BDC"])
def test_placement_cannot_hide_all_the_text_on_a_page(tmp_path, tag):
    font = b"/Subtype/Type1/BaseFont/Helvetica/ToUnicode 7 0 R"
    cmap = to_unicode(b"1 beginbfrange\n<41> <43> <039A>\nendbfrange")
    shown = tag + b" /Span BMC [(AB) 12 (C)] TJ EMC EMC"
    path = page(tmp_path / "placement.pdf", font, shown, {7: stream(cmap)})
    doc = doctwill.load(path, estimate_ocr=True)
    assert doc.content.strip() == "ΚΛΜ"
    assert not doc.warnings
    assert doc.metadata["page_routes"] == ["native"]
    assert doc.metadata["ocr_candidates"] == 0


def test_placement_does_not_duplicate_an_existing_reading(tmp_path):
    font = b"/Subtype/Type1/BaseFont/Helvetica"
    shown = b"(Survey results) Tj 0 -20 Td /PlacedPDF /MC0 BDC (Survey results) Tj EMC"
    doc = doctwill.load(page(tmp_path / "overlay.pdf", font, shown))
    assert doc.content.count("Survey results") == 1


def paragraphs(doc):
    content = doc.content.encode()
    return [content[block["start"] : block["end"]].decode() for block in doc.blocks]


def test_drawings_keep_their_positions_and_leave_the_paragraphs_alone(tmp_path):
    before = text(42, 650, b"At the start of the season.")
    middle = text(42, 400, b"Measurements were repeated in winter.")
    after = text(42, 160, b"At the end of the season.")
    lower = b"/PlacedPDF BMC\n" + text(54, 280, b"Sur") + b"EMC\n"
    upper = (
        b"/Figure <</MCID 2>> BDC /PlacedPDF /Mark BDC\n"
        + text(170, 485, b"12")
        + b"/Span BMC "
        + text(96, 485, b"18")
        + b"EMC\n"
        + text(50, 550, b"Norte")
        + b"EMC EMC\n"
    )
    path = tmp_path / "labels.pdf"
    plain = paragraphs(doctwill.load(write_page(path, before + middle + after)))
    doc = doctwill.load(write_page(path, lower + before + middle + after + upper), location_markers=True)
    assert paragraphs(doc) == [plain[0], "Norte\n18\n12", plain[1], "Sur", plain[2]]
    assert doc.content.count("<!-- page 1 -->") == 1
    assert not doc.tables
    first, second = doc.metadata["figure_text"]
    assert [first["block_index"], second["block_index"]] == [1, 3]
    assert [r["text"] for r in first["runs"]] == ["Norte", "18", "12"]
    assert first["runs"][0]["bbox_pt"][:2] == pytest.approx([50, 233])
    assert doc.metadata["block_boxes"]["3"] == second["runs"][0]["bbox_pt"]
    assert all(b["source"]["page"] == 1 for b in doc.blocks)


def test_a_drawing_stands_in_its_own_column(tmp_path):
    line = b"the ice lay on the river until March and nobody"
    lines = [line, line, line + b"."]
    left = [text(42, y, line) for y, line in zip((650, 636, 622, 590, 576, 562, 530, 516, 502), lines * 3)]
    right = [text(320, y, line) for y, line in zip((530, 516, 502), lines)]
    drawing = b"/PlacedPDF BMC\n" + text(340, 640, b"Snow in cm") + text(340, 600, b"2019") + b"EMC\n"
    path = write_page(tmp_path / "beside.pdf", b"".join(left) + drawing + b"".join(right))
    found = [p.split("\n")[0][:10] for p in paragraphs(doctwill.load(path))]
    assert found == ["the ice la"] * 3 + ["Snow in cm", "the ice la"]


def test_different_codes_can_repeat_text_and_the_same_codes_can_differ(tmp_path):
    # A second font maps XYZ to ABC and ABC to a different alphabet.
    cmap = to_unicode(b"2 beginbfrange\n<58> <5A> <0041>\n<41> <43> <039A>\nendbfrange")
    font = b"/Subtype/Type1/BaseFont/Helvetica/ToUnicode 7 0 R"
    shown = (
        b"/Plain 14 Tf (ABC) Tj /Ink 14 Tf "
        b"/PlacedPDF BMC 0 -70 Td (XYZ) Tj EMC "
        b"/PlacedPDF BMC 0 -70 Td [(A) 20 (BC)] TJ EMC"
    )
    doc = doctwill.load(page(tmp_path / "two-fonts.pdf", font, shown, {7: stream(cmap)}))
    assert doc.content.count("ABC") == doc.content.count("ΚΛΜ") == 1
    assert len(doc.metadata["figure_text"]) == 1


def test_one_changed_digit_is_not_a_second_copy(tmp_path):
    body = text(60, 640, b"Series 2021: 424")
    placed = b"/PlacedPDF <<>> BDC\n" + text(60, 320, b"Series 2021: 425") + b"EMC\n"
    path = write_page(tmp_path / "similar.pdf", body + placed)
    assert paragraphs(doctwill.load(path)) == ["Series 2021: 424", "Series 2021: 425"]
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.load(path, max_blocks=1)


def test_placement_respects_layers_clips_and_render_mode_in_a_form(tmp_path):
    entries = b"/Type/XObject/Subtype/Form/BBox[0 0 300 150]/Resources<</Font<</F1 5 0 R>>>>"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[9 0 R]/D<</OFF[9 0 R]>>>>>>",
        6: stream(text(5, 40, b"Shown") + text(5, 100, b"Outside"), entries),
        7: stream(text(5, 65, b"Disabled"), entries + b"/OC 9 0 R"),
        9: b"<</Type/OCG/Name(Private)>>",
    }
    resources = b"/Properties<</Layer 9 0 R>>/XObject<</X 6 0 R/Y 7 0 R>>/ExtGState<</Zero<</ca 0>>>>"
    content = (
        text(60, 600, b"Ordinary text")
        + b"/PlacedPDF BMC q 1 0 0 1 70 240 cm 0 0 300 80 re W n /X Do /Y Do Q\n"
        + b"/OC /Layer BDC "
        + text(75, 210, b"Hidden")
        + b"EMC\n"
        + b"q /Zero gs "
        + text(80, 180, b"Clear")
        + b"Q\n"
        + b"q 200 0 0 20 40 95 cm BI /W 100 /H 10 /CS /G /BPC 8 ID "
        + b"x" * 1000
        + b" EI Q\n"
        + b"BT /F1 12 Tf 40 100 Td 3 Tr (Invisible) Tj 7 Tr (OnlyClip) Tj ET EMC\n"
    )
    doc = doctwill.load(write_page(tmp_path / "form.pdf", content, objects, resources))
    # An invisible text layer (3 Tr) is the text of a placed scan, as it is outside
    # placements; text that only clips (7 Tr) is not.
    assert paragraphs(doc) == ["Ordinary text", "Shown\nInvisible"]
    run = doc.metadata["figure_text"][0]["runs"][0]
    assert run["bbox_pt"][:2] == pytest.approx([75, 503])


def test_the_invisible_text_layer_of_a_placed_scan_is_read(tmp_path):
    lines = ["Dear members,", "the annual meeting takes place in March.", "Yours sincerely"]
    layer = b"".join(text(65, 600 - 20 * i, line.encode()) for i, line in enumerate(lines))
    layer = layer.replace(b"BT ", b"BT 3 Tr ")
    picture = b"BI /W 250 /H 50 /CS /G /BPC 8 ID " + b"x" * 12500 + b" EI"
    layer = b"q 500 0 0 100 60 540 cm " + picture + b" Q\n" + layer
    assert layer.count(b"3 Tr") == 3
    head = text(65, 750, b"Volume IV")
    for before in (head, b""):  # with a running head outside the placement, and the scan alone
        path = write_page(tmp_path / "scan.pdf", before + b"/PlacedPDF BMC\n" + layer + b"EMC\n")
        doc = doctwill.load(path)
        assert [line for line in lines if line not in doc.content] == []
        assert not doc.warnings


def test_whole_placed_page_with_a_running_head_keeps_its_reading_order(tmp_path):
    body = text(65, 180, b"Last paragraph.") + text(65, 630, b"First paragraph.")
    head = text(65, 750, b"Volume IV")
    path = tmp_path / "whole.pdf"
    expected = doctwill.load(write_page(path, head + body))
    got = doctwill.load(write_page(path, head + b"/PlacedPDF BMC\n" + body + b"EMC\n"))
    assert got.content == expected.content
    assert "First paragraph." in got.content and "Last paragraph." in got.content
    assert "figure_text" not in got.metadata


FIGURE = b"/Figure <</MCID 4>> BDC /PlacedPDF /MC0 BDC\n%sEMC EMC\n"
HEAD = text(60, 750, b"2   Harbour Review", 7)
CHART = b"".join(text(x, 120, year, 7) for x, year in [(140, b"2021"), (240, b"2022"), (340, b"2023")])
CHART += b"".join(text(60, y, name, 7) for y, name in [(170, b"North"), (155, b"South"), (140, b"East")])


def words(text):
    return " ".join(text.split())


@pytest.mark.parametrize("joined", [False, True], ids=["a-run-each", "one-run"])
def test_a_page_that_is_placed_as_a_figure_is_read_down_its_columns(tmp_path, joined):
    texts = prose(2, 24, 40)
    content = HEAD + FIGURE % by_rows(texts, 24, joined=joined)
    doc = doctwill.load(sheet(tmp_path / "journal.pdf", content))
    assert words(" ".join(texts[0] + texts[1])) in words(doc.content), doc.content
    assert "figure_text" not in doc.metadata


def test_articles_that_are_placed_one_by_one_are_text_and_a_chart_is_none(tmp_path):
    left, right = prose(2, 24, 40)
    articles = [
        b"".join(t(x, 90 + 11 * n, line) for n, line in enumerate(part, start))
        for x, lines in [(60, left), (318, right)]
        for start, part in [(0, lines[:19]), (20, lines[20:])]
    ]
    content = HEAD + b"".join(FIGURE % part for part in [*articles[::-1], CHART])
    doc = doctwill.load(sheet(tmp_path / "news.pdf", content))
    for part in (left[:19], left[20:], right[:19], right[20:]):
        assert words(" ".join(part)) in words(doc.content), doc.content
    (chart,) = doc.metadata["figure_text"]
    labels = {run["text"].strip() for run in chart["runs"]}
    assert labels == {"North", "South", "East", "2021", "2022", "2023"}


def test_drawing_before_a_table_keeps_the_table_and_its_block_offsets(tmp_path):
    labels = b"/PlacedPDF BMC\n" + text(45, 675, b"Estuary") + b"EMC\n"
    grid = (
        b"40 400 m 40 490 l S 170 400 m 170 490 l S 300 400 m 300 490 l S\n"
        b"40 400 m 300 400 l S 40 445 m 300 445 l S 40 490 m 300 490 l S\n"
        + text(54, 465, b"Depth")
        + text(186, 465, b"Month")
        + text(54, 420, b"15")
        + text(186, 420, b"March")
    )
    path = write_page(tmp_path / "grid.pdf", grid + labels)
    doc = doctwill.load(path, include_table_cells=True)
    assert paragraphs(doc)[0] == "Estuary"
    (table,) = doc.tables
    assert table["start_block"] == 1
    assert table["end_block"] == len(doc.blocks)
    assert [c["text"] for c in table["cells"]] == ["Depth", "Month", "15", "March"]
    assert "March" in paragraphs(doc)[table["end_block"] - 1]
    assert doc.metadata["figure_text"][0]["block_index"] == 0
    # The table already uses all of this budget, even while its blocks
    # are temporarily set aside to insert the graphic ahead of them.
    with pytest.raises(doctwill.LimitError, match="max_blocks"):
        doctwill.load(path, max_blocks=len(doc.blocks) - 1)


def test_large_stream_keeps_only_the_visible_labels_in_a_nested_placement(tmp_path):
    content = (
        text(48, 650, b"Timeline")
        + b"/PlacedPDF BMC q 50 320 180 170 re W n\n"
        + b"0 0 m 1 1 l S\n" * 22_000
        + b"/PlacedPDF BMC\n"
        + text(62, 430, b"First event")
        + b"EMC\n"
        + text(62, 385, b"Second event")
        + text(62, 270, b"Hidden draft")
        + b"Q EMC\n"
    )
    doc = doctwill.load(write_page(tmp_path / "large.pdf", content))
    assert paragraphs(doc) == ["Timeline", "First event\nSecond event"]
    assert len(doc.metadata["figure_text"]) == 1


@pytest.mark.parametrize("outside", [False, True])
def test_a_frame_drawn_in_segments_can_clip_a_placed_label(tmp_path, outside):
    frame = b"q 30 200 m 220 200 l 225 200 230 205 230 210 c 230 460 l 30 460 l h W n\n"
    mark = b"/PlacedPDF BMC\n"
    content = (
        text(50, 600, b"Stations")
        + (frame + mark if outside else mark + frame)
        + text(44, 330, b"Main station")
        + text(44, 75, b"Below the frame")
        + b"Q EMC\n"
    )
    doc = doctwill.load(write_page(tmp_path / "path.pdf", content))
    assert paragraphs(doc) == ["Stations", "Main station"]


def two_colours(left, right):
    """A picture of two pixels, side by side."""
    entries = b"/Type/XObject/Subtype/Image/Width 2/Height 1/ColorSpace/DeviceRGB/BitsPerComponent 8"
    return stream(bytes.fromhex(left + right), entries)


SKY = {8: two_colours("204080", "c06030"), 9: two_colours("c06030", "204080")}
PICTURES = b"/XObject<</Dawn 8 0 R/Dusk 9 0 R>>"


def over(name, y=640):
    return b"q 300 0 0 40 40 %d cm /%s Do Q\n" % (y, name)


def window(shown):
    """Letters with a picture that shows only through them."""
    return b"q BT 7 Tr " + shown + b" ET " + over(b"Dawn") + b"Q\n"


@pytest.mark.parametrize(
    "ground,behind,shown",
    [
        (b"", over(b"Dawn"), True),
        (b"", b"0.2 0.4 0.6 rg 40 640 300 40 re f", True),
        (b"", b"1 g 40 640 300 40 re f", False),
        (b"", over(b"Dawn", 100), False),
        (b"", b"", False),
        (over(b"Dusk"), over(b"Dawn"), True),
        (b"0.2 0.4 0.6 rg 40 640 300 40 re f", over(b"Dawn"), True),
        (over(b"Dusk"), b"0.2 0.4 0.6 rg 40 640 300 40 re f", True),
        # The same is seen through the letters as beside them.
        (over(b"Dawn"), over(b"Dawn"), False),
        (over(b"Dawn"), b"0.125 0.25 0.5 rg 40 640 300 40 re f", False),
        (b"0.125 0.25 0.5 rg 40 640 300 40 re f", over(b"Dawn"), False),
    ],
)
def test_letters_that_are_a_window_for_a_picture_are_read(tmp_path, ground, behind, shown):
    content = (
        b"/PlacedPDF BMC\n%s\nq BT /F1 24 Tf 7 Tr 48 650 Td (Harbour) Tj ET " % ground
        + behind
        + b" Q EMC\n"
        + text(48, 600, b"Opening hours")
    )
    path = write_page(tmp_path / "window.pdf", content, SKY, PICTURES)
    assert ("Harbour" in doctwill.load(path).content) is shown


# The widths of Helvetica put the last word there.
@pytest.mark.parametrize(
    "part", [b"48 650 Td (Opening)", b"96.7 650 Td (hours)", b"48 650 Td (Opening hours)"]
)
@pytest.mark.parametrize("first", [True, False])
def test_letters_painted_and_a_window_too_are_read_once(tmp_path, part, first):
    # The shadow of a picture falls on some letters of the line, or on all of them.
    parts = [text(48, 650, b"Opening hours", 12), window(b"/F1 12 Tf " + part + b" Tj")]
    content = b"/PlacedPDF BMC\n" + b"".join(parts if first else parts[::-1]) + b"EMC\n"
    path = write_page(tmp_path / "shadow.pdf", content, SKY, PICTURES)
    doc = doctwill.load(path)
    assert paragraphs(doc) == ["Opening hours"]
    assert not doc.warnings


def test_a_window_repeated_for_each_strip_of_a_picture_is_read_once(tmp_path):
    shown = b"/F1 24 Tf 48 650 Td (Harbour) Tj"
    strips = b"".join(
        b"q BT 7 Tr %s ET q 300 0 0 10 40 %d cm /Dawn Do Q Q\n" % (shown, y) for y in (645, 655, 665)
    )
    content = b"/PlacedPDF BMC\n" + strips + b"EMC\n"
    path = write_page(tmp_path / "strips.pdf", content, SKY, PICTURES)
    assert paragraphs(doctwill.load(path)) == ["# Harbour"]


@pytest.mark.skipif(sys.platform != "linux", reason="counts the threads in /proc")
def test_a_look_at_a_picture_leaves_no_thread_for_each_core(tmp_path):
    # In the colours of print, and large enough to be decoded in several parts at once.
    picture = io.BytesIO()
    Image.linear_gradient("L").convert("CMYK").save(picture, "JPEG")
    entries = b"/Type/XObject/Subtype/Image/Width 256/Height 256/ColorSpace/DeviceCMYK"
    entries += b"/BitsPerComponent 8/Filter/DCTDecode"
    content = b"/PlacedPDF BMC\n" + window(b"/F1 24 Tf 48 650 Td (Harbour) Tj") + b"EMC\n"
    objects = SKY | {8: stream(picture.getvalue(), entries)}
    path = write_page(tmp_path / "print.pdf", content, objects, PICTURES)
    code = "import doctwill, sys; print(doctwill.load(sys.argv[1]).content, open('/proc/self/status').read())"
    # A pool of threads has so many of them, also where the machine has few cores.
    many = os.environ | {"RAYON_NUM_THREADS": "40"}
    run = [sys.executable, "-c", code, str(path)]
    shown = subprocess.run(run, env=many, capture_output=True, text=True, timeout=60, check=True).stdout
    assert shown.startswith("# Harbour")
    assert int(re.search(r"^Threads:\s+(\d+)", shown, re.MULTILINE)[1]) < 10


def test_a_picture_is_looked_at_again_where_it_is_larger(tmp_path):
    """The few pixels of the small one would put the edge between its colours in another place."""
    entries = b"/Type/XObject/Subtype/Image/Width 100/Height 1/ColorSpace/DeviceRGB/BitsPerComponent 8"
    row = bytes.fromhex("204080") * 47 + bytes.fromhex("c06030") * 53
    small = b"q BT 7 Tr /F1 6 Tf 100 300 Td (Icon) Tj ET q 3 0 0 6 104 299 cm /Dawn Do Q Q\n"
    large = over(b"Dusk") + window(b"/F1 12 Tf 170 650 Td (iii) Tj")
    objects = {8: stream(row, entries), 9: stream(row, entries)}
    content = small + large + text(48, 600, b"Opening hours")
    words = doctwill.load(write_page(tmp_path / "again.pdf", content, objects, PICTURES)).content
    assert "Opening hours" in words
    assert "i" not in words.replace("Opening", "").replace("Icon", "")


def peak(path):
    """The memory that it takes to read a file, in MB, and its text."""
    program = (
        "import resource, sys, doctwill\n"
        "print(*doctwill.load(sys.argv[1]).content.split())\n"
        "print(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)"
    )
    call = [sys.executable, "-c", program, path]
    shown, most = subprocess.run(call, capture_output=True, text=True, check=True).stdout.splitlines()
    return int(most) * (1 if sys.platform == "darwin" else 1024) >> 20, shown


def zeros(space, inks, depth, wide, high):
    """A picture with all samples zero, which is small in the file."""
    pack, rows = zlib.compressobj(), bytes(wide * inks * depth // 8 * 100)
    data = b"".join(pack.compress(rows) for _ in range(high // 100)) + pack.flush()
    entries = b"/Type/XObject/Subtype/Image/Width %d/Height %d/BitsPerComponent %d/ColorSpace%s"
    return stream(data, entries % (wide, high, depth, space) + b"/Filter/FlateDecode")


INKS = b"[/DeviceN[%s]/DeviceCMYK<</FunctionType 4/Domain[%s]/Range[0 1 0 1 0 1 0 1]/Length 0>>]"


@pytest.mark.parametrize(
    "picture,count",
    [
        ((INKS % (b"".join(b"/I%d" % i for i in range(31)), b"0 1 " * 31), 31, 16, 1500, 1500), 2),
        ((b"/DeviceRGB", 3, 8, 1240, 1700), 24),
        ((b"/DeviceCMYK", 4, 8, 1240, 1700), 24),
    ],
    ids=["many inks", "many pictures", "many of four inks"],
)
def test_a_look_at_the_pixels_behind_letters_takes_little_memory(tmp_path, picture, count):
    shown = b"/F1 24 Tf 48 %d Td (Harbour) Tj ET q 300 0 0 25 40 %d cm /P%d Do Q Q\n"
    under = b"".join(b"q 300 0 0 25 40 %d cm /P%d Do Q\n" % (30 * i, i) for i in range(count))
    over = [shown % (30 * i + 5, 30 * i, (i + 1) % count) for i in range(count)]
    objects = {100 + i: zeros(*picture) for i in range(count)}
    names = b"/XObject<<%s>>" % b"".join(b"/P%d %d 0 R" % (i, 100 + i) for i in range(count))
    took = []
    for mode in (b"q BT 0 Tr ", b"q BT 7 Tr "):
        content = under + b"".join(mode + line for line in over) + text(400, 760, b"Opening hours")
        path = write_page(tmp_path / "pictures.pdf", content, objects, names)
        most, words = peak(path)
        took.append(most)
        assert "Opening hours" in words
    # Painted letters need no such look.
    assert took[1] - took[0] < 80


def test_many_windows_over_many_paints_take_little_time(tmp_path):
    strips = b"".join(b"%.2f 640 1.05 30 re f\n" % (48 + 0.33 * i) for i in range(1600))
    long = window(b"/F1 1 Tf 48 650 Td (%s) Tj" % (b"a" * 5000)) * 300
    content = b"q /Half gs 0.2 0.4 0.6 rg " + strips + b"Q\n" + long + text(48, 600, b"Opening hours")
    resources = PICTURES + b"/ExtGState<</Half<</ca 0.5>>>>"
    path = write_page(tmp_path / "strips.pdf", content, SKY, resources)
    start = time.process_time()
    doc = doctwill.load(path)
    assert time.process_time() - start < 3
    assert "Opening hours" in doc.content or doc.warnings


def test_arabic_letters_that_are_a_window_read_as_painted_ones_do(tmp_path):
    # From left to right as they stand on the page.
    drawn = "\ufe8e\ufee4\ufee8\ufef4\ufeb3"
    pairs = b" ".join(b"<%04X> <%04X>" % (n, ord(c)) for n, c in enumerate(drawn, 1))
    font = b"<</Type/Font" + composite(extra=b"/ToUnicode 6 0 R") + b">>"
    objects = SKY | {
        6: stream(to_unicode(b"%d beginbfchar\n%s\nendbfchar" % (len(drawn), pairs), width=2)),
        7: font,
    }
    shown = b"/F2 24 Tf 48 650 Td " + b" ".join(b"<%04X> Tj" % n for n in range(1, len(drawn) + 1))
    read = {}
    for mode, content in {"painted": b"BT " + shown + b" ET\n", "window": window(shown)}.items():
        path = tmp_path / f"{mode}.pdf"
        write_page(path, content, objects, PICTURES, b"/F2 7 0 R")
        read[mode] = doctwill.load(path).content.strip("# \n")
    assert read["window"] == read["painted"]
    assert unicodedata.normalize("NFKC", read["window"]) == "\u0633\u064a\u0646\u0645\u0627"


def test_text_behind_a_drawing_of_a_million_commands_is_read(tmp_path):
    # A map or a photo in dots easily has more of them.
    dot = b"q 1 0 0 1 90 90 cm 0 0 m 1 0 l 1 1 l h f Q\n"
    content = (
        text(48, 650, b"Harbour")
        + b"/PlacedPDF BMC\n"
        + dot * 150_000
        + b"EMC\n"
        + text(48, 600, b"Opening hours")
    )
    doc = doctwill.load(write_page(tmp_path / "dots.pdf", content))
    assert paragraphs(doc) == ["Harbour", "Opening hours"]
    assert not doc.warnings


@pytest.mark.parametrize("mark", [b"", b"/PlacedPDF BMC EMC\n"])
def test_text_behind_the_limit_of_commands_is_told(tmp_path, mark):
    lines = b"T* " * 1_000_000
    content = mark + b"BT /F1 12 Tf 48 650 Td (Harbour) Tj " + lines + b"0 -50 Td (Opening hours) Tj ET"
    doc = doctwill.load(write_page(tmp_path / "lines.pdf", content))
    assert paragraphs(doc) == ["Harbour"]
    assert [str(w) for w in doc.warnings] == [
        "Page 1 has more text commands than the limit allows. Any text behind the limit was left out."
    ]


def test_reusing_a_form_through_two_clips_and_a_hidden_layer(tmp_path):
    form = b"/Type/XObject/Subtype/Form/BBox[0 0 200 180]/Resources<</Font<</F1 5 0 R>>>>"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[9 0 R]/D<</OFF[9 0 R]>>>>>>",
        6: stream(text(5, 40, b"South") + text(5, 120, b"North") + text(5, 75, b"Middle"), form),
        7: stream(b"/PlacedPDF BMC\n" + text(5, 130, b"Private") + b"EMC", form + b"/OC 9 0 R"),
        9: b"<</Type/OCG/Name(Private)>>",
    }
    resources = b"/Properties<</Layer 9 0 R>>/XObject<</Map 6 0 R/Hidden 7 0 R>>"
    content = (
        text(42, 550, b"Route")
        + b"q 1 0 0 1 60 240 cm /Hidden Do /PlacedPDF BMC /OC /Layer BDC /Map Do EMC\n"
        b"q 0 0 200 60 re W n /Map Do Q q 0 100 200 70 re W n /Map Do Q EMC Q\n"
    )
    doc = doctwill.load(write_page(tmp_path / "bands.pdf", content, objects, resources))
    assert paragraphs(doc) == ["Route", "North\nSouth"]
