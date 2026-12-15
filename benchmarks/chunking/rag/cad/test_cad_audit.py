"""Arithmetic and denominator controls, independent of real drawing labels."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from audit import random_hit, stats, timing


class AuditControls(unittest.TestCase):
    def test_sampling_without_replacement(self):
        self.assertEqual(random_hit(0, 0, 5), 0)
        self.assertAlmostEqual(random_hit(10, 2, 1), 0.2)
        self.assertAlmostEqual(random_hit(10, 2, 5), 1 - 56 / 252)
        self.assertEqual(random_hit(3, 1, 5), 1)
        self.assertEqual(random_hit(4, 0, 5), 0)
        with self.assertRaises(ValueError):
            random_hit(5, 6, 1)

    def test_nearest_rank_and_units(self):
        result = stats("stage", [n / 1000 for n in range(1, 21)])
        self.assertEqual(result, {"stage_total_s": 0.21, "stage_median_ms": 10.5, "stage_p95_ms": 19})

    def test_failed_attempts_and_unattempted_formats(self):
        record = {
            "status": "text",
            "n": 2,
            "q": 10,
            "source_s": 1.0,
            "prepare_s": 0.5,
            "encode_s": 0.3,
            "search_s": 0.2,
        }
        failed = {
            **record,
            "status": "error",
            "n": 0,
            "source_s": 0.1,
            "prepare_s": 0.0,
            "encode_s": 0.0,
            "search_s": 0.0,
        }
        absent = {**failed, "status": "not_applicable"}
        key = ("demo", "text", "dwg")
        result = timing(key, [record, failed], 0.01)
        self.assertEqual(result["attempted_files"], 2)
        self.assertEqual(result["nonempty_files"], 1)
        self.assertEqual(result["searched_questions"], 10)
        self.assertEqual(result["pipeline_total_s"], 2.1)
        self.assertEqual(result["pipeline_with_query_total_s"], 2.3)
        self.assertEqual(result["pipeline_median_ms"], 1050)
        no_attempt = timing(key, [absent], 0.01)
        self.assertEqual(no_attempt["attempted_files"], 0)
        self.assertEqual(no_attempt["pipeline_total_s"], "")
