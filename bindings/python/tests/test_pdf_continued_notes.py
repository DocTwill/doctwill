"""Keep a footnote with its own page after the text it explains."""

import doctwill
import pytest
from test_pdf_overleaf import FOURTH, LAST, MORE, ROOM, THIRD, WORDS, broken, lines, pages, small


@pytest.mark.parametrize("label", ["1", "2.", "(3)"])
def test_a_numbered_note_follows_the_continuing_sentence(tmp_path, label):
    halves = broken(MORE, ROOM)
    note = f"{label} The chart lists every warehouse and its capacity."
    doc = pages(
        tmp_path, [*lines(WORDS, THIRD), *halves[:2], "", *small(note)], [*halves[2:], *lines(LAST, FOURTH)]
    )
    assert MORE in doc.content
    assert doc.content.index(MORE) < doc.content.index(note) < doc.content.index(LAST)
    raw = doc.content.encode()
    blocks = [(raw[b["start"] : b["end"]].decode(), b["source"]["page"]) for b in doc.blocks]
    assert (note, 1) in blocks
    assert (" ".join(halves[2:]), 2) in blocks
    (item,) = doctwill.ingest(tmp_path / "a.pdf")
    words = " ".join(" ".join(p["text"] for p in item.chunks).split())
    assert MORE in words and words.index(MORE) < words.index(note)
