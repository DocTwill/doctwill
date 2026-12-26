"""Words that the end of a line divides with a hyphen are joined, and compounds keep their hyphen."""

from __future__ import annotations

import doctwill
import pytest


def page(path, lines, x=72, top=700, lead=13, size=11):
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    canvas.setFont("Times-Roman", size)
    for i, line in enumerate(lines):
        canvas.drawString(x, top - lead * i, line)
    canvas.save()
    return doctwill.load(path)


def test_a_word_divided_at_the_end_of_a_line(tmp_path):
    doc = page(
        tmp_path / "divided.pdf",
        [
            "At the same time, the decompo-",
            "sition gases such as hydrogen and nitrogen",
            "leave the vessel, and the propor-",
            "tion of the solid grows with each hour.",
        ],
    )
    assert "the decomposition gases" in doc.content
    assert "the proportion of the solid" in doc.content
    assert "decompo-" not in doc.content


def spaced(path, lines):
    """Lines with their distance from the top of the page and the size of their letters."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for down, size, line in lines:
        canvas.setFont("Times-Roman", size)
        canvas.drawString(72, 792 - down, line)
    canvas.save()
    return " ".join(doctwill.load(path).content.split())


def test_no_paragraph_ends_inside_a_divided_word(tmp_path):
    """The lines around a picture or at the edge of a scan stand further apart."""
    lines = [
        "In the first hour the solid falls apart, and the decompo-",
        "sition gases leave the vessel by the upper of the two pipes.",
    ]
    ahead = [
        "The vessel is filled at noon and closed by hand. A lamp shows",
        "that the lid is shut. The pump then starts to run by itself.",
    ]
    text = [(90 + 13 * n, 11, line) for n, line in enumerate([*ahead, lines[0]])]
    for gap in (16, 20, 25):
        out = spaced(tmp_path / f"gap-{gap}.pdf", [*text, (116 + gap, 11, lines[1])])
        assert "the decomposition gases leave" in out, (gap, out)
    # A word has letters of one size: here a note stands below the last line of the page.
    out = spaced(tmp_path / "note.pdf", [*text, (116 + 20, 9, lines[1])])
    assert "decomposition" not in out, out


def styled(path, lines):
    """Lines of words in several faces: how far down they stand, and the words with their face."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for down, words in lines:
        text = canvas.beginText(72, 792 - down)
        for face, size, part in words:
            text.setFont(face, size)
            text.textOut(part)
        canvas.drawText(text)
    canvas.save()
    return doctwill.load(path).content


def test_a_bold_word_makes_no_title_of_a_line_that_goes_on(tmp_path):
    """The programme of a trip: a new line for each place, whose name is bold."""
    body, bold = "Times-Roman", "Times-Bold"
    lines = [
        (90, [(body, 14, "After lunch in the old town the trip goes on to")]),
        (114, [(bold, 14, "Emden"), (body, 14, " in the north, with its old har-")]),
        (131, [(body, 14, "bour, the house of the parents of the")]),
        (148, [(body, 14, "first doctor of the town")]),
        (171, [(body, 14, "At the end there is tea for all guests in the hall.")]),
        (194, [(body, 14, "The bus is back in the town at half past six.")]),
    ]
    out = styled(tmp_path / "bold.pdf", lines)
    assert "**Emden** in the north, with its old harbour, the house of the parents of the first" in (
        " ".join(out.split())
    ), out
    assert "#" not in out, out


def test_a_title_stays_one_where_its_own_word_is_divided(tmp_path):
    body, bold = "Times-Roman", "Times-Bold"
    lines = [
        (90, [(body, 11, "The board of the club was elected in the spring of the year.")]),
        (130, [(bold, 16, "The change of the govern-")]),
        (149, [(bold, 16, "ment of the town")]),
        (176, [(body, 11, "In the summer the town voted, and the old mayor went home.")]),
        (189, [(body, 11, "The new one is a teacher and comes from the north.")]),
    ]
    out = styled(tmp_path / "title.pdf", lines)
    assert "# The change of the government of the town\n" in out, out


def test_a_compound_divided_at_the_end_of_a_line(tmp_path):
    doc = page(
        tmp_path / "compound.pdf",
        [
            "The plan names a term and is long, and the long-",
            "term goals of the board are set out in it.",
            "The well-known rules of the board are well-",
            "known to all of the members of the club.",
        ],
    )
    # Both parts stand alone elsewhere.
    assert "the long-term goals" in doc.content
    # The word is written with its hyphen inside a line.
    assert "are well-known to all" in doc.content


