"""A mail whose HTML version holds a table: the plain version has its cells one after the other."""

import time
from email.message import EmailMessage

import doctwill
import pytest

ROWS = """
<tr><td rowspan="2"><p>Region</p></td><td colspan="2"><p>Orders</p></td><td rowspan="2"><p>Contact</p></td></tr>
<tr><td><p>Spring</p></td><td><p>Summer</p></td></tr>
<tr><td rowspan="2"><p>North</p></td><td><p>118</p></td><td><p>127</p></td><td><p>Ada Lind</p></td></tr>
<tr><td><p>219</p></td><td><p>226</p></td><td><p>Bo Kern</p></td></tr>
"""
PLAIN = """Hello all,

here are the orders, see https://example.org/a/b?c=1 for more.

Region

Orders

Contact

Spring

Summer

North

118

127

Ada Lind

219

226

Bo Kern

Kind regards
Eva
"""


def page(table, more=""):
    return (
        "<html><head><style>p {margin: 0}</style></head><body><p>Hello all,</p><p>here are the <b>orders</b>, see "
        f'<a href="https://example.org/a/b?c=1">here</a> for more.</p><table>{table}</table>{more}'
        "<p>Kind regards<br>Eva</p></body></html>"
    )


def mail(plain, html, picture=False):
    message = EmailMessage()
    message["Subject"] = "Orders"
    message["From"] = "Eva <eva@example.org>"
    message.set_content(plain)
    message.add_alternative(html, subtype="html")
    if picture:
        message.get_payload()[1].add_related(b"\x89PNG\r\n\x1a\n", "image", "png", cid="<logo@example.org>")
    return message.as_bytes()


def passages(tmp_path, data):
    (tmp_path / "orders.eml").write_bytes(data)
    (item,) = doctwill.ingest(tmp_path / "orders.eml")
    return "\n".join(packet["text"] for packet in item.chunks)


@pytest.mark.parametrize("picture", [False, True])
def test_a_table_is_read_from_the_html_version(tmp_path, picture):
    data = mail(PLAIN, page(ROWS, '<img src="cid:logo@example.org">' if picture else ""), picture)
    doc = doctwill.load_bytes("orders.eml", data, include_table_cells=True)
    (table,) = doc.tables
    cells = {c["text"]: (c["row"], c["column"], c["rowspan"], c["colspan"]) for c in table["cells"]}
    assert cells["Orders"] == (1, 2, 1, 2)
    assert cells["North"] == (3, 1, 2, 1)
    assert cells["226"] == (4, 3, 1, 1)
    # Nothing is said twice.
    assert doc.content.count("Bo Kern") == doc.content.count("Kind regards") == 1
    text = passages(tmp_path, data)
    assert "| Region | Orders / Spring | Orders / Summer | Contact |" in text
    assert "| North | 219 | 226 | Bo Kern |" in text


@pytest.mark.parametrize(
    ("plain", "table"),
    [
        # A name and its value in each row: the plain version says it as well.
        (
            "Date: 4 May\nPlace: Oslo\nKind regards",
            "<tr><td>Date</td><td>4 May</td></tr><tr><td>Place</td><td>Oslo</td></tr>",
        ),
        # A table that only places the parts of the page
        (
            "Date: 4 May\nPlace: Oslo\nKind regards",
            "<tr><td></td><td><p>Date: 4 May</p></td><td></td></tr><tr><td></td><td>Place: Oslo</td><td></td></tr>",
        ),
        # The plain version says things that the HTML version leaves out.
        (
            (
                "The meeting moves to Tuesday. Bring your notes, the old plan and a drawing of the bridge.\n"
                "Lunch is at noon in the small hall; tell Mia before Friday if you cannot eat nuts or fish."
            ),
            ROWS,
        ),
    ],
)
def test_the_plain_version_stays_where_it_says_all(plain, table):
    data = mail(plain, page(table))
    doc = doctwill.load_bytes("orders.eml", data)
    assert not doc.tables
    assert doc.content.count(plain.splitlines()[0]) == 1
    assert "here are the" not in doc.content


