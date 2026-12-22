"""Speaker notes stay out of the text of a document, which counts them. The passages of a PPTX, PPT or PPS deck
give the notes of each shown slide after its own text, labelled Notes, as a search unit of their own."""

import io
import json
import struct
import zipfile

import doctwill
import pytest
from pptx import Presentation
from test_hidden_pictures import compound_file, padded, ppt_group, ppt_holder, ppt_record, ppt_shape
from test_opendocument import SPACES

PRIVATE = "PrivateRépétition"
# The notes of a hidden slide, which no output gives.
HIDDEN = "VerborgenNotiz"


def pptx():
    deck = Presentation()
    for i, note in enumerate([PRIVATE + "\n再讀", "  \n ", None, HIDDEN]):
        slide = deck.slides.add_slide(deck.slide_layouts[5])
        slide.shapes.title.text = f"Public {i}"
        if note is not None:
            slide.notes_slide.notes_text_frame.text = note
        if i == 3:
            slide._element.set("show", "0")
    data = io.BytesIO()
    deck.save(data)
    return data.getvalue()


def odp():
    data = io.BytesIO()
    annotation = "<office:annotation><text:p>Review</text:p></office:annotation>"
    page = '<draw:frame presentation:class="page-number"><text:p>2</text:p></draw:frame>'
    notes = [
        (
            f'<draw:frame presentation:class="notes"><draw:text-box><text:p>{PRIVATE}</text:p>'
            "<text:p>再讀</text:p></draw:text-box></draw:frame>"
        ),
        page + "<text:p>  </text:p>" + annotation,
        "<draw:page-thumbnail/>",
        f"<text:p>{PRIVATE}</text:p>",
    ]
    pages = ""
    for i, text in enumerate(notes):
        attr = ' presentation:visibility="hidden"' if i == 3 else ""
        pages += (
            f"<draw:page{attr}><text:p>Public {i}</text:p>"
            f"<presentation:notes>{text}</presentation:notes></draw:page>"
        )
    with zipfile.ZipFile(data, "w") as archive:
        archive.writestr("mimetype", "application/vnd.oasis.opendocument.presentation")
        archive.writestr(
            "content.xml",
            f"<office:document-content {SPACES}><office:body><office:presentation>{pages}"
            "</office:presentation></office:body></office:document-content>",
        )
    return data.getvalue()


def ppt_note(text):
    # Tx_TYPE_NOTES. Other text on the slide is ordinary visible text.
    records = ppt_record(0x0F9F, struct.pack("<I", 2)) + ppt_record(0x0FA0, text.encode("utf-16-le"))
    return ppt_holder(0xF004, ppt_holder(0xF00D, records))


def ppt_slides(*slides):
    """A PPT deck of (shapes, hidden) slides."""
    records = []
    for shapes, hide in slides:
        info = ppt_record(0x03F9, bytes(10) + struct.pack("<H", 4 if hide else 0) + bytes(4))
        records.append(ppt_holder(0x03EE, info, ppt_holder(0x040C, ppt_holder(0xF002, ppt_group(*shapes)))))
    return compound_file({"PowerPoint Document": padded(b"".join(records))})


def ppt():
    notes = [[PRIVATE, "再讀"], ["   "], [], [HIDDEN]]
    return ppt_slides(
        *(([ppt_shape(text=f"Public {i}"), *map(ppt_note, texts)], i == 3) for i, texts in enumerate(notes))
    )


@pytest.mark.parametrize(("ext", "make"), [("odp", odp), ("ppt", ppt), ("pps", ppt), ("pptx", pptx)])
def test_notes_are_counted_per_slide_including_hidden_slides(tmp_path, ext, make):
    path = tmp_path / ("slides." + ext)
    path.write_bytes(make())
    doc = doctwill.load(path)
    assert doc.metadata["slide_count"] == 4
    expected = {"slides": 1, "notes": 2}
    assert doc.metadata.get("hidden_content") == expected
    assert "Public 0" in doc.content and "Public 3" not in doc.content
    result = json.loads(doctwill.convert(path, to="json"))
    assert result["metadata"]["hidden_content"] == expected
    for text in (str(doc.to_dict()), str(result), doctwill.convert(path)):
        assert PRIVATE not in text and HIDDEN not in text
    chunks = doctwill.convert(path, to="chunks")
    assert chunks and chunks[0]["packet"]["document"]["hidden_content"] == expected
    (item,) = doctwill.ingest(path)
    assert item.status == "ok", item.warnings
    assert item.hidden_content == expected
    # The notes of a hidden slide are left out with it.
    assert HIDDEN not in str(chunks) + repr(item)
    if ext == "odp":
        # The OpenDocument reader gives its passages no notes.
        assert PRIVATE not in str(chunks) + repr(item)
        return
    # The notes of a shown slide follow its own text, labelled, and cite the notes of that slide.
    (packet,) = item.chunks
    title = "## " * (ext == "pptx")
    assert packet["text"] == f"{title}Public 0\nNotes\n{PRIVATE}\n再讀\n\n{title}Public 1\n\n{title}Public 2"
    (note,) = [e for e in packet["evidence"] if e["type"] == "notes"]
    assert note["slide"] == 1 and packet["text"][slice(*note["span"])] == f"{PRIVATE}\n再讀"
    found = {packet["text"][slice(*u["span"])]: u["source_ids"] for u in packet.units}
    assert found == {
        f"{title}Public 0": ["g1"],
        f"Notes\n{PRIVATE}\n再讀": [note["id"]],
        f"{title}Public 1": ["g3"],
        f"{title}Public 2": ["g4"],
    }
    assert [c["packet"]["text"] for c in chunks] == [packet["text"]]