def test_the_word_in_one_piece_decides(tmp_path):
    doc = page(
        tmp_path / "piece.pdf",
        [
            "The overall cost is over the plan, all told, and over-",
            "all it is high for the year.",
        ],
    )
    assert "and overall it is high" in doc.content


def test_a_hyphen_inside_a_line_stays_where_the_end_of_another_line_divides_the_word(tmp_path):
    """The file writes "schoolwide" on one page and "school-wide" on others, once at the end of a line."""
    pages = [
        [
            "The schoolwide plan names a coach for every building. A schoolwide team",
            "meets each month. The schoolwide goals hang in the hall, and every",
            "schoolwide rule is read aloud in the first week of the year.",
        ],
        [
            "Some schools write about school-wide aims and others about their plans.",
            "Lunch duty is a school-wide task, and trips need two adults.",
        ],
        [
            "The board pays for the training of all teachers. It also pays for the school-",
            "wide survey in May, for a school-wide feast and for the prizes.",
        ],
    ]
    path = tmp_path / "both.pdf"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(path), pagesize=(612, 792))
    for lines in pages:
        canvas.setFont("Times-Roman", 11)
        for i, line in enumerate(lines):
            canvas.drawString(72, 700 - 13 * i, line)
        canvas.showPage()
    canvas.save()
    text = " ".join(doctwill.load(path).content.split())
    assert "about school-wide aims and others" in text
    assert "Lunch duty is a school-wide task" in text
    assert "It also pays for the schoolwide survey in May, for a school-wide feast" in text


