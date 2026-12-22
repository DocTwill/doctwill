"""Passages are measured in o200k tokens without counting the same text again and again."""

import doctwill
from doctwill import ingestion
from doctwill._native import _TokenCounter, count_tokens, token_ends
from doctwill.layout import _split


def test_a_passage_measured_line_by_line_is_never_below_its_exact_count():
    texts = [
        "Pump P-1\nflows 12 l/s\n\n  at 3 bar.",
        "| a | b |\n| --- | --- |\n| 1 | 2 |",
        "水泵\n流量 12 公升\n",
        "x\n" * 50,
        "naïve café\n🚰 water\n",
    ]
    tokens = ingestion._Tokens()
    for text in texts:
        assert tokens(text) >= count_tokens(text)
    assert tokens("one line") == count_tokens("one line")


def test_ingest_counts_each_line_of_a_long_table_about_once(tmp_path, monkeypatch):
    path = tmp_path / "flows.csv"
    rows = [f"P-{n},{n * 7} l/s,valve V-{n % 13},checked {n % 28 + 1} March" for n in range(3000)]
    path.write_text("pump,flow,valve,note\n" + "\n".join(rows))
    counted = []

    def counting(text):
        counted.append(len(text))
        return count_tokens(text)

    monkeypatch.setattr(ingestion, "count_tokens", counting)
    (doc,) = doctwill.ingest(path, chunk_size=384)
    assert len(doc.chunks) > 20
    # Measuring every passage again as it grows by one row would count the table many times over.
    assert sum(counted) < 3 * path.stat().st_size


def test_a_passage_that_grows_by_lines_is_measured_from_what_it_extends(monkeypatch):
    seen = []

    def counting(line):
        seen.append(line)
        return count_tokens(line)

    monkeypatch.setattr(ingestion, "count_tokens", counting)
    tokens = ingestion._Tokens()
    text = "Pumps"
    for n in range(2000):
        text += f"\nP-{n} runs at {n * 7} l/s" + ("\n" if n % 50 == 0 else "")
        value = tokens(text)
        if n % 97 == 0:
            assert value == _fresh(text)
    assert value == _fresh(text)
    # Each new line is counted once; measuring the whole passage again each time would count 2,000,000.
    assert len(seen) < 3 * 2000
    # A text that does not extend the last one by a line break is measured whole.
    assert tokens("Pumps\nP-0 runs") == _fresh("Pumps\nP-0 runs")
    assert tokens("Pumps\nP-0 runs at 0 l/sX\nmore") == _fresh("Pumps\nP-0 runs at 0 l/sX\nmore")
    assert tokens("Pump\ns") == _fresh("Pump\ns")


def test_measuring_keeps_no_line_of_a_document_after_its_read(tmp_path):
    # The lines that a measure keeps belong to one document and go with it; none stays in the module.
    secret = "Ledger 7Q-XK4: owed to Harbour Pumps, 18,240.55"
    path = tmp_path / "ledger.txt"
    path.write_text("\n".join(f"{secret} on day {n}" for n in range(400)), encoding="utf-8")
    (doc,) = doctwill.ingest(path, chunk_size=64)
    assert doc.status == "ok" and len(doc.chunks) > 3
    for name, value in vars(ingestion).items():
        if isinstance(value, (str, tuple, list, dict)):
            assert secret not in repr(value), name
        info = getattr(value, "cache_info", None)
        assert info is None or info().currsize == 0, name
    # Two documents measured at once keep apart what each has seen.
    first, second = ingestion._Tokens(), ingestion._Tokens()
    assert first("a\nb") == second("a\nb") and first.last[0] == "a\nb" and second("c\nd") == first("c\nd")
    assert first.count is not second.count and first.last is not second.last


def test_each_line_is_counted_alone_with_one_token_for_its_break():
    lines = _TokenCounter().lines
    assert lines("") == 0 and lines("\n") == 1 and lines("\n\n") == 2
    long = "| Pump P-1 | 水槽 | naïve café | 12.5 l/s | checked on 3 March |"
    for text in (
        "one line",
        "a\n",
        "\nb",
        "a \n b",
        "x=\n\n=x",
        "\r\n\r\n",
        f"{long}\n{long}\n\n{long}",
        "🔧\n" * 9,
    ):
        assert lines(text) == lines(text) == _fresh(text)


def _fresh(text):
    lines = text.split("\n")
    return sum(count_tokens(line) for line in lines if line) + len(lines) - 1


def test_token_ends_count_characters_and_end_with_the_text():
    assert token_ends("") == []
    text = " ".join(f"pump{n} moves {n * 7} litres through valve V-{n}." for n in range(50))
    ends = token_ends(text)
    assert len(ends) == count_tokens(text) and ends[-1] == len(text) and ends == sorted(set(ends))
    # A token that ends inside a character ends after it: every offset cuts between characters.
    wide = "水泵 pompe à eau 🚰 " * 20
    ends = token_ends(wide)
    assert len(ends) == count_tokens(wide) and ends[-1] == len(wide) and ends == sorted(ends)


def test_a_long_line_is_cut_where_its_tokens_end_with_few_measurements():
    text = " ".join(f"pump{n} moves {n * 7} litres through valve V-{n}." for n in range(400))
    calls = []

    def measure(s):
        calls.append(s)
        return count_tokens(s)

    measure.token_ends = token_ends
    parts = list(_split(text, "Pumps\n", 120, measure))
    assert "".join(p.removeprefix("Pumps\n") for p in parts) == text
    assert all(p.startswith("Pumps\n") and count_tokens(p) <= 120 for p in parts)
    assert len(calls) <= 2 * len(parts)
    # Halving finds cuts as good, with many more measurements.
    slow = []
    plain = list(_split(text, "Pumps\n", 120, lambda s: slow.append(s) or count_tokens(s)))
    assert all(count_tokens(p) <= 120 for p in plain) and len(slow) > 6 * len(plain)
    assert abs(len(plain) - len(parts)) <= 1
