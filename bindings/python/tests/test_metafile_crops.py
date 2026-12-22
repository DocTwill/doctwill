"""A crop hides part of a picture: only the words of the part that is left may come out."""

import doctwill
import pytest
from test_hidden_pictures import compound_file, padded, ppt_slide
from test_metafile_sight import (
    COPY,
    DUAL,
    FONT,
    MIRROR,
    RESTORE,
    SAVE,
    WHITE,
    deck,
    everything,
    narrow,
    plus,
    region,
    scaled,
    step,
    tiny,
)
from test_metafile_text import (
    HIDDEN,
    WFONT,
    box,
    clip,
    edited,
    emf,
    emr,
    multiformats,
    one_page_pdf,
    pack,
    ppt_emf_blip,
    ppt_picture_shape,
    run,
    wmf,
    word,
    wtext,
)

BLIP = r'(<a:blip r:embed="[^"]+"\s*/>)'
SLIDE = "ppt/slides/slide1.xml"
LEFT, RIGHT = run(20, 20, "SEENa"), run(200, 20, "LEAKa")


def cropped(drawing, rect, kind="emf"):
    """A slide with a picture that is cropped like this."""
    return edited(deck((kind, drawing)), SLIDE, BLIP, rf"\1<a:srcRect {rect}/>")


def check(data, folder, *seen):
    """Exactly these words come out, and the rest is said to be left out."""
    doc, texts, passages = everything(data, folder)
    assert not any("LEAK" in text for text in texts)
    assert sorted(doc.content.split()) == sorted(seen)
    assert all(any(word in passage for passage in passages) for word in seen)
    assert any("may be hidden" in note for note in doc.warnings) and doc.metadata["incomplete"]
    return doc


@pytest.mark.parametrize(
    "rect, words",
    [
        ('r="50000"', [LEFT, RIGHT]),
        ('r="50%"', [LEFT, RIGHT]),
        ('l="-10000" r="50000" b="-5000"', [LEFT, RIGHT]),
        ('l="50000"', [run(20, 20, "LEAKa"), run(200, 20, "SEENa")]),
        ('b="50000"', [run(20, 20, "SEENa"), run(20, 100, "LEAKa")]),
        ('t="50000"', [run(20, 20, "LEAKa"), run(20, 100, "SEENa")]),
        ('l="10000" t="10000" r="50000" b="50000"', [run(40, 30, "SEENa"), run(40, 100, "LEAKa"), RIGHT]),
        # A letter that the crop cuts hides its run.
        ('r="80000"', [run(5, 20, "SEENa"), run(20, 60, "LEAKa")]),
    ],
)
def test_a_crop_leaves_the_words_of_the_part_that_shows(rect, words, tmp_path):
    check(cropped(emf(FONT, *words), rect), tmp_path, "SEENa")


@pytest.mark.parametrize(
    "records",
    [
        [region(COPY, (0, 0, 320, 160))],
        [emr(75, pack("II", 0, COPY))],
        [clip(0, 0, 320, 160), emr(28), region(COPY, (0, 0, 320, 160))],
        [SAVE, clip(0, 0, 5, 5), RESTORE],
        [emr(26, pack("ii", 200, 0))],
        [box(0, 0, 320, 160, WHITE)],
        [DUAL, plus(step(0x4032, 0, pack("4f", 0, 0, 320, 160)))],
    ],
)
def test_no_record_takes_a_crop_back(records, tmp_path):
    check(cropped(emf(FONT, *records, LEFT, RIGHT), 'r="50000"'), tmp_path, "SEENa")


def test_a_clip_and_a_crop_both_count(tmp_path):
    drawing = emf(
        FONT,
        clip(0, 0, 320, 60),
        LEFT,
        RIGHT,
        run(20, 100, "LEAKb"),
        narrow(90, 20, "LEAKc", 90, 20, 100, 40),
    )
    check(cropped(drawing, 'r="50000"'), tmp_path, "SEENa")


@pytest.mark.parametrize(
    "rect", ['l="50000" r="50000"', 'l="70000" r="60000"', 'l="100000"', 'r="a half" l="1"', 'r="96000"']
)
def test_a_crop_that_leaves_nothing_or_cannot_be_read_gives_no_text(rect, tmp_path):
    drawing = emf(FONT, run(20, 20, "LEAKa"), run(200, 20, "LEAKb"))
    assert HIDDEN in check(cropped(drawing, rect), tmp_path).warnings