def test_words_divided_beside_a_large_title_are_joined(tmp_path):
    """The title of the next column is as high as three lines, and longer than each of them."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(tmp_path / "title.pdf"), pagesize=(842, 595), invariant=1
    )
    canvas.setFont("Times-Bold", 34)
    canvas.drawString(260, 466, "Slow decay of all solids in cold water")
    canvas.setFont("Times-Roman", 10)
    lines = [
        "The vessel is filled at noon",
        "and closed by hand. A lamp",
        "shows that the solid decompo-",
        "ses, and that the gases propor-",
        "tional to its weight leave the",
        "vessel by the upper pipe.",
    ]
    for i, line in enumerate(lines):
        canvas.drawString(72, 512 - 11 * i, line)
        canvas.drawString(
            260, 440 - 11 * i, "Each of the solids stands in a vessel of its own, and a lamp shows the hour."
        )
    canvas.save()
    text = " ".join(doctwill.load(tmp_path / "title.pdf").content.split())
    assert "the solid decomposes, and that the gases proportional to its weight" in text


def test_two_words_that_share_their_end_keep_the_first_hyphen(tmp_path):
    """The pair inside a line proves it, whatever a slip has written elsewhere."""
    doc = page(
        tmp_path / "pair.pdf",
        [
            "Im Lehr- und Forschungsbereich stehen die Pressen, und der Lehrund",
            "Forschungsbereich hat eigene Mittel. Jeder Lehr-",
            "und Forschungsbereich berichtet einmal im Jahr.",
        ],
    )
    text = " ".join(doc.content.split())
    assert text.startswith("Im Lehr- und Forschungsbereich stehen")
    assert "Jeder Lehr- und Forschungsbereich berichtet" in text


def test_a_word_that_only_ends_as_a_joining_word_is_joined(tmp_path):
    doc = page(
        tmp_path / "name.pdf",
        [
            "Ferdinand Wagenseil and Richard Koch spoke in May, and later Ferdin-",
            "and Sauerbruch did so too, as the under-",
            "and overground lines were open.",
        ],
    )
    text = " ".join(doc.content.split())
    assert "later Ferdinand Sauerbruch" in text and "the under- and overground" in text


def test_one_letter_behind_a_hyphen_ends_no_word(tmp_path):
    # The sign of an item, and the file writes "lo" as a word too.
    lines = ["O chefe deve cumprir a lei, pois quem lo manda responde por ela:", "l-"]
    lines += ["o acesso ao documento, e o prazo de cinco dias para a resposta;"]
    text = page(tmp_path / "item.pdf", lines).content
    assert "l-o acesso" in " ".join(text.split()).replace("- ", "-"), text
    # An apostrophe binds the letter to the next word.
    lines = ["Le mura dell'antica casa e la porta del-", "l'orto guardano verso il mare."]
    text = page(tmp_path / "article.pdf", lines).content
    assert "la porta dell'orto guardano" in " ".join(text.split()), text


def test_an_adverb_before_a_participle_keeps_its_hyphen(tmp_path):
    doc = page(
        tmp_path / "adverb.pdf",
        [
            "The commit-",
            "tee saw children with an impair-",
            "ment and compared them with typically-",
            "developing children of the same district, ana-",
            "lyzed by the same per-",
            "sons over two years.",
        ],
    )
    text = " ".join(doc.content.split())
    assert "The committee saw" in text and "typically-developing children" in text


def test_the_name_of_a_class_is_not_the_word_in_one_piece(tmp_path):
    doc = page(
        tmp_path / "class.pdf",
        [
            "The class LineTracing holds the settings, and LineTracing writes a log.",
            "Good line-tracing needs a chart of ten metres, and each line-",
            "tracing step takes two minutes.",
        ],
    )
    text = " ".join(doc.content.split())
    assert "Good line-tracing needs" in text and "each line-tracing step" in text


def test_names_and_addresses_keep_their_hyphens(tmp_path):
    doc = page(
        tmp_path / "names.pdf",
        [
            "The house of Saxe-",
            "Coburg stood near the river, see example.org/decompo-",
            "sition for the details of the plan.",
        ],
    )
    assert "Saxe-Coburg" in doc.content
    assert "example.org/decompo-sition" in doc.content


def test_words_divided_in_the_cells_of_a_table(tmp_path):
    path = tmp_path / "cells.pdf"
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    canvas.setFont("Times-Roman", 11)
    rows = [
        [["Part"], ["Use"], ["Remark"]],
        [["Valve"], ["closes the vessel after the decompo-", "sition of the gas"], ["well-known"]],
        [["Gauge"], ["shows the pressure and the tempera-", "ture of the vessel"], ["a well-", "known part"]],
    ]
    edges, top = [72, 150, 350, 470], 700
    for row in rows:
        low = top - 13 * max(map(len, row)) - 6
        for left, right, lines in zip(edges[:-1], edges[1:], row, strict=True):
            canvas.rect(left, low, right - left, top - low)
            for i, line in enumerate(lines):
                canvas.drawString(left + 4, top - 13 * (i + 1), line)
        top = low
    canvas.save()
    doc = doctwill.load(path, include_table_cells=True)
    assert "after the decomposition of the gas" in doc.content, doc.content
    assert "the temperature of the vessel" in doc.content, doc.content
    assert "a well-known part" in doc.content, doc.content
    (table,) = doc.tables
    cells = [cell["text"] for cell in table["cells"]]
    assert "closes the vessel after the decomposition of the gas" in cells, cells
    (item,) = doctwill.ingest(path)
    units = [unit["text"] for chunk in item.chunks for unit in chunk.units]
    text = "\n".join(units + [chunk["text"] for chunk in item.chunks])
    assert "decompo-" not in text and "tempera-" not in text, text


MANY = ["tempera-ture", "hydro-gen", "nitro-gen", "pres-sure", "mole-cule", "satu-rated"]
MANY += ["conden-sation", "evapo-rates", "labora-tory", "thermo-meter", "equi-librium"]


def paragraph(words):
    """Lines that end with the first part of each word and go on with the other."""
    lines, rest = [], ""
    for word in words:
        left, right = word.split("-")
        lines.append(f"{rest}and then they wrote down the {left}-")
        rest = f"{right} of it, "
    return [*lines, f"{rest}and went home."]


def test_a_file_that_divides_its_words_divides_those_of_two_words_too(tmp_path):
    # "care" and "fully" stand alone in the text, and so do "through" and "out".
    lines = paragraph([*MANY[:6], "care-fully", *MANY[6:], "through-out"])
    lines += ["They took care, fully awake, and went through the gate and out."]
    text = page(tmp_path / "many.pdf", lines).content
    assert "the carefully of it" in text, text
    assert "the throughout of it" in text, text
    assert "the equilibrium of it" in text, text


def test_a_word_that_joins_others_is_a_frequent_one(tmp_path):
    # In Dutch "en" joins two words. Here it stands once, in a title.
    filler = "Die Sterne stehen am Himmel und der Mond scheint hell in der Nacht."
    lines = [*paragraph(MANY), *[filler] * 42, "Das Buch En route liegt auf dem Tisch,"]
    lines += ["und dazu eine Geschichte der Observatori-", "en und ihrer alten Uhren."]
    text = page(tmp_path / "rare.pdf", lines, top=740, lead=11, size=8).content
    assert "der Observatorien und ihrer" in " ".join(text.split()), text
    lines = ["They went to the town and to the sea, and to the hills", "for a short-"]
    lines += ["to medium-term stay, and then back to the farm and to work."]
    text = page(tmp_path / "frequent.pdf", lines).content
    assert "a short- to medium-term stay" in " ".join(text.split()), text


def test_the_file_shows_elsewhere_what_the_parts_of_a_word_are(tmp_path):
    lines = paragraph(["high-resolution", *MANY[:6], "PIN-codes", *MANY[6:], "fuss-free", "sing-ing"])
    lines += ["They sing, being free high up in a high-rise with a duty-free shop."]
    text = page(tmp_path / "parts.pdf", lines).content
    # Both are words, and stand beside a hyphen inside a line too.
    assert "the high-resolution of it" in text, text
    assert "the fuss-free of it" in text, text
    assert "the PIN-codes of it" in text, text
    # "sing" is a word, but "ing" only ends others.
    assert "the singing of it" in text, text
    assert "the equilibrium of it" in text, text


def test_a_file_with_many_compounds_keeps_those_at_the_end_of_a_line(tmp_path):
    lines = [
        "A low-cost pump, a two-stage valve, a gas-tight seal and a cast-iron frame",
        "stand in the well-lit hall beside a water-cooled motor and a belt-driven",
        "fan. The heat-resistant pipe leads to an air-",
        "cooled tank with a rust-free lid and a hand-made wheel of a first-rate",
        "firm, a full-time guard and a part-time nurse.",
    ]
    text = page(tmp_path / "compounds.pdf", lines).content
    assert "to an air-cooled tank" in text, text
    lines = paragraph([*MANY, "self-contained", "home-based"])
    text = page(tmp_path / "parts.pdf", lines).content
    assert "the self-contained of it" in text, text
    assert "the home-based of it" in text, text
    assert "the equilibrium of it" in text, text


def test_a_title_in_capitals_and_a_part_of_a_longer_word(tmp_path):
    lines = ["THE RULES OF THE HOUSE ON THE DECOMPO-", "SITION OF GASES IN THE VESSELS OF THE TOWN"]
    text = page(tmp_path / "capitals.pdf", lines).content
    assert "THE DECOMPOSITION OF GASES" in text, text
    lines = [
        "The first analysis was made in the spring, and then the meta-analy-",
        "sis of all the papers on the state-of-",
        "the-art pumps followed in the autumn of the year.",
    ]
    text = page(tmp_path / "longer.pdf", lines).content
    assert "the meta-analysis of all" in text, text
    assert "the state-of-the-art pumps" in text, text


PROSE = [
    "The vessel is filled at noon and closed by",
    "hand. A lamp shows that the lid is shut, and",
    "the pump then starts to run by itself. In the",
    "first hour the solid falls apart, and all that",
    "is left of it stays at the bottom. The two men",
    "write down what they see, hour after hour,",
    "and in the evening they clean the vessel.",
    "Nobody opens the upper pipe before that.",
]


def sheets(path, *pages):
    """Pages of columns, each with its place at the left and its lines."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for columns in pages:
        canvas.setFont("Times-Roman", 11)
        for x, lines in columns:
            for i, line in enumerate(lines):
                canvas.drawString(x, 700 - 13 * i, line)
        canvas.showPage()
    canvas.save()
    doc = doctwill.load(path)
    raw = doc.content.encode()
    texts = [raw[b["start"] : b["end"]].decode() for b in doc.blocks]
    assert all(t and t == t.strip() for t in texts), texts
    return " ".join(doc.content.split())


