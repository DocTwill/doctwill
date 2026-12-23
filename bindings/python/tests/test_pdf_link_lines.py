"""A link that a file draws line by line stays one link, with the words of each line."""

from __future__ import annotations

import re

import doctwill
import pytest

REFERENCES = [
    (
        "https://example.org/ref/52",
        [
            "Knowlton, N., Weigt, L.A., 1998. New dates and new rates for",
            "divergence across the Isthmus of Panama. Proc. R. Soc. B 265.",
        ],
    ),
    (
        "https://example.org/ref/53",
        [
            "Kopac, S., Cohan, F.M., 2011. A theory-based pragmatism for",
            "discovering and classifying newly divergent bacterial species.",
        ],
    ),
]


def references(path, reach):
    """Two references of two lines, each line with its own link area. The area of the
    first line of the second reference reaches `reach` points up into the line above,
    and the file lists it first."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Times-Roman", 10)
    y, areas = 700, []
    for address, lines in REFERENCES:
        for k, line in enumerate(lines):
            canvas.drawString(72, y, line)
            top = y + 9 + (reach if (address, k) == (REFERENCES[1][0], 0) else 0)
            areas.append((address, (72, y - 2, 72 + stringWidth(line, "Times-Roman", 10), top)))
            y -= 12
        y -= 4
    canvas.drawString(72, y - 20, "The two works above are cited in the text of the chapter.")
    for address, area in sorted(areas, key=lambda a: a[0] != REFERENCES[1][0]):
        canvas.linkURL(address, area, relative=0, thickness=0)
    canvas.save()
    return doctwill.load(path).content


@pytest.mark.parametrize("reach", [0, 7])
def test_each_reference_is_one_link(tmp_path, reach):
    text = references(tmp_path / "refs.pdf", reach)
    found = re.findall(r"\[([^\]]*)\]\((https://example\.org/ref/\d+)\)", text)
    assert [address for _, address in found] == [a for a, _ in REFERENCES]
    for (words, _), (_, lines) in zip(found, REFERENCES):
        assert words == " ".join(lines)


def test_a_link_keeps_the_space_after_its_words(tmp_path):
    """A link area over a line whose runs change their font: the space that ends one run
    stays between the words, outside the link, and the two runs make one link."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "visit.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    x, y, runs = 72, 700, [("Times-Roman", "To help the society, visit "), ("Helvetica", "example.org")]
    for font, words in runs:
        canvas.setFont(font, 10)
        canvas.drawString(x, y, words)
        x += stringWidth(words, font, 10)
    canvas.setFont("Times-Roman", 10)
    canvas.drawString(x, y, " or call the office.")
    canvas.linkURL("https://example.org/", (72, y - 2, x, y + 9), relative=0, thickness=0)
    canvas.save()
    text = doctwill.load(path).content
    assert "visit example.org](https://example.org/) or call" in text
    assert "visitexample" not in text


def test_a_link_over_part_of_one_run_wraps_only_its_words(tmp_path):
    """When one PDF text run holds both plain prose and a linked phrase, only the
    words inside the /Link annotation rectangle become the Markdown link."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "inline_link.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 11)
    prefix = "Read the full report at "
    target = "ExamplePortal"
    suffix = " before Friday."
    line = prefix + target + suffix
    y = 700
    canvas.drawString(72, y, line)
    x0 = 72 + stringWidth(prefix, "Helvetica", 11)
    x1 = x0 + stringWidth(target, "Helvetica", 11)
    canvas.linkURL("https://example.org/portal", (x0, y - 2, x1, y + 10), relative=0, thickness=0)
    canvas.save()
    text = doctwill.load(path).content
    assert "Read the full report at [ExamplePortal](https://example.org/portal) before Friday." in text, text
    assert "[Read the full report" not in text, text


def test_an_area_that_touches_the_next_line_links_no_word_of_it(tmp_path):
    """Word draws the area of a link from line to line, so it reaches into the letters above and below it."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "touches.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 10)
    lines = (
        "The committee reads each letter and answers it in the same week.",
        "Please read the yearly report of the harbour before the meeting.",
        "Nobody has to come in person, and no form is needed for all that.",
    )
    for n, words in enumerate(lines):
        canvas.drawString(72, 700 - 12 * n, words)
    left = 72 + stringWidth("Please read the ", "Helvetica", 10)
    right = left + stringWidth("yearly report", "Helvetica", 10)
    canvas.linkURL("https://example.org/report", (left, 683, right, 699), relative=0, thickness=0)
    canvas.save()
    wanted = " ".join(lines).replace("yearly report", "[yearly report](https://example.org/report)")
    assert doctwill.load(path).content.strip() == wanted


