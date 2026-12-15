"""Shared, deterministic evidence rubric for plain and projected CAD records."""

import json
import math
import re
from collections import defaultdict
from dataclasses import dataclass

from capture import LIMIT

DIMENSIONS = ("layer", "label", "geometry", "length", "vertex", "topology", "spline", "attribute")
TARGET = re.compile(r"layout (.+?), entity (\d+) \(([^,()]+), decoded handle ([A-Fa-f0-9]+|absent)\)")
GROUPS = re.compile(r"(?i)(?:^|\s)0\s+SECTION\s+2\s+(?:HEADER|TABLES|CLASSES|BLOCKS|ENTITIES|OBJECTS)\b")
PLAIN_LINE = re.compile(r"LINE (\[[^\]]+\])\s*(?:→|->)\s*(\[[^\]]+\])(?: length (\S+))?")
PLAIN_ROUND = re.compile(r"(ARC|CIRCLE|ELLIPSE) center (\[[^\]]+\])(?: (?:local )?radius (\S+))?")
PLAIN_POLY = re.compile(r"(LWPOLYLINE|POLYLINE) vertices (\d+) closed (true|false)", re.IGNORECASE)
EXPLICIT = re.compile(r"([A-Za-z_][\w]*)\s*[:=]\s*(.+)")


def windows(text):
    """Pack complete lines where possible. No overlap or inserted labels."""
    start = 0
    while start < len(text):
        stop = start + LIMIT
        if stop < len(text):
            boundary = text.rfind("\n", start, stop)
            if boundary < start:
                boundary = text.rfind(" ", start, stop)
            if boundary > start:
                stop = boundary + 1
        piece = text[start:stop].strip()
        if piece:
            yield piece
        start = stop


def classify(text, metadata):
    if not text.strip():
        return "empty"
    if GROUPS.search(text):
        return "raw_echo"
    properties = {line.strip() for field in metadata for line in field.splitlines() if line.strip()}
    lines = {line.strip() for line in text.splitlines() if line.strip()}
    if lines and lines <= properties:
        return "metadata_only"
    return "text"


@dataclass(frozen=True)
class Probe:
    key: tuple
    field: str
    tag: str = ""


def probe(q):
    """Decode the public bank's locator contract, independently of reader output."""
    if q["kind"] not in DIMENSIONS:
        return None
    m = TARGET.search(q["question"])
    if not m:
        raise ValueError(f"Unrecognized handle prompt {q['id']}")
    layout, ordinal, entity, handle = m.groups()
    if handle == "absent":
        return None
    prefix = f"{layout}/{ordinal}/{handle}"
    if not (q["locator"] == prefix or q["locator"].startswith(prefix + "/")):
        raise ValueError(f"Inconsistent source locator {q['id']}")
    key = (layout, handle.upper(), entity.upper())
    tail = q["locator"][len(prefix) :].lstrip("/")
    category = q["kind"]
    if category == "attribute":
        return Probe(key, "attribute_" + tail.upper(), q["question"].rsplit("attached to tag ", 1)[1][:-1])
    if category == "spline":
        field = "degree" if "degree" in q["question"] else "control_count"
    elif category == "vertex":
        field = tail.replace("/", "_")
    elif category == "topology":
        field = "closed"
    elif category == "geometry":
        field = tail or "vertex_count"
    else:
        field = tail or category
    return Probe(key, field)


def literal(q):
    """Standalone literal diagnostic. No field identity or numeric tolerance."""
    return re.compile(r"(?<!\w)" + re.escape(q["answer"]) + r"(?!\w)")


def correct(q, target, value):
    answer = q["answer"]
    if target.tag:
        return isinstance(value, dict) and value.get("tag") == target.tag and value.get("value") == answer
    if q["kind"] in ("layer", "label"):
        return isinstance(value, str) and value.strip() == answer
    if target.field == "closed":
        return isinstance(value, bool) and ("yes" if value else "no") == answer
    if isinstance(value, bool):
        return False
    if isinstance(value, list):
        actual = value
    elif isinstance(value, str):
        actual = value.strip("[]()").split(",")
    else:
        actual = [value]
    expected = answer.split(",")
    if len(actual) != len(expected):
        return False
    try:
        return all(
            math.isfinite(float(a)) and math.isclose(float(a), float(b), abs_tol=1e-6, rel_tol=1e-9)
            for a, b in zip(actual, expected, strict=True)
        )
    except (TypeError, ValueError):
        return False


def read_record(line):
    """Accept explicit JSON or named key/value records and conventional geometry lines."""
    line = line.strip()
    if line.startswith("{"):
        try:
            data = json.loads(line)
        except ValueError:
            return None
        if isinstance(data, dict):
            return data
    if "handle" in line.lower():
        data = {}
        for field in re.split(r"\s*[|;]\s*", line):
            match = EXPLICIT.fullmatch(field)
            if match:
                data[match[1].lower()] = match[2].strip()
        if data.get("handle"):
            return data
    if match := PLAIN_LINE.fullmatch(line):
        return {"type": "LINE", "start": match[1], "end": match[2], "length": match[3]}
    if match := PLAIN_ROUND.fullmatch(line):
        return {"type": match[1], "center": match[2], "radius": match[3]}
    if match := PLAIN_POLY.fullmatch(line):
        return {"type": match[1], "vertex_count": match[2], "closed": match[3].lower() == "true"}
    if line.startswith("Block ") and len(line) > 6:
        return {"type": "INSERT", "name": line[6:]}
    if line.startswith("POINT [") and line.endswith("]"):
        return {"type": "POINT", "location": line[6:]}
    return None


class Evidence:
    """Preserve record boundaries even when two entities share a window."""

    def __init__(self, passages, status):
        self.typed = defaultdict(list)
        self.linked = defaultdict(list)
        if status in ("raw_echo", "metadata_only"):
            return
        for i, passage in enumerate(passages):
            for line in passage.split("\n"):
                data = read_record(line)
                if not data or data.get("parent") is not None:
                    continue
                kind = str(data.get("type") or data.get("kind") or "").upper()
                if not kind:
                    continue
                self.typed[kind].append((i, data))
                if data.get("layout") and data.get("handle"):
                    key = (data["layout"], str(data["handle"]).upper(), kind)
                    self.linked[key].append((i, data))

    def match(self, q, target, layer):
        records = self.linked.get(target.key, ())
        candidates = [(i, r) for i, r in records if r.get(target.field) is not None]
        linked = {i for i, r in candidates if correct(q, target, r[target.field])}
        joint = {
            i
            for i, r in candidates
            if layer and r.get("layer") == layer and correct(q, target, r[target.field])
        }
        # Field-only coincidence is deliberately weaker than an entity citation.
        typed = bool(linked) or any(
            r.get(target.field) is not None and correct(q, target, r[target.field])
            for _, r in self.typed.get(target.key[2], ())
        )
        return bool(records), bool(candidates), typed, linked, joint
