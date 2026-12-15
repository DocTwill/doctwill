"""Small counterexamples for the scorer and the fixture generator."""

import json
import unittest

from merged_inputs import dense, expand_axes, ledger, validate
from merged_score import html_table, score

GRID = [2, 3, [[0, 0, 2, 1, "A"], [0, 1, 1, 2, "B"], [1, 1, 1, 1, "42"], [1, 2, 1, 1, "42"]]]
HTML = '<table><tr><th rowspan="2">A</th><th colspan="2">B</th></tr><tr><td>42</td><td>42</td></tr></table>'


class ScoringTests(unittest.TestCase):
    def test_html_and_native_match(self):
        result = score(GRID, HTML, "md")
        self.assertEqual(result, score(GRID, json.dumps([GRID]), "native"))
        self.assertEqual((result["exact"], result["labeled_merges"], result["positioned"]), (1, 2, 4))

    def test_flat_positions_do_not_imply_spans(self):
        result = score(GRID, "| A | B | |\n|---|---|---|\n| |42|42|", "md")
        self.assertEqual((result["positioned"], result["matched"], result["exact"]), (4, 0, 0))

    def test_missing_value_and_wrong_origin(self):
        result = score(GRID, HTML.replace(">42<", ">43<", 1), "md")
        self.assertEqual((result["found"], result["matched"], result["exact"]), (3, 2, 0))
        result = score(GRID, HTML.replace(">B<", ">A<"), "md")
        self.assertEqual((result["matched"], result["labeled_merges"], result["exact"]), (2, 1, 0))

    def test_wrong_dimension_extra_table_and_missing_export(self):
        result = score(GRID, json.dumps([[3, 3, GRID[2]]]), "native")
        self.assertFalse(result["exact"])
        result = score(GRID, HTML + HTML, "md")
        self.assertEqual((result["matched"], result["predicted"], result["exact"]), (2, 4, 0))
        self.assertEqual(score(GRID, "", "md")["matched"], 0)
        self.assertEqual(score(GRID, "[]", "native")["expected"], 2)

    def test_rectangular_range_and_empty_slots(self):
        expected = [2, 3, [[0, 0, 2, 2, "K70123"], [0, 2, 1, 1, ""], [1, 2, 1, 1, "17%"]]]
        body = '<table><tr><td rowspan="2" colspan="2">K70123</td><td></td></tr><tr><td>17%</td></tr></table>'
        result = score(expected, body, "md")
        self.assertEqual((result["exact"], result["both_matched"], result["found"]), (1, 1, 2))
        self.assertEqual(score(expected, body.replace('rowspan="2"', 'rowspan="1"'), "md")["matched"], 0)

    def test_overlap_rejected(self):
        with self.assertRaises(ValueError):
            html_table(
                '<table><tr><td>A</td><td rowspan="2">B</td></tr><tr><td colspan="2">C</td></tr></table>'
            )

    def test_plans_are_complete_and_dense(self):
        for seed in range(16):
            data = dense(seed)
            validate(data)
            validate(ledger(seed))
            self.assertGreaterEqual(sum(h * w > 1 for _, _, h, w, _ in data[2]), 35)
            for axis, limit in enumerate(data[:2]):
                self.assertEqual({cell[axis] for cell in data[2]}, set(range(limit)))
            expanded = expand_axes(data, seed)
            validate(expanded)
            for axis, limit in enumerate(expanded[:2]):
                self.assertEqual(len({c[axis] for c in expanded[2]}), limit - 2)


if __name__ == "__main__":
    unittest.main()
