"""What the style sheets in a web page or a mail take off the screen stays out of the text."""

import time

import doctwill
import pytest

LEFT_OUT = "Left out {} hidden part{} of the page that nothing on it shows."


def page(css, body):
    return f"<!DOCTYPE html><html><head><style>{css}</style></head><body><p>SEEN</p>{body}</body></html>"


def read(name, html):
    if name == "page.html":
        return doctwill.load_bytes(name, html.encode())
    head = 'Subject: SEEN\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset="utf-8"\r\n\r\n'
    return doctwill.load_bytes(name, (head + html).encode())


@pytest.mark.parametrize(
    ("css", "body"),
    [
        # The line for the list of an inbox, as mail templates have it
        (
            ".preheader {display: none !important; visibility: hidden; mso-hide: all; font-size: 1px;}",
            '<span class="preheader">LEAK</span>',
        ),
        ("#Note{display:none}", '<p id="Note">LEAK</p>'),
        ("nav, .Menu , footer em { DISPLAY : NONE }", "<nav>LEAK</nav><footer>SEEN <em>LEAK</em></footer>"),
        ("div.off > p span{display:none}", '<div class="big off"><p>SEEN <b><span>LEAK</span></b></p></div>'),
        ("<!-- /* } */ .off{color:red;display:none} -->", '<b class="off">LEAK</b>'),
        ('.a::before{content:"}"} .off{display:none}', '<b class="off">LEAK</b>'),
        (
            r".sm\:hide{display:none} .\31 0{display:none}",
            '<b class="sm:hide">LEAK</b><b class="10">LEAK</b>',
        ),
        ("@media screen{.off{display:none}}", '<b class="off">LEAK</b>'),
        ("@layer base{@media all{.off{display:none}}}", '<b class="off">LEAK</b>'),
        # The stronger rule counts, and the later of two that are as strong.
        (".off{display:block}.off{display:none}", '<b class="off">LEAK</b>'),
        ("b.off{display:none}.off{display:block}", '<b class="off">LEAK</b>'),
        (
            ".off{display:none!important}#b{display:block}",
            '<b class="off" id="b" style="display:block">LEAK</b>',
        ),
        ("@layer base{#b{display:block}}.off{display:none}", '<b class="off" id="b">LEAK</b>'),
        # What a print of the page shows does not show on a screen.
        (
            ".off{display:none}",
            '<div class="off" style="visibility:hidden">LEAK <b style="visibility:visible">LEAK</b></div>',
        ),
        # Rows, cells, columns, pictures and entries
        (
            ".off{display:none}",
            "<table><tr><th>SEEN<th class=off>LEAK<tr><td>SEEN<td class=off>LEAK<tr class=off><td>LEAK<td>LEAK</table>",
        ),
        (
            ".off{display:none}",
            "<table><col><col class=off><tr><th>SEEN</th><th>LEAK</th></tr><tr><td>SEEN</td><td>LEAK</td></tr></table>",
        ),
        (
            ".off{display:none}",
            '<ul><li>SEEN</li><li class="off">LEAK</li></ul><img class="off" src="a.png" alt="LEAK">',
        ),
        # The class of an element as an attribute, as templates for old mail programs ask for it
        ('td[class="wide off"], [class*="hide-"]{display:none}', '<b class="hide-all">LEAK</b>'),
        # A rule about another element, or about a part of this one, brings nothing back.
        (".off{display:none} p::after{display:block}", '<p class="off">LEAK</p>'),
        (
            '.off{display:none!important}@media (max-width:600px){*[class="wide"]{display:block!important}}',
            '<p class="off">LEAK</p>',
        ),
        (".a{color:red; &:hover{color:blue}} .off{display:none}", '<p class="off">LEAK</p>'),
        # Elements side by side that look the same
        (".off{display:none}", "SEEN<b class=off>LEAK</b><b class=off>LEAK</b><b class=off>LEAK</b> SEEN"),
        ("", "SEEN<span style='display:none'>LEAK</span><span style='display:none'>LEAK</span>"),
        (
            "",
            "SEEN<sup hidden>LEAK</sup><sup hidden>LEAK</sup> <i hidden>LEAK</i><em hidden>LEAK</em><i>SEEN</i>",
        ),
        ('[class="off b"]{display:none}', '<b class="b off">SEEN</b><b class="off b">LEAK</b>'),
        (
            ".off{display:none}",
            "<b>SEEN</b><i class=off><b>LEAK</b></i><b>SEEN</b><b class=off>LEAK</b><b>SEEN</b>",
        ),
        # The line for the list of an inbox without `display`: from Outlook and from all others
        ("", '<div style="max-height:0; overflow:hidden; mso-hide:all;" aria-hidden="true">LEAK</div>'),
        (
            "",
            '<span style="mso-hide:all;font-size:0;max-height:0px;overflow:hidden !important">LEAK <b>LEAK</b></span>',
        ),
    ],
)
@pytest.mark.parametrize("name", ["page.html", "mail.eml"])
def test_what_a_rule_hides_stays_out(name, css, body, tmp_path):
    html = page(css, body)
    doc = read(name, html)
    shown = html.count("SEEN") + (name == "mail.eml")
    assert (doc.content.count("LEAK"), doc.content.count("SEEN")) == (0, shown)
    assert any(warning.startswith("Left out ") for warning in doc.warnings)
    assert sum(doc.metadata["hidden_content"].values()) >= 1
    path = tmp_path / name
    path.write_bytes(
        html.encode() if name == "page.html" else b"Content-Type: text/html\r\n\r\n" + html.encode()
    )
    (item,) = doctwill.ingest([path])
    passages = " ".join(chunk["text"] for chunk in item.chunks)
    assert "SEEN" in passages and "LEAK" not in passages
    assert "LEAK" not in str(list(item.records()))


