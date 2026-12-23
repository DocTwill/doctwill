# Adapted from doc2mark 0.10.0. See DOC2MARK-LICENSE.txt.
"""Pictures and charts of a sheet."""

from __future__ import annotations

import zipfile
import zlib
from collections.abc import Callable
from dataclasses import replace

from doctwill._columns import get_column_letter
from doctwill._native import written_description
from doctwill.utils.image_utils import FORMAT_TO_MIME, detect_image_format
from doctwill.workbook.cells import to_number
from doctwill.workbook.model import ChartSeries, SheetChart, SheetImage, WorkbookError, WorkbookLimitError
from doctwill.workbook.package import MAX_COLUMN, MAX_ROW, Package, Runs, flagged

_ANCHORS = ("twoCellAnchor", "oneCellAnchor", "absoluteAnchor")
_HEAD = 512  # bytes of a picture that tell its format
_MAX_POINTS = 5_000  # cached values kept per series
_MAX_SERIES = 255  # Excel's own limit
_MAX_LEVELS = 32  # independent hierarchy bound, even for empty levels


def image_mime_type(head: bytes) -> str:
    """The MIME type of a picture, from its first bytes."""
    known = FORMAT_TO_MIME.get(detect_image_format(head))
    if known:
        return known
    return "image/svg+xml" if b"<svg" in head else "application/octet-stream"


def read_drawing(
    package: Package, part: str, sheet: str, read_media: Callable[[str], bytes]
) -> tuple[list[SheetImage], list[SheetChart]]:
    """The pictures and charts of a drawing part, in the order they are stored."""
    rels = package.relationships(part)
    images: list[SheetImage] = []
    charts: list[SheetChart] = []
    path: list[str] = []
    corners: dict[str, dict[str, str]] = {}
    description: list[str | None] = [None]
    alternatives = []
    skip_depth = 0
    hidden_depth = 0  # of the outermost picture, chart or group that the file hides

    def start(tag, attributes):
        nonlocal skip_depth, hidden_depth
        path.append(tag)
        if skip_depth:
            return
        if tag == "AlternateContent":
            alternatives.append((len(images), len(charts)))
        elif tag in {"Choice", "Fallback"}:
            # Keep the first branch that actually yielded drawing evidence.
            # A contentPart or broken relationship may have only a preview.
            if not alternatives or alternatives[-1] != (len(images), len(charts)):
                skip_depth = len(path)
        elif tag in _ANCHORS:
            corners.clear()
        elif tag == "pic":
            description[0] = None
        elif tag == "cNvPr":
            if "pic" in path:
                description[0] = attributes.get("descr") or None
            if flagged(attributes.get("hidden")) and not hidden_depth:
                hidden_depth = len(path) - 2
        elif tag == "blip" and "pic" in path:
            rel = rels.get(attributes.get("r:embed", ""))
            if rel is not None and not rel.external and rel.target in package and rel.kind == "image":
                images.append(
                    _image(
                        package,
                        rel.target,
                        sheet,
                        _corner(corners, "from"),
                        _corner(corners, "to"),
                        description[0],
                        read_media,
                        is_fallback="Fallback" in path,
                        hidden=hidden_depth > 0,
                    )
                )
        elif tag == "chart" and "graphicFrame" in path:
            rel = rels.get(attributes.get("r:id", ""))
            if rel is not None and not rel.external and rel.target in package:
                chart = _chart(package, rel.target, sheet, corners)
                charts.append(replace(chart, hidden=True) if hidden_depth else chart)

    def end(tag, text):
        nonlocal skip_depth, hidden_depth
        path.pop()
        if len(path) < hidden_depth:
            hidden_depth = 0
        if skip_depth:
            if len(path) < skip_depth:
                skip_depth = 0
            return
        if tag == "AlternateContent":
            alternatives.pop()
        elif tag in ("col", "row") and path and path[-1] in ("from", "to"):
            corners.setdefault(path[-1], {})[tag] = text.strip()

    package.walk(part, start, end)
    return images, charts


def _corner(corners: dict[str, dict[str, str]], name: str) -> str | None:
    """The cell of an anchor's corner, None when it has none or a nonsensical one."""
    corner = corners.get(name, {})
    row, column = corner.get("row", ""), corner.get("col", "")
    if not (row.isdecimal() and column.isdecimal() and len(row) < 8 and len(column) < 6):
        return None
    if int(row) >= MAX_ROW or int(column) >= MAX_COLUMN:
        return None
    return f"{get_column_letter(int(column) + 1)}{int(row) + 1}"


