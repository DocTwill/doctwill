"""The fields of a form are read as its page shows them: a box beside its label, a value in its line."""

from __future__ import annotations

import time
from itertools import pairwise
from struct import pack

import doctwill
import pytest
from test_pdf_characters import stream, write
from test_pdf_glyph_order import truetype
from test_pdf_mapping import composite
from test_pdf_mapping import page as printed

HEAD = (72, 740, 14, "Application")


def form(path, words, fields, acro="", pages=1, more=None):
    """Pages with words at their places, (x, y, size, text), and with fields upon them.

    Object 7 is the look of a ticked box, 8 that of an empty one."""
    draw = "".join(f"BT /F {size} Tf {x} {y} Td ({text}) Tj ET\n" for x, y, size, text in words)
    kids = " ".join(f"{100 + n} 0 R" for n in range(pages))
    own = "/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>"
    look = f"/Type/XObject/Subtype/Form/BBox[0 0 10 10]{own}".encode()
    objects = {
        1: f"<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[]{acro}/DR<</Font<</Helv 5 0 R>>>>>>>>",
        2: f"<</Type/Pages/Kids[{kids}]/Count {pages}>>",
        4: stream(draw.encode()),
        5: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>",
        6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats>>",
        7: stream(b"BT /Z 9 Tf 1 1 Td (4) Tj ET", look),
        8: stream(b"", look),
    }
    names = []
    for at, field in enumerate(fields, 10):
        objects[at] = field
        names.append(f"{at} 0 R")
    for n in range(pages):
        objects[100 + n] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R{own}/Annots[{' '.join(names)}]>>"
        )
    objects |= more or {}
    ready = {k: v if isinstance(v, bytes) else v.encode() for k, v in sorted(objects.items())}
    return write(path, ready)


def box(x, y, more, name="Yes", kind="/FT/Btn", height=10):
    looks = f"/AP<</N<</{name} 7 0 R/Off 8 0 R>>>>"
    return f"<</Type/Annot/Subtype/Widget{kind}/F 4/Rect[{x} {y} {x + 10} {y + height}]{looks}{more}>>"


def text(x, y, width, value, more="", look=None, height=16):
    field = f"<</Type/Annot/Subtype/Widget/FT/Tx/F 4/Rect[{x} {y} {x + width} {y + height}]/DA(/Helv 10 Tf 0 g)/V({value})"
    return f"{field}{f'/AP<</N {look} 0 R>>' if look else ''}{more}>>"


def look(draw, width, height=16):
    own = f"/Type/XObject/Subtype/Form/BBox[0 0 {width} {height}]/Resources<</Font<</F 5 0 R>>>>"
    return stream(draw.encode(), own.encode())


def lines(path):
    """The lines of the Markdown. One that begins with a box is an item of a list."""
    return [line.removeprefix("- ") for line in doctwill.load(path).content.splitlines() if line.strip()]


def said(path):
    """What the page says in its order. A row of a table and a paragraph say the same."""
    own = [line.lstrip("# ") for line in lines(path) if not set(line) <= set("|- ")]
    return " ".join(" ".join(own).replace("|", " ").split())


def drawn(path, draw, more=None):
    """A page with a head and with what these operators paint."""
    head = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    return lines(form(path, [], [], more={4: stream((head + draw).encode())} | (more or {})))[1:]


def said_of(found):
    return " ".join(" ".join(found).replace("|", " ").split())


def word(x, y, words, size=11):
    return f"BT /F {size} Tf {x} {y} Td ({words}) Tj ET\n"


def square(x, y, side=10, paint="S"):
    return f"{x} {y} {side} {side} re {paint}\n"


CROSS = "{x} {y} m {r} {t} l S {x} {t} m {r} {y} l S\n"
TICK = "{x} {m} m {m2} {y} l {r2} {t2} l S\n"
PAIR = [("Cats", 700), ("Dogs", 680)]


@pytest.mark.parametrize(
    "state, sign",
    [
        ("/V/Yes/AS/Yes", "☒"),
        ("/V/Off/AS/Off", "☐"),
        # The state of the widget is what the page shows, whatever the field says.
        ("/V/Off/AS/Yes", "☒"),
        ("/V/Yes/AS/Off", "☐"),
        ("/AS/Yes", "☒"),
        # Without a state of its own the value of the field tells it.
        ("/V/Yes", "☒"),
        ("/V/Off", "☐"),
        ("/V(Yes)", "☒"),
        ("/V/Other", "☐"),
        ("", "☐"),
    ],
)
def test_a_box_has_the_state_that_the_page_shows(tmp_path, state, sign):
    path = form(tmp_path / "box.pdf", [HEAD, (90, 700, 10, "I agree to the terms")], [box(74, 699, state)])
    assert f"{sign} I agree to the terms" in lines(path)


@pytest.mark.parametrize("name", ["Yes", "On", "1", "0", "Ja", "Choice#201"])
def test_the_name_of_a_state_says_nothing(tmp_path, name):
    path = form(tmp_path / "name.pdf", [HEAD, (90, 700, 10, "Married")], [box(74, 699, f"/AS/{name}", name)])
    assert "☒ Married" in lines(path)


def test_one_field_can_have_several_boxes(tmp_path):
    words = [
        HEAD,
        (72, 700, 10, "Status:"),
        (130, 700, 10, "single"),
        (190, 700, 10, "married"),
        (250, 700, 10, "widowed"),
    ]
    parent = {30: "<</FT/Btn/Ff 49152/T(status)/V/b/Kids[10 0 R 11 0 R 12 0 R]>>"}
    boxes = [
        box(x, 699, f"/Parent 30 0 R/AS/{state}", name, "")
        for x, name, state in [(116, "a", "Off"), (176, "b", "b"), (236, "c", "Off")]
    ]
    path = form(tmp_path / "group.pdf", words, boxes, more=parent)
    assert "Status: ☐ single ☒ married ☐ widowed" in lines(path)


def test_a_box_behind_its_label_stays_there(tmp_path):
    words = [HEAD, (72, 700, 10, "Yes"), (72, 680, 10, "No"), (72, 660, 10, "Not applicable")]
    path = form(
        tmp_path / "behind.pdf",
        words,
        [box(93, 699, "/AS/Yes"), box(88, 679, "/AS/Off"), box(142, 659, "/AS/Off")],
    )
    text = " ".join(lines(path))
    assert "Yes ☒" in text and "No ☐" in text and "Not applicable ☐" in text, text


def test_boxes_in_a_table_stand_in_their_cells(tmp_path):
    rows = ["Rent", "Heating", "Water"]
    words = [HEAD, (76, 690, 10, "Item"), (226, 690, 10, "Yes"), (296, 690, 10, "No")]
    grid = "0.5 w " + "".join(f"70 {684 - 20 * i} m 360 {684 - 20 * i} l S " for i in range(-1, 4))
    grid += "".join(f"{x} 704 m {x} 624 l S " for x in (70, 220, 290, 360))
    boxes = []
    for i, row in enumerate(rows):
        words.append((76, 670 - 20 * i, 10, row))
        boxes += [
            box(230, 668 - 20 * i, f"/AS/{'Off' if i % 2 else 'Yes'}"),
            box(300, 668 - 20 * i, f"/AS/{'Yes' if i % 2 else 'Off'}"),
        ]
    draw = "".join(f"BT /F {size} Tf {x} {y} Td ({word}) Tj ET\n" for x, y, size, word in words)
    path = form(tmp_path / "table.pdf", [], boxes, more={4: stream((grid + draw).encode())})
    table = [
        [cell.strip() for cell in line.strip("|").split("|")] for line in lines(path) if line.startswith("|")
    ]
    assert [row for row in table if row[0] in rows] == [
        ["Rent", "☒", "☐"],
        ["Heating", "☐", "☒"],
        ["Water", "☒", "☐"],
    ]


def test_a_box_stays_apart_from_its_word_in_a_cell(tmp_path):
    words, boxes = [HEAD], []
    for i, question in enumerate(
        ["Do you smoke?", "Do you own a vehicle?", "Do you receive a pension?", "Do you live here?"]
    ):
        words += [
            (72, 700 - 24 * i, 10, question),
            (344, 700 - 24 * i, 10, "Yes"),
            (404, 700 - 24 * i, 10, "No"),
        ]
        boxes += [
            box(330, 698 - 24 * i, f"/AS/{'Off' if i % 2 else 'Yes'}"),
            box(390, 698 - 24 * i, f"/AS/{'Yes' if i % 2 else 'Off'}"),
        ]
    path = form(tmp_path / "cells.pdf", words, boxes)
    text = doctwill.load(path).content + "".join(c["text"] for d in doctwill.ingest(path) for c in d.chunks)
    assert text.count("☒ Yes") == text.count("☐ No") == 4
    assert text.count("☐ Yes") == text.count("☒ No") == 4


def test_a_value_stands_in_the_line_of_its_label(tmp_path):
    long = "This form is for those who live here and want to bring a guest of theirs to the house."
    words = [
        HEAD,
        (72, 720, 10, long),
        (72, 700, 10, "I,"),
        (210, 700, 10, "born on"),
        (330, 700, 10, "agree."),
        (72, 670, 10, "Place:"),
        (72, 640, 10, long),
    ]
    fields = [
        text(86, 696, 120, "Anneliese Kowalski"),
        text(250, 696, 74, "03/11/1981"),
        text(104, 666, 200, "Trondheim"),
    ]
    found = " ".join(lines(form(tmp_path / "line.pdf", words, fields)))
    assert "I, Anneliese Kowalski born on 03/11/1981 agree." in found
    assert f"Place: Trondheim {long}" in found


def test_no_column_begins_between_a_label_and_its_value(tmp_path):
    words = [
        (36, 745, 15, "Summary of a plan for a public building"),
        (539, 748, 11, "Form F"),
        (
            36,
            721,
            10,
            "Those who plan a building of public use may hand in this page with each copy of what they write about it,",
        ),
        (36, 630, 10, "Name of plan:"),
        (36, 603, 10, "Lead office:"),
        (36, 577, 10, "Contact name:"),
        (36, 550, 10, "Email:"),
        (356, 550, 10, "Phone Number:"),
        (36, 524, 10, "Project Location:"),
        (192, 514, 9, "City"),
        (450, 514, 9, "County"),
        (36, 489, 10, "What is planned (steps, place, and what follows from it)."),
        (475, 36, 9, "Revised in September"),
    ]
    fields = [
        text(99, 626, 476, "A new bridge at the old mill and a roa"),
        text(99, 600, 476, "A new bridge at the old mill and a road to it from the"),
        text(105, 574, 470, "A new bridge at the old mill and a road to it from the"),
        text(66, 547, 284, "astrid at example dot org"),
        text(430, 547, 136, "555 0174"),
        text(115, 521, 460, "A new bridge at the old mill and a road to it f"),
    ]
    assert "Phone Number: 555 0174" in doctwill.load(form(tmp_path / "columns.pdf", words, fields)).content


def test_a_value_reads_as_it_is_painted(tmp_path):
    words = [HEAD, (72, 700, 10, "Amount:"), (72, 670, 10, "Remarks:")]
    fields = [
        text(120, 696, 100, "1250.5", look=40),
        text(120, 626, 200, "The first line is here and the second below", "/Ff 4096", 41, 60),
    ]
    looks = {
        40: look("BT /F 10 Tf 2 4 Td ($ 1,250.50) Tj ET", 100),
        41: look(
            "BT /F 10 Tf 2 46 Td 12 TL (The first line is here) Tj T* (and the second below) Tj ET", 200, 60
        ),
    }
    found = " ".join(lines(form(tmp_path / "painted.pdf", words, fields, more=looks)))
    assert "Amount: $ 1,250.50" in found and "1250.5 " not in found
    assert "The first line is here and the second below" in found


def test_a_word_with_a_cell_for_each_letter_is_one_word(tmp_path):
    draw = "".join(f"BT /F 10 Tf {4 + 20 * i} 4 Td ({c}) Tj ET " for i, c in enumerate("48210377"))
    field = text(130, 696, 160, "48210377", "/Ff 16777216/MaxLen 8", 40)
    path = form(tmp_path / "comb.pdf", [HEAD, (72, 700, 10, "Tax no.:")], [field], more={40: look(draw, 160)})
    assert "Tax no.: 48210377" in lines(path)


def test_new_looks_are_made_from_the_values(tmp_path):
    # The file says that the looks it holds are old ones.
    field = text(120, 696, 200, "Marit Solheim", look=40)
    old = {40: look("BT /F 10 Tf 2 4 Td (Name of the applicant) Tj ET", 200)}
    path = form(
        tmp_path / "old.pdf", [HEAD, (72, 700, 10, "Name:")], [field], "/NeedAppearances true", more=old
    )
    assert "Name: Marit Solheim" in lines(path)


def test_an_old_look_of_an_empty_field_is_not_shown(tmp_path):
    old = {40: look("BT /F 10 Tf 2 4 Td (LEAK) Tj ET", 200)}
    field = text(120, 696, 200, "", look=40)
    path = form(
        tmp_path / "empty.pdf", [HEAD, (72, 700, 10, "Name:")], [field], "/NeedAppearances true", more=old
    )
    assert "LEAK" not in doctwill.load(path).content


def test_the_chosen_entry_of_a_list_stands_behind_its_label(tmp_path):
    options = "/Opt[[(a)(LEAK_other)][(b)(Second class)][(c)(LEAK_more)]]"
    choice = f"<</Type/Annot/Subtype/Widget/FT/Ch/Ff 131072/F 4/Rect[120 696 260 712]/DA(/Helv 10 Tf 0 g)/V(b){options}>>"
    long = "This ticket is good for one day and for every line of the town and of the country around it."
    path = form(
        tmp_path / "choice.pdf",
        [HEAD, (72, 720, 10, long), (72, 700, 10, "Ticket:"), (72, 670, 10, long)],
        [choice],
    )
    found = doctwill.load(path).content
    assert "Ticket: Second class" in found and "LEAK" not in found


def test_the_name_of_a_push_button_is_no_box(tmp_path):
    button = "<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/F 4/Rect[400 696 420 712]/MK<</CA(X)>>/DA(/Helv 10 Tf 0 g)>>"
    path = form(tmp_path / "close.pdf", [HEAD, (72, 700, 10, "Name:"), (72, 670, 10, "Place:")], [button])
    assert "☒" not in doctwill.load(path).content


def test_hidden_fields_stay_out(tmp_path):
    words = [HEAD, (90, 700, 10, "SEEN_label"), (90, 680, 10, "SEEN_other")]
    hidden = [box(74, 699, "/AS/Yes").replace("/F 4", f"/F {flag}") for flag in (2, 32)]
    hidden.append(text(200, 696, 100, "LEAK").replace("/F 4", "/F 2"))
    path = form(tmp_path / "hidden.pdf", words, [*hidden, box(74, 679, "/AS/Yes")])
    everything = doctwill.load(path).content + "".join(
        c["text"] for d in doctwill.ingest(path) for c in d.chunks
    )
    assert "LEAK" not in everything
    # Two ticks and a value are missing. An empty field that nobody sees hides nothing.
    assert doctwill.load(path).metadata["hidden_content"] == {"text": 3}
    empty = [box(74, 699, "/AS/Off").replace("/F 4", "/F 2"), text(200, 696, 100, "").replace("/F 4", "/F 2")]
    assert "hidden_content" not in doctwill.load(form(tmp_path / "empty.pdf", words, empty)).metadata
    assert lines(path)[1:] == ["SEEN_label", "☒ SEEN_other"] or "SEEN_label ☒ SEEN_other" in " ".join(
        lines(path)
    )


