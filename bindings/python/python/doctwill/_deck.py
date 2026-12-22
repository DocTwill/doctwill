"""The parts of a PowerPoint deck that the slide layout reads.

``layout._slides`` walks each slide's shapes and builds the slide graph that ``ingest()`` and
``convert(..., to="chunks")`` cut into passages. It used python-pptx for that. This module gives
the slides in presentation order, their shape trees, the place a placeholder takes from its
layout and master, connector ends, notes and embedded pictures. Only
the native reader decides which text, cells and chart points to display.

Every part is read through a bound on its size and on the bytes of the whole deck, and a part
that declares a document type is refused, so no entity is ever expanded.
"""

from __future__ import annotations

import io
import posixpath
import zipfile
from collections.abc import Iterator
from functools import partial
from typing import IO
from urllib.parse import unquote
from xml.etree import ElementTree as ET

_P = "{http://schemas.openxmlformats.org/presentationml/2006/main}"
_A = "{http://schemas.openxmlformats.org/drawingml/2006/main}"
_R = "{http://schemas.openxmlformats.org/officeDocument/2006/relationships}"
_RELS = "{http://schemas.openxmlformats.org/package/2006/relationships}"
_TYPE = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/"
_STRICT = "http://purl.oclc.org/ooxml/"
_STRICT_TYPE = _STRICT + "officeDocument/relationships/"
_SPACES = {
    _STRICT + "presentationml/main": _P,
    _STRICT + "drawingml/main": _A,
    _STRICT + "officeDocument/relationships": _R,
}

_PART_BYTES = 64 << 20  # the input limit of the native reader
_DECK_BYTES = 256 << 20  # its archive limit

_SHAPES = frozenset(_P + name for name in ("sp", "grpSp", "graphicFrame", "cxnSp", "pic", "contentPart"))
# The master placeholder that a layout placeholder of each type takes its place from.
_MASTER_TYPE = {
    "body": "body",
    "chart": "body",
    "clipArt": "body",
    "ctrTitle": "title",
    "dgm": "body",
    "dt": "dt",
    "ftr": "ftr",
    "media": "body",
    "obj": "body",
    "pic": "body",
    "sldNum": "sldNum",
    "subTitle": "body",
    "tbl": "body",
    "title": "title",
}
_UNITS = {"mm": 36000, "cm": 360000, "in": 914400, "pt": 12700, "pc": 152400, "pi": 152400}


def _name(expanded: str) -> str:
    """ElementTree has resolved the prefix. Accept either edition of the vocabulary."""
    if expanded.startswith("{" + _STRICT):
        uri, _, name = expanded[1:].partition("}")
        if uri in _SPACES:
            return _SPACES[uri] + name
    return expanded


class _Tree(ET.TreeBuilder):
    def doctype(self, name, pubid, system):
        raise ValueError("A part of the deck declares a document type, which a deck never needs.")


class _Strict(_Tree):
    def start(self, tag, attrs):
        return super().start(_name(tag), {_name(k): v for k, v in attrs.items()} if attrs else attrs)

    def end(self, tag):
        return super().end(_name(tag))


def _parser(data: bytes) -> ET.XMLParser:
    # A strict namespace is either literal, escaped in an attribute or
    # encoded in a wide XML part. For ordinary UTF-8 the standard builder
    # can construct the tree without calling Python for every start and end.
    if b"purl.oclc.org" in data or b"&#" in data or b"\0" in data:
        return ET.XMLParser(target=_Strict())
    return ET.XMLParser(target=_Tree())


def _coordinate(value: str) -> int:
    """A length in EMU, written as a number or with a unit such as ``2.5in``."""
    try:
        return int(value)
    except ValueError:
        unit = _UNITS.get(value[-2:])
        if unit is None:
            raise ValueError(f"{value!r} is not a length") from None
        return round(float(value[:-2]) * unit)


def _paragraphs(body: ET.Element | None) -> str:
    """The text of a text body: runs, fields and line breaks, one line per paragraph."""
    if body is None:
        return ""
    lines = []
    for paragraph in body.findall(_A + "p"):
        parts = []
        for item in paragraph:
            if item.tag in (_A + "r", _A + "fld"):
                parts.append(item.findtext(_A + "t") or "")
            elif item.tag == _A + "br":
                parts.append("\v")
        lines.append("".join(parts))
    return "\n".join(lines)


