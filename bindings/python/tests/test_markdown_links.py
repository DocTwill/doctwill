"""A Markdown file can write the address of a link apart from its words. The page has both together."""

import re
import time

import doctwill
import pytest

TEXT = """# Pumps, the [guide][g]

Read [the *guide*][G], the [FAQ][] or the [faq], and [this](https://example.org/x).

- see [here][g]

| Part | Page |
| --- | --- |
| Valve | [shop][s] |

[g]: https://example.org/guide "All pumps"
[Faq]: <https://example.org/faq>
  'Questions'
   [s]: https://example.org/shop?a=1&b=2

Kept are [x][none], [y], `[g]`, \\[g] and the text[^1]
[y]: https://example.org/none

```
[c]: https://example.org/code
```

[^1]: A note.
"""


@pytest.fixture
def path(tmp_path):
    path = tmp_path / "pumps.md"
    path.write_text(TEXT)
    return path


def links(page):
    found = re.findall(r'<a href="([^"]*)"(?: title="([^"]*)")?[^>]*>(.*?)</a>', page)
    return [
        (re.sub("<[^>]*>", "", words), address.replace("&amp;", "&"), title)
        for address, title, words in found
    ]


def test_a_link_has_the_address_of_its_label(path):
    guide, faq = ("https://example.org/guide", "All pumps"), ("https://example.org/faq", "Questions")
    assert links(doctwill.convert(path, to="html")) == [
        ("guide", *guide),
        ("the guide", *guide),
        ("FAQ", *faq),
        ("faq", *faq),
        ("this", "https://example.org/x", ""),
        ("here", *guide),
        ("shop", "https://example.org/shop?a=1&b=2", ""),
    ]


def test_the_lines_with_the_addresses_are_no_text_of_the_page(path):
    text = doctwill.convert(path, to="text")
    assert "the guide (https://example.org/guide), the FAQ (https://example.org/faq)" in text
    assert "All pumps" not in text and "Questions" not in text
    # What only looks like one stays as it is.
    for kept in (
        "[x][none], [y], [g], [g] and the text[^1]",
        "[y]: https://example.org/none",
        "[^1]: A note.",
    ):
        assert kept in text
    assert "[c]: https://example.org/code" in text


def test_the_markdown_and_the_passages_keep_the_text_of_the_file(path):
    assert doctwill.convert(path, to="markdown").strip() == TEXT.strip()
    assert "[the *guide*][G]" in "\n".join(chunk["text"] for chunk in doctwill.convert(path, to="chunks"))


@pytest.mark.parametrize(
    "make",
    [
        lambda n: "[a]: b\n" * n + "\n" + "[a] " * n,
        lambda n: "".join(f"[{i}]: b\n" for i in range(n)) + "\n" + "".join(f"[w][{i}] " for i in range(n)),
        lambda n: "[a]: b\n\n" + "[x " * n + "[a]" + "]" * n,
        lambda n: "[a]: b\n'" * n,
    ],
)
def test_many_of_them_take_no_longer_for_each(tmp_path, make):
    def spent(size):
        path = tmp_path / f"{size}.md"
        path.write_text(make(size))
        runs = []
        for _ in range(3):
            start = time.process_time()
            doctwill.convert(path, to="html")
            runs.append(time.process_time() - start)
        return min(runs)

    assert spent(80_000) < 10 * max(spent(20_000), 0.01)