@pytest.mark.parametrize("need", [False, True])
def test_a_value_that_the_look_does_not_paint_stays_out(tmp_path, need):
    """A viewer paints the look that the file has, unless the form asks for new ones."""
    looks = {
        "empty": "",
        "tagged": "/Tx BMC EMC",
        "framed": "1 g 0 0 120 16 re f 0 G 0.5 0.5 119 15 re S",
        "blank": "BT /F 10 Tf 2 4 Td (  ) Tj ET",
        "cells": "0 G 0 0 m 120 0 l S 120 0 m 120 16 l S 120 16 m 0 16 l S 0 16 m 0 0 l S 60 0 m 60 16 l S",
    }
    words, fields, more = [HEAD, (72, 600, 10, "SEEN_town"), (72, 580, 10, "SEEN_street")], [], {}
    for n, (name, draw) in enumerate(looks.items()):
        words.append((72, 700 - 20 * n, 10, f"SEEN_{name}"))
        fields.append(text(150, 696 - 20 * n, 120, f"LEAK_{name}", look=60 + n))
        more[60 + n] = look(draw, 120)
    # One value has a look, and one has none that anybody could paint.
    fields += [text(150, 596, 120, "SEEN_Oslo", look=70), text(150, 576, 120, "SEEN_Way")]
    more[70] = look("BT /F 10 Tf 2 4 Td (SEEN_Oslo) Tj ET", 120)
    path = form(tmp_path / "blank.pdf", words, fields, "/NeedAppearances true" if need else "", more=more)
    found = doctwill.load(path)
    passages = " ".join(c["text"] for d in doctwill.ingest(path) for c in d.chunks)
    for everything in (" ".join(read.replace("|", " ").split()) for read in (found.content, passages)):
        assert "SEEN_town SEEN_Oslo" in everything and "SEEN_street SEEN_Way" in everything
        assert all(f"SEEN_{name}" in everything for name in looks)
        assert all((f"LEAK_{name}" in everything) == need for name in looks), everything
    assert found.metadata.get("hidden_content") == (None if need else {"text": len(looks)})


def test_a_value_is_no_heading(tmp_path):
    words = [
        HEAD,
        *(
            (72, 690 - 14 * i, 9, f"Line {i} of the form says what one has to write down here.")
            for i in range(8)
        ),
    ]
    # A value has the size of its label, and that can have the letters of a title.
    words.append((72, 500, 13, "Place of birth"))
    name = text(72, 540, 300, "Marit Solheim", height=30).replace("/Helv 10 Tf", "/Helv 20 Tf")
    town = text(400, 497, 100, "Oslo")
    button = "<</Type/Annot/Subtype/Widget/FT/Btn/Ff 65536/F 4/Rect[400 540 520 570]/MK<</CA(Print form)>>/DA(/Helv 18 Tf 0 g)>>"
    found = lines(form(tmp_path / "large.pdf", words, [name, button, town]))
    titles = [line for line in found if line.startswith("#")]
    assert not [line for line in titles if "Marit" in line or "Print" in line or "Oslo" in line], found
    assert "Marit Solheim" in " ".join(found) and "Print form" in " ".join(found)


def test_a_row_of_labels_is_no_heading(tmp_path):
    """Two labels beside each other leave room for two answers, however large they are."""
    sentence = "The office keeps what you write down here for as long as the law says it has to."
    words = [HEAD, *((72, 690 - 14 * i, 9, sentence) for i in range(8))]
    words += [(72, 540, 14, "Signature:          Date:"), (72, 500, 14, "Part 4: The house:")]
    words += [(72, 480 - 14 * i, 9, sentence) for i in range(4)]
    found = lines(form(tmp_path / "labels.pdf", words, []))
    assert "Signature: Date:" in found, found
    assert [line for line in found if line.startswith("#") and "Part 4" in line], found


def test_a_running_field_is_said_once(tmp_path):
    words = [HEAD, *((72, 690 - 14 * i, 10, f"Line {i} of the text stands on this page.") for i in range(12))]
    mark = text(380, 30, 180, "Not to be copied", "/Ff 1")
    found = doctwill.load(form(tmp_path / "running.pdf", words, [mark], pages=6)).content
    assert found.count("Not to be copied") == 1


SEAL = "BT /F 9 Tf 0 1 -1 0 14 4 Tm (Number 2020-0038) Tj ET"


def test_turned_words_of_a_field_tear_no_sentence(tmp_path):
    words = [HEAD, *((72, 690 - 14 * i, 10, f"Line {i} of a text that goes on") for i in range(8))]
    seal = "<</Type/Annot/Subtype/Widget/FT/Btn/Ff 4096/F 4/Rect[30 560 50 700]/AP<</N 40 0 R>>>>"
    found = " ".join(lines(form(tmp_path / "seal.pdf", words, [seal], more={40: look(SEAL, 20, 140)})))
    assert "Number 2020-0038" in found and "☐" not in found
    assert " ".join(f"Line {i} of a text that goes on" for i in range(8)) in found


def test_the_two_halves_of_a_signature_are_read_one_after_the_other(tmp_path):
    draw = "BT /F 16 Tf 2 40 Td 18 TL (Marit) Tj T* (Solheim) Tj ET BT /F 7 Tf 90 46 Td 8 TL (Signed by Marit) Tj T* (Solheim) Tj T* (Date: 2021.02.27) Tj ET"
    field = "<</Type/Annot/Subtype/Widget/FT/Sig/F 132/Rect[130 640 330 700]/AP<</N 40 0 R>>>>"
    words = [HEAD, (72, 670, 10, "Signature:"), (72, 610, 10, "Send the form to the office.")]
    found = lines(form(tmp_path / "signature.pdf", words, [field], more={40: look(draw, 200, 60)}))
    assert "Signature: Marit Solheim Signed by Marit Solheim Date: 2021.02.27" in found


def test_two_signatures_side_by_side_are_read_from_the_left(tmp_path):
    """The words behind the last line of a text, here the number of the page, do not give it their line."""
    signed = {
        at: f"BT /F 7 Tf 90 44 Td 9 TL (Signed by {name}) Tj T* (Date: 2021.02.27) Tj T* (Place: Oslo) Tj T* (Seal 38) Tj ET"
        for at, name in ((40, "Marit Solheim"), (41, "Jonas Lie"))
    }
    place = "<</Type/Annot/Subtype/Widget/FT/Sig/F 132/Rect[{} 40 {} 100]/AP<</N {} 0 R>>>>"
    fields = [place.format(20, 270, 40), place.format(260, 510, 41)]
    words = [HEAD, (72, 700, 10, "The house is sold to the tenant."), (282, 46, 10, "2 of 2")]
    more = {at: look(draw, 250, 60) for at, draw in signed.items()}
    found = said(form(tmp_path / "signatures.pdf", words, fields, more=more))
    first, second = (
        f"Signed by {name} Date: 2021.02.27 Place: Oslo Seal 38" for name in ("Marit Solheim", "Jonas Lie")
    )
    assert first in found and second in found
    assert found.index(first) < found.index(second)


@pytest.mark.parametrize(
    "turn, matrix, place", [(90, "0 1 -1 0", (92, 120, 108, 320)), (270, "0 -1 1 0", (504, 472, 520, 672))]
)
def test_a_turned_page_reads_like_a_level_one(tmp_path, turn, matrix, place):
    def at(x, y):  # From the level page of 792 by 612 to the sheet
        return (612 - y, x) if turn == 90 else (y, 792 - x)

    words = [
        (72, 540, 14, "Application"),
        (72, 508, 10, "Amount:"),
        (72, 480, 10, "Paid in full"),
        (72, 460, 10, "Still open"),
    ]
    draw = "".join(
        f"BT /F {size} Tf {matrix} {at(x, y)[0]} {at(x, y)[1]} Tm ({word}) Tj ET\n"
        for x, y, size, word in words
    )
    shift = "16 0" if turn == 90 else "0 200"
    own = (
        f"/Type/XObject/Subtype/Form/BBox[0 0 200 16]/Matrix[{matrix} {shift}]/Resources<</Font<</F 5 0 R>>>>"
    )
    value = f"<</Type/Annot/Subtype/Widget/FT/Tx/F 4/Rect[{' '.join(map(str, place))}]/V(1250.5)/AP<</N 40 0 R>>>>"
    (x, y), (u, v) = at(140, 479), at(150, 489)
    tick = box(0, 0, "/AS/Yes").replace(
        "/Rect[0 0 10 10]", f"/Rect[{min(x, u)} {min(y, v)} {max(x, u)} {max(y, v)}]"
    )
    more = {4: stream(draw.encode()), 40: stream(b"BT /F 10 Tf 2 4 Td ($ 1,250.50) Tj ET", own.encode())}
    more[100] = (
        f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Rotate {turn}/Contents 4 0 R/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>/Annots[10 0 R 11 0 R]>>"
    )
    found = " ".join(lines(form(tmp_path / "turned.pdf", [], [value, tick], more=more)))
    assert "Amount: $ 1,250.50" in found and "Paid in full ☒" in found, found


@pytest.mark.parametrize("tagged", [False, True])
def test_a_row_of_points_leads_to_its_box(tmp_path, tagged):
    ask, then = (
        "Tick this box if you were married all the year and lived in one house",
        "Caution: Do not sign before every line is full.",
    )
    points = "".join(f"BT /F 10 Tf {x} 700 Td (.) Tj ET\n" for x in range(378, 540, 12))
    first = f"BT /F 10 Tf 72 700 Td ({ask}) Tj ET\n{points}"
    second = f"BT /F 10 Tf 72 686 Td ({then}) Tj ET\n"
    more = {4: stream(f"/P<</MCID 0>>BDC\n{first}EMC\n/P<</MCID 1>>BDC\n{second}EMC".encode())}
    if tagged:
        more[1] = (
            "<</Type/Catalog/Pages 2 0 R/AcroForm<</Fields[10 0 R]>>/MarkInfo<</Marked true>>/StructTreeRoot 50 0 R>>"
        )
        more[50] = "<</Type/StructTreeRoot/K 51 0 R>>"
        more[51] = "<</S/Document/P 50 0 R/K[52 0 R 53 0 R 54 0 R]>>"
        more[52] = "<</S/P/P 51 0 R/Pg 100 0 R/K 0>>"
        more[53] = "<</S/Form/P 51 0 R/Pg 100 0 R/K<</Type/OBJR/Obj 10 0 R/Pg 100 0 R>>>>"
        more[54] = "<</S/P/P 51 0 R/Pg 100 0 R/K 1>>"
    found = lines(form(tmp_path / "points.pdf", [], [box(546, 699, "/AS/Yes")], more=more))
    assert found == [f"{ask} ☒", then]


@pytest.mark.parametrize("state, sign", [("Yes", "☒"), ("Off", "☐")])
def test_a_sign_printed_for_the_box_is_the_box(tmp_path, state, sign):
    words = [HEAD, (74, 700, 14, "\\244"), (90, 700, 10, "Married")]
    found = lines(form(tmp_path / "sign.pdf", words, [box(73, 699, f"/AS/{state}")]))
    assert f"{sign} Married" in found


@pytest.mark.parametrize("state, sign", [("Yes", "☒"), ("Off", "☐")])
def test_the_last_letter_of_a_word_is_no_tick(tmp_path, state, sign):
    """A box can be laid over the end of the word before it, and an x can end that word."""
    words = [HEAD, (72, 700, 10, "Fax"), (72, 660, 10, "Ta"), (83.7, 660, 10, "x"), (74, 620, 10, "x")]
    words.append((90, 620, 10, "Married"))
    boxes = [box(84.7, y, f"/AS/{state}") for y in (699, 659)]
    boxes.append(box(72, 619, "/AS/Off"))
    read = said(form(tmp_path / "fax.pdf", words, boxes))
    assert read == f"Application Fax {sign} Tax {sign} ☒ Married"


def test_a_value_stands_for_the_whole_stroke_below_it(tmp_path):
    long = "This form is for those who live here and want to bring a guest of theirs to the house."
    words = [
        HEAD,
        *((72, 700 - 14 * i, 10, long) for i in range(4)),
        (72, 600, 14, f"Signature: {'_' * 30} Date: {'_' * 10}"),
    ]
    words.append((72, 570, 10, f"From {'_' * 60} by train"))
    fields = [text(300, 598, 80, "Marit"), text(110, 566, 100, "Oslo"), text(260, 566, 100, "Bergen")]
    found = " ".join(lines(form(tmp_path / "stroke.pdf", words, fields)))
    assert "Signature: Marit Date:" in found and "From Oslo Bergen by train" in found


def test_a_line_with_a_box_is_no_title(tmp_path):
    long = "This form is for those who live here and want to bring a guest of theirs to the house."
    words = [
        HEAD,
        *((72, 700 - 14 * i, 10, long) for i in range(6)),
        (72, 580, 14, "Plan"),
        (134, 580, 14, "indoors"),
        (224, 580, 14, "outdoors"),
    ]
    boxes = [box(120, 580, "/AS/Yes"), box(210, 580, "/AS/Off")]
    found = lines(form(tmp_path / "title.pdf", words, boxes))
    assert "Plan ☒ indoors ☐ outdoors" in found


def test_a_signature_beside_a_page_number_stays(tmp_path):
    words = "".join(
        f"BT /F 10 Tf 72 {700 - 14 * i} Td (Line {i} of the text stands on every page of this letter.) Tj ET\n"
        for i in range(12)
    )
    sign = "BT /F 8 Tf 2 36 Td 9 TL (MARIT SOLHEIM) Tj T* (MINISTRY OF WORKS) Tj T* (13.08.2020 10:46:08 UTC) Tj ET"
    more = {4: stream(words.encode()), 40: look(sign, 180, 46)}
    for n in range(4):
        more[60 + n] = stream(f"BT /F 12 Tf 294 52 Td ({n + 1}) Tj ET".encode())
        signed = "/Annots[10 0 R]" if n == 3 else ""
        own = "/Resources<</Font<</F 5 0 R>>>>"
        more[100 + n] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents[4 0 R {60 + n} 0 R]{own}{signed}>>"
        )
    field = "<</Type/Annot/Subtype/Widget/FT/Sig/F 132/Rect[330 23 510 69]/AP<</N 40 0 R>>>>"
    found = doctwill.load(form(tmp_path / "signed.pdf", [], [field], pages=4, more=more))
    assert "MARIT SOLHEIM MINISTRY OF WORKS 13.08.2020 10:46:08 UTC" in found.content
    assert "MARIT" not in str(found.metadata.get("page_furniture"))


def test_a_high_box_belongs_to_the_line_that_is_nearer(tmp_path):
    words = [HEAD, (85, 641, 8, "Sequencing"), (85, 630.5, 8, "Staining"), (85, 620, 8, "Culture")]
    fields = [
        box(72, 638.4, "/AS/Off", height=17.3),
        box(72, 628, "/AS/Yes", height=17.3),
        box(72, 617.5, "/AS/Off", height=17.3),
    ]
    assert lines(form(tmp_path / "high.pdf", words, fields))[1:] == [
        "☐ Sequencing",
        "☒ Staining",
        "☐ Culture",
    ]


def test_a_box_printed_behind_the_words_of_a_line_stays(tmp_path):
    cmap = b"""/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Own def
1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfchar <6F> <2610> endbfchar endcmap end end"""
    draw = b"""BT /F 14 Tf 72 740 Td (Application) Tj ET
BT /F 11 Tf 72 700 Td (The owner of the house has read what the town asks of all) Tj ET
BT /F 11 Tf 72 686 Td (who live in it \\(water, light, etc.\\)) Tj ET BT /Z 11 Tf 250 686 Td (o) Tj ET
BT /F 11 Tf 72 650 Td (The owner of the house pays for the water.) Tj ET"""
    font = "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats/ToUnicode 9 0 R>>"
    read = lines(form(tmp_path / "behind.pdf", [], [], more={4: stream(draw), 6: font, 9: stream(cmap)}))
    assert read[1:] == [
        "The owner of the house has read what the town asks of all who live in it (water, light, etc.) ☐",
        "The owner of the house pays for the water.",
    ]


def test_a_stamp_tears_no_line(tmp_path):
    """What a field paints over the words of a page has no place between them."""
    words = [
        HEAD,
        (72, 500, 11, "The pump runs."),
        (72, 100, 11, "Check the switch"),
        (161, 100, 11, "of the pump"),
    ]
    words += [(225, 100, 11, "as the list"), (283, 100, 11, "of parts says")]
    stamp = look("BT /F 8 Tf 2 5 Td (Nobody may copy this page or a part of it.) Tj ET", 180)
    fields = [text(150, 95, 180, "", "/Ff 1", look=60)]
    read = " ".join(lines(form(tmp_path / "stamp.pdf", words, fields, more={60: stamp})))
    assert read.endswith(
        "Check the switch of the pump as the list of parts says Nobody may copy this page or a part of it."
    )


