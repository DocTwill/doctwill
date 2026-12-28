import doctwill
from pptx import Presentation
from test_slide_comments import pptx


def test_show_comments_only_on_visible_slides(tmp_path):
    path = tmp_path / "plan.pptx"
    path.write_bytes(pptx())
    assert "Remark" not in doctwill.load(path).content
    doc = doctwill.load(path, include_slide_notes=True)
    assert doc.content.index("Public 0") < doc.content.index("Remark one") < doc.content.index("Public 1")
    assert "Remark two" in doc.content and "Remark three" in doc.content
    assert "Remark four" not in doc.content
    assert "## Comments" in doc.content


def test_notes_are_opt_in(tmp_path):
    deck = Presentation()
    for i in range(2):
        slide = deck.slides.add_slide(deck.slide_layouts[5])
        slide.shapes.title.text = f"Agenda {i}"
        slide.notes_slide.notes_text_frame.text = f"Speaker details {i}"
    path = tmp_path / "slides.pptx"
    deck.save(path)
    assert "Speaker details" not in doctwill.convert(path)
    text = doctwill.convert(path, include_slide_notes=True)
    assert (
        text.index("Agenda 0")
        < text.index("## Speaker notes")
        < text.index("Speaker details 0")
        < text.index("Agenda 1")
    )
    assert text.count("Speaker details") == 2
