"""Explain additional native formula positions without counting every array result as an anchor."""

import argparse
import csv
import sys
from pathlib import Path
from zipfile import ZipFile

import doctwill
from lxml import etree
from openpyxl.utils import coordinate_to_tuple, range_boundaries

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from office import parts


def coverage(file):
    native = doctwill.load(file, include_formulas=True, include_workflows=True)
    predicted = {(v["sheet"], v["cell"]) for v in native.metadata["formulas"]}
    direct = set()
    covered = set()
    with ZipFile(file) as z:
        for _, sh, part in parts(z, "xl/workbook.xml", "sheet"):
            label = sh.get("name")
            if sh.get("state", "visible") != "visible" or not part.startswith("xl/worksheets/"):
                continue
            ranges = []
            with z.open(part) as stream:
                for _, row in etree.iterparse(
                    stream, events=("end",), tag="{*}row", resolve_entities=False, no_network=True
                ):
                    for cell in row.iterchildren("{*}c"):
                        formula = cell.find("{*}f")
                        if formula is None:
                            continue
                        direct.add((label, cell.get("r")))
                        if formula.get("t") == "array" and formula.get("ref"):
                            ranges.append(range_boundaries(formula.get("ref")))
                    row.clear()
                    while row.getprevious() is not None:
                        del row.getparent()[0]
            for sheet, address in predicted - direct:
                if sheet != label:
                    continue
                r, c = coordinate_to_tuple(address)
                if any(left <= c <= right and top <= r <= bottom for left, top, right, bottom in ranges):
                    covered.add((sheet, address))
    return [
        file.name,
        len(predicted),
        len(predicted & direct),
        len(covered),
        len(predicted - direct - covered),
    ]


if __name__ == "__main__":
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("rich", type=Path)
    cli.add_argument("dest", type=Path)
    cli.add_argument("--regression", type=Path)
    a = cli.parse_args()
    with a.dest.open("w", newline="") as f:
        w = csv.writer(f, lineterminator="\n")
        w.writerow(["file", "reported", "xml_f", "array_follower", "unexplained"])
        for name, root in [("rich", a.rich), ("regression", a.regression)]:
            if not root:
                continue
            with (HERE / "results" / (name + ".csv")).open() as ledger:
                for row in csv.DictReader(ledger):
                    if row["ext"] == "xlsm" and row.get("formula_reported") != row.get("formula_expected"):
                        w.writerow(coverage(root / "files" / row["file"]))