def test_small_words_beside_a_title_are_no_part_of_it(tmp_path):
    sign = look("BT /F 6 Tf 2 20 Td 7 TL (Signed by Marit Solheim) Tj T* (Date: 2021.02.15) Tj ET", 120, 30)
    field = "<</Type/Annot/Subtype/Widget/FT/Sig/F 132/Rect[20 734 140 764]/AP<</N 40 0 R>>>>"
    words = [
        (300, 740, 28, "Notice"),
        *((72, 690 - 14 * i, 10, f"Line {i} of the letter stands here for all to read.") for i in range(8)),
    ]
    read = lines(form(tmp_path / "beside.pdf", words, [field], more={40: sign}))
    assert "# Notice" in read and "Signed by Marit Solheim Date: 2021.02.15" in read


def test_a_note_stays_apart_from_the_field_before_it(tmp_path):
    fields = [
        text(72, 696, 64, "Place: Athens", look=60),
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[136.6 696 220 712]/DA(/Helv 10 Tf 0 g)/Contents(Number: 258)>>",
    ]
    look_of_field = look("BT /F 10 Tf 2 4 Td (Place: Athens) Tj ET", 64)
    read = " ".join(lines(form(tmp_path / "note.pdf", [HEAD], fields, more={60: look_of_field})))
    assert "Place: Athens Number: 258" in read


@pytest.mark.parametrize(
    "mark",
    [
        CROSS,
        TICK,
        "5 790 m " + TICK,
        "BT /F 10 Tf {x} {y} Td (X) Tj ET\n",
        "BT /Z 10 Tf {x} {y} Td (4) Tj ET\n",
    ],
)
def test_a_square_drawn_beside_a_word_is_a_box(tmp_path, mark):
    draw = ""
    for y in (700, 680, 660):
        draw += (
            word(72, y, "Question")
            + square(200, y - 1)
            + word(215, y, "Yes")
            + square(260, y - 1)
            + word(275, y, "No")
        )
    at = {"x": 202, "y": 681, "r": 208, "t": 687, "m": 684, "m2": 205, "r2": 212, "t2": 691}
    drawn(tmp_path / "drawn.pdf", draw + mark.format(**at))
    empty = "Question ☐ Yes ☐ No"
    assert said(tmp_path / "drawn.pdf") == f"Application {empty} Question ☒ Yes ☐ No {empty}"


@pytest.mark.parametrize(
    "white", ["1 1 1 rg", "1 g", "0 0 0 0 k", "/DeviceGray cs 1 sc", "/DeviceRGB cs 1 1 1 scn"]
)
def test_a_colour_that_is_set_in_a_text_is_that_of_the_box_behind_it(tmp_path, white):
    """The colour for the next box can be set before the text object ends."""
    draw = "".join(
        f"0 g BT /F 11 Tf 88 {y} Td (\\(1 g\\) {name}) Tj {white} ET {square(72, y - 1, paint='B')}"
        for name, y in [("Birds", 720), *PAIR]
    )
    drawn(tmp_path / "white.pdf", draw)
    assert said(tmp_path / "white.pdf") == "Application ☐ (1 g) Birds ☐ (1 g) Cats ☐ (1 g) Dogs"


@pytest.mark.parametrize(
    "ground", ["/White cs 1 sc", "/White cs 1 scn", "1 g", "/Ink cs 0 scn", "0 0 0 0 k", "0.9 0.95 1 rg"]
)
def test_a_box_with_a_light_ground_is_empty(tmp_path, ground):
    draw = "".join(
        f"q {ground} {square(72, y - 1, paint='f')} Q {square(72, y - 1)}{word(88, y, name)}"
        for name, y in PAIR
    )
    page = (
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R/Z 6 0 R>>"
    )
    page += "/ColorSpace<</White[/ICCBased 9 0 R]/Ink[/Separation/Own/DeviceGray 11 0 R]>>>>>>"
    tint = "<</FunctionType 2/Domain[0 1]/C0[1]/C1[0]/N 1>>"
    more = {100: page, 9: stream(b"", b"/N 1/Alternate/DeviceGray"), 11: tint}
    assert drawn(tmp_path / "ground.pdf", draw, more) == ["☐ Cats", "☐ Dogs"]


def rounded(x, y, side=10):
    a, b, r = 1, side - 1, side
    corner = f"{x} {y + a} m {x} {y + b} l {x} {y + r} {x} {y + r} {x + a} {y + r} c {x + b} {y + r} l "
    corner += f"{x + r} {y + r} {x + r} {y + r} {x + r} {y + b} c {x + r} {y + a} l "
    return corner + f"{x + r} {y} {x + r} {y} {x + b} {y} c {x + a} {y} l {x} {y} {x} {y} {x} {y + a} c h S\n"


def stepped(x, y, side=10):
    """Each corner is cut by two very short lines."""
    a, b, r = 0.1, side - 0.1, side
    steps = [
        (0, a),
        (0, b),
        (0, r),
        (a, r),
        (b, r),
        (r, r),
        (r, b),
        (r, a),
        (r, 0),
        (b, 0),
        (a, 0),
        (0, 0),
        (0, a),
    ]
    ways = " l ".join(f"{x + u} {y + v}" for u, v in steps[1:])
    return f"1 g {x} {y + a} m {ways} l b 0 g\n"


def raised(x, y, side=10):
    """A line around it, and a light and a dark edge within, as a viewer paints a raised field."""
    a, b, c, d = 1, 2, side - 1, side - 2
    dark = [(a, a), (a, c), (c, c), (d, d), (b, d), (b, b)]
    light = [(c, c), (c, a), (a, a), (b, b), (d, b), (d, d)]
    edges = ""
    for tone, points in ((0.5, dark), (0.75, light)):
        ways = " l ".join(f"{x + u} {y + v}" for u, v in points[1:])
        edges += f"{tone} g {x + points[0][0]} {y + points[0][1]} m {ways} l f "
    return f"1 g {square(x, y, side, 'f')}{edges}0 g {x + 0.5} {y + 0.5} {side - 1} {side - 1} re s\n"


def sunken(x, y, side=10):
    """White, with a line of its own for each side, and dark ones within two of them."""
    end = side - 0.25
    ways = [
        (0, end, end, end, 0.5),
        (0.25, 0, 0.25, end, 0.5),
        (0.75, 1, 0.75, 9, 0.25),
        (1, 9.25, 9, 9.25, 0.25),
    ]
    ways += [(end, 0, end, side, 0.83), (0, 0.25, side, 0.25, 0.83)]
    lines_ = "".join(f"{tone} G {x + a} {y + b} m {x + c} {y + d} l S " for a, b, c, d, tone in ways)
    return f"q 1 g {square(x, y, side, 'f')}0.5 w {lines_}Q\n"


@pytest.mark.parametrize("draw_box", [rounded, stepped, raised, sunken])
def test_a_box_can_have_round_corners_or_edges_of_light_and_shadow(tmp_path, draw_box):
    draw = "".join(draw_box(72, y - 1) + word(88, y, name) for name, y in PAIR)
    draw += draw_box(172, 699) + CROSS.format(x=174, y=701, r=180, t=707) + word(188, 700, "Birds")
    assert said_of(drawn(tmp_path / "shape.pdf", draw)) == "☐ Cats ☒ Birds ☐ Dogs"


def sided(x, y, side=10):
    """Each side is a line of its own, and the lowest one goes on to the end of the page."""
    ways = [(0, side, side, side), (0, 0, 0, side), (side, 0, side, side), (0, 0, 500 - x, 0)]
    return "".join(f"{x + a} {y + b} m {x + c} {y + d} l S\n" for a, b, c, d in ways)


def bordered(x, y, side=10, high=None):
    """A text program paints a border as thin rectangles, and each corner apart."""
    high = high or side
    ways = [(0, 0, side, 0.5), (0, high, side, 0.5), (0, 0, 0.5, high), (side, 0, 0.5, high)]
    ways += [(a, b, 0.5, 0.5) for a in (0, side) for b in (0, high)]
    return "".join(f"{x + a} {y + b} {c} {d} re f\n" for a, b, c, d in ways)


def cut_out(x, y, side=10):
    """A black square with a hole in it, whose line goes around the other way."""
    return f"{x} {y} {side} {side} re {x + 1} {y + side - 1} {side - 2} {2 - side} re f\n"


def thick(x, y, side=10):
    return f"2.4 w {square(x, y, side)}1 w\n"


def white(x, y, side=10):
    return f"0.8 0.9 0.7 rg {x - 6} {y - 6} 100 {side + 12} re f 1 g {square(x, y, side, 'f')}0 g\n"


@pytest.mark.parametrize("draw_box", [sided, bordered, cut_out, thick, white])
def test_a_box_can_be_drawn_in_many_ways(tmp_path, draw_box):
    places = [("Cats", 72, 700), ("Birds", 172, 700)]
    places += [(name, 72, 680 - 20 * n) for n, name in enumerate(("Dogs", "Fish", "Hens", "Cows"))]
    draw = ""
    for name, x, y in places:
        draw += draw_box(x, y - 1) + word(x + 16, y, name)
        if name in ("Birds", "Fish", "Hens"):
            draw += CROSS.format(x=x + 3, y=y + 2, r=x + 7, t=y + 6)
    read = said_of(drawn(tmp_path / "way.pdf", draw))
    assert read == "☐ Cats ☒ Birds ☐ Dogs ☒ Fish ☒ Hens ☐ Cows"


def test_what_looks_like_such_a_box_is_none(tmp_path):
    """The corners of a printed code, the white points of a list on a colour, and the cells of three tables: with long
    lines, with lines painted piece by piece, and with a white ground for each cell besides."""
    code = "".join(cut_out(x, y, 9) + square(x + 2.7, y + 2.7, 3.6, "f") for x, y in ((72, 699), (92, 699)))
    code += word(106, 700, "www.example.org")
    points = "0.4 0.7 0.2 rg 40 600 400 140 re f 1 g "
    points += "".join(square(72, 702 - 20 * n, 5, "f") + word(88, 700 - 20 * n, "Item") for n in range(4))
    rows = "".join(f"72 {700 - 12 * n} m 400 {700 - 12 * n} l S\n" for n in range(6))
    rows += "".join(f"{x} 640 m {x} 700 l S\n" for x in (72, 84, 400))
    rows += "".join(word(90, 691 - 12 * n, "Value", 9) for n in range(5))
    pieces, y = "", 700
    for name, high in (("Gain", 18), ("Loss", 30), ("Cost", 18), ("Rent", 30), ("Food", 18)):
        y -= high
        pieces += bordered(72, y, 18, high) + bordered(90, y, 200, high) + word(96, y + 5, name)
    white = "1 g " + "".join(
        f"{x} {y} {wide} 18 re f\n" for y in (682, 634, 586) for x, wide in ((72, 18), (90, 200))
    )
    for n, draw in enumerate((code, points, rows, pieces, white + "0 g " + pieces)):
        assert not {"☐", "☒"} & set("".join(drawn(tmp_path / f"{n}.pdf", draw))), n


def test_a_square_of_four_lines_is_a_box_only_where_there_is_a_choice(tmp_path):
    """The end of a proof stands alone, the keys of a device have one word, and two squares of a plan share theirs."""
    proof = (
        word(72, 700, "This gives the claim for every number.")
        + sided(290, 699)
        + word(306, 700, "and so on for the rest")
    )
    keys = "".join(sided(x, 699) + word(x + 14, 700, "Config") for x in (72, 142, 212, 282))
    plan = (
        "".join(sided(x, y) for x in (72, 86) for y in (699, 659))
        + word(102, 700, "pixel")
        + word(102, 660, "three")
    )
    for n, draw in enumerate((proof, keys, plan)):
        assert not {"☐", "☒"} & set("".join(drawn(tmp_path / f"{n}.pdf", draw))), n
    # Two answers are a choice, wherever they stand.
    answers = sided(72, 699) + word(88, 700, "Yes") + sided(172, 699) + word(188, 700, "No")
    assert said_of(drawn(tmp_path / "answers.pdf", answers)) == "☐ Yes ☐ No"


def test_the_cell_around_a_box_is_none(tmp_path):
    """A form is a table, and each of its boxes stands in a cell that is nearly square."""
    draw = ""
    for n, name in enumerate(("Inspected", "Received", "Accepted")):
        x = 72 + 120 * n
        draw += (
            sided(x, 696, 16)
            + f"1 g {square(x + 3, 699, 10, 'f')}0 g "
            + square(x + 3, 699)
            + word(x + 20, 700, name)
        )
    assert said_of(drawn(tmp_path / "cells.pdf", draw)) == "☐ Inspected ☐ Received ☐ Accepted"


def test_boxes_with_a_white_ground_and_four_lines_can_stand_in_a_table(tmp_path):
    """They have no words of their own, only the names of their columns far above them. The ground tells that they are boxes."""
    draw = word(398, 720, "YES") + word(438, 720, "NO")
    asked = (
        "Have you served before?",
        "Were you hurt then?",
        "Do you get a pension?",
        "Is a claim still open?",
    )
    for n, name in enumerate(asked):
        y = 700 - 24 * n
        draw += word(72, y, name)
        for x in (400, 440):
            draw += f"1 g {square(x, y - 1, 10, 'f')}0 g " + sided(x, y - 1)
        draw += CROSS.format(x=403 + 40 * (n % 2), y=y + 2, r=407 + 40 * (n % 2), t=y + 6)
    read = said_of(drawn(tmp_path / "ground.pdf", draw))
    assert read.count("☒") == 4 and read.count("☐") == 4, read
    assert "Have you served before? ☒ ☐" in read and "Were you hurt then? ☐ ☒" in read, read


def test_an_icon_in_a_white_square_is_no_tick(tmp_path):
    icon = (
        "0.8 0.5 0.2 rg 60 690 300 24 re f 1 g "
        + square(300, 696, 12, "f")
        + "0 g "
        + word(303, 699, "<", 12)
    )
    icon += "1 g " + word(200, 698, "LIVE CASES", 12) + "0 g "
    assert not {"☐", "☒"} & set("".join(drawn(tmp_path / "icon.pdf", icon)))


def circle(x, y, side=9, paint="S"):
    """Four bows, as nearly every program draws a circle."""
    r = side / 2
    a, b, k = x + r, y + r, 0.5523 * r
    bows = f"{a + r} {b} m {a + r} {b + k} {a + k} {b + r} {a} {b + r} c {a - k} {b + r} {a - r} {b + k} {a - r} {b} c "
    bows += f"{a - r} {b - k} {a - k} {b - r} {a} {b - r} c {a + k} {b - r} {a + r} {b - k} {a + r} {b} c h "
    return bows + paint + "\n"


def test_a_round_button_that_a_page_draws_says_whether_it_is_chosen(tmp_path):
    draw = word(72, 720, "Do you have a cat?") + word(72, 660, "Do you have a dog?")
    for n, y in enumerate((700, 640)):
        for m, (x, name) in enumerate(((72, "Yes"), (122, "No"))):
            draw += circle(x, y - 1) + word(x + 16, y, name)
            # A raised button has two more bows, one light and one dark.
            half = f"{x + 2} {y + 5} m {x + 2} {y + 7} {x + 4} {y + 7} {x + 7} {y + 6} c S 0 G\n"
            draw += "0.5 G " + half
            if n == m:
                draw += circle(x + 2.5, y + 1.5, 4, "f")
    read = said_of(drawn(tmp_path / "round.pdf", draw))
    assert read == "Do you have a cat? ☒ Yes ☐ No Do you have a dog? ☐ Yes ☒ No"