@pytest.mark.parametrize("turn", [False, True])
def test_a_word_divided_at_the_foot_of_a_column_or_a_page(tmp_path, turn):
    """The next column begins with its second part. The file has the word in one piece elsewhere."""
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    second = ["sition gases again and close the book.", *PROSE]
    pages = [[(72, first)], [(72, second)]] if turn else [[(72, first), (330, second)]]
    out = sheets(tmp_path / "foot.pdf", *pages)
    assert "they weigh the decomposition gases again and close the book." in out, out


def test_a_compound_divided_at_the_foot_of_a_column(tmp_path):
    first = ["The long-range order of the solid is lost.", *PROSE, "On the next day they look for the long-"]
    second = ["range order again and close the book.", *PROSE]
    out = sheets(tmp_path / "compound.pdf", [(72, first), (330, second)])
    assert "they look for the long-range order again" in out, out


def test_a_column_that_goes_on_with_another_word_keeps_it(tmp_path):
    """The next column can begin with a text of its own, and the word goes on somewhere else."""
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    second = ["the gases again, and they close the book.", *PROSE]
    out = sheets(tmp_path / "other.pdf", [(72, first), (330, second)])
    assert "they weigh the decompo- the gases again" in out, out


def test_a_second_part_that_is_no_word_belongs_to_the_word_on_the_page_before(tmp_path):
    first = [*PROSE, "On the next day they weigh the decompo-"]
    out = sheets(
        tmp_path / "page.pdf", [(72, first)], [(72, ["sition gases again and close the book.", *PROSE])]
    )
    assert "they weigh the decomposition gases again" in out, out


