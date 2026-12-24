"""The JSON of a packet is written natively, and says what the Python encoder says."""

import json
import random

import pytest

pytest.importorskip("doctwill._native", reason="requires the installed native module")
from doctwill import agent
from doctwill._native import _json, _json_within, _TokenCounter, count_tokens
from doctwill.layers import ChunkPacket


def _python(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=False, allow_nan=False)


def _values(rng):
    """Values of every kind that a packet holds, with what JSON has to escape."""
    letters = [chr(n) for n in range(160)] + [
        "\u2028",
        "\ufeff",
        "水",
        "ß",
        "🔧",
        "\U0010ffff",
        "word ",
        '"',
        "\\",
    ]
    numbers = [
        0,
        -0.0,
        0.1,
        1e16,
        1e15,
        123456789012345680.0,
        1e-4,
        1e-5,
        5e-324,
        -1.7976931348623157e308,
        2.5,
    ]
    numbers += [2**63 - 1, -(2**63), 7, -1, True, False, None]

    def text():
        return "".join(rng.choices(letters, k=rng.randrange(12)))

    def value(depth):
        kind = rng.randrange(8 if depth < 5 else 5)
        if kind < 3:
            return text()
        if kind < 5:
            return rng.choice([*numbers, rng.uniform(-1e6, 1e6), rng.random() * 10 ** rng.randrange(-30, 30)])
        if kind == 5:
            return [value(depth + 1) for _ in range(rng.randrange(5))]
        return {text(): value(depth + 1) for _ in range(rng.randrange(5))}

    return value


def test_the_native_writer_writes_what_the_python_encoder_writes():
    value = _values(random.Random(7))
    for _ in range(4000):
        made = value(0)
        assert _json(made) == _python(made), made
    deep = nested = []
    for _ in range(31):
        nested.append([])
        nested = nested[0]
    assert _json(deep) == _python(deep)


class _Name(str):
    __slots__ = ()


@pytest.mark.parametrize("odd", [2**63, 10**40, (1, "a"), {1: "a"}, {None: 2}, _Name("pump"), "\ud800"])
def test_what_only_the_python_encoder_knows_is_left_to_it(odd):
    counter = _TokenCounter()
    for value in (odd, [1, odd], {"a": {"b": odd}}):
        assert _json(value) is None and _json_within(value, 4096) is None
        assert agent._encode(value) == _python(value)
    assert counter.fits_json({"a": odd}, 4) is None


def test_what_json_does_not_have_is_refused_as_before():
    within = []
    within.append(within)
    for odd, error in ((float("nan"), "Out of range"), (float("-inf"), "Out of range"), (within, "Circular")):
        assert _json([odd]) is None
        with pytest.raises(ValueError, match=error):
            agent._encode({"a": odd})
    with pytest.raises(TypeError):
        agent._encode({"a": object()})


def test_a_packet_fits_at_exactly_the_tokens_of_its_json():
    value = _values(random.Random(8))
    counter = _TokenCounter()
    for _ in range(1500):
        packet = {"text": value(0), "data": value(0)}
        tokens = count_tokens(_python(packet))
        assert counter.fits_json(packet, tokens) and not counter.fits_json(packet, tokens - 1)
        # A finished passage is a dictionary of a class of its own, and is measured without the Python encoder too.
        passage = ChunkPacket(packet, headings=set())
        assert counter.fits_json(passage, tokens) is True and counter.fits_json(passage, tokens - 1) is False


def test_the_length_of_a_value_is_decided_only_where_it_is_certain():
    value = _values(random.Random(9))
    decided = 0
    for _ in range(4000):
        made = value(0)
        size = len(_python(made))
        for limit in (0, size // 2, size - 1, size, size + 3, 2 * size, 1024):
            found = _json_within(made, limit)
            assert found is None or found == (size <= limit), (made, limit)
            decided += found is not None
        assert agent._repeatable(made) == (size <= agent._REPEATED)
    assert decided > 15_000
    # The points of a long outline are not all looked at.
    assert _json_within([[0.5, 1.5]] * 10**6 + [float("nan")], 1024) is False


def test_plain_cell_allowance_covers_the_actual_compact_packet():
    # The native reader writes these keys between quotes, with no spaces.
    # Only complete pieces of the ordinary tokenizer may be discounted.
    for part in ("cell", "value", "field", '":"', '","', '"},{"'):
        assert count_tokens(part) == 1
    rng = random.Random(57)
    fields = ["Name", "Sales 2027", "X", "ID", "Qty 123456789", "alpha 水 2"]
    for n in (1, 2, 8, 64, 128, 511, 1001):
        cells = [
            {
                "cell": f"AB{r}",
                "value": rng.choice(["15", "a", "1 0", "Order no. 42", "2️⃣3", "5e-8", "1.23", str(r * 3001)]),
                "field": rng.choice(fields),
            }
            for r in range(n)
        ]
        charge = _TokenCounter.cell_bound(cells)
        assert charge is not None
        packet = {"data": {"sheet": "A", "cells": []}, "context_nodes": [], "links": []}
        initial = count_tokens(_python(packet))
        packet["data"]["cells"] = cells
        assert count_tokens(_python(packet)) <= initial + charge


@pytest.mark.parametrize("value", ["", " quoted", 'a"b', "a\\b", "a\tb", "ü", None, False, 23])
def test_an_uncertain_cell_always_uses_the_full_counter(value):
    assert _TokenCounter.cell_bound([{"cell": "A1", "value": value}]) is None
    assert _TokenCounter.cell_bound([{"cell": "A1", "value": "3", "shown": "USD 3"}]) is None