def test_a_circle_can_be_something_else(tmp_path):
    """The numbers of steps, the points of a diagram, a sign that stands alone, circles of several sizes, and the ends of wires
    in a plan. Where no choice was made nothing tells a button from these."""
    names = [("Cats", 700), ("Dogs", 680), ("Fish", 660)]
    labels = "".join(word(88, y, name) for name, y in names)
    steps = labels + "".join(circle(72, y - 1) + word(74, y, str(n + 1), 8) for n, (_, y) in enumerate(names))
    points = labels + "".join(circle(72, y - 1) + circle(74.5, y + 1.5, 4, "f") for _, y in names)
    alone = labels + circle(72, 699)
    sizes = labels + "".join(circle(72, y - 1, 8 + n) for n, (_, y) in enumerate(names))
    wires = labels + "".join(circle(72, y - 1) for _, y in names)
    for n, draw in enumerate((steps, points, alone, sizes, wires)):
        assert not {"☐", "☒"} & set("".join(drawn(tmp_path / f"{n}.pdf", draw))), n


@pytest.mark.parametrize("whole", [False, True])
def test_a_box_can_stand_a_little_lower_than_its_only_line(tmp_path, whole):
    places = [(72, "$10"), (136, "$20"), (200, "$50")]
    draw = "".join(square(x, 693) for x, _ in places)
    if whole:
        draw += word(72, 700, "     $10               $20               $50")
    else:
        draw += "".join(word(x + 15, 700, name) for x, name in places)
    # The line of another column stands as high as the boxes.
    aside = "".join(word(330, y, "Our thanks go to all of you.") for y in (720, 707, 694, 681, 668))
    read = drawn(tmp_path / "lower.pdf", word(72, 726, "Here is my gift:") + draw + aside)
    assert "☐ $10 ☐ $20 ☐ $50" in read, read


def test_points_or_a_number_can_stand_between_a_box_and_its_word(tmp_path):
    points = "".join(word(x, 700, ".") for x in range(202, 480, 12)) + word(482, 700, "\\267")
    lead = word(72, 700, "Check here if you moved") + points + square(492, 699)
    items = "".join(
        square(72, 659 - 20 * n) + word(88, 660 - 20 * n, f"{n}.") + word(104, 660 - 20 * n, name)
        for n, name in ((1, "Cats"), (2, "Dogs"))
    )
    line = (
        word(72, 580, "Form(s): 1")
        + square(130, 579)
        + word(144, 580, "8814")
        + word(188, 580, "2")
        + square(198, 579)
    )
    line += word(212, 580, "4972") + word(256, 580, "3") + square(266, 579)
    read = said_of(drawn(tmp_path / "between.pdf", lead + items + line))
    assert read == "Check here if you moved ☐ ☐ 1. Cats ☐ 2. Dogs Form(s): 1 ☐ 8814 2 ☐ 4972 3 ☐", read


def test_a_box_stands_at_the_middle_of_a_label_of_two_lines(tmp_path):
    draw = ""
    for y, state in ((700, ""), (660, CROSS.format(x=74, y=657, r=80, t=663)), (620, "")):
        draw += (
            square(72, y - 5)
            + state
            + word(88, y + 2, "Check here if you used", 8)
            + word(88, y - 7, f"another way in {y}", 8)
        )
    found = drawn(tmp_path / "two.pdf", draw)
    assert said_of(found) == " ".join(
        f"{'☒' if y == 660 else '☐'} Check here if you used another way in {y}" for y in (700, 660, 620)
    )


@pytest.mark.parametrize("own", [True, False])
def test_a_high_box_stands_before_the_first_line_of_its_label(tmp_path, own):
    """A box as high as two lines, drawn or a field of its own, beside three lines of a label."""
    label = [
        "Family member: this includes all",
        "children up to the age of 18 who",
        "live with their parents.",
    ]
    draw, fields, want = "", [], []
    for n, y in enumerate((700, 645, 590)):
        draw += "" if own else square(72, y, 20)
        fields += [box(72, y, "/AS/Off", height=20)] if own else []
        draw += "".join(word(100, y + 15.4 - 11.5 * k, f"{line} {n}", 10) for k, line in enumerate(label))
        want.append("☐ " + " ".join(f"{line} {n}" for line in label))
    head = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    found = lines(form(tmp_path / "three.pdf", [], fields, more={4: stream((head + draw).encode())}))[1:]
    assert said_of(found) == " ".join(want)


@pytest.mark.parametrize("own", [True, False])
def test_a_label_painted_with_a_blank_before_it_keeps_its_words(tmp_path, own):
    draw, fields, names = "", [], ("Depo-Provera", "YES, regularly", "MMWW, illicit")
    for y, name in zip((700, 680, 660), names, strict=True):
        draw += ("" if own else square(72, y - 1)) + word(84, y, f" {name}")
        fields += [box(72, y - 1, "/AS/Off")] if own else []
    head = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    found = lines(form(tmp_path / "blank.pdf", [], fields, more={4: stream((head + draw).encode())}))[1:]
    assert found == [f"☐ {name}" for name in names]


def test_the_last_box_of_a_row_can_stand_farther_from_its_word(tmp_path):
    draw = word(77.2, 700, "Requested service: ", 9)
    for x, name, at in ((228, "Standard: ", 296), (330.8, "Priority: ", 399), (432, "Emergency: ", 507)):
        draw += word(x, 700, name, 9) + square(at, 695, 17)
    found = said_of(drawn(tmp_path / "row.pdf", draw))
    assert found == "Requested service: Standard: ☐ Priority: ☐ Emergency: ☐"


@pytest.mark.parametrize("comment", ["", "has nothing to do with it"])
def test_a_table_can_have_one_row_of_boxes(tmp_path, comment):
    """Each box stands below the name of its column. The words behind the last one are the next field of
    the row and not its label: that box alone was read then."""
    edges = (67, 225, 275, 325, 387, 437, 562)
    names = ("Name of the firm", "Grant", "Fees", "Support", "Other", "Remarks")
    draw = "0.5 w\n" + word(72, 630, "Imagen", 10) + word(442, 630, comment, 10)
    for n, (left, right) in enumerate(pairwise(edges)):
        draw += word(left + 5, 655, names[n], 10)
        draw += f"{left} 645 {right - left} 25 re {left} 620 {right - left} 25 re S\n"
        draw += square(left + 11, 628) if 0 < n < 5 else ""
        draw += CROSS.format(x=left + 13, y=630, r=left + 19, t=636) if n == 2 else ""
    found = drawn(tmp_path / "row.pdf", draw)
    assert found[0] == f"| {' | '.join(names)} |"
    assert found[-1] == f"| Imagen | ☐ | ☒ | ☐ | ☐ | {comment} |"


@pytest.mark.parametrize("below", ["", "This office answers in one week. " * 2])
@pytest.mark.parametrize("before", [True, False])
def test_lines_from_right_to_left_stay_as_they_are(tmp_path, before, below):
    """The words of such a line are put in order by their letters, and a sign between them tore it. The
    boxes of the lines from left to right on such a page are still read."""
    rows = [
        [("1.", "זכר"), ("2.", "נקבה")],
        [("1.", "ארבעים"), ("2.", "חמישים")],
        [("1.", "רווק"), ("2.", "גרוש")],
    ]
    codes = {chr(0x5D0 + n): chr(97 + n) for n in range(26)}
    draw, own = word(72, 740, "Application", 14), {}
    for n, row in enumerate(rows):
        for k, (number, name) in enumerate(row):
            right, y = 540 - 160 * k, 690 - 24 * n
            painted = "".join(codes[c] for c in reversed(name))
            left = right - 20 - 6 * len(name)
            draw += word(right - 10, y, number) + word(left, y, painted).replace("/F ", "/Z ")
            draw += square(right + 6 if before else left - 16, y - 1)
    if below:
        draw += (
            "".join(word(72, 560 - 14 * n, below) for n in range(9)) + square(72, 419) + word(88, 420, "Yes")
        )
        draw += square(172, 419) + word(188, 420, "No")
    names = "".join(f"/afii{57664 + n}" for n in range(26))
    own[4] = stream(draw.encode())
    own[6] = (
        f"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding<</Type/Encoding/Differences[97{names}]>>>>"
    )
    found = " ".join(lines(form(tmp_path / "turned.pdf", [], [], more=own)))
    # Markdown needs a sign before the stop of a number that begins a line inside a text.
    found = found.translate(dict.fromkeys([ord("\\"), *range(0x2066, 0x206A)]))
    assert " ".join(f"{number} {name}" for row in rows for number, name in row) in found
    assert found.count("☐") == (2 if below else 0) and ("☐ Yes ☐ No" in found) == bool(below)


@pytest.mark.parametrize("marked", [False, True], ids=["no mark", "one mark for the page"])
def test_a_box_in_a_ruled_table_is_no_cell_of_its_own(tmp_path, marked):
    """The frame of a box crosses like the lines of a cell, and the boxes came twice. A program can put one
    mark around all that a page shows. Every word was taken for a part of the table then, and those that
    stand in no cell came behind it in one piece."""
    text = [
        (72, 740, 16, "Grants of the year"),
        (72, 700, 10, "This sentence stands above the table and tells what the table is about."),
        (72, 560, 10, "This one stands below it and names the office that counted the money."),
        (72, 520, 10, "The last one of the page is a paragraph of its own and ends the report."),
    ]
    edges = (72, 232, 272, 316, 380, 420, 540)
    names = ("Name of the firm", "Grant", "Fees", "Support", "Other", "Remarks")
    draw = "".join(word(x, y, line, size) for x, y, size, line in text)
    for k, (left, right) in enumerate(pairwise(edges)):
        draw += f"{left} 638 {right - left} 37 re S\n" + word(left + 5, 655, names[k], 9)
        # The outer fields have a frame of their own inside their cells.
        frame = (left + 1.4, 621.4, right - left - 3, 15) if k in (0, 5) else (left, 620, right - left, 18)
        draw += "{} {} {} {} re S\n".format(*frame)
    draw += word(77, 626, "Imagen", 9) + word(425, 626, "since the spring", 9)
    draw += "".join(square(x, 624) for x in (247, 289, 343, 395)) + CROSS.format(x=291, y=626, r=297, t=632)
    more = {
        1: "<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 50 0 R>>",
        4: stream(f"/P<</MCID 0>>BDC\n{draw}EMC".encode()),
        50: "<</Type/StructTreeRoot/K 51 0 R>>",
        51: "<</S/Document/P 50 0 R/K[52 0 R]>>",
        52: "<</S/P/P 51 0 R/Pg 100 0 R/K 0>>",
    }
    more = more if marked else {4: stream(draw.encode())}
    found = lines(form(tmp_path / "mark.pdf", [], [], more=more))
    assert "| Imagen | ☐ | ☒ | ☐ | ☐ | since the spring |" in found
    assert [line.lstrip("# ") for line in found if line[0] != "|"] == [line for *_, line in text]


def test_an_item_behind_a_title_is_no_title(tmp_path):
    """Tags call the whole line of a form a title, and a blank is painted between its two halves."""
    text = [f"Line {n} of the letter tells everyone how to come to the town and back." for n in range(4)]
    draw = "/P<</MCID 0>>BDC\n" + "".join(word(72, 700 - 13 * n, line, 10) for n, line in enumerate(text))
    line = word(72, 620, "Way there", 10) + word(200, 620, "Date   Hour  ", 10) + word(300, 620, " ", 10)
    line += word(66, 620, "  ", 10) + word(338, 620, "Train ", 10) + word(380, 620, "Station  ", 10)
    draw += f"EMC\n/H3<</MCID 1>>BDC\n{line}EMC\n/Artifact BMC\n{square(322, 619)}EMC\n"
    more = {
        1: "<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 50 0 R>>",
        4: stream(draw.encode()),
        50: "<</Type/StructTreeRoot/K 51 0 R>>",
        51: "<</S/Document/P 50 0 R/K[52 0 R 53 0 R]>>",
        52: "<</S/P/P 51 0 R/Pg 100 0 R/K 0>>",
        53: "<</S/H3/P 51 0 R/Pg 100 0 R/K 1>>",
    }
    found = doctwill.load(form(tmp_path / "tag.pdf", [], [], more=more)).content
    assert [line for line in found.splitlines() if line][:2] == [" ".join(text), "### Way there"]
    assert "# -" not in found and "- ☐ Train Station" in found


def test_boxes_before_short_words_leave_them_in_their_columns(tmp_path):
    """Two short lists side by side. Each is read from its first word to its last one."""
    more = "ask for a small one"
    lists = [
        f"corn, onions, cantaloupe, celery, {more}, yam, rice, soy".split(", "),
        f"beet, pie, mint, figs, {more}, eggplant, ham, okra".split(", "),
    ]
    draw, want = "", []
    for x, names in zip((60, 220), lists, strict=True):
        for n, name in enumerate(names):
            draw += word(x + 14, 640 - 20 * n, name, 10)
            draw += "" if name == more else square(x, 639 - 20 * n, 8)
            want.append(name if name == more else f"☐ {name}")
    assert drawn(tmp_path / "lists.pdf", draw) == want


def test_all_boxes_of_a_page_can_be_drawn_at_once(tmp_path):
    """One path has the squares of all boxes, and one stroke draws them."""
    names = [("Cats", 72, 700), ("Dogs", 172, 700), ("Birds", 72, 680), ("Fish", 172, 680)]
    draw = " ".join(f"{x} {y - 1} 10 10 re" for _, x, y in names) + " S\n"
    draw += "".join(word(x + 16, y, name) for name, x, y in names)
    draw += CROSS.format(x=174, y=701, r=180, t=707)
    drawn(tmp_path / "once.pdf", draw)
    assert said(tmp_path / "once.pdf") == "Application ☐ Cats ☒ Dogs ☐ Birds ☐ Fish"
    # Lines that a path draws beside each other are no box.
    lines_ = "72 699 m 82 699 l 172 699 m 182 699 l S\n"
    both = lines_ + word(88, 700, "Cats") + word(188, 700, "Dogs")
    assert said_of(drawn(tmp_path / "lines.pdf", both)) == "Cats Dogs"


@pytest.mark.parametrize("far", [False, True])
def test_a_tick_in_a_drawn_box_goes_to_its_label(tmp_path, far):
    """The tick is a letter of its own. Far from the words, points lead to it."""
    x = 320 if far else 190
    points = "".join(word(at, 700, ".") for at in range(202, 310, 12)) if far else ""
    draw = word(72, 700, "Check here if you moved") + points + square(x, 699)
    draw += f"BT /Z 10 Tf {x + 1} 700 Td (4) Tj ET\n"
    draw += word(72, 670, "Name of the town") + square(190, 669) + word(206, 670, "Oslo")
    read = said_of(drawn(tmp_path / "tick.pdf", draw))
    assert read == "Check here if you moved ☒ Name of the town ☐ Oslo", read


@pytest.mark.parametrize("kind", ["blanks", "frames", "list"])
def test_a_printed_box_with_a_shadow_is_one_where_a_page_is_a_form(tmp_path, kind):
    """The sign marks the points of a list on other pages. A form has places to write on: lines of strokes or frames."""
    names = [("Individual", 700), ("Joint owner", 686), ("Trust", 672)]
    draw = word(72, 720, "Who opens the account? Choose one of these three:")
    draw += "".join(f"BT 72 {y} Td /Z 11 Tf (q) Tj /F 11 Tf (  {name}) Tj ET\n" for name, y in names)
    for n in range(3):
        y = 620 - 30 * n
        draw += word(72, y, f"Name of owner {n + 1}: " + "_" * 30 * (kind == "blanks"))
        draw += f"200 {y - 5} 200 18 re S\n" * (kind == "frames")
    form(tmp_path / "form.pdf", [], [], more={4: stream(draw.encode())})
    read = doctwill.load(tmp_path / "form.pdf").content
    sign = "" if kind == "list" else "□ "
    assert [line for line in read.splitlines() if line.startswith("-")] == [
        f"- {sign}{name}" for name, _ in names
    ], read