def test_a_blank_notes_part_has_no_omission(tmp_path):
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[5])
    slide.shapes.title.text = "La page"
    slide.notes_slide.notes_text_frame.text = "  \n\t"
    path = tmp_path / "blank.pptx"
    deck.save(path)
    assert "hidden_content" not in doctwill.load(path).metadata
    assert not next(doctwill.ingest(path)).hidden_content


def test_count_survives_an_empty_deck_with_no_passages(tmp_path):
    deck = Presentation()
    slide = deck.slides.add_slide(deck.slide_layouts[6])
    slide.notes_slide.notes_text_frame.text = HIDDEN
    slide._element.set("show", "0")
    path = tmp_path / "only.pptx"
    deck.save(path)
    (item,) = doctwill.ingest(path)
    assert item.hidden_content == {"slides": 1, "notes": 1}
    assert not item.chunks
    assert HIDDEN not in repr(item)


def test_a_slide_that_shows_nothing_but_has_notes_gives_a_passage_of_its_notes(tmp_path):
    deck = Presentation()
    blank = deck.slides.add_slide(deck.slide_layouts[6])
    blank.notes_slide.notes_text_frame.text = "Begrüßung:\vZiele des Projekts nennen."
    titled = deck.slides.add_slide(deck.slide_layouts[5])
    titled.shapes.title.text = "Zeitplan"
    path = tmp_path / "talk.pptx"
    deck.save(path)
    doc = doctwill.load(path)
    assert "Begrüßung" not in doc.content
    assert doc.warnings == ["No text in slide 1: only speaker notes, which are not included."]
    (item,) = doctwill.ingest(path)
    # The passages give the notes, so the reader's warning does not hold for them; the text still counts them.
    assert item.hidden_content == {"notes": 1} and item.status == "ok" and not item.warnings
    (packet,) = item.chunks
    assert packet["text"] == "Notes\nBegrüßung:\nZiele des Projekts nennen.\n\n## Zeitplan"
    assert [(e["type"], e["slide"]) for e in packet["evidence"]] == [("notes", 1), ("slide", 2)]
    assert [packet["text"][slice(*u["span"])] for u in packet.units] == [
        "Notes\nBegrüßung:\nZiele des Projekts nennen.",
        "## Zeitplan",
    ]


@pytest.mark.parametrize("ext", ["ppt", "pps"])
def test_a_binary_slide_of_notes_alone_gives_them_line_by_line(tmp_path, ext):
    # A text atom ends a paragraph with a carriage return and a soft return with a vertical tab.
    talk = ppt_slides(
        ([ppt_note("Begrüßung:\vZiele nennen.\r\r  Danach Fragen.  ")], False),
        ([ppt_shape(text="Zeitplan")], False),
        ([ppt_shape(text="Anhang"), ppt_note(HIDDEN)], True),
    )
    path = tmp_path / f"talk.{ext}"
    path.write_bytes(talk)
    doc = doctwill.load(path)
    assert "Begrüßung" not in doc.content and HIDDEN not in doc.content
    assert doc.warnings == ["No text in slide 1: only speaker notes, which are not included."]
    (item,) = doctwill.ingest(path)
    assert item.hidden_content == {"slides": 1, "notes": 2} and item.status == "ok" and not item.warnings
    (packet,) = item.chunks
    assert packet["text"] == "Notes\nBegrüßung:\nZiele nennen.\nDanach Fragen.\n\nZeitplan"
    assert [(e["type"], e["slide"]) for e in packet["evidence"]] == [("notes", 1), ("slide", 2)]
    assert [packet["text"][slice(*u["span"])] for u in packet.units] == [
        "Notes\nBegrüßung:\nZiele nennen.\nDanach Fragen.",
        "Zeitplan",
    ]
    chunks = doctwill.convert(path, to="chunks")
    assert [c["packet"]["text"] for c in chunks] == [packet["text"]]


def test_the_warning_about_slides_of_notes_stays_unless_the_passages_give_every_one():
    from doctwill.ingestion import _spoken

    warning = "No text in slides 1-3, 7: only speaker notes, which are not included."
    assert _spoken(warning, {1, 2, 3, 7})
    assert not _spoken(warning, {1, 3, 7})
    assert not _spoken(
        "No text in slides 1-20 and 3 more: only speaker notes, which are not included.", set(range(99))
    )
    assert not _spoken("No text in slide 2: only pictures.", {2})