@pytest.mark.parametrize(
    "pattern, replacement",
    [
        ('prst="rect"', 'prst="ellipse"'),
        (r'<a:prstGeom prst="rect">.*?</a:prstGeom>|<a:prstGeom prst="rect"/>', ""),
        (r"<a:fillRect/>", '<a:fillRect l="-50000"/>'),
        (r"(?s)<a:stretch>.*?</a:stretch>", '<a:tile sx="50000" sy="50000"/>'),
        (r'cx="\d+" cy="\d+"', 'cx="0" cy="0"'),
    ],
)
def test_a_cropped_picture_that_is_no_plain_frame_gives_no_text(pattern, replacement, tmp_path):
    data = cropped(emf(FONT, run(20, 20, "LEAKa"), run(200, 20, "LEAKb")), 'r="50000"')
    assert HIDDEN in check(edited(data, SLIDE, pattern, replacement), tmp_path).warnings


def test_a_picture_gives_what_all_its_places_show(tmp_path):
    drawing = emf(FONT, run(5, 20, "LEAKa"), run(120, 20, "SEENa"), RIGHT)
    twice = deck(("emf", drawing), ("emf", drawing))
    crops = iter(['<a:srcRect l="20000"/>', '<a:srcRect r="40000"/>'])
    parts = edited(twice, SLIDE, BLIP, r"\1@")
    for crop in crops:
        parts = edited(parts, SLIDE, r"(?s)^(.*?)@", rf"\1{crop}")
    check(parts, tmp_path, "SEENa")
    # An uncropped place shows no less.
    halves = emf(FONT, LEFT, RIGHT)
    twice = deck(("emf", halves), ("emf", halves))
    parts = edited(edited(twice, SLIDE, BLIP, r"\1@"), SLIDE, r"(?s)^(.*?)@", r'\1<a:srcRect r="50000"/>')
    check(edited(parts, SLIDE, "@", ""), tmp_path, "SEENa")


def test_a_cropped_picture_gives_the_words_of_its_records_and_not_those_of_its_pdf(tmp_path):
    drawing = emf(FONT, multiformats(one_page_pdf("LEAK in the PDF")), LEFT, RIGHT)
    check(cropped(drawing, 'r="50000"'), tmp_path, "SEENa")


def test_a_crop_of_a_drawing_whose_size_is_not_told_gives_no_text(tmp_path):
    words = emf(FONT, run(20, 20, "LEAKa"), run(200, 20, "LEAKb"))
    check(cropped(words[:24] + bytes(16) + words[40:], 'r="50000"'), tmp_path)
    alone = plus(step(0x4001, 0, pack("4I", 0xDBC01002, 1, 96, 96)))
    check(cropped(emf(FONT, alone, run(20, 20, "LEAKa")), 'r="50000"'), tmp_path)


def test_a_wmf_is_cropped_with_and_without_a_header_that_tells_its_size(tmp_path):
    records = [*WFONT, wtext(20, 20, b"SEENa"), wtext(200, 20, b"LEAKa")]
    check(cropped(wmf(*records), 'r="50000"', "wmf"), tmp_path, "SEENa")
    # The window of the records fills the picture, whatever box the header names.
    for corners in ((0, 0, 320, 160), (0, 0, 640, 240)):
        head = pack("IH4hHIH", 0x9AC6CDD7, 0, *corners, 96, 0, 0)
        check(cropped(head + wmf(*records), 'r="50000"', "wmf"), tmp_path, "SEENa")


def test_a_crop_of_a_mirrored_drawing_gives_no_text(tmp_path):
    # The left half shows what the records place on the right.
    words = [MIRROR, run(20, 20, "LEAKa"), run(200, 20, "LEAKb")]
    check(cropped(emf(FONT, *words), 'r="50000"'), tmp_path)


