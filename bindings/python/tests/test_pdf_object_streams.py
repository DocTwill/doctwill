"""A PDF whose object streams would take too much memory in the second reading is read without it."""

import resource
import sys
import zlib

import doctwill
from test_pdf_words import page, text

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
    """80 labels among many lines, a page that is read a second time."""
    shown = b"".join(text(40 + i % 10 * 50, 700 - i // 10 * 12, b"L%02d" % i, 7) for i in range(80))
    return shown + b"0 0 1 RG 10 10 m 20 20 l S\n" * 1500


def peak():
    """The most memory this process has used, in bytes."""
    return resource.getrusage(resource.RUSAGE_SELF).ru_maxrss * (1 if sys.platform == "darwin" else 1024)


def test_object_streams_too_large_for_the_second_reading(tmp_path):
    large = page(tmp_path / "large.pdf", labels(), objects={20: packed(NULLS)})
    before = peak()
    doc = doctwill.load(large)
    assert peak() - before < 1 << 30
    assert "L00" in doc.content and "L79" in doc.content
    assert any("not read a second time" in note for note in doc.warnings)
    # A list a thousand times shorter is read as before.
    small = page(tmp_path / "small.pdf", labels(), objects={20: packed(NULLS // 1000)})
    doc = doctwill.load(small)
    assert "L00" in doc.content and "L79" in doc.content
    assert not any("second time" in note for note in doc.warnings)