def test_a_cross_drawn_over_a_printed_box_ticks_it(tmp_path):
    """The box is a letter of a font for signs, and somebody drew a line over it by hand."""
    font = "/Resources<</Font<</F 5 0 R/Z 6 0 R>>>>"
    draw = "".join(f"BT /Z 10 Tf 72 {y} Td (o) Tj ET\n" + word(88, y, name) for name, y in PAIR)
    page = f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R{font}>>"
    plain = said_of(drawn(tmp_path / "plain.pdf", draw, {100: page}))
    ticked = said_of(drawn(tmp_path / "ticked.pdf", draw + "72 699 m 81 708 l S\n", {100: page}))
    assert plain.count("☒") == 0 and ticked.startswith("☒ Cats") and ticked.count("☒") == 1


def ring(size, thick, *inside, cut=0):
    """The width and the lines of a letter: a square, whose corners can be cut, the hole in it, and what stands there."""

    def square(a, b):
        corners = (
            (a, a + cut),
            (a, b - cut),
            (a + cut, b),
            (b - cut, b),
            (b, b - cut),
            (b, a + cut),
            (b - cut, a),
            (a + cut, a),
        )
        return list(dict.fromkeys((x + 60, y) for x, y in corners))

    return size + 120, [square(0, size), square(thick, size - thick)[::-1], *inside]


def spot(*points):
    return [(420 + x, 360 + y) for x, y in points]


ARMS = [(-220, -180), (-40, 0), (-220, 180), (-180, 220), (0, 40), (180, 220)]
CROSSED = spot(*ARMS, *((-x, -y) for x, y in ARMS))
HOOK = spot((-220, -30), (-170, 20), (-50, -110), (180, 230), (230, 190), (-45, -220))
FRAMES = {1: ring(720, 60), 2: ring(720, 60, CROSSED), 3: ring(720, 60, HOOK)}
# The shadow of a box is a part of its line, and so is the end of a tick that runs into the frame. The hole goes around the rest.
SHADOW = [(60, 80), (60, 740), (720, 740), (720, 660), (800, 660), (800, 0), (140, 0), (140, 80)]
HOLE = [(120, 140), (660, 140), (660, 680), (120, 680)]
JOINED = [(60, 0), (60, 720), (760, 720), (800, 770), (850, 740), (780, 660), (780, 0)]
BITTEN = [
    (720, 60),
    (720, 590),
    (440, 130),
    (380, 130),
    (230, 340),
    (280, 380),
    (400, 220),
    (660, 660),
    (120, 660),
    (120, 60),
]
OTHERS = {1: (860, [SHADOW, HOLE]), 2: (900, [JOINED, BITTEN]), 3: (900, [JOINED, BITTEN])}
# A shadow can also go off slantwise, so that two corners of its line are cut.
SLANTED = {
    1: (
        900,
        [
            [(60, 0), (60, 630), (160, 730), (790, 730), (790, 100), (690, 0)],
            [(110, 50), (640, 50), (640, 580), (110, 580)],
        ],
    )
}


# The cross of a box can touch its frame, so that the hole is parted, consist of two bars, or be written by hand; and a tick can
# go over the edge. Each stands between an empty box and a ticked one that nobody doubts.
BARS = ([(60, 100), (100, 60), (540, 500), (500, 540)], [(540, 100), (500, 60), (60, 500), (100, 540)])
FAR = ([(-20, 20), (20, -20), (620, 580), (580, 620)], [(620, 20), (580, -20), (-20, 580), (20, 620)])
PARTS = [
    [(40, 0), (560, 0), (300, 260)],
    [(600, 40), (600, 560), (340, 300)],
    [(560, 600), (40, 600), (300, 340)],
    [(0, 560), (0, 40), (260, 300)],
]
BRUSH = [
    (290, 200),
    (240, 135),
    (160, 75),
    (45, 165),
    (155, 225),
    (235, 285),
    (150, 360),
    (125, 435),
    (205, 540),
    (275, 390),
    (300, 375),
    (455, 500),
    (540, 415),
    (460, 380),
    (365, 290),
    (550, 195),
    (455, 100),
    (320, 180),
]
OVER = [(120, 270), (170, 320), (280, 180), (680, 740), (740, 700), (280, 70)]
STRANGE = {"bars": BARS, "far": FAR, "brush": [BRUSH], "over": [OVER]}


def turned(line, left):
    """A line of a font goes around ink to the right and around a hole to the left."""
    twice = sum(a[0] * b[1] - b[0] * a[1] for a, b in zip(line, line[1:] + line[:1], strict=True))
    return [(x + 120, y + 60) for x, y in (line if (twice > 0) == left else line[::-1])]


@pytest.mark.parametrize("told", ["¢", "\uf0a3", None])
@pytest.mark.parametrize("kind", ["parts", "bars", "far", "brush", "over"])
def test_a_tick_that_touches_its_frame_is_one(tmp_path, kind, told):
    width, (outer, hole) = ring(720, 60)
    if kind == "parts":
        lines = [outer, *(turned(line, left=True) for line in PARTS)]
    else:
        lines = [outer, hole, *(turned(line, left=False) for line in STRANGE[kind])]
    read = lettered(tmp_path / "tick.pdf", {1: FRAMES[1], 2: (width, lines), 3: FRAMES[2]}, told)
    assert " ".join(read.split()).endswith("Yes □ No ☒ Later ☒"), read


@pytest.mark.parametrize("told", ["¢", "\uf0a3", None])
def test_a_box_with_an_unknown_sign_in_it_is_told_as_unreadable(tmp_path, told):
    """A second box in the box, or a letter. Nothing would tell that the page says more behind "No"."""
    width, (outer, hole) = ring(720, 60)
    inside = (
        [(300, 240), (300, 480), (540, 480), (540, 240)],
        [(400, 200), (400, 520), (440, 520), (440, 200)],
    )
    for n, sign in enumerate(inside):
        path = tmp_path / f"{n}.pdf"
        read = lettered(path, {1: FRAMES[1], 2: (width, [outer, hole, sign]), 3: FRAMES[2]}, told)
        assert " ".join(read.split()).endswith("Yes □ No Later ☒"), read
        assert "unreadable text" in str(doctwill.load(path).warnings)
        # An icon can have a frame too, and nobody misses it.
        lettered(path, {1: FRAMES[1], 2: (width, [outer, hole, sign]), 3: FRAMES[2]}, "\ue905")
        assert not doctwill.load(path).warnings


def compact(glyphs):
    """A Type 1C program with the glyphs cent, sterling and currency, which the file tells by these names."""

    def index(*items):
        ends = [1 + sum(map(len, items[:at])) for at in range(len(items) + 1)]
        return pack(">HB", len(items), 2) + b"".join(pack(">H", end) for end in ends) + b"".join(items)

    def drawing(lines):
        out, pen = b"", (0, 0)
        for line in lines:
            for at, (x, y) in enumerate(line):
                out += pack(">BhBhB", 28, x - pen[0], 28, y - pen[1], 5 if at else 21)
                pen = (x, y)
        return out + b"\x0e"

    head = bytes([1, 0, 4, 2]) + index(b"Orchid")
    start = len(head + index(bytes(12))) + 4
    # The names of a cent, a pound and a currency are the numbers 97, 98 and 103 of the list that every program shares.
    charset = b"\0" + pack(">HHH", 97, 98, 103)
    top = index(pack(">BiBBiB", 29, start, 15, 29, start + len(charset), 17))
    return (
        head + top + b"\0\0\0\0" + charset + index(b"\x0e", *(drawing(lines) for _, lines in glyphs.values()))
    )


def lettered(path, glyphs, told, name=b"Orchid", kind="TrueType"):
    """Three answers, each with a letter of a font behind it. `told` is what the file says of these letters."""
    codes = [b"<%0*x>" % (4 if kind == "TrueType" else 2, code) for code in glyphs]
    words = [
        b"/Plain 12 Tf (%s ) Tj /Ink 12 Tf %s Tj" % pair
        for pair in zip((b"Yes", b" No", b" Later"), codes, strict=True)
    ]
    descriptor = b"<</Type/FontDescriptor/FontName/%s/Flags 4/FontFile%s 8 0 R>>"
    if kind == "TrueType":
        font = composite(
            extra=b"/ToUnicode 9 0 R" if told else b"",
            descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap/Identity",
        )
        more = {7: descriptor % (name, b"2"), 8: stream(truetype(glyphs))}
        list_of = b"".join(b"<%04x><%04x>" % (code, ord(told or " ")) for code in glyphs)
        more[9] = stream(
            b"1 begincodespacerange <0000><ffff> endcodespacerange 3 beginbfchar %s endbfchar" % list_of
        )
        return doctwill.load(printed(path, font.replace(b"Orchid", name), b" ".join(words), more)).content
    font = b"/Subtype/Type1/BaseFont/Orchid/FontDescriptor 7 0 R/FirstChar 1/LastChar 3/Widths[840 840 840]"
    font += b"/Encoding<</Type/Encoding/Differences[1/cent/sterling/currency]>>"
    more = {7: descriptor % (name, b"3"), 8: stream(compact(glyphs), b"/Subtype/Type1C")}
    return doctwill.load(printed(path, font, b" ".join(words), more)).content


@pytest.mark.parametrize("glyphs", [FRAMES, OTHERS, FRAMES | SLANTED], ids=["plain", "joined", "slanted"])
@pytest.mark.parametrize(
    "told, kind", [("¢", "TrueType"), ("\uf0a3", "TrueType"), (None, "TrueType"), ("¢£¤", "CFF")]
)
def test_a_box_that_a_font_draws_is_read_as_one(tmp_path, told, kind, glyphs):
    """The file tells the key that a box lies on, or its number, or nothing. The page shows a box, or a ticked one."""
    read = lettered(tmp_path / "form.pdf", glyphs, told, kind=kind)
    assert " ".join(read.split()).endswith("Yes □ No ☒ Later ☒"), read


@pytest.mark.parametrize("told, shown", [("\uf07f", "Yes □ No ☒ Later ☒"), ("\uf0b7", "Yes • No ☒ Later ☒")])
def test_a_number_that_no_sign_has_is_the_empty_box_of_its_font(tmp_path, told, shown):
    """Who writes 7F in the font Symbol wants the box that a font shows for what it does not have. A point is a point."""
    lines = [(50, 0), (50, 625), (550, 625), (550, 0)], [(66, 16), (535, 16), (535, 609), (66, 609)]
    read = lettered(tmp_path / "symbol.pdf", {0: (600, lines), 1: FRAMES[2], 2: FRAMES[3]}, told, b"Symbol")
    assert shown in " ".join(read.split()), read


def test_a_letter_that_looks_like_a_box_stays_a_letter(tmp_path):
    """A font of letters has rings, and Chinese characters with a frame: 因. A box of a list can hold a full square."""
    inside = spot((-220, -220), (-20, 220), (20, 220), (220, -220), (140, -220), (0, 100), (-140, -220))
    full = spot((-100, -100), (-100, 100), (100, 100), (100, -100))
    letters = {1: ring(720, 60, cut=50), 2: ring(720, 60, inside), 3: ring(300, 30)}
    for n, glyphs in enumerate([letters, letters | {1: ring(720, 60, full)}]):
        # The second is in a square frame, so it is no º. What it is nobody tells.
        told = lettered(tmp_path / f"told{n}.pdf", glyphs, "º")
        assert " ".join(told.split()).endswith("Yes º No Later º" if n == 0 else "Yes No Later º"), told
        for name in (b"Orchid", b"Wingdings-Regular"):
            assert not set("□☒☐") & set(lettered(tmp_path / f"untold{n}.pdf", glyphs, None, name))
    # A letter is one in a font of letters, whatever that draws, and the key of a sign in a font of signs.
    assert "Yes U No U Later U" in " ".join(lettered(tmp_path / "letters.pdf", FRAMES, "U").split())
    signs = lettered(tmp_path / "signs.pdf", FRAMES, "U", b"WP-IconicSymbolsA")
    assert "Yes □ No ☒ Later ☒" in " ".join(signs.split()), signs


def test_boxes_wider_than_high_stand_before_their_words(tmp_path):
    names = ["Petitioner", "Respondent", "Attorney", "Other party", "Nobody"]
    draw = "".join(
        f"72 {700 - 20 * n} 18 9 re S {word(95, 701 - 20 * n, name)}" for n, name in enumerate(names)
    )
    ticked = draw + CROSS.format(x=77, y=661, r=83, t=667)
    found = [f"{'☒' if name == 'Attorney' else '☐'} {name}" for name in names]
    assert drawn(tmp_path / "wide.pdf", ticked) == found
    # Two of them can be cells for a number.
    cells = "".join(
        f"72 {700 - 20 * n} 18 9 re S {word(95, 701 - 20 * n, name)}"
        for n, name in enumerate(["days", "hours"])
    )
    assert not {"☐", "☒"} & set("".join(drawn(tmp_path / "cells.pdf", cells)))


def test_nothing_of_a_layer_that_is_switched_off_is_a_box_or_a_tick(tmp_path):
    draw = "".join(square(72, y - 1) + word(88, y, name) for name, y in PAIR)
    draw += (
        "/OC /L BDC "
        + CROSS.format(x=74, y=701, r=80, t=707)
        + square(172, 699)
        + "EMC "
        + word(188, 700, "Birds")
    )
    draw += "/Off Do\n"
    page = (
        "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F 5 0 R/Z 6 0 R>>"
    )
    page += "/XObject<</Off 71 0 R>>/Properties<</L 70 0 R>>>>>>"
    hidden = CROSS.format(x=74, y=681, r=80, t=687).encode()
    more = {
        1: "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[70 0 R]/D<</OFF[70 0 R]>>>>>>",
        70: "<</Type/OCG/Name(Answers)>>",
        71: stream(hidden, b"/Type/XObject/Subtype/Form/BBox[0 0 612 792]/OC 70 0 R"),
        100: page,
    }
    assert said_of(drawn(tmp_path / "layer.pdf", draw, more)) == "☐ Cats Birds ☐ Dogs"


def test_squares_for_another_reason_are_no_boxes(tmp_path):
    cells = word(72, 700, "Name") + "".join(square(120 + 12 * n, 698, 12) for n in range(9))
    keys = "".join(
        square(72, 640 - 20 * n, paint="B") + word(90, 641 - 20 * n, name)
        for n, name in enumerate(("North", "South"))
    )
    keys = f"0.2 0.4 0.8 rg\n{keys}" + square(72, 600) + word(90, 601, "West")
    points = "".join(square(300 + 31 * n, 400 + 17 * n, 7) for n in range(8)) + word(312, 401, "Growth")
    numbers = "".join(
        square(72 + 60 * n, 300, 14) + word(76 + 60 * n, 303, n) + word(92 + 60 * n, 303, "Step")
        for n in range(1, 4)
    )
    for n, draw in enumerate((cells, keys, points, numbers)):
        assert not {"☐", "☒"} & set("".join(drawn(tmp_path / f"{n}.pdf", draw)))


def test_a_colon_leads_to_its_box(tmp_path):
    """Behind a colon a box can stand farther away than behind any other word. Such a box was left out, or
    stood on a line of its own."""
    draw = word(72, 700, "First survey :") + square(192, 699) + word(260, 700, "Change :") + square(380, 699)
    draw += TICK.format(x=194, y=701, m=704, m2=196, r2=202, t2=708)
    assert said_of(drawn(tmp_path / "far.pdf", draw)) == "First survey : ☒ Change : ☐"


def test_a_sum_of_money_is_the_label_of_its_box(tmp_path):
    """The first box of such a row was missing, and each of the others stood behind the sum before it."""
    draw = word(72, 720, "I wish to support the choir with a gift of:")
    for x, name in ((72, "$100"), (136, "$250"), (200, "\\200 1.000"), (276, "Other")):
        draw += square(x, 699) + word(x + 16, 700, name)
    assert drawn(tmp_path / "gift.pdf", draw)[-1] == "☐ $100 ☐ $250 ☐ € 1.000 ☐ Other"


