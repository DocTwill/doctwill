"""Printed pages in plain text files, with form feeds between them and lines that repeat beside these."""

import doctwill
import pytest

FEED = "\f"


def load(text, name="notes.txt"):
    return doctwill.load_bytes(name, text.encode())


def printed(
    bodies,
    head="RFC 9999            Pumps            May 2026",
    foot="Lin        Standards Track       [Page {}]",
):
    pages = []
    for i, body in enumerate(bodies, 1):
        top = f"{head.format(i)}\n\n\n" if i > 1 else ""
        pages.append(f"{top}{body}\n\n\n\n{foot.format(i)}\n")
    return f"{FEED}\n".join(pages)


def margins(doc):
    return [(line["page"], line["place"], line["text"]) for line in doc.metadata.get("page_furniture", [])]


def test_lines_that_repeat_beside_a_form_feed_are_left_out():
    text = printed(["   A pump moves water", "   from one tank", "   to another one", "   and back."])
    doc = load(text)
    assert margins(doc) == [
        (2, "footer", "Lin Standards Track [Page 2]"),
        (3, "header", "RFC 9999 Pumps May 2026"),
        (3, "footer", "Lin Standards Track [Page 3]"),
        (4, "header", "RFC 9999 Pumps May 2026"),
        (4, "footer", "Lin Standards Track [Page 4]"),
    ]
    # The first copy stays, and each other line keeps its place.
    words = " ".join(doc.content.replace("\f", " ").split())
    assert words == (
        "A pump moves water Lin Standards Track [Page 1] RFC 9999 Pumps May 2026 from one tank to another one and back."
    )
    lines = text.split("\n")
    assert all(lines[b["source"]["first"] - 1].strip() for b in doc.blocks)
    assert len(doc.content.split("\n")) == len(lines) == doc.metadata["line_count"]


@pytest.mark.parametrize("foot", ["Page {}", "- {} -", "[Page {}]", "{}"])
def test_lines_that_only_number_the_pages_all_go(foot):
    doc = load(printed(["Water", "Oil", "Seals", "Shafts"], head="", foot=foot))
    assert doc.content.split() == ["Water", "Oil", "Seals", "Shafts"]
    assert [page for page, place, _ in margins(doc) if place == "footer"] == [1, 2, 3, 4]


def test_left_and_right_pages_can_differ():
    pages = [f"text {'abcdefgh'[i]}\n\n{'Pumps' if i % 2 else 'Care of Pumps'} {i + 1}\n" for i in range(8)]
    doc = load(FEED.join(pages))
    assert doc.content.split() == [
        *["text", "a", "Care", "of", "Pumps", "1", "text", "b"],
        *[word for c in "cdefgh" for word in ("text", c)],
    ]


@pytest.mark.parametrize(
    "text",
    [
        # Two pages show no habit.
        printed(["one", "two"]),
        # Names of columns stand directly above their rows.
        FEED.join(f"Part   Weight\nSeal {i}   {i} g\nShaft   9 g" for i in range(5)),
        # Lines that change in other ways than a page number are text.
        FEED.join(f"Town {i * 7}\n\nLeeds {i}\n\nTotal {i * 3}\n" for i in range(5)),
        # No form feed
        printed(["one", "two", "three", "four"]).replace(FEED, ""),
        # The only line of a page is its text.
        FEED.join(f"Page {i}\n" for i in range(1, 6)),
        FEED.join(["  Seal"] * 5),
    ],
)
def test_other_lines_stay(text):
    doc = load(text)
    assert margins(doc) == []
    assert doc.content == text


def test_passages_go_on_over_a_page_break(tmp_path):
    path = tmp_path / "pumps.txt"
    bodies = [f"   Pump {'abcdefghij'[i]} moves water from one tank to the next tank." for i in range(10)]
    path.write_text(printed(bodies), encoding="utf-8")
    (item,) = doctwill.ingest([path])
    text = "\n".join(chunk["text"] for chunk in item.chunks)
    assert text.count("[Page") == 1 and text.count("RFC 9999") == 1
    assert all(body.strip() in text for body in bodies)