@pytest.mark.parametrize("pictures", [1, 7])
@pytest.mark.parametrize("known", ["The decomposition of the solid needs heat.", "The solid needs heat."])
def test_pictures_between_two_pages_part_no_word(tmp_path, pictures, known):
    """The pictures of a page stand behind its text. Only `load()` leaves them out."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(str(tmp_path / "a.pdf"), invariant=1)
    image = pytest.importorskip("PIL.Image")
    reader = pytest.importorskip("reportlab.lib.utils").ImageReader
    first = [known, *PROSE, "On the next day they weigh the decompo-"]
    for lines in (first, ["sition gases again and close the book.", *PROSE]):
        canvas.setFont("Times-Roman", 11)
        for i, line in enumerate(lines):
            canvas.drawString(72, 700 - 13 * i, line)
        for n in range(pictures):
            drawing = image.new("RGB", (60, 60), (20 * n, 90, 200))
            canvas.drawImage(reader(drawing), 72 + 65 * n, 200, 60, 60)
        canvas.showPage()
    canvas.save()
    path = tmp_path / "a.pdf"
    graph = doctwill.read_layout(path)
    assert sum(b.kind == "image" for b in graph.blocks) == 2 * pictures
    passages = [chunk["text"] for item in doctwill.ingest(path) for chunk in item.chunks]
    for texts in ([doctwill.load(path).content], [b.text for b in graph.blocks], passages):
        text = " ".join(" ".join(texts).split())
        assert "they weigh the decomposition gases again" in text and "decompo-" not in text, text


def far_apart(path, first, between, *others, feet=()):
    """A page that ends inside a word, texts below it, and pages of which one goes on with it. What stands
    behind "**" is bold. `feet` are the numbers at both sides of the foot of each page."""
    feet = iter(feet)
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for lines, notes in ((first, between), *((page, []) for page in others)):
        for i, line in enumerate(lines):
            plain, _, bold = line.partition("**")
            canvas.setFont("Times-Roman", 11)
            canvas.drawString(72, 740 - 13 * i, plain)
            end = 72 + canvas.stringWidth(plain, "Times-Roman", 11)
            canvas.setFont("Times-Bold", 11)
            canvas.drawString(end, 740 - 13 * i, bold)
        canvas.setFont("Times-Roman", 9)
        for i, note in enumerate(notes):
            canvas.drawString(72, 560 - 40 * i, note)
        for x, number in zip((72, 520), next(feet, ()), strict=False):
            canvas.drawString(x, 30, str(number))
        canvas.showPage()
    canvas.save()
    doc = doctwill.load(path)
    raw = doc.content.encode()
    texts = [raw[b["start"] : b["end"]].decode() for b in doc.blocks]
    assert all(t and t == t.strip() for t in texts), texts
    return texts


NOTES = [
    "Plate 4 The upper pipe of the vessel.",
    "Plate 5 The lamp that shows the lid.",
    "All plates were made in the year 1961.",
    "The book of the two men has 40 leaves.",
    "Page 12 shows the pump in the hall.",
    "Drawings by the men of the town.",
    "Printed in the hall of the town.",
]


@pytest.mark.parametrize("known", ["The decomposition of the solid needs heat.", "The solid needs heat."])
@pytest.mark.parametrize("count", [0, 4, 7])
def test_the_second_part_of_a_word_stands_behind_the_notes_of_a_page(tmp_path, count, known):
    texts = far_apart(
        tmp_path / "notes.pdf",
        [known, *PROSE, "On the next day they weigh the decompo-"],
        NOTES[:count],
        ["sition gases again and close the book.", *PROSE],
    )
    assert any("they weigh the decomposition" in " ".join(t.split()) for t in texts), texts
    assert not any("decompo-" in t or t.startswith("sition") for t in texts), texts


def test_a_word_of_the_file_goes_on_behind_a_text_in_small_letters(tmp_path):
    """The caption below the text begins with a small letter as the second part does."""
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    second = ["sition gases again and close the book.", *PROSE]
    texts = far_apart(tmp_path / "small.pdf", first, ["see the plate in the hall of the town"], second)
    assert any("they weigh the decomposition" in " ".join(t.split()) for t in texts), texts
    assert "see the plate in the hall of the town" in texts, texts
    # Without the word in one piece nothing tells which of the two texts goes on.
    first[0] = "The solid needs heat."
    texts = far_apart(tmp_path / "open.pdf", first, ["see the plate in the hall of the town"], second)
    assert any(t.endswith("they weigh the decompo-") for t in texts), texts


def test_a_second_part_that_is_a_text_by_itself_takes_the_first_part(tmp_path):
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    texts = far_apart(tmp_path / "single.pdf", first, [], ["sition.", "", "", *PROSE])
    assert "decomposition." in texts, texts
    assert any(" ".join(t.split()).endswith("On the next day they weigh the") for t in texts), texts


def test_a_text_of_two_words_does_not_give_away_both(tmp_path):
    """Its first word belongs to the text above it, and the text below it could go on with its last one."""
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    texts = far_apart(tmp_path / "both.pdf", first, ["sition decompo-", "sition"], PROSE)
    assert any("they weigh the decomposition" in " ".join(t.split()) for t in texts), texts
    assert "decompo-" in texts and "sition" in texts, texts


def test_a_page_with_a_plate_stands_between_the_two_parts(tmp_path):
    first = ["The decomposition of the solid needs heat.", *PROSE, "On the next day they weigh the decompo-"]
    last = ["sition gases again and close the book.", *PROSE]
    texts = far_apart(tmp_path / "plate.pdf", first, [], ["Plate 4 The upper pipe of the vessel."], last)
    assert any("they weigh the decomposition" in " ".join(t.split()) for t in texts), texts


def test_the_nearer_first_part_has_the_second_part(tmp_path):
    """A name in the list is torn, and its rest follows; an older line ends with "de-"."""
    first = ["The desition and the position of the lamp are known.", *PROSE, "They wrote down the de-"]
    notes = ["Plate 4 The lamp, the pipe and the po-", "sition of the vessel in the hall."]
    texts = far_apart(tmp_path / "nearer.pdf", first, notes, PROSE)
    assert any("the pipe and the position" in " ".join(t.split()) for t in texts), texts
    assert any(t.endswith("They wrote down the de-") for t in texts), texts


@pytest.mark.parametrize("notes", [[], ["Case 7 of the court."]], ids=["next-to-it", "further-up"])
def test_a_note_does_not_take_the_second_part_of_a_word_above_it(tmp_path, notes):
    """The first part is bold and the second one is not, so they stay apart. They belong together all the same."""
    first = [*PROSE, "The long periods of frost are over.", "In winter they close for shorter **peri-"]
    notes = ["Plate 4 The lamp that was made for the Commu-", *notes]
    second = ["ods and open it again in the spring.", *PROSE]
    texts = far_apart(tmp_path / "claim.pdf", first, notes, second)
    assert any(t.endswith("Commu-") for t in texts), texts
    assert not any("ommuods" in t for t in texts), texts


@pytest.mark.parametrize(
    ("feet", "notes", "joined"),
    [
        ([(22, 39), (38, 23)], 1, False),
        ([(36, 25), (26, 35)], 0, True),
        ([(36, 25), (26, 35)], 1, False),
        ([(22, 23), (24, 25)], 1, True),
        ([(22, 73), (24, 25)], 1, True),
        ([(22,), (23,)], 1, True),
    ],
    ids=["booklet", "goes on", "left page", "double pages", "a number read wrongly", "pages"],
)
def test_the_numbers_of_a_booklet_tell_whether_the_next_sheet_goes_on_with_a_word(
    tmp_path, feet, notes, joined
):
    """Two pages that do not follow each other stand on each sheet, and their numbers have the same sum on all of them.
    Every second sheet begins with the page that follows the last one, but not with the one that follows its left page.
    The file knows none of the words."""
    first = [*PROSE, "On the next day the unions wrote to all of their undersi-"]
    second = ["gned members, and nobody answered before noon.", *PROSE]
    texts = far_apart(tmp_path / "sheet.pdf", first, ["Plate 4 The lamp."] * notes, second, feet=feet)
    assert any("undersigned" in t for t in texts) == joined, texts
    assert any(t.endswith("undersi-") for t in texts) != joined, texts


def test_a_word_by_itself_is_no_second_part_of_a_compound(tmp_path):
    first = [
        "All non-total losses count, and non-tobacco goods too.",
        *PROSE,
        "On this day they pay for non-",
    ]
    texts = far_apart(tmp_path / "compound.pdf", first, [], ["to", "", "", *PROSE])
    assert "to" in texts, texts
    assert any(t.endswith("they pay for non-") for t in texts), texts


def test_a_short_word_is_not_put_together_from_afar(tmp_path):
    first = [
        "The cargo of the ship was light, and they go home.",
        *PROSE,
        "On the next day they weigh the car-",
    ]
    second = ["go home, said the older of the two men.", *PROSE]
    texts = far_apart(tmp_path / "short.pdf", first, NOTES[:5], second)
    assert any(t.endswith("they weigh the car-") for t in texts), texts


def bold(path, lines, top=700, lead=13, size=11):
    """Lines of runs, each a text in bold or not."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(612, 792), invariant=1
    )
    for i, runs in enumerate(lines):
        x = 72
        for text, heavy in runs:
            font = "Times-Bold" if heavy else "Times-Roman"
            canvas.setFont(font, size)
            canvas.drawString(x, top - lead * i, text)
            x += canvas.stringWidth(text, font, size)
    canvas.save()
    return doctwill.load(path).content


