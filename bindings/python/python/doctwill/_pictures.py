"""The pictures that a caller gets beside the passages: which passage shows which picture."""

from __future__ import annotations

import re
from bisect import bisect_left
from collections import defaultdict

# The sign that the native reader writes where a picture stands.
_SIGN = re.compile(r"\]\((img-[0-9a-f]{12})\.png\)")
_AREA = re.compile(r"([A-Z]{1,3})([1-9][0-9]*)(?::([A-Z]{1,3})([1-9][0-9]*))?")


def _rows(entry):
    """The first and the last row of a sheet that a piece of evidence covers, if it says so."""
    area = _AREA.fullmatch(str(entry.get("range") or entry.get("cell") or "").replace("$", ""))
    if area:
        return int(area[2]), int(area[4] or area[2])
    row = entry.get("row")
    return (row, entry.get("last_row") or row) if isinstance(row, int) else None


def _by_rows(images, chunks):
    """The pictures that stand on the rows of a passage, by the place of the passage among `chunks`. The sign of a
    picture on a worksheet stands in the passage of its objects, and the rows beside it say what it shows."""
    anchors = defaultdict(list)
    for image in images:
        if "skip" in image:
            continue
        for place in image["places"]:
            source = place["source"]
            if source.get("sheet") and source.get("row"):
                anchors[source["sheet"]].append((source["row"], image["id"]))
    for places in anchors.values():
        places.sort()
    found = defaultdict(list)
    if anchors:
        for number, chunk in enumerate(chunks):
            for entry in chunk.get("evidence") or ():
                here = anchors.get(entry.get("sheet"))
                if here and (rows := _rows(entry)):
                    first, end = bisect_left(here, (rows[0],)), bisect_left(here, (rows[1] + 1,))
                    found[number].extend(name for _, name in here[first:end])
    return found


def given(doc, chunks, graph=None):
    """The pictures of a document, each with the ids of the passages that show it. Each of these gets the ids of its
    pictures as `images`. No passage holds a picture itself."""
    images = doc.images
    if not images:
        return images
    known = {image["id"]: image for image in images}
    for image in images:
        image["passages"] = []
    by_rows = _by_rows(images, chunks)
    for number, chunk in enumerate(chunks):
        ids = _SIGN.findall(chunk["text"]) + by_rows.get(number, [])
        if ids := [name for name in dict.fromkeys(ids) if name in known]:
            chunk["images"] = ids
            for name in ids:
                known[name]["passages"].append(chunk["id"])
    # On a slide the layout knows the box of each shape.
    blocks = getattr(graph, "_ids", None)
    if blocks:
        boxes = {
            block.id: block.source.get("bbox_pt") for block in graph.blocks if block.source.get("bbox_pt")
        }
        for place in (place for image in images for place in image["places"]):
            if "bbox_pt" not in place and (box := boxes.get(blocks.get(place.get("block")))):
                place["bbox_pt"] = box
    return images