class _Package:
    """The parts of the deck, read on demand and within bounds."""

    def __init__(self, source: str | IO[bytes]):
        from ._native import _DeckArchive

        self._archive = None
        self._source = source
        if isinstance(source, _DeckArchive):
            self._archive = source
        elif type(source) is io.BytesIO:
            try:
                self._archive = _DeckArchive(source.getvalue())
            except ValueError:
                pass
        if self._archive is None:
            self._open()
        else:
            self._members = self._archive
        self._spent = 0
        self._trees: dict[str, ET.Element] = {}
        self._shapes: dict[str, tuple[str | None, list[tuple]] | None] = {}
        self._rels: dict[str, list[tuple[str, str, str]]] = {}
        self._positions: dict[tuple[str, int, str], int | None] = {}
        self._targets: dict[str, dict[str, str]] = {}

    def _open(self):
        from ._native import _DeckArchive

        if isinstance(self._source, _DeckArchive):
            self._source = io.BytesIO(self._source._original())
        self._zip = zipfile.ZipFile(self._source)
        infos = self._zip.infolist()
        self._members = {}
        for info in infos:
            self._members.setdefault(info.filename, info)
        # Part names are not case-sensitive. An exact name still wins.
        for info in infos:
            self._members.setdefault(info.filename.lower(), info)

    def blob(self, name: str) -> bytes:
        if self._archive is not None:
            data = self._archive.read_part(name, min(_PART_BYTES, _DECK_BYTES - self._spent))
            if data is not None:
                self._spent += len(data)
                return data
            # Preserve zipfile's own diagnosis for damaged or unusual entries.
            self._archive = None
            self._open()
        info = self._members.get(name) or self._members.get(name.lower())
        if info is None:
            raise KeyError(f"The deck has no part {name}.")
        if info.file_size > _PART_BYTES or self._spent + info.file_size > _DECK_BYTES:
            raise ValueError(f"The part {name} of the deck is beyond the reading limits.")
        with self._zip.open(info) as stream:
            data = stream.read(_PART_BYTES + 1)
        self._spent += len(data)
        if len(data) > _PART_BYTES or self._spent > _DECK_BYTES:
            raise ValueError(f"The part {name} of the deck is beyond the reading limits.")
        return data

    def _native(self, read: str, name: str) -> tuple | None:
        """What a method of the native archive makes of a part, behind the size of the part. None if only the
        parser can read it."""
        if self._archive is None:
            return None
        found = getattr(self._archive, read)(name, min(_PART_BYTES, _DECK_BYTES - self._spent))
        if found is not None:
            self._spent += found[0]
        return found

    def shapes(self, name: str) -> tuple[str | None, list[tuple]] | None:
        """What a slide says of its showing, and the shapes on it, a layout or a master, as ``shapes.rs`` gives
        them. None if only the parser can read the part."""
        if name not in self._shapes:
            found = self._native("read_shapes", name)
            self._shapes[name] = None if found is None else found[1:]
        return self._shapes[name]

    def _links(self, path: str) -> list[tuple[str, str, str, bool]]:
        """The id, type and target of each link in a list, and whether it leads out of the package."""
        found = self._native("read_links", path)
        if found is not None:
            return found[1]
        return [
            (
                link.get("Id", ""),
                link.get("Type", ""),
                link.get("Target", ""),
                link.get("TargetMode") == "External",
            )
            for link in self.xml(path).iter(_RELS + "Relationship")
        ]

    def _outline(self, name: str) -> bytes | None:
        """A part without the elements that this module asks nothing about, such as fonts and animations:
        ``outline.rs`` names them. None if the parser has to see the whole part."""
        found = self._native("read_outline", name)
        return None if found is None else found[1]

    def xml(self, name: str) -> ET.Element:
        if name not in self._trees:
            try:
                data = self._outline(name)
                if data is None:
                    data = self.blob(name)
                parser = _parser(data)
                parser.feed(data)
                self._trees[name] = parser.close()
            except ET.ParseError as exc:
                raise ValueError(f"The part {name} of the deck is not well-formed XML: {exc}") from None
        return self._trees[name]

    def relationships(self, part: str) -> list[tuple[str, str, str]]:
        """The (id, type, target part) of each internal relationship of a part ("" is the package)."""
        if part not in self._rels:
            folder, base = posixpath.split(part)
            path = posixpath.join(folder, "_rels", base + ".rels")
            found = []
            if path in self._members or path.lower() in self._members:
                for key, kind, target, outside in self._links(path):
                    if outside or not target:
                        continue
                    if target.startswith("/"):
                        resolved = posixpath.normpath(target.lstrip("/"))
                    else:
                        resolved = posixpath.normpath(posixpath.join(folder, target))
                    if resolved not in self._members and unquote(resolved) in self._members:
                        resolved = unquote(resolved)
                    found.append((key, kind, resolved))
            self._rels[part] = found
        return self._rels[part]

    def related(self, part: str, rid: str | None) -> str:
        if part not in self._targets:
            targets = {}
            for key, _, target in self.relationships(part):
                targets.setdefault(key, target)
            self._targets[part] = targets
        if rid is None or rid not in self._targets[part]:
            raise KeyError(f"{part} has no relationship {rid}.")
        return self._targets[part][rid]

    def related_by(self, part: str, kind: str) -> str | None:
        return next(
            (t for _, rtype, t in self.relationships(part) if rtype in (_TYPE + kind, _STRICT_TYPE + kind)),
            None,
        )


