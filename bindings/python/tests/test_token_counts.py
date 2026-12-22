"""Ingestion and the ordinary o200k encoder agree for whole strings and table rows."""

import random

from doctwill._native import _TokenCounter, count_tokens, token_ends


def test_document_counter_agrees_with_the_ordinary_encoder():
    measure = _TokenCounter()
    texts = [
        "",
        "Water, WATER, WaterValve, ISO9001 for 11/12/2024.",
        "it's I'll HE'D we've YOU'RE we're we're'not",
        "| 4237.12 |  -92 | pump P-3 | code2024 |\n",
        '{"id":"g10","span":[23848,23901],"line":302}',
        "\x00\fAir\r\n/@@ \t  4\r\r/\nZ\n\n",
        "水槽 / débit 1.52 m³/s, ٠٣٩ and 👩‍🔧",
        "12٢⅓ ₄⑥",
        "  \r\n \r\t \f\n   ",
        "\x1c\x1d\x1e\x1f",
        "m" * 5000,
        "!" * 140,
    ]
    for text in texts:
        assert measure(text) == count_tokens(text) == len(token_ends(text))
    for n in range(1000):
        for digits in {str(n), str(n).zfill(2), str(n).zfill(3)}:
            assert measure(digits) == count_tokens(digits) == 1


def test_count_matches_across_spaces_suffixes_and_case_changes():
    rng = random.Random(38261)
    alphabet = "aBcDEf'RE'Ve've'LL's \t\t\v\r\n:/,{}|_-.? 0123456789"
    measure = _TokenCounter()
    for _ in range(3000):
        text = "".join(rng.choices(alphabet, k=rng.randrange(1, 170)))
        assert measure(text) == count_tokens(text), repr(text)
    for byte in range(128):
        text = chr(byte).join(("a", "B", "12", "$", "one", "TWO", " "))
        assert measure(text) == count_tokens(text)


def test_count_matches_in_every_script():
    """The counter cuts text itself. The encoder cuts it with a regular expression."""
    measure = _TokenCounter()
    around = (
        "{0}",
        "a{0}b",
        "A{0}B",
        " {0}x",
        "{0}{0}'S",
        "7{0}8",
        "!{0}\r\n/",
        "\xa0{0}\u0301Q",
        "DZ\u01c5{0}q",
    )
    # One character of each part of every block, as well as those on both sides of a class.
    for start in range(128, 0x110000, 47 * 256):
        for code in range(start, start + 47 * 256, 47):
            if not 0xD800 <= code < 0xE000 and code < 0x110000:
                text = around[code % len(around)].format(chr(code))
                assert measure(text) == count_tokens(text), ascii(text)
    rng = random.Random(90417)
    pieces = [
        *"aZ's \t\n\r/!-09",
        *"éÉßŞşıİſǅǈʰªº",  # letters with and without case
        *"дЖαΩאبक表格あア한",
        *"\u0301\u0903\u20dd\u200d\ufe0f",  # marks and joiners
        *"²½Ⅲ٣७５〇㊉",
        *"\x85\xa0\u2003\u2028\u3000",  # spaces
        *"…—“”·€№→✅👩🔧\ue000\uffff\U000e0001",
        "'re",
        "'\u017f",
        "'LL",
        "'ve",
        "  ",
        "ABC",
        "word",
        "\u0915\u093f",
    ]
    for _ in range(12_000):
        text = "".join(rng.choices(pieces, k=rng.randrange(1, 24)))
        assert measure(text) == count_tokens(text), ascii(text)


def test_the_answer_to_a_limit_is_exact_in_every_script():
    counter = _TokenCounter()
    text = "水槽 débit — 1.52 m³/s ٠٣٩ 👩\u200d🔧 it\u2019s IT'\u017f\n" * 40
    n = count_tokens(text)
    assert counter(text) == n
    for limit in (0, 1, n - 1, n, n + 1, len(text.encode()) - 1, len(text.encode())):
        assert counter.fits(text, limit) == counter.proves_fit(text, limit) == (n <= limit)


def test_distinct_identifiers_and_long_words_do_not_depend_on_cache_space():
    measure = _TokenCounter()
    for i in range(10_000):
        name = "".join(chr(97 + (i // p) % 26) for p in (1, 26, 676))
        text = f"{name} {name} {name}"
        assert measure(text) == count_tokens(text)
    for text in ("".join(["measure"] * 80), "Åland 12 €", "abc! abc!"):
        assert measure(text) == count_tokens(text)


def test_packet_size_shortcut_only_accepts_text_that_fits():
    counter = _TokenCounter()
    # A whitespace run followed by a number can take one more token
    # than the same run at the end of the input.
    for left in ("ZZ   1", "one   2", "42,043", "A's", "Ⅲ", "₃", "e\\n"):
        for right in ("\x81", "é", "工", "５", "\u0301", "✅"):
            for text in (left + right, right + left, f'"{left}{right} 13.6 {left}"'):
                assert not counter.proves_fit(text, count_tokens(text) - 1)
                assert counter.proves_fit(text, len(text.encode()))
    text = "Temperature 492.18 on rack " * 80 + "測定"
    assert counter.proves_fit(text, count_tokens(text) + 16)


def test_table_cut_and_passage_share_exact_row_counts():
    import doctwill

    lines = [f"水槽 {i},Åland {i % 3},🫧" for i in range(70)]
    data = ("Source,Destination,Type\n" + "\n".join(lines)).encode()
    doc = doctwill.load_bytes("transfer.csv", data, include_table_cells=True)
    counter = _TokenCounter()
    parts = doc._table_passages(0, 128, "", counter=counter)
    assert len(parts) > 2 and parts == doc._table_passages(0, 128, "")
    for body, *_ in parts:
        for line in body.split("\n"):
            for text in (line, line[:-1], line + "X", line + "\n" + line):
                assert counter(text) == count_tokens(text)
    # A caller-supplied measure keeps control over table cutting.
    assert doc._table_passages(0, 128, "", len, counter) == doc._table_passages(0, 128, "", len)


def test_packet_bounds_match_exact_count_on_both_sides_of_limit():
    counter = _TokenCounter()
    rng = random.Random(4879)
    alphabet = " A's\t\t:\n\r0٣4.７d_EZ/&#_Ⅲş́一ッé🚰"
    for _ in range(600):
        body = "".join(rng.choices(alphabet, k=rng.randrange(1, 160)))
        text = f"{body} 5,003 12=✅ 4 {body}1234"
        n = count_tokens(text)
        assert not counter.fits(text, n - 1)
        assert counter.fits(text, n)
    text = "🗒" + '"sheet":"Floor","row":12345,' * 8000 + " Ä"
    n = count_tokens(text)
    for limit in (0, 4096, n - 1, n, len(text.encode())):
        assert counter.fits(text, limit) == (n <= limit)
    assert counter.fits("", 0)