BEFORE = "The members met in the hall of the town at nine in the morning and"
AFTER = "All of them went home in the evening, when the lamps of the town were lit."


def test_a_bold_sentence_over_several_lines_is_one_run(tmp_path):
    text = bold(
        tmp_path / "bold.pdf",
        [
            [(BEFORE, False)],
            [("voted, ", False), ("that no gas of the decompo-", True)],
            [("sition may leave the vessel before the end of the experi-", True)],
            [("ment", True), (", and wrote it down in the book of the town.", False)],
            [(AFTER, False)],
        ],
    )
    run = "**that no gas of the decomposition may leave the vessel before the end of the experiment**"
    assert run in text, text


def test_a_plain_blank_between_bold_words_ends_no_run(tmp_path):
    words = ["none", "of", "the", "rules", "of", "the", "house", "may", "change", "this", "year"]
    runs = [part for word in words for part in ((word, True), (" ", False))]
    text = bold(tmp_path / "blank.pdf", [[(BEFORE, False)], runs, [(AFTER, False)]])
    assert "**none of the rules of the house may change this year**" in text, text


def test_a_run_that_changes_its_style_at_the_end_of_a_line_ends_there(tmp_path):
    text = bold(
        tmp_path / "ends.pdf",
        [
            [("The first rule of the house is the one that all of them know by heart", True)],
            [("and nobody has to read it out loud, " + "when the members meet again.", False)],
            [(AFTER, False)],
        ],
    )
    assert "know by heart**" in text, text
    assert "**and nobody" not in text, text


