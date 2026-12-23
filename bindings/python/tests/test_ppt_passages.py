"""The title of a slide heads the passages of that slide in the binary format, and of no other one."""

import struct

import doctwill
from test_hidden_pictures import ppt_holder, ppt_record
from test_ppt_hidden_shapes import build_deck, chars, text_header, text_shape


def title(text):
    form = ppt_record(0xF00A, struct.pack("<II", 1024, 0), instance=1, version=2)
    return ppt_holder(0xF004, form, ppt_holder(0xF00D, text_header(0), chars(text)))


def test_a_title_heads_all_of_its_slide_and_nothing_of_the_next(tmp_path):
    path = tmp_path / "a.ppt"
    slides = [
        [title("Pumps"), text_shape("A pump lifts water.")],
        # No title, and then one that the file lists behind the text.
        [text_shape("A valve holds it back.")],
        [text_shape("A mill grinds corn."), title("Mills"), text_shape("Its wheel turns slowly.")],
    ]
    path.write_bytes(build_deck(slide_shapes=slides[0], more_slides=slides[1:]))
    (item,) = doctwill.ingest(path)
    texts = ["## Pumps\nA pump lifts water.", "A valve holds it back."]
    texts.append("## Mills\nA mill grinds corn.\nIts wheel turns slowly.")
    assert [chunk["text"] for chunk in item.chunks] == ["\n\n".join(texts)]
    # A passage for each slide.
    (item,) = doctwill.ingest(path, chunk_size=15)
    assert [chunk["text"] for chunk in item.chunks] == texts
    assert [chunk["context"] for chunk in item.chunks] == [["Pumps"], [], ["Mills"]]