def _placeholder(element: ET.Element) -> ET.Element | None:
    """The ``p:ph`` of a shape: in the ``p:nvPr`` of its first child."""
    first = next(iter(element), None)
    props = None if first is None else first.find(_P + "nvPr")
    return None if props is None else props.find(_P + "ph")


def _frame(element: ET.Element) -> ET.Element | None:
    """The transform that sets a shape's own place."""
    if element.tag in (_P + "graphicFrame", _P + "contentPart"):
        return element.find(_P + "xfrm")
    props = element.find(_P + ("grpSpPr" if element.tag == _P + "grpSp" else "spPr"))
    return None if props is None else props.find(_A + "xfrm")


_GEOMETRY = {"left": ("off", "x"), "top": ("off", "y"), "width": ("ext", "cx"), "height": ("ext", "cy")}


def _own(element: ET.Element, name: str) -> int | None:
    frame = _frame(element)
    if frame is None:
        return None
    child, key = _GEOMETRY[name]
    node = frame.find(_A + child)
    value = None if node is None else node.get(key)
    return None if value is None else _coordinate(value)


def _shape_elements(tree: ET.Element | None) -> list[ET.Element]:
    return [] if tree is None else [child for child in tree if child.tag in _SHAPES]


class _TextFrame:
    def __init__(self, text: str):
        self.text = text


class _Image:
    def __init__(self, blob: bytes):
        self.blob = blob


