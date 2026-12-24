"""Long fixed-width padding has a token count and can be cut into passages."""

import json

import doctwill
import pytest
from doctwill._native import _TokenCounter, count_tokens, token_ends
from test_office_text import paragraph, word


@pytest.mark.parametrize(("blank", "width"), [(" ", 128), ("\t", 16), ("\xa0", 8), ("\u3000", 16)])
def test_padding_counts_and_offsets_use_the_same_tokens(blank, width):
    # One blank goes with the next word. Keep a whole number of repeated tokens before it.
    length = 1 << 20
    text = "East" + blank * (length + 1) + "West"
    last = blank + "West"
    expected = [4] + list(range(4 + width, 5 + length, width))
    expected.extend(4 + length + end for end in token_ends(last))
    assert token_ends(text) == expected
    counter = _TokenCounter()
    n = len(expected)
    assert count_tokens(text) == counter(text) == counter.lines(text) == n
    assert counter.fits(text, n) and not counter.fits(text, n - 1)
    assert counter.proves_fit(text, n) and not counter.proves_fit(text, n - 1)


def test_padding_in_json_does_not_bypass_the_packet_limit():
    counter = _TokenCounter()
    for n in (999_998, 999_999, 1_000_100):
        packet = {"text": "East" + " " * n + "West"}
        size = count_tokens(json.dumps(packet, separators=(",", ":")))
        assert counter.fits_json(packet, size)
        assert not counter.fits_json(packet, size - 1)


@pytest.mark.parametrize("extension", ["txt", "csv", "html", "docx"])
@pytest.mark.parametrize("pattern", ["{}East West", "East{}West", "East West{}"])
def test_padding_does_not_lose_the_words_around_it(tmp_path, extension, pattern):
    text = pattern.format(" " * 1_000_100)
    path = tmp_path / f"stations.{extension}"
    if extension == "docx":
        path.write_bytes(word(paragraph(text)))
    elif extension == "html":
        path.write_text(f"<pre>{text}</pre>", encoding="utf-8")
    elif extension == "csv":
        path.write_text(f'Route,Zone\n"{text}",North\n', encoding="utf-8")
    else:
        path.write_text(text, encoding="utf-8")

    chunks = doctwill.convert(path, to="chunks")
    result = "".join(chunk["text"] for chunk in chunks)
    assert 0 <= result.find("East") < result.find("West")
    assert all(count_tokens(chunk["text"]) <= 4096 for chunk in chunks)


@pytest.mark.parametrize("blank", ["\t", "\xa0"])
def test_other_padding_in_passages(tmp_path, blank):
    path = tmp_path / "stations.txt"
    path.write_text(f"East{blank * 1_000_100}West", encoding="utf-8")
    (doc,) = doctwill.ingest(path)
    assert doc.status == "ok"
    assert "".join(packet["text"] for packet in doc.chunks).split() == ["East", "West"]
    assert len({packet["id"] for packet in doc.chunks}) == len(doc.chunks)
    for packet in doc.chunks:
        assert count_tokens(packet["text"]) <= 4096
        encoded = json.dumps(packet, ensure_ascii=False, separators=(",", ":"))
        assert count_tokens(encoded) <= 8 * 4096


def test_tabs_that_fit_the_packet_stay_in_one_piece(tmp_path):
    path = tmp_path / "stations.txt"
    text = "East" + "\t" * 15_000 + "West"
    path.write_text(text, encoding="utf-8")
    (chunk,) = doctwill.convert(path, to="chunks")
    assert chunk["text"] == text
