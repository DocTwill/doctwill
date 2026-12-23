"""The fields of a form are read as its page shows them: a box beside its label, a value in its line."""

from __future__ import annotations

import doctwill
import pytest
from test_pdf_characters import stream, write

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


def test_a_box_is_a_word_of_its_own(tmp_path):
    """The signs of the boxes come from a font of their own and touch the words beside them."""
    letters = (
        "1 begincodespacerange <00> <FF> endcodespacerange 2 beginbfchar <6F> <2610> <78> <2612> endbfchar"
    )
    draw = "BT /F 14 Tf 72 740 Td (Application) Tj ET\n"
    for y, signs in ((700, "xo"), (680, "ox")):
        draw += f"BT /F 10 Tf 72 {y} Td (Cats:) Tj ET\n"
        for x, sign, word in ((95.4, signs[0], "Yes"), (121.4, signs[1], "No")):
            draw += f"BT /Z 10 Tf {x} {y} Td ({sign}) Tj ET BT /F 10 Tf {x + 7.7} {y} Td ({word}) Tj ET\n"
    own = {
        4: stream(draw.encode()),
        6: "<</Type/Font/Subtype/Type1/BaseFont/ZapfDingbats/ToUnicode 40 0 R>>",
        40: stream(f"begincmap {letters} endcmap".encode()),
    }
    read = said(form(tmp_path / "near.pdf", [], [], more=own))
    assert read == "Application Cats: ☒ Yes ☐ No Cats: ☐ Yes ☒ No"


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


def test_a_row_of_such_a_table_can_have_several_lines(tmp_path):
    words = [HEAD]
    for x, lines_of_head in ((330, ("Very", "good")), (400, ("Rather", "good")), (470, ("Not", "good"))):
        words += [(x, 700 - 11 * n, 10, line) for n, line in enumerate(lines_of_head)]
    asked = [
        (["How we answered your", "questions on the telephone"], 0),
        (["The hours of the office"], 2),
        (["The room in which you had", "to wait"], 1),
    ]
    fields, y = [], 660
    for question, on in asked:
        words += [(72, y - 12 * n, 10, line) for n, line in enumerate(question)]
        middle = y - 6 * (len(question) - 1)
        fields += [
            box(x + 8, middle - 2, "/AS/Yes" if k == on else "/AS/Off") for k, x in enumerate((330, 400, 470))
        ]
        y -= 40
    read = doctwill.load(form(tmp_path / "house.pdf", words, fields)).content
    assert "|  | Very good | Rather good | Not good |" in read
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
