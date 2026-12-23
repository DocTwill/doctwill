"""A comment in a Markdown file is shown by no viewer. The Markdown and the passages keep the file's own text."""

import re

import doctwill
import pytest

TEXT = """# Plan

<!-- toc -->

Water <!-- SECRET one --> runs.

<!--
# SECRET two

| SECRET | three |
| --- | --- |
- SECRET four

Table 1: SECRET eight
-->

- a <!-- SECRET five -->
<!-- SECRET six -->
- b

| Part | Size |
| --- | --- |
| Valve <!-- SECRET seven --> | 5 |

`<!-- code -->` and \\<!-- typed -->

```
<!-- also code -->
```

Last <!-- open
"""


@pytest.fixture
def path(tmp_path):
    path = tmp_path / "plan.md"
    path.write_text(TEXT)
    return path


@pytest.mark.parametrize("to", ["html", "text", "xml"])
def test_no_page_shows_a_comment(path, to):
    page = doctwill.convert(path, to=to)
    assert "SECRET" not in page and "toc" not in page
    if to != "text":
        page = re.sub(r"<[^>]*>", "", page).replace("&lt;", "<").replace("&gt;", ">")
    for kept in ("Water runs.", "<!-- code --> and <!-- typed -->", "<!-- also code -->", "Last <!-- open"):
        assert kept in page


def titles(document):
    text = document.content.encode()
    return [text[b["start"] : b["end"]].decode() for b in document.blocks if b["kind"] == "heading"]


def test_a_comment_has_no_title_and_no_table(path):
    document = doctwill.load(path)
    assert document.content == TEXT == doctwill.convert(path, to="markdown")
    assert titles(document) == ["# Plan"] and len(document.tables) == 1


def test_a_comment_inside_front_matter_or_code_is_text(tmp_path):
    path = tmp_path / "a.md"
    path.write_text("---\ntitle: a\n---\n    <!-- code -->\n\n~~~\n<!-- one\n~~~\n\n# Title\n\n-->\n")
    document = doctwill.load(path)
    assert titles(document) == ["# Title"]
    assert "&lt;!-- code --&gt;" in doctwill.convert(path, to="html")