class Shape:
    """One shape of a slide, or of a group on it."""

    def __init__(self, element: ET.Element, slide: Slide, top: bool):
        self._element = element
        self._slide = slide
        # Only a shape directly on the slide takes a place from a placeholder of the layout.
        self._ph = _placeholder(element) if top else None
        names = next(iter(element), None)
        props = None if names is None else names.find(_P + "cNvPr")
        self.shape_id = int(props.get("id", "0")) if props is not None else 0
        self._frame = _frame(element)
        self.hidden = props.get("hidden") if props is not None else None
        self.description = props.get("descr", "") if props is not None else ""

    def bounds(self):
        """Read each transform once. A partial override inherits only the missing coordinates."""
        frame = self._frame
        off = None if frame is None else frame.find(_A + "off")
        ext = None if frame is None else frame.find(_A + "ext")
        values = [
            None if node is None else node.get(key)
            for node, key in ((off, "x"), (off, "y"), (ext, "cx"), (ext, "cy"))
        ]
        inherited = self._ph is not None and self._element.tag in (_P + "sp", _P + "pic")
        for i, name in enumerate(_GEOMETRY):
            value = values[i]
            if value is not None:
                values[i] = _coordinate(value)
            else:
                values[i] = (self._slide._inherited(self._ph, name) if inherited else None) or 0
        return values

    @property
    def rotation(self) -> float:
        frame = self._frame
        turn = 0 if frame is None else int(frame.get("rot", "0")) % 21_600_000
        return turn / 60_000

    @property
    def is_group(self):
        return self._element.tag == _P + "grpSp"

    @property
    def is_picture(self):
        return (
            self._element.tag == _P + "pic"
            and self._ph is None
            and self._element.find(f"{_P}nvPicPr/{_P}nvPr/{_A}videoFile") is None
        )

    @property
    def is_line(self):
        return self._element.tag == _P + "cxnSp"

    @property
    def shapes(self) -> list[Shape]:
        """The shapes of a group, in the order of the file."""
        return [Shape(e, self._slide, False) for e in _shape_elements(self._element)]

    @property
    def child_frame(self) -> tuple[int, int, int, int] | None:
        """A group's child offset and extent (x, y, cx, cy): the space its shapes are placed in."""
        frame = self._frame if self._element.tag == _P + "grpSp" else None
        offset = None if frame is None else frame.find(_A + "chOff")
        extent = None if frame is None else frame.find(_A + "chExt")
        if offset is None or extent is None:
            return None
        return (
            _coordinate(offset.get("x", "0")),
            _coordinate(offset.get("y", "0")),
            _coordinate(extent.get("cx", "0")),
            _coordinate(extent.get("cy", "0")),
        )

    @property
    def ends(self) -> tuple[int, int] | None:
        """The ids of the shapes a connector joins, when both ends are attached."""
        start = next(self._element.iter(_A + "stCxn"), None)
        end = next(self._element.iter(_A + "endCxn"), None)
        if start is None or end is None:
            return None
        return int(start.get("id", "")), int(end.get("id", ""))

    @property
    def has_text_frame(self) -> bool:
        return self._element.tag == _P + "sp"

    @property
    def text(self) -> str:
        return _paragraphs(self._element.find(_P + "txBody"))

    @property
    def image(self) -> _Image:
        blip = self._element.find(f"{_P}blipFill/{_A}blip")
        rid = None if blip is None else blip.get(_R + "embed")
        if rid is None:
            raise ValueError(f"Picture {self.shape_id} has no embedded image.")
        package = self._slide._package
        return _Image(package.blob(package.related(self._slide.part, rid)))


class _Plain:
    """A shape that ``shapes.rs`` has read, with what `Shape` tells of an element."""

    def __init__(self, read: tuple, slide: Slide, top: bool):
        (
            kind,
            self.shape_id,
            self.hidden,
            self.description,
            self._place,
            self._turn,
            self.child_frame,
            holder,
            self.ends,
            self.text,
            self._image,
            self._parts,
        ) = read
        self._slide = slide
        self._ph = holder if top and kind in ("sp", "pic", "film") else None
        self.is_group = kind == "grpSp"
        self.is_picture = kind == "pic" and self._ph is None
        self.is_line = kind == "cxnSp"
        self.has_text_frame = kind == "sp"

    def bounds(self):
        values = list(self._place)
        if None in values:
            for i, name in enumerate(_GEOMETRY):
                if values[i] is None:
                    values[i] = (self._slide._inherited(self._ph, name) if self._ph else None) or 0
        return values

    @property
    def rotation(self) -> float:
        return self._turn % 21_600_000 / 60_000

    @property
    def shapes(self) -> list[_Plain]:
        return [_Plain(shape, self._slide, False) for shape in self._parts]

    @property
    def image(self) -> _Image:
        if self._image is None:
            raise ValueError(f"Picture {self.shape_id} has no embedded image.")
        package = self._slide._package
        return _Image(package.blob(package.related(self._slide.part, self._image)))


def _holders(package: _Package, part: str) -> Iterator[tuple]:
    """The type and number of each placeholder of a layout or master, whether it is a text shape, and a
    function that gives a measure of its own place."""
    read = package.shapes(part)
    if read is None:
        tree = package.xml(part).find(f"{_P}cSld/{_P}spTree")
        for element in _shape_elements(tree):
            mark = _placeholder(element)
            if mark is not None:
                own = partial(_own, element)
                yield mark.get("type", "obj"), mark.get("idx", "0"), element.tag == _P + "sp", own
        return
    for kind, _, _, _, place, _, _, holder, *_ in read[1]:
        if holder is not None:
            yield *holder, kind == "sp", dict(zip(_GEOMETRY, place, strict=True)).get


