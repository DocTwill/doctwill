"""The layout reads the original parts on demand, also on the native in-memory path."""

import io
import zipfile

import pytest
from doctwill import _deck
from test_office_text import deck, group, picture, shape


def packed(parts, method=zipfile.ZIP_STORED):
    out = io.BytesIO()
    with zipfile.ZipFile(out, "w", method) as archive:
        for name, data in parts:
            archive.writestr(name, data)
    return out.getvalue()


@pytest.mark.parametrize("method", [zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED])
def test_exact_names_before_aliases(method):
    parts = [("A.xml", b"first"), ("a.xml", b"lower"), ("B.xml", b"mixed"), ("B.XML", b"last")]
    package = _deck._Package(io.BytesIO(packed(parts, method)))
    assert package.blob("A.xml") == b"first"
    assert package.blob("A.XML") == b"lower"
    assert package.blob("b.xml") == b"mixed"
    assert package.blob("B.XML") == b"last"
    assert package._archive is not None
    with pytest.raises(KeyError, match="The deck has no part missing.xml"):
        package.blob("missing.xml")


def test_legacy_names_and_duplicates_keep_zipfile_semantics():
    package = _deck._Package(io.BytesIO(packed([("École.xml", b"ok")])))
    assert package.blob("école.xml") == b"ok"
    with pytest.warns(UserWarning, match="Duplicate name"):
        data = packed([("a", b"first"), ("a", b"second")])
    assert _deck._Package(io.BytesIO(data)).blob("a") == b"first"


@pytest.mark.parametrize("limit", ["_PART_BYTES", "_DECK_BYTES"])
def test_read_limits_apply_across_readers(monkeypatch, limit):
    package = _deck._Package(io.BytesIO(packed([("a", b"1234"), ("b", b"56789")])))
    monkeypatch.setattr(_deck, limit, 4 if limit == "_PART_BYTES" else 8)
    assert package.blob("a") == b"1234"
    with pytest.raises(ValueError, match="The part b of the deck is beyond the reading limits"):
        package.blob("b")


def test_bad_picture_is_only_opened_when_requested():
    data = packed([("xml", b"<slide/>"), ("image", b"abcdef")]).replace(b"abcdef", b"aBcDeF", 1)
    package = _deck._Package(io.BytesIO(data))
    assert package.xml("xml").tag == "slide"
    assert package._spent == 8
    with pytest.raises(zipfile.BadZipFile, match="CRC"):
        package.blob("image")


def test_zipfile_still_reports_mismatched_local_names():
    data = packed([("a.xml", b"<s/>")]).replace(b"a.xml", b"b.xml", 1)
    with pytest.raises(zipfile.BadZipFile, match="differ"):
        _deck._Package(io.BytesIO(data)).xml("a.xml")


def test_transitional_xml_needs_no_per_tag_translation(monkeypatch):
    def unexpected(tag):
        raise AssertionError(f"Translating ordinary name {tag}")

    monkeypatch.setattr(_deck, "_name", unexpected)
    slides = _deck.Presentation(io.BytesIO(deck(shape("Mot &amp; 水")))).slides
    assert next(next(slides).shapes).text == "Mot & 水"


@pytest.mark.parametrize("encoding", ["utf-8", "utf-16"])
@pytest.mark.parametrize("prefix", ["purl", "p&#117;rl"])
def test_strict_names_in_element_and_attribute(encoding, prefix):
    base = f"http://{prefix}.oclc.org/ooxml/"
    raw = (
        f'<g:sld xmlns:g="{base}presentationml/main" '
        f'xmlns:id="{base}officeDocument/relationships" id:embed="図"/>'
    ).encode(encoding)
    node = _deck._Package(io.BytesIO(packed([("one.xml", raw)]))).xml("one.xml")
    assert node.tag == _deck._P + "sld"
    assert node.attrib == {_deck._R + "embed": "図"}


@pytest.mark.parametrize("encoding", ["utf-8", "utf-16"])
def test_both_builders_reject_doctype_before_expansion(encoding):
    raw = '<!DOCTYPE a [<!ENTITY b "text">]><a>&b;</a>'.encode(encoding)
    with pytest.raises(ValueError, match="declares a document type"):
        _deck._Package(io.BytesIO(packed([("one.xml", raw)]))).xml("one.xml")


def test_evidence_for_group_and_picture_stays_in_order():
    data = deck(group(shape("前"), shape("Après", hidden=True)) + picture("Cover"), shape("End"))
    first, last = _deck.Presentation(io.BytesIO(data)).slides
    grouped, image = first.shapes
    assert [(s.text, s.hidden) for s in grouped.shapes] == [("前", "0"), ("Après", "1")]
    assert [s.text for s in last.shapes] == ["End"]
    assert image.image.blob == b"\x89PNG\r\n\x1a\n"


def test_layout_keeps_the_source_when_the_reader_moves_on(tmp_path):
    from doctwill import Loader
    from doctwill._native import _DeckArchive

    path = tmp_path / "place.pptx"
    data = deck(shape("Right", (5, 1, 4, 3)) + shape("Left", (1, 1, 4, 3)))
    path.write_bytes(data)
    reader = Loader()._parsed(path, 1, None, 4096, False)
    _, parsed, error = next(reader)
    assert error is None
    reader.close()
    path.write_bytes(deck(shape("Changed")))
    archive = parsed[3]
    assert isinstance(archive, _DeckArchive)
    slide = next(_deck.Presentation(archive).slides)
    assert [s.text for s in slide.shapes] == ["Right", "Left"]
    assert [s.bounds()[0] for s in slide.shapes] == [5000, 1000]
    with pytest.raises(KeyError, match="has no part"):
        slide._package.blob("missing.xml")
    assert slide._package.blob("ppt/media/image1.png") == b"\x89PNG\r\n\x1a\n"