def in_cell_pictures(package: Package) -> dict[str, str]:
    """``{value-metadata index: picture part}`` of the pictures placed in cells.

    Excel stores such a cell as the error ``#VALUE!`` with a ``vm`` index, found through ``metadata.xml``
    (valueMetadata -> XLRICHVALUE future metadata), ``rdrichvalue.xml`` (a rich value whose structure has
    ``_rvRel:LocalImageIdentifier``), ``richValueRel.xml`` and its relationships.
    """

    def part(suffix: str) -> str | None:
        return package.find(suffix)

    metadata, values, structures, rels = (
        part("/metadata.xml"),
        part("/rdrichvalue.xml"),
        part("/rdrichvaluestructure.xml"),
        part("/richvaluerel.xml"),
    )
    if not (metadata and values and structures and rels):
        return {}
    types: list[str] = []
    future: list[int] = []  # rich value of each XLRICHVALUE future-metadata block
    cells: list[tuple[int, int]] = []  # (type, future block) of each value-metadata block
    where = {"future": False, "values": False}
    limit = package.limits.max_annotations
    entries = [0]

    def count() -> None:
        entries[0] += 1
        if entries[0] > 4 * limit:
            raise WorkbookLimitError("max_annotations", limit, "pictures placed in cells")

    def on_metadata(tag, attributes):
        count()
        if tag == "metadataType":
            types.append(attributes.get("name", ""))
        elif tag == "futureMetadata":
            where["future"] = attributes.get("name") == "XLRICHVALUE"
        elif tag == "valueMetadata":
            where["values"] = True
        elif tag == "rvb" and where["future"]:
            future.append(_number(attributes.get("i")))
        elif tag == "rc" and where["values"]:
            cells.append((_number(attributes.get("t")), _number(attributes.get("v"))))

    def off_metadata(tag, _text):
        if tag == "futureMetadata":
            where["future"] = False
        elif tag == "valueMetadata":
            where["values"] = False

    package.walk(metadata, on_metadata, off_metadata)
    keys: list[list[str]] = []

    def on_structure(tag, attributes):
        count()
        if tag == "s":
            keys.append([])
        elif tag == "k" and keys:
            keys[-1].append(attributes.get("n", ""))

    package.walk(structures, on_structure)
    images: list[int | None] = []  # relationship index of each rich value
    found: list[str | None] = []

    def on_value(tag, attributes):
        count()
        if tag == "rv":
            images.append(None)
            found.clear()
            found.append(attributes.get("s"))

    def off_value(tag, text):
        if tag == "v" and found:
            found.append(text)
        elif tag == "rv" and found:
            structure = _number(found[0])
            names = keys[structure] if 0 <= structure < len(keys) else []
            if "_rvRel:LocalImageIdentifier" in names:
                position = names.index("_rvRel:LocalImageIdentifier") + 1
                if position < len(found):
                    images[-1] = _number(found[position])

    package.walk(values, on_value, off_value)
    ids: list[str] = []

    def on_rel(tag, attributes):
        count()
        if tag == "rel":
            ids.append(attributes.get("r:id", ""))

    package.walk(rels, on_rel)
    targets = package.relationships(rels)
    pictures: dict[str, str] = {}
    for index, (kind, block) in enumerate(cells, start=1):
        if not (0 < kind <= len(types) and types[kind - 1] == "XLRICHVALUE" and 0 <= block < len(future)):
            continue
        value = future[block]
        image = images[value] if 0 <= value < len(images) else None
        rel = targets.get(ids[image]) if image is not None and 0 <= image < len(ids) else None
        if rel is not None and not rel.external and rel.target in package:
            pictures[str(index)] = rel.target
    return pictures


def _number(text: str | None) -> int:
    return int(text) if text and text.isdecimal() and len(text) < 10 else -1


def image_from_part(
    package: Package,
    part: str,
    sheet: str,
    first: str | None,
    last: str | None,
    description: str | None,
    read_media: Callable[[str], bytes],
) -> SheetImage:
    return _image(package, part, sheet, first, last, description, read_media)


def _image(
    package: Package,
    part: str,
    sheet: str,
    first: str | None,
    last: str | None,
    description: str | None,
    read_media: Callable[[str], bytes],
    *,
    is_fallback=False,
    hidden=False,
) -> SheetImage:
    try:
        with package.open(part) as stream:
            mime_type = image_mime_type(stream.read(_HEAD))
    except (
        WorkbookError,
        OSError,
        ValueError,
        EOFError,
        LookupError,
        zipfile.BadZipFile,
        zlib.error,
        NotImplementedError,
        RuntimeError,
    ):  # a damaged picture does not make the data unreadable
        mime_type = "application/octet-stream"
    return SheetImage(
        sheet,
        first,
        last,
        mime_type,
        package.size(part),
        description if description and written_description(description) else None,
        lambda: read_media(part),
        is_fallback=is_fallback,
        hidden=hidden,
    )