@pytest.mark.parametrize("font", ["Helvetica", "Courier"])
def test_a_link_over_a_blank_leaves_nothing(tmp_path, font):
    """A blank has no words that lead to an address. In a font of equal widths it even was a block of code."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "blank.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)

    def line(y, *runs):
        x = 72
        for words, face, address in runs:
            canvas.setFont(face, 10)
            canvas.drawString(x, y, words)
            end = x + stringWidth(words, face, 10)
            if address:
                canvas.linkURL(address, (x, y - 2, end, y + 9), relative=0, thickness=0)
            x = end

    line(
        700,
        ("The harbour office is open on Monday.", "Helvetica", None),
        ("   ", font, "https://example.org/a"),
    )
    line(640, ("     ", font, "https://example.org/b"))
    report = "https://example.org/c"
    line(
        580,
        ("Read the report", "Helvetica", report),
        (" ", font, report),
        ("of the year", "Times-Roman", report),
    )
    line(520, ("Boats need a permit from April to June.", "Helvetica", None))
    canvas.save()
    text = doctwill.load(path).content
    assert [p.strip() for p in text.split("\n\n") if p.strip()] == [
        "The harbour office is open on Monday.",
        f"[Read the report of the year]({report})",
        "Boats need a permit from April to June.",
    ]


def test_a_link_belongs_to_the_words_in_its_area(tmp_path):
    """The area of a link begins over the blank behind a label and reaches up into the line above. Neither is a part of the link."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "label.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    label, words = "Internet: ", "the page of the office"
    start = 72 + stringWidth(label, "Helvetica-Bold", 10)
    canvas.setFont("Helvetica", 10)
    canvas.drawString(72, 712, "Write to us or look at all the dates of the year on")
    canvas.drawString(start, 700, words)
    canvas.setFont("Helvetica-Bold", 10)
    canvas.drawString(72, 700, label)
    area = (start - 1, 697, start + stringWidth(words, "Helvetica", 10), 714)
    canvas.linkURL("https://example.org/office", area, relative=0, thickness=0)
    canvas.save()
    text = " ".join(doctwill.load(path).content.split())
    assert text == (
        "Write to us or look at all the dates of the year on "
        f"**Internet:** [{words}](https://example.org/office)"
    )


def test_an_address_with_brackets_is_a_link(tmp_path):
    """An open bracket without its partner ends the address for a reader of Markdown. The lines of the link stay one link."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")

    path = tmp_path / "doi.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 10)
    address = "https://example.org/JHEP11(2017)188"
    for y, words in (
        (700, "Light in the harbour, part one of the"),
        (686, "study of all lamps and their colours."),
    ):
        canvas.drawString(72, y, words)
        canvas.linkURL(address, (72, y - 2, 260, y + 9), relative=0, thickness=0)
    canvas.save()
    text = doctwill.load(path).content.strip()
    words = "Light in the harbour, part one of the study of all lamps and their colours."
    assert text == f"[{words}](https://example.org/JHEP11%282017%29188)"


def test_a_paragraph_with_a_link_has_its_whole_place(tmp_path):
    """The page does not show the address, so the lines behind the link belong to the paragraph too."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "place.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 10)
    start = "We thank the "
    lines = (
        start + "harbour office for the lists of all boats that came in",
        "between April and June, and the pilots for their notes on the",
        "tides, which are printed at the end of this report.",
    )
    for n, words in enumerate(lines):
        canvas.drawString(72, 700 - 12 * n, words)
    left = 72 + stringWidth(start, "Helvetica", 10)
    right = left + stringWidth("harbour office", "Helvetica", 10)
    canvas.linkURL("https://example.org/office", (left, 698, right, 709), relative=0, thickness=0)
    canvas.save()
    doc = doctwill.load(path)
    assert doc.content.count("](https://example.org/office)") == 1
    (box,) = doc.metadata["block_boxes"].values()
    assert box[1] <= 792 - 700 and box[3] >= 792 - 676