def test_the_body_of_a_figure_is_no_box(tmp_path):
    """A pictogram below the name of each column, and one beside its meaning. The arm of the figure begins
    in its body."""

    def figure(x, y):
        arm = f"{x + 3} {y + 5} m {x + 3} {y + 16} l {x + 6} {y + 16} l {x + 6} {y + 5} l s\n"
        return f"{x} {y} 9 10 re S\n{arm}"

    draw = figure(300, 689) + word(314, 690, "Rating over front") + word(480, 641, "m (ft)")
    for n in range(4):
        draw += word(80 + 90 * n, 665, f"{6 + n}.0 m") + figure(84 + 90 * n, 640)
        draw += word(80 + 90 * n, 610, f"{7390 - 310 * n}") + word(80 + 90 * n, 590, f"{6230 - 270 * n}")
    assert not {"☐", "☒"} & set("".join(drawn(tmp_path / "figures.pdf", draw)))


def test_the_only_square_of_a_page_is_a_box_if_nothing_else_hangs_on_it(tmp_path):
    alone = square(72, 699) + word(88, 700, "Nothing to report")
    assert drawn(tmp_path / "alone.pdf", alone) == ["☐ Nothing to report"]
    wire = "82 704 m 86 704 l 86 760 l S\n"
    page_number = square(72, 699) + word(88, 700, "230") + word(120, 700, "Journal of old books")
    coloured = f"0.9 0.6 0.4 rg {square(72, 699, paint='B')} 0 g {word(88, 700, 'These rooms are taken')}"
    diamond = "0 0.4 0.4 rg 200 704 m 205 709 l 210 704 l 205 699 l h f 0 g\n" + word(216, 700, "This year")
    sizes = "72 712 20 10 re S\n" + word(98, 714, "Two metres")
    for n, draw in enumerate((alone + wire, page_number, coloured, alone + diamond, alone + sizes)):
        assert not {"☐", "☒"} & set("".join(drawn(tmp_path / f"{n}.pdf", draw))), n


def test_a_square_with_a_picture_in_it_is_no_box(tmp_path):
    draw = ""
    for n, name in enumerate(("Flat", "Steep", "Very steep")):
        y = 700 - 20 * n
        draw += square(72, y - 1) + word(88, y, name)
        for x0, y0, x1, y1 in ((74, 1, 80, 4 + n), (74, 3, 77, 8), (75, 6, 77, 8)):
            draw += f"{x0} {y + y0} m {x1} {y + y0} l {x1} {y + y1} l f\n"
    assert not {"☐", "☒"} & set("".join(drawn(tmp_path / "pictures.pdf", draw)))


def many(paint, names=("Cats", "Dogs", "Birds")):
    """Words below each other with what is painted before each of them."""
    return "".join(paint(700 - 20 * n) + word(90, 700 - 20 * n, name) for n, name in enumerate(names))


SMALL = "/Type/XObject/Subtype/Image/ColorSpace/DeviceGray/BitsPerComponent 8/Width 8/Height 8"


def painted(path, draw):
    """The page can paint a picture, a shading, and what is nearly clear."""
    names = "/Font<</F 5 0 R/Z 6 0 R>>/XObject<</Picture 9 0 R>>/ExtGState<</Faint<</ca .2/CA .2>>>>"
    shade = "/Shading<</Blue<</ShadingType 2/ColorSpace/DeviceRGB/Coords[0 0 600 0]/Function 11 0 R>>>>"
    page = "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources"
    more = {
        100: f"{page}<<{names}{shade}>>>>",
        9: stream(bytes(range(0, 128, 2)), SMALL.encode()),
        11: "<</FunctionType 2/Domain[0 1]/C0[0.1 0.4 0.8]/C1[0.2 0.7 0.9]/N 1>>",
    }
    return drawn(path, draw, more)


def test_parts_of_a_drawing_are_no_boxes(tmp_path):
    def body(y):
        return f"1 g 72 {y} m 72 {y + 5} l 72 {y + 7} 74 {y + 7} 75 {y + 7} c 80 {y + 7} l 82 {y + 7} 82 {y + 6} 82 {y + 5} c 82 {y} l b 0 g\n"

    def pin(y):
        return square(72, y - 1) + f"77 {y + 4} m 60 {y + 4} l 60 500 l S\n"

    def icon(y):
        dots = "".join(f"{x} {y + up} 1.5 1.5 re f " for x in (74, 78) for up in (1, 5))
        return square(72, y - 1) + f"0.94 g {dots} 0 g\n"

    def key(y):
        return f"q 72 {y - 1} 10 10 re W n 40 0 0 40 60 {y - 9} cm /Picture Do Q " + square(72, y - 1)

    bars = "60 600 m 300 600 l S " + "".join(
        square(80 + 60 * n, 600) + word(76 + 60 * n, 590, name, 8)
        for n, name in enumerate(("2019", "2020", "2021"))
    )
    letter = "{0} 699 m {0} 708 l {1} 708 l {1} 706 l {2} 706 l {2} 704 l {1} 704 l {1} 702 l {2} 702 l {2} 699 l h f "
    title = (
        letter.format(60, 62, 69)
        + square(72, 699, 9)
        + letter.format(83, 85, 92)
        + word(100, 700, "of the year")
    )
    button = square(72, 699, 14) + "4 w 0.1 w 92 699 60 14 re S\n" + word(96, 703, "Admission")
    for n, draw in enumerate((many(body), many(pin), many(icon), many(key), bars, title, button)):
        found = "".join(painted(tmp_path / f"{n}.pdf", draw))
        assert not {"☐", "☒"} & set(found), (n, found)


def test_a_tick_can_be_a_picture_or_a_shading(tmp_path):
    ticks = {
        "q 7 0 0 6 74 702 cm /Picture Do Q\n": "☒ Cats ☐ Dogs ☐ Birds",
        "q 73 703 m 76 700 l 83 708 l 76 702 l h W n /Blue sh Q\n": "☒ Cats ☐ Dogs ☐ Birds",
        # A letter of a watermark is no mark.
        "q /Faint gs 73 700 m 77 709 l 81 700 l 79 700 l 77 705 l 75 700 l h f Q\n": "☐ Cats ☐ Dogs ☐ Birds",
    }
    for n, (tick, read) in enumerate(ticks.items()):
        found = said_of(painted(tmp_path / f"{n}.pdf", many(lambda y: square(72, y - 1)) + tick))
        assert found == read, (n, found)


def test_a_small_tick_over_a_printed_box_ticks_it(tmp_path):
    """The square of the sign is smaller than its letter, and the line of the tick has a width."""
    signs = many(lambda y: f"BT /Z 10 Tf 72 {y} Td (o) Tj ET\n")
    found = said_of(painted(tmp_path / "small.pdf", signs + "1 w 74.5 703 m 75.5 702 l 77.3 704.8 l S\n"))
    assert found.startswith("☒ Cats") and found.count("☒") == 1, found


def test_a_field_over_a_drawn_square_is_one_box(tmp_path):
    draw = "".join(square(72, y - 1) + word(88, y, name) for name, y in PAIR)
    fields = [box(72, 699, "/AS/Yes"), box(72, 679, "/AS/Off")]
    assert lines(form(tmp_path / "one.pdf", [], fields, more={4: stream(draw.encode())})) == [
        "☒ Cats",
        "☐ Dogs",
    ]


def test_the_word_behind_a_printed_box_goes_on_in_its_line(tmp_path):
    """The blank behind the sign of a box can reach over the next word, as in the files of Word."""
    draw = "".join(f"72 {y} 300 .8 re f " for y in (600, 620, 640))
    draw += "".join(f"{x} 600 .8 40.8 re f " for x in (72, 200, 372))
    for x, y, font, word in [
        (76, 626, "/F 10 Tf 0 Tw", "Name"),
        (204, 626, "/F 10 Tf 0 Tw", "Post"),
        (76, 606, "/F 10 Tf 0 Tw", "Hanne Solheim"),
        (204, 606, "/F 10 Tf 0 Tw", "Clerk"),
        (72, 500, "/F 10 Tf 0 Tw", "Do you work in this office? "),
        (208, 500, "/Z 10 Tf 7 Tw", "o "),
        (219, 500, "/F 10 Tf 0 Tw", "YES"),
        (246, 500, "/Z 10 Tf 7 Tw", "o "),
        (257, 500, "/F 10 Tf 0 Tw", "NO"),
    ]:
        draw += f"BT {font} {x} {y} Td ({word}) Tj ET\n"
    boxes = [box(207, 498, "/AS/Off"), box(245, 498, "/AS/Yes")]
    path = form(tmp_path / "printed.pdf", [], boxes, more={4: stream(draw.encode())})
    assert "Do you work in this office? ☐ YES ☒ NO" in lines(path)


ASKED = [
    ("Do you smoke?", False),
    ("Have you ever been refused a visa?", True),
    ("Do you own a vehicle?", False),
    ("Are you employed at present?", True),
    ("Do you receive a pension?", False),
]


@pytest.mark.parametrize("behind", [False, True])
def test_a_question_goes_on_with_its_boxes_far_at_the_right(tmp_path, behind):
    words, fields = [HEAD], []
    for n, (question, yes) in enumerate(ASKED):
        y = 700 - 24 * n
        words.append((72, y, 11, question))
        for x, word, on in ((330, "Yes", yes), (394, "No", not yes)):
            words.append((x + 14 if behind else x, y, 11, word))
            fields.append(box(x if behind else x + 22, y - 2, "/AS/Yes" if on else "/AS/Off"))
    signs = ("☐ Yes ☒ No", "☒ Yes ☐ No") if behind else ("Yes ☐ No ☒", "Yes ☒ No ☐")
    read = said(form(tmp_path / "questions.pdf", words, fields))
    assert read == " ".join(["Application", *(f"{question} {signs[yes]}" for question, yes in ASKED)])


def test_answers_below_each_other_stay_with_their_question(tmp_path):
    asked = [
        (
            [
                "Should the money be held by the notary until",
                "the entry in the register is made and the keys",
                "are given to the buyer?",
            ],
            True,
        ),
        (["Is the house empty?"], False),
        (["Is the road to the house finished and paid?", "(Please ask the town hall for the papers)"], True),
        (["Is the house let to somebody who stays in it after", "the sale?"], True),
        (["Does the buyer know the state of the house?"], True),
    ]
    words, fields, y = [HEAD], [], 700
    for question, yes in asked:
        words += [(72, y - 12 * n, 10, line) for n, line in enumerate(question)]
        for n, (word, on) in enumerate((("Yes", yes), ("No", not yes))):
            words.append((360, y - 25 * n, 10, word))
            fields.append(box(334, y - 25 * n - 2, "/AS/Yes" if on else "/AS/Off"))
        y -= 68
    whole = [" ".join(question) + (" ☒ Yes ☐ No" if yes else " ☐ Yes ☒ No") for question, yes in asked]
    assert said(form(tmp_path / "sale.pdf", words, fields)) == " ".join(["Application", *whole])


def test_a_list_with_boxes_beside_a_text_stays_a_column(tmp_path):
    text = [
        "The office is open on every day of the week",
        "but Sunday. Who comes for the first time brings",
        "a passport and a letter from the landlord. The",
        "letter must not be older than three months. We",
        "send the answer by post within two weeks, and",
        "no fee is due before it has come. Who moves in",
        "the meantime tells us the new address at once.",
        "Children need no form of their own. They are",
        "named on the form of one of their parents.",
    ]
    papers = [
        "Passport",
        "Letter of the landlord",
        "Proof of income",
        "Photograph",
        "Certificate of birth",
        "Old permit",
    ]
    words = [HEAD] + [(72, 700 - 13 * n, 10, line) for n, line in enumerate(text)]
    words += [(348, 700 - 19 * n, 10, word) for n, word in enumerate(papers)]
    fields = [box(330, 698 - 19 * n, "/AS/Yes" if n % 2 else "/AS/Off") for n in range(len(papers))]
    read = said(form(tmp_path / "beside.pdf", words, fields))
    assert " ".join(text) in read
    assert " ".join(f"{'☒' if n % 2 else '☐'} {word}" for n, word in enumerate(papers)) in read


@pytest.mark.parametrize("above", [False, True])
def test_a_word_above_or_below_a_box_is_its_label(tmp_path, above):
    """Two telephone numbers with two boxes each, and the words in one line below or above them."""
    y = 716 if above else 690
    words = [(72, 740, 10, "Telephone"), (300, 740, 10, "Second telephone")]
    words += [
        (x, y, 7, name)
        for x, name in ((139, "Mobile"), (171, "Land line"), (469, "Mobile"), (501, "Land line"))
    ]
    fields = [
        box(x, 700, f"/AS/{state}") for x, state in ((145, "Yes"), (180, "Off"), (475, "Off"), (510, "Yes"))
    ]
    read = said(form(tmp_path / "row.pdf", words, fields))
    for part in ("☒ Mobile ☐ Land line", "☐ Mobile ☒ Land line"):
        assert part in read, read


def test_boxes_below_the_words_of_one_run_have_a_word_each(tmp_path):
    words = [(72, 700, 10, "Currency"), (300, 687, 10, "USD / CAD / YEN / EUR")]
    fields = [
        box(x, 698, f"/AS/{state}") for x, state in ((305, "Off"), (334, "Yes"), (362, "Off"), (390, "Off"))
    ]
    read = said(form(tmp_path / "one.pdf", words, fields))
    assert "☐ USD / ☒ CAD / ☐ YEN / ☐ EUR" in read, read


def test_drawn_boxes_can_have_their_words_below_them(tmp_path):
    draw = "".join(
        square(x, 700) + word(x + at, 690, name, 7)
        for x, at, name in ((145, -5, "Mobile"), (180, -9, "Land line"))
    )
    read = said_of(drawn(tmp_path / "drawn.pdf", draw + CROSS.format(x=182, y=702, r=188, t=708)))
    assert "☐ Mobile ☒ Land line" in read, read


def test_boxes_in_rows_below_each_other_keep_their_columns(tmp_path):
    words = [(200, 720, 10, "Yes"), (240, 720, 10, "No"), (72, 700, 10, "Smoker"), (72, 680, 10, "Driver")]
    fields = [
        box(x, y, f"/AS/{state}")
        for x, y, state in ((203, 698, "Yes"), (242, 698, "Off"), (203, 678, "Off"), (242, 678, "Yes"))
    ]
    read = said(form(tmp_path / "rows.pdf", words, fields))
    assert "Yes No Smoker ☒ ☐ Driver ☐ ☒" in read, read


def test_a_box_within_a_wide_blank_stands_between_the_words(tmp_path):
    """One tab reaches from the end of a word over the box to the next word."""
    widths = " ".join("5000" if chr(code) == "~" else "500" for code in range(32, 127))
    letters = (
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap 1 begincodespacerange <00> <FF> "
        b"endcodespacerange 1 beginbfrange <20> <7A> <0020> endbfrange 1 beginbfchar <7E> <0009> endbfchar "
        b"endcmap end end"
    )
    more = {
        5: "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding/FirstChar 32/LastChar 126"
        f"/Widths[{widths}]/ToUnicode 90 0 R>>",
        90: stream(letters),
    }
    row = [(72, 700, 10, "Insured: Yes~No")]
    fields = [box(141, 698, "/AS/Yes"), box(195, 698, "/AS/Off")]
    assert lines(form(tmp_path / "tab.pdf", row, fields, more=more)) == ["Insured: Yes ☒ No ☐"]


def test_a_blank_between_a_box_and_its_label_tears_no_line(tmp_path):
    """The blank can be painted by itself, and the words of the line in several pieces."""
    hours = [
        ("35 hours or more in the week", ""),
        ("25 to", " 34 hours in the week"),
        ("5 to", " 24 hours in the week"),
    ]
    draw = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    for n, (first, rest) in enumerate(hours):
        first = f"A person who works for the office {first}"
        draw += (
            f"BT /Z 10 Tf 82 {700 - 13 * n} Td ( ) Tj 4 0 Td /F 10 Tf ({first}) Tj /Z 10 Tf ({rest} ) Tj ET\n"
        )
    fields = [box(70, 698 - 13 * n, "/AS/Yes" if n == 1 else "/AS/Off") for n in range(len(hours))]
    other = "<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Oblique/Encoding/WinAnsiEncoding>>"
    path = form(tmp_path / "hours.pdf", [], fields, more={4: stream(draw.encode()), 6: other})
    signs = "☐☒☐"
    whole = [
        f"{sign} A person who works for the office {a}{b}" for sign, (a, b) in zip(signs, hours, strict=True)
    ]
    assert [line.replace("*", "") for line in lines(path)[1:]] == whole


