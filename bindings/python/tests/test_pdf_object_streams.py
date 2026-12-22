"""A PDF whose object streams would take too much memory in the second reading is read without it."""

import resource
import struct
import sys
import zlib

import doctwill
from test_pdf_words import FONT, page, stream, text

# Nulls in a list that nothing refers to, as a long tagged book keeps them in
# its structure tree. As objects of the second reader they take over 4 GiB.
NULLS = 18_000_000


def packed(count):
    """An object stream with one list of `count` nulls."""
    index = b"21 0 "
    data = zlib.compress(index + b"[" + b"null " * count + b"]", 1)
    return b"<</Type/ObjStm/N 1/First %d/Filter/FlateDecode/Length %d>>\nstream\n%s\nendstream" % (
        len(index),
        len(data),
        data,
    )


def labels():
    """80 labels among many lines, a page that has much ink for its few words."""
    shown = b"".join(text(40 + i % 10 * 50, 700 - i // 10 * 12, b"L%02d" % i, 7) for i in range(80))
    return shown + b"0 0 1 RG 10 10 m 20 20 l S\n" * 1500


def scattered():
    """The same page with many more pieces of text than letters. Most letters may be lost, so it is read a second time."""
    return labels() + text(40, 20, b" ", 7) * 1000


def peak():
    """The most memory this process has used, in bytes."""
    return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * (1 if sys.platform == "darwin" else 1024)


def test_object_streams_too_large_for_the_second_reading(tmp_path):
    large = page(tmp_path / "large.pdf", scattered(), objects={20: packed(NULLS)})
    before = peak()
    doc = doctwill.load(large)
    assert peak() - before < 1 << 30
    assert "L00" in doc.content and "L79" in doc.content
    assert any("not read a second time" in note for note in doc.warnings)
    # A list a thousand times shorter is read as before.
    small = page(tmp_path / "small.pdf", scattered(), objects={20: packed(NULLS // 1000)})
    doc = doctwill.load(small)
    assert "L00" in doc.content and "L79" in doc.content
    assert not any("second time" in note for note in doc.warnings)


def test_a_page_that_was_read_whole_is_not_read_again(tmp_path):
    # Nobody loads the file a second time, or it would say that this takes too much memory.
    whole = page(tmp_path / "whole.pdf", labels(), objects={20: packed(NULLS)})
    doc = doctwill.load(whole)
    assert "L00" in doc.content and "L79" in doc.content
    assert not any("second time" in note for note in doc.warnings)


def modern(objects, packed):
    """Numbered objects, the first one the catalog, with their table in a stream. `packed` gives the object stream
    and the index of each object that stands in one."""
    out = bytearray(b"%PDF-1.5\n")
    places = {}
    for number, body in objects.items():
        places[number] = len(out)
        out += b"%d 0 obj\n%s\nendobj\n" % (number, body)
    table = max(objects) + 1
    size = max(table + 1, *(n + 1 for n in packed))
    start = len(out)
    rows = bytearray()
    for number in range(size):
        if number in packed:
            rows += struct.pack(">BIH", 2, *packed[number])
        elif number in places or number == table:
            rows += struct.pack(">BIH", 1, places.get(number, start), 0)
        else:
            rows += struct.pack(">BIH", 0, 0, 65535 if number == 0 else 0)
    out += b"%d 0 obj\n<</Type/XRef/Size %d/W[1 4 2]/Root 1 0 R/Length %d>>\nstream\n" % (
        table,
        size,
        len(rows),
    )
    out += rows + b"\nendstream\nendobj\nstartxref\n%d\n%%%%EOF\n" % start
    return bytes(out)


def test_an_object_stream_whose_length_stands_in_itself_is_left_out(tmp_path):
    # The second reader would unpack the object stream to read its length, and read its length to unpack it,
    # until its stack ran out and the process stopped.
    index = b"30 0 "
    data = zlib.compress(index + b"5", 1)
    own = b"<</Type/ObjStm/N 1/First %d/Filter/FlateDecode/Length 30 0 R>>\nstream\n%s\nendstream" % (
        len(index),
        data,
    )
    objects = {
        1: b"<</Type/Catalog/Pages 2 0 R>>",
        2: b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
        3: b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 10 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
        5: FONT,
        10: stream(scattered()),
        20: own,
    }
    path = tmp_path / "own.pdf"
    path.write_bytes(modern(objects, {30: (20, 0)}))
    doc = doctwill.load(path)
    assert "L00" in doc.content and "L79" in doc.content
