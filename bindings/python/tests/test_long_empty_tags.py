"""XML lets an empty element have an end tag of its own: `<p:ph></p:ph>` is `<p:ph/>`. ONLYOFFICE writes all so."""

import io
import re

import doctwill
from pptx import Presentation
from test_speaker_note_lists import rewritten


def look(path):
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    passages = [(packet["text"], [unit["text"] for unit in packet.units]) for packet in item.chunks]
    return (
        doc.content,
        doc.blocks,
        doc.metadata["hidden_content"],
        passages,
        item.hidden_content,
        item.warnings,
    )


def test_a_deck_reads_the_same_with_end_tags_on_its_empty_elements(tmp_path):
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[1])
    slide.shapes.title.text = "Zeitplan"
    body = slide.placeholders[1].text_frame
    body.text = "Goals"
    deeper = body.add_paragraph()
    deeper.text, deeper.level = "Costs", 1
    slide.notes_slide.notes_text_frame.text = "Say hello"
    data = io.BytesIO()
    deck.save(data)
    short, long = tmp_path / "short.pptx", tmp_path / "long.pptx"
    short.write_bytes(data.getvalue())
    parts = r"ppt/(slide|notes)\w+/\w+\.xml"
    end = lambda xml: re.sub(r"<([\w:]+)([^<>]*?)/>", r"<\1\2></\1>", xml)
    long.write_bytes(rewritten(data.getvalue(), parts, end))
    assert look(short) == look(long)
    assert doctwill.load(long).content == "## Zeitplan\n\n- Goals\n  - Costs"
    (passage,) = doctwill.convert(long, to="chunks")
    assert passage["text"] == "## Zeitplan\n- Goals\n  - Costs\nNotes\nSay hello"