def printed_sheets(path, numbers, *, rule, heading=False):
    """The two stories continue on opposite halves of a different sheet."""
    canvas = pytest.importorskip("reportlab.pdfgen.canvas").Canvas(
        str(path), pagesize=(940, 700), invariant=1
    )
    for pair in numbers:
        if rule:
            canvas.line(470, 54, 470, 650)
        for column, number in enumerate(pair):
            lines = [
                f"Book page {number} records the discussions of the committee.",
                "The meeting on the previous day considered a larger project",
                "to expand the supply of books for libraries in the region.",
                "All the members voted in favour of the revised budget.",
                *[f"The delegates from section {number} discussed proposal {i}." for i in range(12)],
                "The proceedings were approved by the committee.",
            ]
            if number == 12:
                lines[-1] = "At the next session we will consider the decompo-"
            if number == 13:
                lines[0] = "sition of the soft materials after prolonged exposure."
            if number == 24:
                lines[-1] = "We should remember to follow the necessary precau-"
            if number == 25:
                lines[0] = "tions before returning the truck to the maintenance garage."
            canvas.setFont("Times-Roman", 11)
            for at, line in enumerate(lines):
                canvas.drawString(55 + 460 * column, 610 - 20 * at, line)
            canvas.setFont("Times-Roman", 9)
            canvas.drawString(880 if column else 48, 672 if heading else 32, str(number))
        canvas.showPage()
    canvas.save()
    return doctwill.load(path)


@pytest.mark.parametrize("rule", [False, True])
@pytest.mark.parametrize("heading", [False, True])
@pytest.mark.parametrize(
    "numbers", [[(12, 25), (24, 13)], [(24, 13), (12, 25)], [(25, 12), (23, 14), (13, 24)]]
)
def test_printed_pages_join_words_on_the_sheet_with_the_next_number(tmp_path, numbers, rule, heading):
    doc = printed_sheets(tmp_path / "fold.pdf", numbers, rule=rule, heading=heading)
    raw = doc.content.encode()
    for number, word, tail in [
        (12, "the decomposition", "of the soft materials"),
        (24, "necessary precautions", "before returning the truck"),
    ]:
        page = next(i for i, pair in enumerate(numbers, 1) if number in pair)
        texts = [raw[b["start"] : b["end"]].decode() for b in doc.blocks if b["source"].get("page") == page]
        assert sum(text.count(word) for text in texts) == 1, texts
        assert doc.content.count(word) == doc.content.count(tail) == 1
        assert all(text.strip() == text and text for text in texts)
    assert "decompo-" not in doc.content and "precau-" not in doc.content
    assert doc.content.count("discussed proposal") == 24 * len(numbers)