def test_links_are_found_in_every_form(tmp_path):
    """A file can write an annotation into the list of its page, and each value of it behind a reference."""
    from test_pdf_words import FONT, stream, write

    names = ("direct", "reference", "rectangle", "scheme", "blanks")
    lines = b"".join(
        b"1 0 0 1 72 %d Tm (Read the %s) Tj\n" % (700 - 40 * n, name.encode()) for n, name in enumerate(names)
    )
    rect = [b"[72 %d 200 %d]" % (698 - 40 * n, 709 - 40 * n) for n in range(5)]
    note = b"<</Type/Annot/Subtype/Link/Rect %s/A %s>>"
    action = b"<</S/URI/URI %s>>"
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>/Annots[%s 6 0 R 9 0 R 12 0 R 13 0 R]>>"
        % (note % (rect[0], action % b"(https://example.org/direct)")),
        4: stream(b"BT /F1 10 Tf\n%sET\n" % lines),
        5: FONT,
        6: note % (rect[1], b"7 0 R"),
        7: action % b"8 0 R",
        8: b"(https://example.org/reference)",
        9: note % (b"10 0 R", action % b"(https://example.org/rectangle)"),
        10: b"[72 618 11 0 R 629]",
        11: b"200",
        12: note % (rect[3], action % b"(www.example.org/scheme)"),
        13: note % (rect[4], action % b"( https://example.org/blanks\\r)"),
    }
    text = doctwill.load(write(tmp_path / "forms.pdf", objects)).content
    found = re.findall(r"\[([^\]]*)\]\(([^)]*)\)", text)
    starts = {"scheme": "http://www.example.org/"}
    assert found == [(f"Read the {name}", starts.get(name, "https://example.org/") + name) for name in names]


def test_links_beside_a_ruled_table_stay(tmp_path):
    """A page with a drawn table is read in another way than a page of text. Its links are the same."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "table.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Helvetica", 10)
    start, words = "The tides of all harbours stand in ", "the yearly list"
    canvas.drawString(72, 700, start + words + " of the pilots.")
    left = 72 + stringWidth(start, "Helvetica", 10)
    right = left + stringWidth(words, "Helvetica", 10)
    canvas.linkURL("https://example.org/tides", (left, 698, right, 709), relative=0, thickness=0)
    rows = [("Harbour", "Boats", "Pilots"), ("North", "41", "7"), ("South", "38", "5"), ("West", "12", "2")]
    canvas.grid([72, 172, 272, 372], [660 - 20 * n for n in range(5)])
    for n, row in enumerate(rows):
        for k, cell in enumerate(row):
            canvas.drawString(76 + 100 * k, 646 - 20 * n, cell)
    canvas.save()
    doc = doctwill.load(path)
    assert len(doc.tables) == 1
    assert f"{start}[{words}](https://example.org/tides) of the pilots." in doc.content


@pytest.mark.parametrize("ruled", [False, True])
def test_no_blank_parts_a_link_from_the_sign_that_belongs_to_it(tmp_path, ruled):
    """A program that writes each link as a field of its own leaves a blank beside it."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    from reportlab.pdfbase.pdfmetrics import stringWidth

    path = tmp_path / "fields.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Times-Roman", 10)
    lines = [
        ["Write to ", "*the office ", " . It keeps the minutes ( ", "*all of them ", " ), too."],
        ["The harbour has a page, ", "*example.org ", " , and a list of [ ", "*ships ", " ] there."],
        ["The first chapter is ", "*about ships ", " . . . . . 5 and what follows is on page 6."],
        ["The file is ", "*example.org/minutes ", " .pdf and the French ask ", "*pourquoi ", " ?"],
    ]
    for n, line in enumerate(lines):
        x, y = 72, 700 - 40 * n
        for run in line:
            words = run.lstrip("*")
            canvas.drawString(x, y, words)
            if run != words:
                right = x + stringWidth(words.rstrip(), "Times-Roman", 10)
                canvas.linkURL("https://example.org/", (x, y - 2, right, y + 8), thickness=0)
            x += stringWidth(words, "Times-Roman", 10)
    if ruled:  # A page with a drawn table is read in another way.
        canvas.grid([72, 172, 272], [500, 480, 460])
        for x, y, cell in [(76, 486, "Ship"), (176, 486, "Tons"), (76, 466, "Ada"), (176, 466, "12")]:
            canvas.drawString(x, y, cell)
    canvas.save()
    text = doctwill.load(path).content.replace("](https://example.org/)", "]")
    assert "Write to [the office]. It keeps the minutes ([all of them]), too." in text
    assert "a page, [example.org], and a list of [[ships]] there." in text
    # Nor is a row of dots such a sign, or the ending of a name. French has a blank.
    assert "[about ships] . . . . . 5" in text
    assert "[example.org/minutes] .pdf and the French ask [pourquoi] ?" in text