def test_letters_are_as_large_as_the_part_that_is_left_shows_them(tmp_path):
    # 0.4 pixels are too few in a picture 320 pixels wide, and enough in a quarter of it.
    small = emf(FONT, scaled(0.02), run(1000, 4000, "SEENa"), run(9000, 4000, "LEAKa"))
    check(cropped(small, 'r="75000"'), tmp_path, "SEENa")
    check(cropped(emf(FONT, scaled(0.01), run(1000, 4000, "LEAKa")), 'r="75000"'), tmp_path)


def test_a_drawing_of_a_few_pixels_is_cropped_as_closely(tmp_path):
    words = emf(FONT, run(20, 20, "SEENa"), run(150, 20, "LEAKa"))
    check(cropped(tiny(words), 'r="50000"'), tmp_path, "SEENa")


def test_a_crop_in_a_word_file_counts_as_on_a_slide():
    data = edited(
        word(("emf", emf(FONT, LEFT, RIGHT))), "word/document.xml", BLIP, r'\1<a:srcRect r="50000"/>'
    )
    doc = doctwill.load_bytes("plan.docx", data)
    assert doc.content == "Before the drawing\n\nSEENa\n\nAfter the drawing"
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]


@pytest.mark.parametrize(
    "side, words",
    [
        (0x0103, [LEFT, RIGHT]),
        (0x0102, [run(20, 20, "LEAKa"), run(200, 20, "SEENa")]),
        (0x0101, [run(20, 20, "SEENa"), run(20, 100, "LEAKa")]),
        (0x0100, [run(20, 20, "LEAKa"), run(20, 100, "SEENa")]),
    ],
)
def test_a_crop_in_a_binary_deck_leaves_the_part_that_shows(side, words):
    def read(shape):
        streams = {
            "PowerPoint Document": padded(ppt_slide("Intro", shape)),
            "Pictures": padded(ppt_emf_blip(emf(FONT, *words))),
        }
        return doctwill.load_bytes("deck.ppt", compound_file(streams))

    shape = ppt_picture_shape(1, crop=(side, 32768))
    doc = read(shape)
    assert "SEENa" in doc.content and "LEAK" not in str(doc.to_dict())
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]
    # Another shape than the frame of a picture may hide more, and so may a whole side.
    ellipse = shape.replace(pack("HH", 75 << 4 | 2, 0xF00A), pack("HH", 3 << 4 | 2, 0xF00A))
    assert ellipse != shape
    for hidden in (ellipse, ppt_picture_shape(1, crop=(side, 65536))):
        doc = read(hidden)
        assert "SEEN" not in doc.content and "LEAK" not in str(doc.to_dict()) and HIDDEN in doc.warnings


def test_a_crop_leaves_the_whole_words_of_a_run(tmp_path):
    drawing = emf(FONT, run(20, 20, "SEENa SEENb LEAKa LEAKb"))
    doc = check(cropped(drawing, 'r="50000"'), tmp_path, "SEENa", "SEENb")
    assert doc.warnings == ["Left out 1 run of text in a picture: it may be hidden."]


def test_only_a_place_that_shows_a_picture_cuts_it():
    """A hidden slide that crops a picture takes nothing from the slide that shows all of it."""
    whole, half, none = (
        ppt_picture_shape(1),
        ppt_picture_shape(1, crop=(0x0103, 32768)),
        ppt_picture_shape(1, anchor=(10, 10, 14, 14)),
    )

    def read(second, *slides):
        pictures = ppt_emf_blip(emf(FONT, run(20, 20, "SEENa"), run(200, 20, second)))
        stream = b"".join(slides)
        return doctwill.load_bytes(
            "deck.ppt", compound_file({"PowerPoint Document": padded(stream), "Pictures": padded(pictures)})
        )

    shown = ppt_slide("Shown", whole)
    for hidden in (ppt_slide("Hidden", half, hide=True), ppt_slide("Hidden", none, hide=True)):
        for slides in ((shown, hidden), (hidden, shown)):
            doc = read("SEENb", *slides)
            assert "SEENa SEENb" in doc.content and "Hidden" not in doc.content
            assert not any("may be hidden" in note for note in doc.warnings)
    # The other way round, all that shows is the half.
    doc = read("LEAKa", ppt_slide("Shown", half), ppt_slide("Hidden", whole, hide=True))
    assert "SEENa" in doc.content and "LEAK" not in doc.content
