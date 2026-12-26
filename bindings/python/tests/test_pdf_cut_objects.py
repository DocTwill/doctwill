"""A partial object stream can still contain a complete, indexed page tree."""

import zlib

import doctwill
import pytest
from test_pdf_characters import stream
from test_pdf_lost_objects import FONT, WORDS, page, without_table
from test_pdf_object_streams import modern
from test_pdf_passwords import make_pdf


def cut_document(cut, *, level=0, catalog=True):
    shown = b"BT /F 11 Tf 72 700 Td (" + WORDS.encode() + b") Tj ET"
    normal = page(shown)
    items = {k: normal[k] for k in ([1, 2, 3] if catalog else [2, 3])}
    items[10] = b"(The end of the transfer may be missing after this point)"
    outside = {4: normal[4], 5: FONT}
    if not catalog:
        outside[1] = normal[1]
    index = body = b""
    for n, value in items.items():
        index += b"%d %d " % (n, len(body))
        body += value + b" "
    first = len(index)
    count = len(items)
    if cut == "bad final entry":
        index = index.replace(b"10 ", b"xx ", 1)
    if cut == "wrong start":
        first = 1
    if cut == "wrong count":
        count += 4
    if cut == "zero":
        index = index.replace(b"3 ", b"0 ", 1)
    if cut == "duplicate":
        index = index.replace(b"3 ", b"2 ", 1)
    if cut == "limit":
        count = 99999999
    if cut == "partial page":
        body = body[: body.index(b"/Resources")]
    data = zlib.compress(index + body, level)
    spec = b"/Type/ObjStm/N %d/First %d/Filter/FlateDecode" % (count, first)
    outside[20] = stream(data, spec)
    whole = modern(outside, {n: (20, i) for i, n in enumerate(items)})
    start = whole.index(data)
    if cut == "intact":
        return whole
    if cut == "after":
        return whole[: start + len(data)]
    if cut == "tail":
        return whole[: start + len(data) - 9]
    if cut == "header":
        return whole[: start + 7]
    return without_table(whole)


@pytest.mark.parametrize("level", [0, 6])
@pytest.mark.parametrize("catalog", [True, False])
@pytest.mark.parametrize("cut", ["after", "tail", "wrong start", "wrong count", "bad final entry"])
def test_complete_pages_in_a_cut_object_stream(tmp_path, level, catalog, cut):
    path = tmp_path / "truncated.pdf"
    path.write_bytes(cut_document(cut, level=level, catalog=catalog))
    doc = doctwill.load(path)
    assert doc.content.strip() == WORDS
    assert any("incomplete" in s.lower() or "cut short" in s.lower() for s in doc.warnings)
    assert doc.metadata["incomplete"]
    assert WORDS in doctwill.convert(path, to="markdown")
    (item,) = doctwill.ingest(path)
    assert item.status == "partial"
    assert any(WORDS in p["text"] for p in item.chunks)


@pytest.mark.parametrize("cut", ["header", "partial page", "limit", "zero", "duplicate"])
def test_the_index_and_the_whole_page_dictionary_are_required(cut):
    try:
        result = doctwill.load_bytes("unreadable.pdf", cut_document(cut))
    except doctwill.DocumentError:
        return
    assert WORDS not in result.content


@pytest.mark.parametrize("catalog", [True, False])
def test_a_complete_stream_uses_the_normal_reader(catalog):
    doc = doctwill.load_bytes("intact.pdf", cut_document("intact", catalog=catalog))
    assert doc.content.strip() == WORDS
    assert not doc.warnings


@pytest.mark.parametrize("locked", [False, True])
def test_a_trailer_that_lost_its_closing_delimiter_keeps_its_protection(locked):
    data = make_pdf(WORDS, "required" if locked else "")
    data = data[: data.rindex(b">>")]
    if locked:
        with pytest.raises(doctwill.DocumentError, match="password"):
            doctwill.load_bytes("protected.pdf", data)
    else:
        doc = doctwill.load_bytes("permitted.pdf", data)
        assert doc.content.strip() == WORDS
        assert doc.metadata["incomplete"]
