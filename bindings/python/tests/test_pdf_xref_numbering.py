"""A classic cross-reference table whose first subsection is numbered from 1 but lists object 0 first.

Object 0 heads the list of free objects and always has generation 65535 (ISO 32000-1 §7.5.4). Some scanning
programs write that entry first under the subsection header "1 N", so that each entry names the next object.
"""

import doctwill
import pytest

FONT = b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>"
LINES = [b"Minutes of the harbour board", b"Second page of the minutes", b"A page added later"]
HEAD = b"0000000000 65535 f "


def stream(text):
    data = b"BT /F1 12 Tf 72 700 Td (%s) Tj ET" % text
    return b"<</Length %d>>\nstream\n%s\nendstream" % (len(data), data)


def page(content, tree, font):
    resources = b"/Resources<</Font<</F1 %d 0 R>>>>" % font
    return b"<</Type/Page/Parent %d 0 R/MediaBox[0 0 612 792]/Contents %d 0 R%s>>" % (
        tree,
        content,
        resources,
    )


def objects(count, font=1):
    """Font, each page's content and page, page tree, catalog and information, in the order a scanner writes them."""
    tree = font + 1 + 2 * count
    body = [(font, FONT)]
    for i in range(count):
        content = font + 1 + 2 * i
        body += [(content, stream(LINES[i])), (content + 1, page(content, tree, font))]
    kids = b" ".join(b"%d 0 R" % (font + 2 + 2 * i) for i in range(count))
    body += [(tree, b"<</Type/Pages/Kids[%s]/Count %d>>" % (kids, count))]
    body += [(tree + 1, b"<</Type/Catalog/Pages %d 0 R>>" % tree), (tree + 2, b"<</Producer(made up)>>")]
    return body, tree + 1


def write(out, body, eol):
    offsets = {}
    for number, value in body:
        offsets[number] = len(out)
        out += b"%d 0 obj%s%s%sendobj%s" % (number, eol, value, eol, eol)
    return offsets


def ending(out, size, root, start, eol, more=b""):
    out += b"trailer%s<</Size %d/Root %d 0 R%s>>%s" % (eol, size, root, more, eol)
    out += b"startxref%s%d%s%%%%EOF%s" % (eol, start, eol, eol)


def shifted(eol=b"\n", pages=2):
    """One subsection over objects 0 to the last, declared as starting at 1."""
    body, root = objects(pages)
    out = bytearray(b"%PDF-1.3" + eol)
    offsets = write(out, body, eol)
    start, size = len(out), max(offsets) + 1
    rows = [HEAD] + [b"%010d 00000 n " % offsets[n] for n in range(1, size)]
    out += b"xref%s1 %d%s" % (eol, size, eol) + b"".join(row + eol for row in rows)
    ending(out, size, root, start, eol)
    return out, root, start


def read(data):
    """The lines of the text without the page marks, and the number of pages."""
    doc = doctwill.load_bytes("scan.pdf", bytes(data))
    lines = [line for line in doc.content.split("\n") if line.strip() and not line.startswith("<!--")]
    return lines, doc.metadata["page_count"]


@pytest.mark.parametrize("eol", [b"\r", b"\n", b"\r\n"])
def test_a_table_numbered_from_one_that_lists_object_zero_first(eol):
    content, pages = read(shifted(eol)[0])
    assert pages == 2
    assert content == [LINES[0].decode(), LINES[1].decode()]


def test_an_update_after_such_a_table_keeps_its_own_numbers():
    # The first section has the fault; an update written by another program adds a page with the right numbers.
    out, root, start = shifted(b"\r")
    tree, content, added = root - 1, root + 2, root + 3
    offsets = write(out, [(content, stream(LINES[2])), (added, page(content, tree, 1))], b"\r\n")
    kids = b"3 0 R 5 0 R %d 0 R" % added
    offsets |= write(out, [(tree, b"<</Type/Pages/Kids[%s]/Count 3>>" % kids)], b"\r\n")
    update = len(out)
    out += b"xref\r\n0 1\r\n0000000000 65535 f\r\n"
    out += b"".join(b"%d 1\r\n%010d 00000 n\r\n" % (n, offsets[n]) for n in sorted(offsets))
    ending(out, added + 1, root, update, b"\r\n", b"/Prev %d" % start)
    content, pages = read(out)
    assert pages == 3
    assert content == [line.decode() for line in LINES]


def test_a_subsection_that_starts_at_object_one_on_purpose_keeps_its_numbers():
    # Object 1 is free for good (generation 65535): the headers at the offsets prove the declared numbers.
    body, root = objects(2, font=2)
    out = bytearray(b"%PDF-1.3\n")
    offsets = write(out, body, b"\n")
    start, size = len(out), max(offsets) + 1
    out += b"xref\n0 1\n%s\n1 %d\n%s\n" % (HEAD, size - 1, HEAD)
    out += b"".join(b"%010d 00000 n \n" % offsets[n] for n in range(2, size))
    ending(out, size, root, start, b"\n")
    content, pages = read(out)
    assert pages == 2
    assert content == [LINES[0].decode(), LINES[1].decode()]


def test_offsets_that_prove_nothing_leave_the_table_to_be_rebuilt():
    out, _, start = shifted()
    # Every offset points past the end: no header decides, so the objects themselves are found again.
    rows = bytes(out[start:]).split(b"\n")
    rows = [b"9%09d 00000 n " % i if row.endswith(b" 00000 n ") else row for i, row in enumerate(rows)]
    content, pages = read(bytes(out[:start]) + b"\n".join(rows))
    assert pages == 2
    assert content == [LINES[0].decode(), LINES[1].decode()]
