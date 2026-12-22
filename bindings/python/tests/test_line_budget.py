"""Growing a passage must not measure all its prefixes."""

from doctwill._native import count_tokens
from doctwill.ingestion import _Tokens
from doctwill.layout import DocumentGraph


def test_short_lines_cost_one_pass_over_their_text():
    graph = DocumentGraph("lectures.txt", "d")
    for i in range(5000):
        graph.add("text", str(i % 7), {"line": i + 1})
    tokens = _Tokens()
    counted = []

    def measure(text):
        counted.append(len(text))
        return tokens(text)

    measure._line_tokens = tokens.lines
    chunks = graph.chunks(4096, measure=measure)
    assert [len(c.block_ids) for c in chunks] == [2048, 2048, 904]
    assert sum(counted) <= sum(len(c.text) for c in chunks)


def test_internal_line_breaks_headings_and_splits_match_whole_passage_measurement():
    graph = DocumentGraph("inventaire.txt", "d")
    root = graph.add("heading", "Entrées\n2026", {})
    for i in range(90):
        graph.add("text", ("a\n\nb", "débit", "水槽", "🚰" * 13, "x\n")[i % 5], {"page": i // 20}, root)
    for limit in (9, 24, 63, 128, 257):
        tokens = _Tokens()

        def measure(text, tokens=tokens):
            return tokens(text)

        before = graph.chunks(limit, measure=measure)
        measure._line_tokens = tokens.lines
        assert graph.chunks(limit, measure=measure) == before


def test_short_passages_skip_tokenization_and_custom_measures_still_see_newlines():
    graph = DocumentGraph("notes.txt", "d")
    for i, text in enumerate(("東京", "à", "a", "b")):
        graph.add("text", text, {"line": i + 1})

    def upper(text):
        return len(text.encode())

    def unexpected(line):
        raise AssertionError(f"no need to tokenize {line!r}")

    upper._line_tokens = unexpected
    assert len(graph.chunks(13, measure=upper)) == 1
    assert len(graph.chunks(4, measure=lambda s: len(s.replace("\n", "")))) == 2
    assert graph.chunks(5, measure=count_tokens) == graph.chunks(5, measure=lambda s: count_tokens(s))