@pytest.mark.parametrize("told", ["", "¢", "□"])
def test_a_sign_that_nobody_knows_is_a_tick_only_in_the_box(tmp_path, told):
    """One operator paints a box and what stands behind it, a sign for which the file tells no letter."""
    star = [
        (460, 700),
        (560, 460),
        (800, 460),
        (610, 300),
        (690, 60),
        (460, 200),
        (230, 60),
        (310, 300),
        (120, 460),
        (360, 460),
    ]
    glyphs = {1: ring(720, 60), 2: (920, [star])}
    more = {
        7: b"<</Type/FontDescriptor/FontName/Orchid/Flags 4/FontFile2 8 0 R>>",
        8: stream(truetype(glyphs)),
        9: stream(
            b"1 begincodespacerange <0000><ffff> endcodespacerange 1 beginbfchar <0001><%04x> endbfchar"
            % ord(told or " ")
        ),
    }
    font = composite(
        extra=b"/ToUnicode 9 0 R" if told else b"", descriptor=b"/FontDescriptor 7 0 R/CIDToGIDMap/Identity"
    )
    beside = b"/Plain 12 Tf (Yes ) Tj /Ink 12 Tf <00010002> Tj /Plain 12 Tf ( No ) Tj /Ink 12 Tf <0001> Tj"
    read = doctwill.load(printed(tmp_path / "beside.pdf", font, beside, more)).content
    assert " ".join(read.split()) == "Yes □ No □"
    within = beside + b" /Ink 6 Tf 1 0 0 1 102 382 Tm <0002> Tj"
    read = doctwill.load(printed(tmp_path / "within.pdf", font, within, more)).content
    assert " ".join(read.split()) == "Yes □ No ☒"


@pytest.mark.parametrize("high", [0, 2, 4])
def test_a_blank_that_stands_higher_than_its_line_tears_nothing(tmp_path, high):
    """Word sets the blank behind a box a little higher than the label. It stood alone, behind the label, and
    the next box began a paragraph of its own."""
    draw = word(60, 720, "The title of the property is held by the society that asks for the exemption.")
    draw += word(60, 700, "Property was acquired by")
    for x, name, more in (
        (186, "Deed", ""),
        (236, "Contract", " on the day that the deed of the county shows"),
    ):
        draw += square(x, 698, 9) + word(x + 10, 700 + high, " ") + word(x + 14, 700, name + more)
    draw += word(60, 686, "or by an instrument in the office of the recorder of the county.")
    found = doctwill.load(form(tmp_path / "deed.pdf", [], [], more={4: stream(draw.encode())})).content
    assert (
        "Property was acquired by ☐ Deed ☐ Contract on the day that the deed of the county shows or" in found
    )


def test_a_word_printed_inside_a_box_is_its_label(tmp_path):
    words = [HEAD, (72, 700, 8, "Title:")]
    words += [
        (at, 700, 7, word)
        for at, word in ((106, "Mrs."), (124, "Ms."), (138, "Miss"), (156, "Mr."), (172, "Dr."))
    ]
    # Boxes laid over the words of one line, to be ringed.
    words.append((72, 660, 10, "Do you smoke? YES / NO"))
    fields = [
        f"<</Type/Annot/Subtype/Widget/FT/Btn/F 4/Rect[{a} {y} {b} {y + 13}]/AP<</N<</Yes 7 0 R/Off 8 0 R>>>>/AS/{state}>>"
        for y, a, b, state in (
            (696, 104, 121, "Off"),
            (696, 121, 136, "Off"),
            (696, 136, 153, "Yes"),
            (696, 153, 169, "Off"),
            (696, 169, 184, "Off"),
            (656, 141, 165, "Yes"),
            (656, 170, 190, "Off"),
        )
    ]
    read = said(form(tmp_path / "title.pdf", words, fields))
    assert "Title: ☐ Mrs. ☐ Ms. ☒ Miss ☐ Mr. ☐ Dr." in read
    assert "Do you smoke? ☒ YES / ☐ NO" in read


@pytest.mark.parametrize("ruled", [False, True])
def test_a_box_is_a_word_of_its_own(tmp_path, ruled):
    """The signs of the boxes come from a font of their own and touch the words beside them. A page with a ruled
    table is put together from its parts."""
    letters = (
        "1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <6F> <2610> <78> <2612> endbfchar"
    )
    draw = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    for y, signs in ((700, "xo"), (680, "ox")):
        draw += f"BT /F 10 Tf 72 {y} Td (Cats:) Tj ET\n"
        for x, sign, word in ((95.4, signs[0], "Yes"), (121.4, signs[1], "No")):
            draw += f"BT /Z 10 Tf {x} {y} Td ({sign}) Tj ET BT /F 10 Tf {x + 7.7} {y} Td ({word}) Tj ET\n"
    if ruled:
        draw += "".join(f"72 {y} m 372 {y} l S\n" for y in (640, 620, 600, 580))
        draw += "".join(f"{x} 640 m {x} 580 l S\n" for x in (72, 222, 372))
        for y, cells in ((626, ("Animal", "Weight")), (606, ("Horse", "480")), (586, ("Goat", "60"))):
            draw += "".join(
                f"BT /F 10 Tf {x} {y} Td ({cell}) Tj ET\n" for x, cell in zip((78, 228), cells, strict=True)
            )
        draw += "BT /Z 10 Tf 72 550 Td (o) Tj ET BT /F 10 Tf 79.7 550 Td (Check here if this is a new address.) Tj ET\n"
    own = {
        4: stream(draw.encode()),
        6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats/ToUnicode 40 0 R>>",
        40: stream(f"begincmap {letters} endcmap".encode()),
    }
    read = said(form(tmp_path / "near.pdf", [], [], more=own))
    more = " Animal Weight Horse 480 Goat 60 ☐ Check here if this is a new address." if ruled else ""
    assert read == "Application Cats: ☒ Yes ☐ No Cats: ☐ Yes ☒ No" + more


def test_the_same_box_in_every_row_belongs_to_its_row(tmp_path):
    words = [
        HEAD,
        (90, 700, 10, "Income tax"),
        (90, 682, 10, "Sales tax"),
        (90, 664, 10, "Tax on wages of the staff"),
    ]
    words += [(342, y, 10, "without the last payment") for y in (700, 682)]
    fields = [box(74, y, "/AS/Off") for y in (699, 681, 663)]
    fields += [box(326, 699, "/AS/Yes"), box(326, 681, "/AS/Off")]
    read = said(form(tmp_path / "tax.pdf", words, fields))
    assert (
        "☐ Income tax ☒ without the last payment ☐ Sales tax ☐ without the last payment ☐ Tax on wages"
        in read
    )


def test_a_note_stands_where_it_is_painted(tmp_path):
    """The rectangle of the note reaches down to the line of the signature beside it."""
    signed = ["Signed by Anna Berg", "Date: 2026.12.01", "Place: Oslo"]
    own = "".join(f"BT /F 8 Tf 2 {28 - 10 * n} Td ({line}) Tj ET\n" for n, line in enumerate(signed))
    signature = text(72, 676, 120, " ".join(signed), look=60, height=38)
    note = "<</Type/Annot/Subtype/FreeText/F 4/Rect[190 704 360 724]/DA(/Helv 12 Tf 0 g)/Contents(Number: 7-258)/AP<</N 61 0 R>>>>"
    looks = {60: look(own, 120, 38), 61: look("BT /F 12 Tf 2 9 Td (Number: 7-258) Tj ET", 170, 20)}
    words = [HEAD, (72, 640, 10, "Page of the register")]
    read = said(form(tmp_path / "note.pdf", words, [signature, note], more=looks))
    assert read == " ".join(["Application Number: 7-258", *signed, "Page of the register"])


def test_words_typed_onto_a_form_stand_behind_their_labels(tmp_path):
    """Nobody types exactly onto the line of dots, and a form can print a cell for each letter."""
    dots = "." * 50
    words = [
        HEAD,
        (72, 690, 10, f"Address: {dots}{dots}"),
        (72, 668, 10, f"Postcode: |__|__|__|__| Town: {dots}"),
        (72, 646, 10, "Remarks of the office"),
    ]
    notes, looks = [], {}
    for number, (x, y, typed) in enumerate(
        [(120, 689, "12 Mill Lane"), (122, 667, "3 3 7 0"), (232, 669, "Oslo")], 60
    ):
        notes.append(
            f"<</Type/Annot/Subtype/FreeText/F 4/Rect[{x} {y} {x + 90} {y + 14}]/DA(/Helv 10 Tf 0 g)"
            f"/Contents({typed})/AP<</N {number} 0 R>>>>"
        )
        looks[number] = look(f"BT /F 10 Tf 2 4 Td ({typed}) Tj ET", 90, 14)
    read = said(form(tmp_path / "typed.pdf", words, notes, more=looks))
    assert read == "Application Address: 12 Mill Lane Postcode: 3 3 7 0 Town: Oslo Remarks of the office"


def test_words_typed_between_printed_ones_stand_at_their_places(tmp_path):
    """One note can fill several cells of a line: its writer typed blanks up to the next one."""
    words = [HEAD, (72, 690, 10, "Order:"), (150, 690, 10, "A"), (200, 690, 10, "Y")]
    words += [(72, 660, 10, "Town:"), (72, 630, 10, "Remarks of the office")]
    note = (
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[108 {y} 288 {top}]/DA(/Helv 10 Tf 0 g)"
        "/Contents({text})/AP<</N {number} 0 R>>>>"
    )
    notes = [
        note.format(y=686, top=700, text="D            2P1        N", number=60),
        note.format(y=656, top=670, text="Oslo          0150", number=61),
    ]
    looks = {
        60: look("BT /F 10 Tf 2 4 Td (D            ) Tj 60 0 Td (2P1        ) Tj 50 0 Td (N) Tj ET", 180, 14),
        61: look("BT /F 10 Tf 2 4 Td (Oslo          0150) Tj ET", 180, 14),
    }
    read = said(form(tmp_path / "cells.pdf", words, notes, more=looks))
    assert read == "Application Order: D A 2P1 Y N Town: Oslo 0150 Remarks of the office"


def test_each_line_of_a_typed_note_stands_in_its_own_line(tmp_path):
    dots = "." * 60
    words = [HEAD, (72, 690, 10, f"Name: {dots}"), (72, 670, 10, f"Town: {dots}")]
    words += [(72, 640, 10, "Remarks of the office")]
    note = (
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[110 664 290 704]/DA(/Helv 10 Tf 0 g)"
        "/Contents(Marit Solheim\\r0150 Oslo)/AP<</N 60 0 R>>>>"
    )
    looks = {60: look("BT /F 10 Tf 2 27 Td (Marit Solheim) Tj 0 -20 Td (0150 Oslo) Tj ET", 180, 40)}
    read = said(form(tmp_path / "lines.pdf", words, [note], more=looks))
    assert read == "Application Name: Marit Solheim Town: 0150 Oslo Remarks of the office"


def test_an_address_goes_on_in_the_next_line_of_a_note(tmp_path):
    """The note itself has no blank there."""
    words = [HEAD, (72, 640, 10, "Remarks of the office")]
    first, last = "Source: https://example.org/reports/", "2024/water.html; 6 May 2024."
    note = (
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[72 664 290 704]/DA(/Helv 10 Tf 0 g)"
        f"/Contents({first}{last})/AP<</N 60 0 R>>>>"
    )
    looks = {60: look(f"BT /F 10 Tf 2 27 Td ({first}) Tj 0 -14 Td ({last}) Tj ET", 218, 40)}
    read = said(form(tmp_path / "address.pdf", words, [note], more=looks))
    assert "](https://example.org/reports/2024/water.html); 6 May 2024." in read, read


def test_lines_of_a_note_closer_than_those_of_the_form_are_not_glued(tmp_path):
    words = [HEAD, (72, 660, 11, "Name:"), (72, 640, 11, "Street:")]
    note = (
        "<</Type/Annot/Subtype/FreeText/F 4/Rect[110 600 260 672]/DA(/Helv 11 Tf 0 g)"
        "/Contents(Marit Solheim, Peter Hagen, both of Bergen)/AP<</N 60 0 R>>>>"
    )
    rows = "(Marit Solheim,) Tj T* (Peter Hagen,) Tj T* (both of Bergen) Tj"
    looks = {60: look(f"BT /F 11 Tf 13 TL 2 60 Td {rows} ET", 150, 72)}
    read = said(form(tmp_path / "close.pdf", words, [note], more=looks))
    assert read.startswith("Application Name: Marit Solheim, Peter Hagen,"), read
    assert "both of Bergen" in read and "Street:" in read and "Hagen,both" not in read


WORD = "2 w 0 G 10 4 m 10 24 l 20 24 l 20 14 l 10 14 l S 30 4 m 36 24 l 42 4 l S 33 12 m 39 12 l S 50 4 m 50 24 l S 60 4 m 60 24 l 70 14 l 60 4 l S"
FRAMED = "0.5 w 0 0 1 RG 1 1 0.8 rg 1 1 198 28 re B 2 3 m 198 3 l S "
PICTURE = "/Type/XObject/Subtype/Image/ColorSpace/DeviceGray/BitsPerComponent 8/Width {0}/Height {0}"
LETTERS = "BT /F 10 Tf 2 4 Td (SEEN {}) Tj ET"


@pytest.mark.parametrize("kind", ["FreeText", "Stamp"])
def test_the_words_of_a_note_can_be_drawn(tmp_path, kind):
    """A look without letters shows its words as lines or as a picture. One that shows nothing says that nobody sees them."""
    looks = {
        "SEEN lines": WORD,
        "SEEN lines in a frame": FRAMED + WORD,
        "SEEN light on dark": "0 g 0 0 200 30 re f " + WORD.replace("0 G", "1 G"),
        "SEEN picture": "q 100 0 0 20 4 4 cm /Large Do Q",
        "SEEN form": "/Lines Do",
        "SEEN state": {"On": LETTERS.format("state"), "Off": ""},
        "SEEN fonts of the page": None,
        "SEEN missing": "null",
        "LEAK nothing": " ",
        "LEAK frame": FRAMED,
        "LEAK state": {"On": "", "Off": WORD},
        "LEAK light": WORD.replace("0 G", "1 G"),
        "LEAK dark on dark": "0 g 0 0 200 30 re f " + WORD,
        "LEAK under a sheet": WORD + " 1 g 0 0 200 30 re f",
        "LEAK clipped": "0 0 1 1 re W n " + WORD,
        "LEAK not painted": WORD.replace(" S", " n"),
        "LEAK outside": "1 0 0 1 500 0 cm " + WORD,
        "LEAK one dot": ".001 0 0 .001 9 9 cm " + WORD,
        "LEAK layer": "/OC /L BDC " + WORD + " EMC",
        "LEAK clear": "/Clear gs " + WORD,
        "LEAK picture of one dot": "q 100 0 0 20 4 4 cm /Small Do Q",
        "LEAK empty form": "/Nothing Do",
        "LEAK broken": "broken",
    }
    own = "/Type/XObject/Subtype/Form/BBox[0 0 200 30]"
    names = "/Font<</F 5 0 R>>/XObject<</Large 201 0 R/Small 202 0 R/Lines 203 0 R/Nothing 204 0 R>>"
    names = f"/Resources<<{names}/Properties<</L 205 0 R>>/ExtGState<</Clear<</CA 0/ca 0>>>>>>"
    more = {
        1: "<</Type/Catalog/Pages 2 0 R/OCProperties<</OCGs[205 0 R]/D<</OFF[205 0 R]>>>>>>",
        201: stream(bytes(range(0, 250, 10)) * 25, PICTURE.format(25).encode()),
        202: stream(b"\0", PICTURE.format(1).encode()),
        203: stream(WORD.encode(), own.encode()),
        204: stream(b"", own.encode()),
        205: "<</Type/OCG/Name(Notes)>>",
    }
    fields = []
    for at, (text, look) in enumerate(looks.items()):
        number, (column, row) = 300 + 3 * at, divmod(at, 12)
        x, y = 72 + 250 * column, 650 - 50 * row
        painted = f"{number} 0 R"
        if isinstance(look, dict):
            painted = f"<</On {painted}/Off {number + 1} 0 R>>"
        fields.append(
            f"<</Type/Annot/Subtype/{kind}/F 4/Rect[{x} {y} {x + 200} {y + 30}]/DA(/Helv 10 Tf 0 g)"
            f"/Contents({text})/AS/On/AP<</N {painted}>>>>"
        )
        if look is None:
            more[number] = stream(LETTERS.format("fonts of the page").encode(), own.encode())
        elif look == "null":
            more[number] = look
        elif look == "broken":
            more[number] = stream(WORD.encode(), (own + "/Filter/FlateDecode" + names).encode())
        else:
            for part, draw in enumerate(look.values() if isinstance(look, dict) else [look]):
                more[number + part] = stream(draw.encode(), (own + names).encode())
    path = form(tmp_path / "drawn.pdf", [HEAD], fields, more=more)
    doc = doctwill.load(path)
    passages = (c["text"] for d in doctwill.ingest(path) for c in d.chunks)
    for text in (said(path), " ".join(" ".join(passages).split())):
        assert "LEAK" not in text, text
        for words in (words for words in looks if words.startswith("SEEN")):
            assert words in text, (words, text)
    hidden = sum(words.startswith("LEAK") for words in looks)
    assert doc.metadata["hidden_content"] == {"text": hidden}