def test_printed_pages_with_a_missing_leaf_do_not_join_across_the_fold(tmp_path):
    doc = printed_sheets(tmp_path / "gap.pdf", [(12, 25), (22, 15)], rule=False)
    assert "decompo-" in doc.content and "sition" not in doc.content
    assert "decompotions" not in doc.content and "decompo-tions" not in doc.content
    assert "tions before returning" in doc.content


def uneven_scan(path, kind, shift, step, separate, continuation):
    """One hidden text run for each word over the image of a page."""
    from test_pdf_characters import scan, stream, write
    from test_pdf_order import FONTS, t

    pages = [
        [
            "The public report included the maintenance routine.",
            "A large amount of work was carried out during the year.",
            "Three teams of local operators investigated the decompo-",
        ],
        [
            f"{continuation} of chemical products following the long storm.",
            "The office will publish the next report in two months.",
            "The system was inspected by three operators.",
        ],
    ]
    data = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R 4 0 R]/Count 2>>",
        **FONTS,
    }
    for n, lines in enumerate(pages):
        labels = []
        for i, line in enumerate(lines):
            x = 72
            for j, word in enumerate(line.split()):
                y = 92 + step * i
                if kind == "alternate":
                    y += shift if j % 2 else -shift
                if kind == "tip" and word in ("decompo-", continuation):
                    y += shift
                if kind == "rise":
                    y += shift * (j % 4) / 2
                if kind == "tight" and j % 2:
                    y += shift if i % 2 == 0 else -shift
                if kind == "hyphen" and word.endswith("-"):
                    labels.append((y, x, t(x, y, word[:-1], 10)))
                    end = x + 5 * (len(word) - 1)
                    labels.append((y + shift, end, t(end, y + shift, "-", 10)))
                else:
                    labels.append((y, x, t(x, y, word + ("" if separate else " "), 10)))
                x += 5 * len(word) + (3 if separate else 5)
        ops = scan(612, 792) + b"q 3 Tr\n" + b"".join(v for _, _, v in sorted(labels)) + b"Q\n"
        data[3 + n] = (
            b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents %d 0 R"
            b"/Resources<</Font<</F1 5 0 R>>>>>>" % (7 + n)
        )
        data[7 + n] = stream(ops)
    return doctwill.load(write(path, data)), " ".join(line for page in pages for line in page)


@pytest.mark.parametrize("separate", [False, True])
@pytest.mark.parametrize(
    ("kind", "shift", "step"),
    [("tip", 3.2, 11), ("alternate", -3.2, 11), ("rise", -4, 13), ("hyphen", -4, 11), ("tight", -4, 11)],
)
def test_uneven_scan_lines_keep_a_word_divided_by_a_page_turn(tmp_path, kind, shift, step, separate):
    doc, original = uneven_scan(tmp_path / "scan.pdf", kind, shift, step, separate, "sition")
    assert " ".join(doc.content.split()) == original.replace("decompo- sition", "decomposition")
    raw = doc.content.encode()
    assert any(
        b["source"].get("page") == 1 and b"decomposition" in raw[b["start"] : b["end"]] for b in doc.blocks
    )


@pytest.mark.parametrize("shift", [0, 3.2])
def test_uneven_scan_lines_keep_the_capital_at_a_new_page_separate(tmp_path, shift):
    doc, _ = uneven_scan(tmp_path / "new.pdf", "tip", shift, 13, False, "Samples")
    assert "decompo-" in doc.content and "Samples of chemical" in doc.content
    assert "decompo-Samples" not in doc.content


def test_printed_pages_with_repeated_numbers_leave_an_ambiguous_turn_open(tmp_path):
    numbers = [(12, 25), (24, 13), (13, 24)]
    doc = printed_sheets(tmp_path / "duplicate.pdf", numbers, rule=True)
    assert "decomposition" not in doc.content and "precautions" not in doc.content
    assert doc.content.count("decompo-") == 1 and doc.content.count("precau-") == 2
    assert doc.content.count("sition of the soft") == 2
    assert doc.content.count("tions before returning") == 1


def test_uneven_scan_lines_do_not_take_a_word_used_independently(tmp_path):
    doc, original = uneven_scan(tmp_path / "independent.pdf", "alternate", 3.2, 13, False, "report")
    assert " ".join(doc.content.split()) == original
