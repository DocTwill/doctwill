"""A standalone first-slide subject can name later passages."""

import doctwill
import pytest
from test_office_text import deck, shape


@pytest.mark.parametrize(
    ("subject", "keep"),
    [
        ("Northern transit plan 2032", True),
        ("Annual Safety Review", True),
        ("Water Supply Strategy", True),
        ("7 October 2029", False),
        ("March 12, 2030", False),
        ("Agenda and introductions", False),
        ("Coastal route maintenance", True),
        ("Taylor Anderson", False),
        ("16 March 2027", False),
        ("Agenda for today", False),
        ("Welcome", False),
    ],
)
def test_only_a_cover_title_is_carried_to_later_slides(tmp_path, subject, keep):
    path = tmp_path / "brief.pptx"
    body = "The committee will discuss the proposed inspection windows and revised service arrangements. "
    path.write_bytes(
        deck(
            shape(subject, kind="title"),
            *(shape(f"Phase {i}", kind="title") + shape(body * 5) for i in range(2, 8)),
        )
    )
    (item,) = doctwill.ingest(path, chunk_size=128)
    later = [p for p in item.chunks if body.strip() in p["text"] and subject not in p["text"]]
    assert later
    for packet in later:
        assert (subject in packet.get("index_text", "")) == keep, packet.get("document")