def test_a_note_says_what_its_look_paints(tmp_path):
    """The text that it keeps besides can be an older one, or a remark that nobody is to read."""
    own = "/Type/XObject/Subtype/Form/BBox[0 0 200 70]/Resources<</Font<</F 5 0 R>>/Properties<</L 70 0 R>>>>"
    rows = " T* ".join(f"(SEEN row {c}) Tj" for c in "abcd")
    looks = {
        60: "",
        61: "BT /F 10 Tf 2 4 Td (SEEN words) Tj ET",
        62: "/OC /L BDC BT /F 10 Tf 2 4 Td (LEAK layer) Tj ET EMC",
        63: f"BT /F 10 Tf 12 TL 2 54 Td {rows} ET",
        64: "BT /F 10 Tf 2 4 Td (SEEN stamp) Tj ET",
        65: "BT /F 10 Tf 2 4 Td (SEEN line) Tj ET",
    }
    more = {number: stream(draw.encode(), own.encode()) for number, draw in looks.items()}
    layers = "/OCProperties<</OCGs[70 0 R]/D<</OFF[70 0 R]>>>>"
    more |= {1: f"<</Type/Catalog/Pages 2 0 R{layers}>>", 70: "<</Type/OCG/Name(Notes)>>"}
    notes = [
        ("FreeText", "LEAK empty", 60),
        ("FreeText", "LEAK other words", 61),
        ("FreeText", "LEAK layer", 62),
        ("FreeText", "SEEN row a SEEN row b SEEN row c SEEN row d LEAK row e", 63),
        ("FreeText", "SEEN line LEAK rest", 65),
        ("Stamp", "LEAK remark", 64),
        ("FreeText", "SEEN without a look", None),
        ("FreeText", "LEAK hidden", None),
    ]
    fields = [
        f"<</Type/Annot/Subtype/{kind}/F {2 if 'hidden' in kept else 4}/DA(/Helv 10 Tf 0 g)"
        f"/Rect[72 {620 - 75 * at} 272 {690 - 75 * at}]/Contents({kept}){f'/AP<</N {look} 0 R>>' if look else ''}>>"
        for at, (kind, kept, look) in enumerate(notes)
    ]
    path = form(tmp_path / "notes.pdf", [HEAD], fields, more=more)
    # Nobody sees four of the texts and the end of two more. That of a stamp is a remark on it.
    assert doctwill.load(path).metadata["hidden_content"] == {"text": 6}
    passages = (c["text"] for d in doctwill.ingest(path) for c in d.chunks)
    found = [said(path), " ".join(" ".join(passages).split())]
    for text in found:
        assert "LEAK" not in text, text
        for words in ("words", "row a", "row b", "row c", "row d", "line", "stamp", "without a look"):
            assert f"SEEN {words}" in text, (words, text)


def note_with_a_look(place, words, number):
    """A typed note of one or more lines, and the object that paints it."""
    x0, y0, x1, y1 = place
    rows = " T* ".join(f"({row}) Tj" for row in words)
    kept = "\\r".join(words)
    note = (
        f"<</Type/Annot/Subtype/FreeText/F 4/Rect[{x0} {y0} {x1} {y1}]/DA(/Helv 10 Tf 0 g)"
        f"/Contents({kept})/AP<</N {number} 0 R>>>>"
    )
    return note, look(f"BT /F 10 Tf 12 TL 2 {y1 - y0 - 11} Td {rows} ET", x1 - x0, y1 - y0)


def test_a_note_above_the_text_changes_nothing_in_its_order(tmp_path):
    """Three lines typed over the middle of a page made it look like one with columns."""
    rows = [
        (231.1, 672, 8.4, "Losses of the water works in the last year"),
        (279.1, 645.7, 7.3, "2018"),
        (225.9, 629.2, 7.3, "*** The data of this report are right by 88 of 100 points. ***"),
        (199.9, 511.2, 7.3, "Water without revenue as a share of the water supplied:"),
        (420.2, 511.2, 7.3, "26.8%"),
        (202.8, 498.3, 7.3, "Water without revenue as a share of the running costs:"),
        (231.8, 396.1, 7.3, "Index of the leaks in the mains [now / at best]:"),
    ]
    draw = "".join(f"BT /F {size} Tf 82 Tz {x} {y} Td ({text}) Tj ET\n" for x, y, size, text in rows)
    more = {
        1: "<</Type/Catalog/Pages 2 0 R/MarkInfo<</Marked true>>/StructTreeRoot 50 0 R>>",
        4: stream(f"/P<</MCID 0>>BDC\n{draw}EMC".encode()),
        50: "<</Type/StructTreeRoot/K 51 0 R>>",
        51: "<</S/Document/P 50 0 R/K[52 0 R]>>",
        52: "<</S/P/P 51 0 R/Pg 100 0 R/K 0>>",
    }
    title = ["City of Bergen", "Schedule of the water works", "30 June 2018"]
    note, painted = note_with_a_look((220, 720, 400, 772), title, 60)
    plain = said(form(tmp_path / "plain.pdf", [], [], more=more))
    typed = said(form(tmp_path / "typed.pdf", [], [note], more=more | {60: painted}))
    assert typed == f"{' '.join(title)} {plain}"


def test_the_title_below_a_stamped_number_stays(tmp_path):
    """Two of many papers in one file have the same title in the same place. It is no running head."""
    font = "/Resources<</Font<</F 5 0 R>>>>"
    more, notes = {}, {}
    for page in range(12):
        top = "THE CORPORATION OF THE TOWN" if page in (5, 7) else f"Paper {page} of the council"
        rows = [(738 if page in (5, 7) else 745, top), (712, f"Order {31 + page}")]
        rows += [
            (680 - 14 * n, f"Line {n} of paper {page} says something of its own, {n * page}.")
            for n in range(14)
        ]
        draw = "".join(f"BT /F 11 Tf 72 {y} Td ({row}) Tj ET\n" for y, row in rows)
        if page in (5, 7):
            stamp = [f"10.{3 if page == 5 else 4}"]
            notes[page], more[300 + page] = note_with_a_look((520, 768, 560, 784), stamp, 300 + page)
            more[400 + page] = notes[page]
        more[200 + page] = stream(draw.encode())
        marks = f"/Annots[{400 + page} 0 R]" if page in notes else ""
        more[100 + page] = (
            f"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents {200 + page} 0 R{font}{marks}>>"
        )
    found = doctwill.load(form(tmp_path / "papers.pdf", [], [], pages=12, more=more)).content
    assert found.count("THE CORPORATION OF THE TOWN") == 2


def test_two_boxes_laid_over_each_other_are_one(tmp_path):
    words = [HEAD, (92, 700, 10, "Adult"), (150, 700, 10, "Child"), (210, 700, 10, "Guest")]
    fields = []
    for x, one, other in ((74, "Off", "Yes"), (132, "Off", "Off"), (192, "Yes", "Off")):
        fields.append(box(x, 698, f"/AS/{one}"))
        fields.append(box(x + 2, 699, f"/AS/{other}").replace(f"{x + 12} 709", f"{x + 7} 704"))
    read = lines(form(tmp_path / "twice.pdf", words, fields))
    assert read == ["# Application", "☒ Adult ☐ Child ☒ Guest"]


STAY = [
    ("Friendly staff", 0),
    ("Short waiting time", 1),
    ("Clean rooms", 2),
    ("Clear information", 0),
    ("Fair price", None),
]


def grid(rows, heads, y=700, step=18):
    """The words and fields of a table without lines: a question, and a box in each column."""
    words = [(x, y, 10, name) for x, name in heads]
    fields = []
    for n, (question, on) in enumerate(rows, 1):
        words.append((72, y - step * n, 10, question))
        for k, (x, _) in enumerate(heads):
            fields.append(box(x + 3, y - step * n - 2, "/AS/Yes" if k == on else "/AS/Off"))
    return words, fields


def test_the_columns_of_a_table_without_lines_are_named_above_it(tmp_path):
    words, fields = grid(STAY, ((300, "Yes"), (350, "No"), (398, "n/a")))
    read = doctwill.load(form(tmp_path / "stay.pdf", [HEAD, *words], fields)).content
    rows = ["|  | Yes | No | n/a |", "|---|---|---|---|"]
    for question, on in STAY:
        rows.append(f"| {question} | {' | '.join('☒' if k == on else '☐' for k in range(3))} |")
    assert "\n".join(rows) in read


@pytest.mark.parametrize("first", [False, True])
def test_a_row_of_such_a_table_can_have_several_lines(tmp_path, first):
    """The boxes stand beside the middle of a question or beside its first line. The column of the
    questions can have a name too, which is painted after the others and beside their last line, and the
    whole table can stand right below the title of the page."""
    words, top = [HEAD], 714 if first else 700
    for x, lines_of_head in ((330, ("Very", "good")), (400, ("Rather", "good")), (470, ("Not", "good"))):
        words += [(x, top - 11 * n, 10, line) for n, line in enumerate(lines_of_head)]
    name = "How do you like" if first else ""
    words.append((72, top - 11, 10, name))
    asked = [
        (["How we answered your", "questions on the telephone"], 0),
        (["The hours of the office"], 2),
        (["The room in which you had", "to wait"], 1),
    ]
    fields, y = [], top - 34
    for question, on in asked:
        words += [(72, y - 12 * n, 10, line) for n, line in enumerate(question)]
        beside = y - (0 if first else 6 * (len(question) - 1))
        fields += [
            box(x + 8, beside - 2, "/AS/Yes" if k == on else "/AS/Off") for k, x in enumerate((330, 400, 470))
        ]
        y -= 12 * len(question) + 12
    read = doctwill.load(form(tmp_path / "house.pdf", words, fields)).content
    assert f"| {name} | Very good | Rather good | Not good |" in read
    for question, on in asked:
        assert f"| {' '.join(question)} | {' | '.join('☒' if k == on else '☐' for k in range(3))} |" in read


def test_two_columns_of_boxes_with_words_are_no_table(tmp_path):
    left, right = ("Passport", "Photograph", "Visa"), ("Letter", "Old permit", "Ticket")
    words, fields = [HEAD, (72, 720, 10, "Please bring these papers with you:")], []
    for x, names in ((90, left), (250, right)):
        for n, name in enumerate(names):
            words.append((x, 700 - 18 * n, 10, name))
            fields.append(box(x - 16, 698 - 18 * n, "/AS/Off"))
    read = doctwill.load(form(tmp_path / "papers.pdf", words, fields)).content
    assert "|" not in read
    assert all(f"☐ {name}" in read for name in left + right)


def test_a_sentence_over_columns_of_boxes_does_not_name_them(tmp_path):
    words, fields = grid(STAY, ((300, ""), (350, ""), (398, "")))
    words = [w for w in words if w[3]] + [
        (
            72,
            706,
            10,
            "Please tick one of the three boxes in each line and give the form to the person at the desk",
        )
    ]
    read = doctwill.load(form(tmp_path / "desk.pdf", [HEAD, *words], fields)).content
    assert (
        "Please tick one of the three boxes in each line and give the form to the person at the desk" in read
    )
    assert all(question in read for question, _ in STAY)


@pytest.mark.parametrize("gap", [30, 36, 50])
def test_a_box_within_a_line_gets_no_mark_of_a_list(tmp_path, gap):
    """Programs paint a blank between the answers of a row. Each box behind a wide gap got the mark of an
    item, though the line went on: "☐ Oral drops - ☐ Rhythm"."""
    draw, x = word(60, 700, "Are you using any of these?", 9), 60
    for name in ("not at school", "Oral drops", "Rhythm", "Other"):
        draw += square(x, 687, 8) + word(x + 12, 688, name, 9)
        x += 12 + 4.5 * len(name) + gap
        draw += word(x - gap / 2 - 2, 688, " ", 9)
    draw += word(60, 650, "The office answers within two weeks after the form has come.", 9)
    found = doctwill.load(form(tmp_path / "row.pdf", [], [], more={4: stream(draw.encode())})).content
    assert "☐ Oral drops ☐ Rhythm ☐ Other" in found and " - ☐" not in found


def shared_by_many(path, shared, many):
    """A form with many buttons of a group, states of a button, entries to choose from or layers."""
    draw, fields, more = "", [], {}
    if shared == "group":
        more[60] = f"<</FT/Btn/T(a)/V/Yes/Kids[{' '.join(f'{100_000 + n} 0 R' for n in range(many))}]>>"
        fields = [box(72 + n % 400, 400 + n // 400, "/AS/Yes/Parent 60 0 R", kind="") for n in range(many)]
    elif shared == "states":
        more[60] = f"<<{''.join(f'/S{n} 7 0 R' for n in range(2 * many))}>>"
        button = "<</Type/Annot/Subtype/Widget/FT/Btn/F 4/Rect[{} 700 {} 710]/AP<</N 60 0 R>>/AS/S{}>>"
        fields = [button.format(72 + n / 10, 82 + n / 10, n) for n in range(many // 5)]
    elif shared == "choices":
        more[60] = f"[{''.join(f'[(c{n})(Town {n})]' for n in range(4 * many))}]"
        for n in range(1, many // 8):
            field = text(72, 700 - n / 10, 90, f"c{4 * many - n}", "/Opt 60 0 R")
            fields.append(field.replace("/FT/Tx", "/FT/Ch"))
    else:
        more[60] = f"<<{''.join(f'/L{n} 61 0 R' for n in range(many))}>>"
        more[61] = "<</Type/OCG/Name(Plan)>>"
        draw = "".join(f"/OC /L{n} BDC 9 9 m 9 {9 + n % 700} l S EMC\n" for n in range(many))
        more[4] = stream((word(72, 740, "Application") + draw).encode())
    form(path, [HEAD], fields, more=more)
    if shared == "layers":
        own = b"/Resources<</Font<</F 5 0 R/Z 6 0 R>>"
        path.write_bytes(path.read_bytes().replace(own, own + b"/Properties 60 0 R"))
    return path


@pytest.mark.parametrize("shared", ["group", "states", "choices", "layers"])
def test_a_list_that_thousands_share_is_looked_at_where_it_stands(tmp_path, shared):
    """The buttons of a group, their states, the entries to choose from and the layers of a drawing were
    copied for each field or line that looked up one of them. Four times as many took 16 times as long."""

    def seconds(many):
        path = shared_by_many(tmp_path / f"{many}.pdf", shared, many)
        times = []
        for _ in range(3):
            start = time.process_time()
            found = doctwill.load(path).content
            times.append(time.process_time() - start)
        assert "Application" in found
        assert f"Town {4 * many - 1}" in found or shared != "choices"
        return min(times)

    assert seconds(20_000) < 9 * seconds(5_000)
