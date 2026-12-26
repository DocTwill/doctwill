"""PDF content recovery is bounded by the bytes encountered, including at EOF."""

import subprocess
import sys
import time

import doctwill
import pytest
from test_pdf_words import page, stream, text


@pytest.mark.parametrize("newline", [False, True])
def test_comment_after_form_name_ends_at_a_line_break(tmp_path, capfd, newline):
    class Reader:
        def recognize(self, picture, neighbors):
            return ""

    form = stream(
        text(36, 455, b"Painted"),
        b"/Type/XObject/Subtype/Form/BBox[0 0 600 780]/Resources<</Font<</F1 5 0 R>>>>",
    )
    name = b"/A%B\n Do" if newline else b"/A%B Do"
    body = text(35, 660, b"Retained") + b"1 0 0 1 0 0 cm " + name + b"\n"
    path = page(tmp_path / "form.pdf", body, objects={7: form}, resources=b"/XObject<</A 7 0 R>>")
    for ocr in (None, Reader()):
        doc = doctwill.load(path, ocr=ocr)
        assert "Retained" in doc.content
        assert ("Painted" in doc.content) is newline
    assert not capfd.readouterr().err


@pytest.mark.parametrize("opening", [b"[(Q)-7(2)", b"<< /Label "])
def test_unfinished_operands_do_not_hide_later_text(tmp_path, opening):
    # Broken operands are between two complete text objects. A bare letter
    # inside the damage is an operator to the recovering reader, so a cap
    # on *consecutive* failures alone cannot bound the work.
    body = text(40, 700, b"Opening") + b"BT /F1 12 Tf " + opening * 2200 + b" ET\n"
    path = page(tmp_path / "cut.pdf", body + text(40, 600, b"Closing"))
    start = time.process_time()
    doc = doctwill.load(path)
    assert time.process_time() - start < 2
    assert "Opening" in doc.content and "Closing" in doc.content
    assert any("operand" in note for note in doc.warnings)
    assert doc.metadata["incomplete"]
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    clean = page(tmp_path / "next.pdf", text(40, 600, b"Following"))
    assert not any("operand" in w for w in doctwill.load(clean).warnings)


@pytest.mark.parametrize("count", [41, 61, 91])
@pytest.mark.parametrize("every", [3, 5])
def test_letters_too_far_away_for_a_number_leave_the_rest_of_the_page(tmp_path, count, every):
    # The gap between two such places is no number either, and the gaps of a line are put in order.
    line = []
    for i in range(count):
        apart = f"-4{'0' * 38}" if i % every == every - 1 and i < count - 1 else "0"
        line.append(f"1 0 0 1 {72 + 3 * (i * 37 % 101)} 700 Tm {apart} Tc (a{i} b) Tj")
    body = f"BT /F1 10 Tf {' '.join(line)} ET ".encode()
    path = page(tmp_path / "far.pdf", body + text(72, 600, b"Words on the page"))
    assert "Words on the page" in doctwill.load(path).content


@pytest.mark.parametrize("first", [False, True])
def test_moves_beyond_the_numbers_leave_the_rest_of_the_page(tmp_path, first):
    # Letters in even gaps can fill the cells of a form. The sum of these two moves is no number.
    even, odd = (f"[(A) {gap} (B) {gap} (C) {gap} (D)] TJ" for gap in (-900, f"-1{'0' * 39} 1{'0' * 39}"))
    lines = [even, odd, even] if first else [odd, even]
    body = f"BT /F1 10 Tf 72 700 Td {' 0 -20 Td '.join(lines)} ET ".encode()
    path = page(tmp_path / "wide.pdf", body + text(72, 600, b"Words"))
    assert "Words" in doctwill.load(path).content


def test_damaged_trailer_with_many_short_lines_fails_promptly():
    # The same broken header can be repeated by a partial transfer. There
    # is only one final endobj. Scanning each growing prefix used to cost
    # the sum of all the line lengths accumulated so far.
    data = b"%PDF-1.7\n2 0 obj\n<< /Broken ?\n" + b"% missing\n" * 50_000 + b"endobj\n"
    start = time.process_time()
    with pytest.raises(doctwill.DocumentError):
        doctwill.load_bytes("broken.pdf", data)
    assert time.process_time() - start < 2


def passages(path):
    return "\n".join(r["text"] for item in doctwill.ingest(path) for _, r in item.records())


# Points as dark as letters, which read as commands leave nothing to see behind them.
DARK = b"night EI 0 0 1 1 re W n q " * 12


