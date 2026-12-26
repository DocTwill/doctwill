"""A repeated marginal text box on a PPTX notes page is not the speaker's notes."""

import io
import re
import zipfile

import doctwill
import pytest
from pptx import Presentation

LABEL = "Winter session"
SPOKEN = "Keep the audience involved"


def deck(tmp_path, placed, *, body="", extra=False, duplicate=False, bottom=True, hidden=False):
    slides = Presentation()
    for i in range(len(placed)):
        slide = slides.slides.add_slide(slides.slide_layouts[5])
        slide.shapes.title.text = f"Slide {i + 1}"
        slide.notes_slide.notes_text_frame.text = body
    original = io.BytesIO()
    slides.save(original)
    path = tmp_path / "labels.pptx"

    def box(i, left):
        offset = (
            f'<a:off x="{left}" y="8600000"/><a:ext cx="3400000" cy="350000"/>' if left is not None else ""
        )
        note = f"<a:p><a:r><a:t>Question {i}</a:t></a:r></a:p>" if extra else ""
        stamp = "<a:p><a:r><a:t>Winter </a:t></a:r><a:r><a:t>session</a:t></a:r></a:p>"
        paragraphs = note + stamp if bottom else stamp + note
        return (
            f'<p:sp><p:nvSpPr><p:cNvPr id="24" name="Label" hidden="{int(hidden)}"/>'
            '<p:cNvSpPr txBox="1"/><p:nvPr/></p:nvSpPr>'
            f"<p:spPr><a:xfrm>{offset}</a:xfrm></p:spPr><p:txBody><a:bodyPr/>{paragraphs}</p:txBody></p:sp>"
        )

    with zipfile.ZipFile(original) as old, zipfile.ZipFile(path, "w") as new:
        for name in old.namelist():
            data = old.read(name)
            match = re.fullmatch(r"ppt/notesSlides/notesSlide(\d+).xml", name)
            if match:
                i = int(match[1])
                left = placed[i - 1]
                if left is not False:
                    boxes = box(i, left) * (2 if duplicate else 1)
                    data = data.replace(b"</p:spTree>", boxes.encode() + b"</p:spTree>")
            new.writestr(name, data)
    return path


def outputs(path):
    doc = doctwill.load(path)
    (item,) = doctwill.ingest(path)
    count = lambda d: d.get("notes", 0)
    assert count(doc.metadata.get("hidden_content", {})) == count(item.hidden_content or {})
    return (
        count(item.hidden_content or {}),
        [p["text"] for p in item.chunks],
        [u["text"] for p in item.chunks for u in p.units],
    )


@pytest.mark.parametrize("boxes", [[100] * 4, [100, 100, False, 100, False], [100] * 12])
def test_a_repeated_label_alone_does_not_create_speaker_notes(tmp_path, boxes):
    count, passages, units = outputs(deck(tmp_path, boxes))
    assert count == 0
    assert all(LABEL not in s and "Notes\n" not in s for s in passages + units)


@pytest.mark.parametrize("bottom", [False, True])
def test_real_lines_around_a_repeated_label_survive(tmp_path, bottom):
    count, passages, units = outputs(deck(tmp_path, [100] * 5, body=SPOKEN, extra=True, bottom=bottom))
    assert count == 5
    for out in (passages, units):
        assert LABEL not in "\n".join(out)
        for i in range(1, 6):
            assert any(f"Question {i}" in s for s in out)
    assert sum(s.count(SPOKEN) for s in passages) == 5


@pytest.mark.parametrize(
    "placements",
    [
        [100, 100],
        [100, 100, False, False],
        [100, 100, 100, False, False, False],
        [100, 200, 300, 400],
        [None] * 4,
    ],
)
def test_no_majority_at_one_position_keeps_the_text(tmp_path, placements):
    count, passages, _ = outputs(deck(tmp_path, placements))
    expected = sum(x is not False for x in placements)
    assert count == expected
    assert sum(s.count(LABEL) for s in passages) == expected


def test_same_words_in_the_body_are_still_a_note(tmp_path):
    count, passages, _ = outputs(deck(tmp_path, [100] * 4, body=LABEL))
    assert count == 4
    assert sum(s.count(LABEL) for s in passages) == 4


def test_two_copies_on_one_page_do_not_give_three_votes(tmp_path):
    count, passages, _ = outputs(deck(tmp_path, [100, 100, False, False], duplicate=True))
    assert count == 2 and any(LABEL in s for s in passages)


def test_hidden_text_boxes_never_supply_notes(tmp_path):
    count, passages, units = outputs(deck(tmp_path, [100] * 4, hidden=True))
    assert count == 0 and all(LABEL not in s for s in passages + units)
