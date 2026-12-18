"""The spread of a gain: on how many files, and in how many source groups, DocTwill does better than another reader.

The pattern of tools/spread.py, made part of the claims page (CONDITIONS.md, 16 December 2026). A mean can rest on a
few files or on one source of the corpus; the spread shows it: the files where DocTwill is better, worse and the same,
and the source groups on each side, a group's side being the sign of its files' differences summed.
"""

from __future__ import annotations

from collections import defaultdict
from dataclasses import dataclass

TOLERANCE = 1e-9  # a difference no larger than this is no difference
NO_GROUP = "no known source"  # the group of a file that no ledger places


@dataclass(frozen=True)
class Spread:
    better: int
    worse: int
    same: int
    groups_better: int
    groups_worse: int
    groups_same: int

    def text(self):
        return (
            f"files better {self.better:,}, worse {self.worse:,}, same {self.same:,}; "
            f"source groups better {self.groups_better}, worse {self.groups_worse}"
        )


def spread(change, group_of):
    """`change` maps each file to DocTwill's difference against the other reader, signed so that above zero is better
    for DocTwill; `group_of` maps a file to its source group. None without any file."""
    if not change:
        return None
    sums = defaultdict(float)
    for f, v in change.items():
        sums[group_of.get(f) or NO_GROUP] += v
    return Spread(
        better=sum(v > TOLERANCE for v in change.values()),
        worse=sum(v < -TOLERANCE for v in change.values()),
        same=sum(abs(v) <= TOLERANCE for v in change.values()),
        groups_better=sum(v > TOLERANCE for v in sums.values()),
        groups_worse=sum(v < -TOLERANCE for v in sums.values()),
        groups_same=sum(abs(v) <= TOLERANCE for v in sums.values()),
    )


def between(ours, theirs, group_of, higher=True):
    """The spread over the files that both readers have a value for: `ours` and `theirs` map a file to a value."""
    both = ours.keys() & theirs.keys()
    sign = 1 if higher else -1
    return spread({f: sign * (ours[f] - theirs[f]) for f in both}, group_of)