@pytest.mark.parametrize("far", [False, True])
@pytest.mark.parametrize(
    "entries, data",
    [
        # Only width, height and bits tell the end.
        (b"/W 30 /H 10 /BPC 8 /CS /G", DARK[:300]),
        (b"/Width 5 /Height 20 /BitsPerComponent 8 /ColorSpace /DeviceRGB", DARK[:300]),
        (b"/W 24 /H 100 /IM true", DARK[:300]),
        # The page names its colours: one, three or four numbers for a point.
        (b"/W 10 /H 10 /BPC 8 /CS /Ink", DARK[:300]),
        # A packed one ends before the next commands, which are plain text.
        (b"/W 9 /H 9 /BPC 8 /CS /G /F /RL", b"\x15 EI \x8f0 0 1 1 re W n q \xce\x02\x80"),
    ],
)
def test_the_bytes_of_a_picture_do_not_end_it(tmp_path, entries, data, far):
    lines = b"".join(text(40, 600 - 20 * i, b"Line %d behind it" % i) for i in range(4))
    # Behind the first 4,096 bytes of a page another part of the reader looks for the text.
    before = text(40, 700, b"Opening") + b"0 0 m 1 1 l S\n" * (400 if far else 1)
    picture = b"q 90 0 0 90 40 610 cm BI %s\nID %s\nEI Q\n" % (entries, data)
    space = b"/ColorSpace<</Ink /DeviceRGB>>"
    path = page(tmp_path / "picture.pdf", before + picture + lines, resources=space)
    told = ["Opening", *(f"Line {i} behind it" for i in range(4))]
    for out in (doctwill.load(path).content, passages(path)):
        assert all(out.count(line) == 1 for line in told)
        assert "night" not in out


@pytest.mark.parametrize("entries", [b"/W 9 /H 9 /BPC 8 /CS /G", b"/W 9 /H 9 /F /Fl", b"/W 9 /H 9 /F /A85"])
def test_pictures_without_an_end_are_looked_for_once(tmp_path, entries):
    # A hundred thousand beginnings, each with an EI behind it that ends no picture.
    body = text(40, 700, b"Before") + b"BI %s ID xEIx\n" % entries * 100_000 + text(40, 600, b"Behind")
    path = page(tmp_path / "pictures.pdf", body)
    start = time.perf_counter()
    content = doctwill.load(path).content
    assert time.perf_counter() - start < 10
    assert content.split() == ["Before", "Behind"]


@pytest.mark.parametrize("far", [False, True])
@pytest.mark.parametrize(
    "resource, command",
    [
        (b"Harbour#20Sans", b"Harbour#20Sans"),
        (b"Harbour", b"Harbou#72"),
        (b"Hafen#e4", b"Hafen\xe4"),
        (b"Hafen\xe4", b"Hafen\xe4"),
        # The same two bytes, which are UTF-8.
        (b"Hafen#c3#a4", "Hafenä".encode()),
        ("Hafenä".encode(), b"Hafen#C3#a4"),
        # No escape, but two signs of the name.
        (b"Hafen#4", b"Hafen#4"),
    ],
)
def test_a_font_is_found_by_a_name_with_escaped_characters(tmp_path, resource, command, far):
    table = b"".join(b"<%04X> <%04X>\n" % (ord(c) - 29, ord(c)) for c in "Bridgeopnsatw ")
    cmap = (
        b"/CIDInit/ProcSet findresource begin 12 dict begin begincmap\n"
        b"1 begincodespacerange <0000> <FFFF> endcodespacerange\n"
        b"14 beginbfchar\n" + table + b"endbfchar endcmap end end"
    )
    font = (
        b"<</Type/Font/Subtype/Type0/BaseFont/HarbourSans/Encoding/Identity-H/ToUnicode 8 0 R"
        b"/DescendantFonts[<</Type/Font/Subtype/CIDFontType2/BaseFont/HarbourSans/DW 600"
        b"/CIDSystemInfo<</Registry(Adobe)/Ordering(Identity)/Supplement 0>>>>]>>"
    )
    shown = b"".join(b"%04X" % (ord(c) - 29) for c in "Bridge opens at two")
    choose = b"/%s 12 Tf" % command
    gap = b"0 0 m 1 1 l S\n" * (400 if far else 1)
    # The second text object takes over the font of the first one.
    body = b"BT %s 40 700 Td ET\n%sBT 40 660 Td <%s> Tj ET" % (choose, gap, shown)
    fonts = b"/%s 7 0 R" % resource
    objects = {7: font, 8: stream(cmap)}
    path = page(tmp_path / "names.pdf", body, objects=objects, fonts=fonts)
    assert doctwill.load(path).content.strip() == "Bridge opens at two"
    assert "Bridge opens at two" in passages(path)


