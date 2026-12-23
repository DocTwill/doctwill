"""What stands below the words of an item and belongs to it stands inside the item, on the page, in XML and in plain text."""

from pathlib import Path

import doctwill
import pytest
from test_plain_passages import named

ROOT = Path(__file__).resolve().parents[3]
MARKDOWN = """1. Install:

   Some words
   over two lines.

   ```sh
   make
     test
   ```

   | a | b |
   | - | - |
   | 1 | 2 |

2. Next

   - nested

     below nested

   after nested
3. Last

   ## Title

Outside.
"""


def shown(name, data, to):
    page = doctwill.convert(named(name, data), to=to)
    return page.split("<body>\n")[1].split("</body>")[0] if to == "html" else page


def test_the_page_of_a_markdown_file():
    assert shown("steps.md", MARKDOWN.encode(), "html") == (
        '<ol>\n<li value="1">Install:\n<p>Some words\nover two lines.</p>\n'
        "<pre><code>make\n  test</code></pre>\n"
        "<table>\n<tr><th>a</th><th>b</th></tr>\n<tr><td>1</td><td>2</td></tr>\n</table>\n</li>\n"
        '<li value="2">Next\n<ul>\n<li>nested\n<p>below nested</p>\n</li>\n</ul>\n<p>after nested</p>\n</li>\n'
        '<li value="3">Last\n<h2>Title</h2>\n</li>\n</ol>\n<p>Outside.</p>\n'
    )


def test_the_text_of_a_markdown_file():
    assert shown("steps.md", MARKDOWN.encode(), "text") == (
        "1. Install:\n\n  Some words\n  over two lines.\n\n  make\n    test\n\n  a\tb\n  1\t2\n\n"
        "2. Next\n  - nested\n\n    below nested\n\n  after nested\n\n3. Last\n\n  Title\n\nOutside.\n"
    )


def test_the_schema_knows_what_an_item_holds():
    etree = pytest.importorskip("lxml.etree")
    xml = shown("steps.md", MARKDOWN.encode(), "xml")
    assert '<item number="2">Next\n<list>\n<item>nested\n<p>below nested</p>\n</item>\n</list>\n' in xml
    assert '<pre language="sh">make\n  test</pre>' in xml
    schema = etree.XMLSchema(etree.parse(str(ROOT / "docs" / "convert.xsd")))
    schema.assertValid(etree.fromstring(xml.encode()))


def test_the_items_of_a_web_page():
    page = (
        b"<ol><li><p>one</p><p>more of one</p></li><li>two<pre>a\n  b</pre></li><li>three</li></ol><p>end</p>"
    )
    assert shown("page.html", page, "html") == (
        '<ol>\n<li value="1">one\n<p>more of one</p>\n</li>\n<li value="2">two\n'
        "<pre><code>a\n  b</code></pre>\n</li>\n"
        '<li value="3">three</li>\n</ol>\n<p>end</p>\n'
    )


def test_a_line_that_stands_further_out_ends_the_item():
    page = shown("notes.txt", b"- one\n\n  more\n\n still outside\n\n- two\n", "html")
    assert page == (
        "<ul>\n<li>one\n<p>more</p>\n</li>\n</ul>\n<p>still outside</p>\n<ul>\n<li>two</li>\n</ul>\n"
    )


def test_a_line_right_below_an_item_goes_on_with_it_in_a_markdown_file():
    assert "<li>one\ntwo</li>" in shown("lazy.md", b"- one\ntwo\n", "html")
    # A person who types a text means what the lines look like.
    assert "<li>one</li>\n</ul>\n<p>two</p>" in shown("lazy.txt", b"- one\ntwo\n", "html")