def test_an_amount_is_no_address(tmp_path):
    # Some programs make a link of all that has a point between two signs.
    path = tmp_path / "fees.pdf"
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    page = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    page.setFont("Helvetica", 10)
    rows = (
        ("the fee is $4,205.00", "https://4,205.00", "$4,205.00"),
        ("the paper doi.org.10.1136", "https://doi.org.10.1136/annals-2021", "doi.org.10.1136"),
        ("the harbour quay.example", "https://quay.example", "quay.example"),
        ("the lamp 192.0.2.7:8080", "http://192.0.2.7:8080/lamp", "192.0.2.7:8080"),
    )
    for i, (words, address, label) in enumerate(rows):
        page.drawString(72, 700 - 40 * i, words)
        left = 72 + page.stringWidth(words[: -len(label)], "Helvetica", 10)
        right = 72 + page.stringWidth(words, "Helvetica", 10)
        page.linkURL(address, (left, 697 - 40 * i, right, 709 - 40 * i))
    page.save()
    text = doctwill.load(path).content
    assert "the fee is $4,205.00" in text
    assert "the paper doi.org.10.1136" in text
    assert "the harbour [quay.example](https://quay.example)" in text
    assert "the lamp [192.0.2.7:8080](http://192.0.2.7:8080/lamp)" in text


@pytest.mark.parametrize(
    ("printed", "address", "rest"),
    [
        ("(see https://example.org/a)", "https://example.org/a", ")"),
        ("(see https://example.org/a).", "https://example.org/a", ")."),
        ('"https://example.org/log"', "https://example.org/log", '"'),
        # A bracket that the address opens is a part of it.
        ("(see https://example.org/a_(b))", "https://example.org/a_(b)", ")"),
        ("https://example.org/a_(b) and", "https://example.org/a_(b)", " and"),
    ],
)
def test_a_printed_address_ends_before_what_closes_the_text_around_it(tmp_path, printed, address, rest):
    """The bracket went into the address, and a viewer showed it twice."""
    module = pytest.importorskip("reportlab.pdfgen.canvas")
    path = tmp_path / "address.pdf"
    canvas = module.Canvas(str(path), pagesize=(612, 792), invariant=1)
    canvas.setFont("Times-Roman", 11)
    canvas.drawString(72, 700, f"The lamps of the harbour {printed}")
    for line in range(4):
        canvas.drawString(
            72, 660 - 14 * line, "The pumps were painted and tested in spring, and all of them run."
        )
    canvas.save()
    text = doctwill.load(path).content.split("\n")[0]
    assert f"[{address}]({address}){rest}" in text.replace("\\", ""), text
    assert "".join(doctwill.convert(path, to="text").split()).count("".join(printed.split())) == 1
