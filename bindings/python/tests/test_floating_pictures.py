"""A picture that floats beside the text of an RTF file is a property of its shape, and is read like the others.

The files are built here as Word writes them. The recognizer is a stand-in in this process: nothing leaves it.
"""

import io

import doctwill
import pytest


def scan(text, size=(420, 160)):
    image = pytest.importorskip("PIL.Image")
    draw = pytest.importorskip("PIL.ImageDraw")
    font = pytest.importorskip("PIL.ImageFont")
    page = image.new("RGB", size, "white")
    draw.Draw(page).text((20, 50), text, fill="black", font=font.load_default(size=32))
    out = io.BytesIO()
    page.save(out, format="PNG")
    return out.getvalue()


class Reader:
    provider = "stand-in"
    model = "widths"
    markdown = False

    def __init__(self):
        self.seen = []

    def recognize(self, picture, neighbors):
        width = int.from_bytes(picture[16:20], "big")
        self.seen.append(width)
        return {"text": f"PICTURE {width}", "confidence": 95.0}


def blip(width):
    return r"{\pict{\*\picprop}\picwgoal6300\pichgoal2400\pngblip " + scan("PUMPS", (width, 160)).hex() + "}"


def shape(*properties, result=""):
    """A shape in the form of Word 97 and later, with a copy for older readers."""
    values = "".join(r"{\sp{\sn " + name + r"}{\sv " + value + "}}" for name, value in properties)
    return (
        r"{\shp{\*\shpinst\shpleft100\shptop100\shpright6400\shpbottom2500\shpbxcolumn\shpbypara\shpwr1"
        + values
        + r"}{\shprslt"
        + result
        + "}}"
    )


def rtf(*parts):
    return (r"{\rtf1\ansi Before\par " + "".join(parts) + r" Beside it\par After\par}").encode()


def read(data):
    reader = Reader()
    doc = doctwill.load_bytes("letter.rtf", data, ocr=reader)
    return doc, reader


def texts(doc):
    return [doc.content[b["start"] : b["end"]] for b in doc.to_dict()["blocks"]]


def test_a_picture_beside_the_text_is_read_behind_its_paragraph():
    data = rtf(shape(("shapeType", "75"), ("pib", blip(420)), ("fLine", "0")))
    doc, reader = read(data)
    assert reader.seen == [420] and texts(doc) == ["Before", "Beside it", "PICTURE 420", "After"]
    (reading,) = doc.to_dict()["readings"]
    assert (reading["status"], reading["object"]) == ("read", "picture")
    # Without OCR the file reads as it always did.
    plain = doctwill.load_bytes("letter.rtf", data)
    assert texts(plain) == ["Before", "Beside it", "After"] and not plain.to_dict().get("readings")


def test_the_copy_for_older_readers_is_not_read_again():
    copy = r"{\*\do\dobxcolumn\dobypara\dprect}" + blip(421)
    doc, reader = read(rtf(shape(("pib", blip(420)), result=copy)))
    assert reader.seen == [420] and doc.content.count("PICTURE") == 1


def test_pictures_in_a_group_are_all_read():
    inner = r"{\shp{\*\shpinst{\sp{\sn pib}{\sv " + blip(422) + r"}}}}"
    group = r"{\shpgrp{\*\shpinst\shpleft0\shptop0\shpright6400\shpbottom2500" + inner + "}}"
    _, reader = read(rtf(shape(("pib", blip(420))), group))
    assert reader.seen == [420, 422]


@pytest.mark.parametrize("before", [True, False])
def test_a_hidden_shape_keeps_its_picture_to_itself(before):
    hidden, picture = ("fHidden", "1"), ("pib", blip(420))
    _, reader = read(rtf(shape(*((hidden, picture) if before else (picture, hidden)))))
    assert reader.seen == []
    _, reader = read(rtf(r"{\v " + shape(picture) + "}", r"{\deleted " + shape(picture) + "}"))
    assert reader.seen == []


def test_other_properties_with_a_picture_are_no_picture_of_the_text():
    # A shape can keep the pattern of its fill or its line as a picture although neither shows.
    _, reader = read(rtf(shape(("fillBlip", blip(420)), ("fFilled", "0"), ("lineFillBlip", blip(421)))))
    assert reader.seen == []