# --------------------------------------------------------------------------- charts


def _chart(package: Package, part: str, sheet: str, corners: dict[str, dict[str, str]]) -> SheetChart:
    """The chart of a chart part (``c:chartSpace``; ``cx:chartSpace`` charts give their type and title)."""
    path: list[str] = []
    types: list[str] = []
    title = Runs()
    series: list[dict] = []
    current = None

    def start(tag, attributes):
        nonlocal current
        path.append(tag)
        title.start(tag, attributes)
        if tag == "ser":
            current = None
            if len(path) < 2 or not path[-2].endswith("Chart") or len(series) >= _MAX_SERIES:
                return
            current = {}
            series.append(current)
            kind = path[-2][:-5].lower()
            if kind not in types:
                types.append(kind)
        elif tag == "series" and "layoutId" in attributes:  # cx:
            if attributes["layoutId"] not in types:
                types.append(attributes["layoutId"])
        elif tag == "lvl" and current is not None and path[-2] == "multiLvlStrCache":
            levels = current.setdefault("levels", [])
            current["level"] = None
            if len(levels) < _MAX_LEVELS:
                current["level"] = {}
                levels.append(current["level"])
        elif tag == "pt" and current is not None:
            index = attributes.get("idx", "")
            current["point"] = int(index) if index.isdecimal() and len(index) < 6 else None
        elif tag.endswith("Chart") and path[-2:-1] == ["plotArea"]:
            kind = tag[:-5].lower()
            if kind not in types:
                types.append(kind)

    def end(tag, text):
        nonlocal current
        path.pop()
        if tag == "ser":
            current = None
        elif "title" in path and "plotArea" not in path and "legend" not in path:
            if tag in ("t", "v"):
                title.add(text)
            elif tag in ("p", "br"):
                title.start("r", {})
                title.add("\n")
        elif current is not None and "ser" in path:
            _series_value(current, path[path.index("ser") + 1 :], tag, text)

    package.walk(part, start, end)
    return SheetChart(
        sheet,
        "+".join(types) or "unknown",
        " ".join(title.text().split()) or None,
        _corner(corners, "from"),
        _corner(corners, "to"),
        tuple(_series(item) for item in series),
    )


_ROLES = {"tx": "name", "cat": "categories", "xVal": "categories", "val": "values", "yVal": "values"}


def _series_value(series: dict, path: list[str], tag: str, text: str) -> None:
    """One ``<f>`` (a range) or ``<v>`` (a cached value) of a series."""
    role = _ROLES.get(path[0]) if path else None
    if role is None:
        return
    if tag == "f":
        series.setdefault(role + "_range", text.strip())
    elif tag == "v":
        if "pt" in path:
            point = series.get("point")
            if point is not None and point < _MAX_POINTS:
                if role == "categories" and "lvl" in path:
                    # A multi-level cache reuses the same point indices in
                    # each level. Never combine a parent into a leaf gap.
                    level = series.get("level")
                    if (
                        level is not None
                        and series.get("level_count", 0) < _MAX_POINTS
                        and point not in level
                    ):
                        level[point] = text
                        series["level_count"] = series.get("level_count", 0) + 1
                else:
                    series.setdefault(role, {}).setdefault(point, text)
        else:  # a literal name
            series.setdefault(role, {}).setdefault(0, text)


def _series(found: dict) -> ChartSeries:
    def literals(cached):
        return tuple(cached.get(index) for index in range(max(cached) + 1)) if cached else ()

    levels = found.get("levels") or ([found["categories"]] if "categories" in found else [])
    categories = literals(levels[0]) if levels else ()
    values = literals(found.get("values", {}))
    name = found.get("name", {}).get(0)
    return ChartSeries(
        name=name or None,
        categories_range=found.get("categories_range"),
        values_range=found.get("values_range"),
        categories=tuple(map(_point, categories)),
        values=tuple(map(_point, values)),
        name_range=found.get("name_range"),
        category_levels=tuple(tuple(sorted(level.items())) for level in levels),
        value_literals=values,
    )


def _point(text: str | None):
    if text is None:
        return None
    number = to_number(text)
    return text if number is None else number