def test_a_stub_gives_way_to_the_table():
    data = mail("Your program cannot show this message.", page(ROWS))
    doc = doctwill.load_bytes("orders.eml", data)
    assert len(doc.tables) == 1
    assert "Your program" not in doc.content


def test_the_selected_page_keeps_internal_anchors():
    links = '<h2 id="orders">Order summary</h2><a href="#orders">Continue</a>'
    doc = doctwill.load_bytes("orders.eml", mail(PLAIN, page(ROWS, links)))
    assert len(doc.tables) == 1
    anchors = doc.metadata["internal_anchors"]
    assert anchors["fragments"] == ["orders"]
    block = doc.blocks[anchors["ids"]["orders"]]
    assert "Order summary" in doc.content.encode()[block["start"] : block["end"]].decode()


def test_the_selected_page_keeps_picture_slots_and_visibility():
    from base64 import b64encode

    from test_ocr_objects import read, scan

    uri = "data:image/png;base64," + b64encode(scan("Scheme")).decode()
    more = f'<img src="{uri}"><span hidden>Private</span>'
    data = mail(PLAIN, page(ROWS, more))
    plain = doctwill.load_bytes("orders.eml", data)
    extracted = doctwill.load_bytes("orders.eml", data, extract_images=True)
    doc, _, reader = read("orders.eml", data)
    for view in [plain, extracted, doc]:
        assert len(view.tables) == 1 and "Private" not in view.content
        assert view.metadata["hidden_content"] == {"text": 1}
    assert not plain.images and not plain.readings
    assert len(extracted.images) == 1
    assert len(reader.seen) == 1 and "PICTURE 1" in doc.content


def test_words_of_the_plain_version_alone_are_counted(tmp_path):
    def counts(plain):
        doc = doctwill.load_bytes("orders.eml", mail(plain, page(ROWS)))
        assert doc.warnings == [] and len(doc.tables) == 1
        return doc.metadata.get("hidden_content")

    assert counts(PLAIN) is None
    assert counts(PLAIN + "Strictly confidential\n") == {"words": 2}
    # The message is not less complete for that.
    (tmp_path / "orders.eml").write_bytes(mail(PLAIN + "Confidential\n", page(ROWS)))
    (item,) = doctwill.ingest(tmp_path / "orders.eml")
    assert item.status == "ok" and item.hidden_content == {"words": 1}


def test_versions_inside_of_versions_are_read_once():
    """Each level of a message can hold a plain version and the next level. The page in the last one counts at each."""
    rows = "".join(f"<tr><td>Port {n}</td><td>{n}</td><td>{n + 1}</td></tr>" for n in range(6000))
    text = "\n".join(f"Port {n}\n{n}\n{n + 1}" for n in range(6000))

    def nested(levels):
        inner = f"Content-Type: text/html; charset=utf-8\n\n{page(rows)}\n"
        for level in range(levels):
            mark = f"=={level}=="
            inner = (
                f'Content-Type: multipart/alternative; boundary="{mark}"\n\n--{mark}\n'
                f"Content-Type: text/plain; charset=utf-8\n\nHello all, here are the orders\n{text}\n--{mark}\n"
                f"{inner}\n--{mark}--\n"
            )
        return f"Subject: Orders\nFrom: eva@example.org\nMIME-Version: 1.0\n{inner}".encode()

    def seconds(data):
        start = time.perf_counter()
        doc = doctwill.load_bytes("orders.eml", data)
        assert len(doc.tables) == 1 and doc.content.count("Port 5999") == 1
        return time.perf_counter() - start

    once, often = (min(seconds(data) for _ in range(3)) for data in (nested(1), nested(24)))
    # The plain versions alone are 24 times as long.
    assert often < 12 * once


def test_a_table_over_the_limits_leaves_the_plain_version():
    data = mail(PLAIN, page(ROWS + '<tr><td colspan="16000">x</td><td colspan="16000">y</td></tr>'))
    doc = doctwill.load_bytes("orders.eml", data)
    assert not doc.tables
    assert "Bo Kern" in doc.content