class _NotesSlide:
    def __init__(self, package: _Package, part: str):
        self._text = self._body = None
        read = package.shapes(part)
        if read is not None:
            for kind, *_, holder, _, text, _, _ in read[1]:
                if holder is not None and holder[0] == "body":
                    self._text = text if kind == "sp" else None
                    break
            return
        tree = package.xml(part).find(f"{_P}cSld/{_P}spTree")
        for element in _shape_elements(tree):
            ph = _placeholder(element)
            if ph is not None and ph.get("type", "obj") == "body":
                self._body = element
                break

    @property
    def notes_text_frame(self) -> _TextFrame | None:
        if self._text is not None:
            return _TextFrame(self._text)
        if self._body is None or self._body.tag != _P + "sp":
            return None
        return _TextFrame(_paragraphs(self._body.find(_P + "txBody")))


class Slide:
    """One slide: its own element, its shapes and its notes."""

    def __init__(self, package: _Package, part: str):
        self._package = package
        self.part = part
        self._read = package.shapes(part)
        self._element = package.xml(part) if self._read is None else None
        self._layout = None

    @property
    def show(self) -> str:
        """What the slide says of its showing."""
        show = self._element.get("show") if self._read is None else self._read[0]
        return "1" if show is None else show

    @property
    def shapes(self):
        if self._read is not None:
            return (_Plain(shape, self, True) for shape in self._read[1])
        # A shape knows its slide. Keeping that shape on the slide would
        # retain the whole package until cyclic garbage collection.
        tree = self._element.find(f"{_P}cSld/{_P}spTree")
        return (Shape(e, self, True) for e in _shape_elements(tree))

    def _inherited(self, ph: ET.Element | tuple, name: str) -> int | None:
        """A placeholder's place on the layout, then on the master."""
        if self._layout is None:
            self._layout = self._package.related_by(self.part, "slideLayout") or ""
        layout_part = self._layout
        if not layout_part:
            return None
        idx = ph[1] if isinstance(ph, tuple) else int(ph.get("idx", "0"))
        key = layout_part, idx, name
        cache = self._package._positions
        if key not in cache:
            cache[key] = self._lookup(layout_part, idx, name)
        return cache[key]

    def _lookup(self, layout_part, idx, name):
        for kind, number, text, own in _holders(self._package, layout_part):
            if int(number) != idx:
                continue
            found = own(name)
            if found is not None or not text:
                return found
            kind = _MASTER_TYPE.get(kind)
            master = self._package.related_by(layout_part, "slideMaster")
            if kind is None or master is None:
                return None
            return next(
                (own(name) for other, _, _, own in _holders(self._package, master) if other == kind), None
            )
        return None

    @property
    def has_notes_slide(self) -> bool:
        return self._package.related_by(self.part, "notesSlide") is not None

    @property
    def notes_slide(self) -> _NotesSlide:
        part = self._package.related_by(self.part, "notesSlide")
        if part is None:
            raise KeyError(f"{self.part} has no notes.")
        return _NotesSlide(self._package, part)


class Presentation:
    """A deck, read from a path or a binary stream."""

    def __init__(self, source: str | IO[bytes]):
        self._package = _Package(source)
        main = self._package.related_by("", "officeDocument")
        if main is None:
            raise KeyError("The package names no main document.")
        self._main = main
        found = self._package._native("read_slides", main)
        if found is None:
            root = self._package.xml(main)
            if root.tag != _P + "presentation":
                raise ValueError("The package holds no presentation.")
            found = None, [s.get(_R + "id") for s in root.findall(f"{_P}sldIdLst/{_P}sldId")]
        self._ids = found[1]

    @property
    def slides(self) -> Iterator[Slide]:
        """The slides in the order the presentation lists them. A missing slide part is passed over."""
        for rid in self._ids:
            try:
                part = self._package.related(self._main, rid)
            except KeyError:
                continue
            yield Slide(self._package, part)
