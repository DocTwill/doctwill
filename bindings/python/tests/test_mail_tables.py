"""A mail whose HTML version holds a table: the plain version has its cells one after the other."""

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


def test_a_table_over_the_limits_leaves_the_plain_version():
    data = mail(PLAIN, page(ROWS + '<tr><td colspan="16000">x</td><td colspan="16000">y</td></tr>'))
    doc = doctwill.load_bytes("orders.eml", data)
    assert not doc.tables
    assert "Bo Kern" in doc.content