@pytest.mark.parametrize(
    ("css", "body"),
    [
        # On paper or on a small screen only
        ("@media print{.a{display:none}}", '<b class="a">SEEN</b>'),
        ("@media only screen and (max-width: 600px){.a{display:none!important}}", '<b class="a">SEEN</b>'),
        ("@supports (display:grid){.a{display:none}}", '<b class="a">SEEN</b>'),
        # Something else can show it: another screen, a pointer, a state, or a style of its own.
        (".a{display:none}@media (max-width:600px){.a{display:block}}", '<b class="a">SEEN</b>'),
        (
            ".a{display:none}.menu:hover .a{display:block}",
            '<div class="menu">SEEN <b class="a">SEEN</b></div>',
        ),
        (".a{display:none}.a.open{display:block}", '<b class="a">SEEN</b>'),
        ("#a{display:none}#a:target{display:block}", '<b id="a">SEEN</b>'),
        (".a{display:none}", '<b class="a" style="display:inline">SEEN</b>'),
        (".a{display:none}b.a{display:inline}", '<b class="a">SEEN</b>'),
        (
            '.a{display:none}.a[aria-hidden="false"]{display:block}',
            '<b class="a" aria-hidden="true">SEEN</b>',
        ),
        ('.a[data-view=""]{display:none}', '<b class="a" data-view="">SEEN</b>'),
        # The page's own program handles it.
        (".a{display:none}", '<b class="more a">SEEN</b><script>$("p .a, .b").show()</script>'),
        (".a{display:none}", '<b class="a">SEEN</b><button data-bs-target=".a">SEEN</button>'),
        (".a{display:none}", '<b class="a">SEEN</b><b class="a">SEEN</b><i data-target=".a">SEEN</i>'),
        # Elements that no rule names
        (".a{display:none}", '<b class="A">SEEN</b><b class="aa">SEEN</b><i id="a">SEEN</i>'),
        ("ul > .a{display:none} p .a{display:none}", '<ul><li><b class="a">SEEN</b></li></ul>'),
        # Only Internet Explorer 6 knew an element around the page.
        ("* html .a, .b html{display:none}", '<b class="a">SEEN</b>'),
        # Not a style sheet that counts
        (
            "</style><style media=print>.a{display:none}</style><style type=text/x>.a{display:none}",
            '<b class="a">SEEN</b>',
        ),
        ("</style><noscript><style>.a{display:none}</style></noscript><style>", '<b class="a">SEEN</b>'),
        (
            "</style><style id=a>.a{display:none}</style><script>document.getElementById('a').remove()</script><style>",
            '<b class="a">SEEN</b>',
        ),
        # A button that only Outlook shows in another way, a menu that is folded, and a box with a height
        (
            "",
            '<a style="mso-hide:all;color:#fff">SEEN</a><div style="max-height:0;overflow:hidden">SEEN</div>',
        ),
        ("", '<div style="max-height:0;overflow:hidden;mso-hide:all;max-height:40px">SEEN</div>'),
        ("", '<div style="max-height:0;mso-hide:all">SEEN</div>'),
        # A sheet that ends too early
        (".a{display:none", '<b class="b">SEEN</b>'),
        (".b{color:red} .a{display", '<b class="a">SEEN</b>'),
    ],
)
def test_what_can_come_to_the_screen_stays(css, body):
    html = page(css, body)
    doc = read("page.html", html)
    assert doc.content.count("SEEN") == html.count("SEEN")
    assert doc.warnings == []


def test_a_page_that_shows_nothing_yet_is_read():
    doc = read("page.html", "<style>body{display:none}</style><body><p>SEEN</p></body>")
    assert doc.content == "SEEN"
    assert len(doc.warnings) == 1


def test_what_is_left_out_is_counted():
    body = '<p class="off">one</p><p class="off">two</p>'
    doc = read("page.html", page(".off{display:none}", body))
    assert doc.warnings == [LEFT_OUT.format(2, "s")]
    assert doc.metadata["hidden_content"] == {"text": 2}


def test_many_rules_and_elements_take_little_time():
    # Each element has the name that each rule asks for, below another that no element has.
    rules = "".join(f".x{i} .y .z .a{{display:none}}" for i in range(3000))
    body = "<div class=y>" * 60 + '<b class="a z">SEEN</b>' * 3000
    doc = read("page.html", page(f"{rules}.off{{display:none}}", f'<b class="off">LEAK</b><p>SEEN</p>{body}'))
    assert "LEAK" not in doc.content
    assert doc.content.count("SEEN") >= 2


def test_a_rule_that_wins_spares_the_weaker_ones():
    """Each of 30,000 elements went through 60,000 rules that could not win any more."""

    def seconds(name):
        rules = ".a{display:none!important}" + f".{name}{{display:none}}" * 60_000
        html = page(rules, "<p>SEEN</p>" + '<p class="a">LEAK</p>' * 30_000)
        start = time.process_time()
        content = read("page.html", html).content
        assert "SEEN" in content and "LEAK" not in content
        return time.process_time() - start

    other, same = seconds("c"), seconds("a")
    assert same < 3 * other + 1, (other, same)
