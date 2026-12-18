"""Damage notices describe the extraction, never words a user can cite."""

import io
import zipfile

import doctwill
from test_office_text import deck, paragraph, shape, word


def damaged(raw, name, cut):
    out = io.BytesIO()
    with zipfile.ZipFile(io.BytesIO(raw)) as source, zipfile.ZipFile(out, "w") as target:
        for part in source.namelist():
            body = source.read(part)
            if part == name:
                if not cut:
                    continue
                body = body[: len(body) * 2 // 3]
            target.writestr(part, body)
    return out.getvalue()


def test_an_unreadable_slide_keeps_its_position_and_no_report_in_the_text(tmp_path):
    data = deck(shape("Lampe"), shape("Stuhl"), shape("Mauer"))
    for cut in (False, True):
        path = tmp_path / "deck.pptx"
        path.write_bytes(damaged(data, "ppt/slides/slide2.xml", cut))
        doc = doctwill.load(path)
        assert doc.content.split() == ["Lampe", "Mauer"]
        assert doc.metadata["incomplete"] and doc.metadata["slide_count"] == 3
        assert [b["source"]["slide"] for b in doc.blocks] == [1, 3]
        assert any("slide2.xml" in w for w in doc.warnings)
        (item,) = doctwill.ingest(path)
        assert item.status == "partial"
        assert all("unreadable" not in c["text"] for c in item.chunks)


def test_a_torn_word_document_retains_the_readable_paragraphs():
    raw = word("".join(paragraph(t) for t in ["Anfang", "Mitte", "Ende", "Fin"]))
    doc = doctwill.load_bytes("note.docx", damaged(raw, "word/document.xml", True))
    assert doc.content.split() == ["Anfang", "Mitte"]
    assert doc.metadata["incomplete"] and any("document.xml" in w for w in doc.warnings)


def test_the_author_can_write_about_an_unreadable_part():
    literal = "[skipped unreadable part /word/document.xml]"
    data = word(paragraph(literal))
    doc = doctwill.load_bytes("original.docx", data)
    assert "skipped unreadable part /word/document.xml" in doc.content
    assert not doc.warnings
