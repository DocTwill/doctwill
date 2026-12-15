"""Report original field counts alongside a source-spacing sensitivity check.

Use the original output matches, with no modifications to the converters or
their scoring. Restrict only the source counts of amounts and percentages.
This detects sensitivity to text extracted across columns or separate rows.
"""

import argparse
import json
import re
from collections import Counter

from facts import NUMBER, cleaned
from run import ROOT, read_output

TIGHT = {
    "currency": re.compile(r"(?<![0-9+−-])[+−-]?[$£€¥][ \t]?[+−-]?" + NUMBER + r"(?![0-9]|[.,][0-9])"),
    "percent": re.compile(r"(?<![0-9.,+−-])[+−-]?" + NUMBER + r"[ \t]?%"),
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate")
    args = parser.parse_args()
    original = json.loads((ROOT / f"{args.candidate}-facts.json").read_text())
    groups = {}
    for name, kind, key, count, base, _, trial in original["rows"]:
        if kind != "numbered_label":
            groups.setdefault(name, []).append((kind, key, count, base, trial))
    data = []
    for name, records in groups.items():
        source = cleaned(read_output("witness", name))
        counts = {
            kind: Counter(re.sub(r"\s+", "", m[0]).casefold() for m in pattern.finditer(source))
            for kind, pattern in TIGHT.items()
        }
        totals = [0] * 6
        for kind, key, n, b, t in records:
            keep = min(n, counts[kind][key]) if kind in counts else n
            for i, item in enumerate([n, b, t, keep, min(b, keep), min(t, keep)]):
                totals[i] += item
        data.append([name, *totals])
    result = {
        "columns": ["file", "source", "base", "trial", "tight_source", "tight_base", "tight_trial"],
        "rows": data,
    }
    (ROOT / f"{args.candidate}-spacing.json").write_text(json.dumps(result, indent=2))
    print(args.candidate, [sum(row[i] for row in data) for i in range(1, 7)])


if __name__ == "__main__":
    main()