@pytest.mark.parametrize(
    "line, words",
    [
        # Each letter a word of its own.
        (b"BT /F1 1 Tf 40 700 Td " + b"(a) Tj .95 0 Td " * 100_000 + b"ET", ["a"] * 100_000),
        # Two fonts in turn.
        (b"BT 40 700 Td " + b"/F1 1 Tf (a) Tj /F2 1 Tf (b) Tj " * 50_000 + b"ET", ["ab" * 50_000]),
        # From the bottom to the top.
        (
            b"".join(
                b"BT /F1 1 Tf 0 1 -1 0 300 %.2f Tm (a) Tj ET " % (40 + n * 0.556) for n in range(80_000)
            ),
            ["a" * 80_000],
        ),
        # All of them on one spot.
        (b"BT /F1 12 Tf 40 700 Td " + b"(a) Tj 0 0 Td " * 100_000 + b"ET", ["a"]),
    ],
    ids=["words", "fonts", "turned", "piled up"],
)
def test_the_time_for_a_line_grows_with_its_letters(tmp_path, line, words):
    sheet = (
        b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 100100 100100]/Contents[10 0 R]"
        b"/Resources<</Font<</F1 5 0 R/F2 6 0 R>>>>>>"
    )
    serif = b"<</Type/Font/Subtype/Type1/BaseFont/Times-Roman/Encoding/WinAnsiEncoding>>"
    path = page(tmp_path / "line.pdf", line, objects={3: sheet, 6: serif})
    start = time.process_time()
    content = doctwill.load(path).content
    assert time.process_time() - start < 2
    assert content.split() == words


def test_a_page_that_saves_its_state_again_and_again_takes_little_memory(tmp_path):
    body = text(40, 700, b"Before") + b"q " * 5_000_000 + text(40, 600, b"Behind")
    path = page(tmp_path / "saved.pdf", body)
    # On Linux ru_maxrss can include pytest's resident set at fork.
    # VmHWM measures only the executable that reads this page.
    program = (
        "import resource, sys, doctwill\n"
        "print(*doctwill.load(sys.argv[1]).content.split())\n"
        "if sys.platform == 'linux':\n"
        "    with open('/proc/self/status') as status:\n"
        "        print(next(line.split()[1] for line in status if line.startswith('VmHWM:')))\n"
        "else:\n"
        "    print(resource.getrusage(resource.RUSAGE_SELF).ru_maxrss)"
    )
    call = [sys.executable, "-c", program, path]
    shown, peak = subprocess.run(call, capture_output=True, text=True, check=True).stdout.splitlines()
    assert shown == "Before Behind"
    assert int(peak) * (1 if sys.platform == "darwin" else 1024) < 3 << 29


@pytest.mark.parametrize("deep", [10_010, 400_000])
@pytest.mark.parametrize(
    ("change", "shown"),
    [
        (b"q 3 Tr Q ", ["Amid"]),
        (b"3 Tr q 0 Tr Q ", []),
        (b"q 0 0 5 5 re W n Q ", ["Amid"]),
        (b"q 1 0 0 1 0 5000 cm Q ", ["Amid"]),
    ],
    ids=["seen", "hidden", "clip", "place"],
)
def test_a_state_is_taken_back_however_many_are_open(tmp_path, deep, change, shown):
    body = text(40, 700, b"Before") + b"q " * deep + change + text(40, 600, b"Amid")
    body += b"Q " * deep + text(40, 500, b"Behind")
    doc = doctwill.load(page(tmp_path / "deep.pdf", body))
    assert doc.content.split() == ["Before", *shown, "Behind"]
    assert not doc.metadata.get("incomplete")


@pytest.mark.parametrize("change", [b"1 w ", b"1 0 0 1 0.0001 0 cm ", b"0.5 g "])
def test_a_page_with_a_hundred_thousand_different_states_ends_there(tmp_path, change):
    # What stands behind them is not judged any more, so none of it comes out. It may
    # cover what stands before them, as the white area does here.
    body = text(40, 700, b"Before") + (b"q " + change) * 100_010
    body += b"1 g 0 690 5000 40 re f 0 g " + text(40, 600, b"Seen") + b"3 Tr " + text(40, 500, b"Hidden")
    doc = doctwill.load(page(tmp_path / "many.pdf", body))
    assert not doc.content.split()
    assert any(warning.startswith("Page 1") for warning in map(str, doc.warnings))
    assert doc.metadata["incomplete"]


@pytest.mark.parametrize(
    ("around", "shown"),
    [
        (b"/P BMC ", ["Amid"]),
        (b"/Span<</MCID 1>>BDC ", ["Amid"]),
        (b"/Span<</ActualText(Amidst)>>BDC ", ["Amidst"]),
        (b"/OC/Off BDC ", []),
    ],
    ids=["plain", "numbered", "replaced", "layer"],
)
def test_a_hundred_thousand_marked_sequences_lie_in_each_other(tmp_path, around, shown):
    # What holds inside each is known without a look at all that are open.
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[7 0 R]/D<</OFF[7 0 R]>>>>>>",
        7: b"<</Type/OCG/Name(Off)>>",
    }
    took = []
    for deep in (25_000, 100_000):
        body = text(40, 700, b"Before") + around + b"/P BMC " * deep + text(40, 600, b"Amid")
        body += b"/P BMC EMC " * deep + b"EMC " * (deep + 1) + text(40, 500, b"Behind")
        path = page(tmp_path / "nested.pdf", body, objects=objects, resources=b"/Properties<</Off 7 0 R>>")
        start = time.process_time()
        doc = doctwill.load(path)
        took.append(time.process_time() - start)
        assert doc.content.split() == ["Before", *shown, "Behind"]
    # Four times as many: not sixteen times as long.
    assert took[1] < 8 * took[0]
