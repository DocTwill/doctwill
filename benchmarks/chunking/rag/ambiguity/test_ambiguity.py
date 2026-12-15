"""Constructed controls for source ambiguity and receipt integrity."""

import gzip
import json
import sys
import tempfile
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
import diagnose as d


def item(uid, fmt, q, a):
    file = uid + "." + fmt
    return d.Item(
        uid,
        file,
        fmt,
        "real",
        "agent",
        d.fingerprint(q),
        d.fingerprint(d.normalize(q)),
        d.fingerprint(d.normalize(a)),
        d.overlap(q, a, file),
    )


class Ambiguity(unittest.TestCase):
    def test_scope_conflict_and_unicode(self):
        rows = [
            item("1", "pdf", "ＳＡＬＥＳ  total?", "10"),
            item("2", "pdf", "sales\nTOTAL?", "10"),
            item("3", "xlsx", "sales total?", "20"),
        ]
        ids, counts, answers, variants = d.group(rows, "global")
        self.assertEqual(
            (ids.tolist(), counts.tolist(), answers.tolist(), variants.tolist()), ([0, 0, 0], [3], [2], [3])
        )
        _, counts, answers, _ = d.group(rows, "format")
        self.assertEqual(counts.tolist(), [2, 1])
        self.assertEqual(answers.tolist(), [1, 1])

    def test_prompt_weights_and_no_arbitrary_first_target(self):
        ids = np.array([0, 0, 0, 1])
        ranks = np.array([[1, 1, 1], [0, 0, 2], [0, 0, 0], [2, 4, 4]])
        stats = d.summarize(ids, ranks)
        self.assertEqual(stats, d.summarize(ids[::-1], ranks[::-1]))
        self.assertEqual(stats["hit5"], 2)
        self.assertAlmostEqual(stats["macro_hit5"], (1 / 3 + 1) / 2)
        self.assertEqual(stats["prompts_all_targets_hit5"], 1)
        self.assertEqual(stats["prompts_any_target_hit5"], 2)

    def test_leak_screen_propagates_over_all_sibling_sources(self):
        rows = [item("1", "pdf", "Subtotal 1,230?", "1230"), item("2", "xls", "subtotal 1,230?", "300")]
        flagged = [x for x in d.partitions(rows, "global") if x[:3] == ("leak_screen", "flagged", "all")]
        self.assertEqual(flagged[0][3].tolist(), [0, 1])
        self.assertTrue(d.overlap("A" * 64, "123", "unknown")[2])

    def test_receipt_rank_bounds(self):
        for pair in ([0, 3], [2, 1], [0, 6], [-1, 0], [True, 1], [1]):
            with self.assertRaises(ValueError):
                d.parse_ranks(pair)
        self.assertEqual(d.parse_ranks([2, 5]), (2, 5))

    def test_incomplete_duplicate_and_wrong_file_receipts_rejected(self):
        data = [item("1", "pdf", "Question?", "X")]
        entry = {"file": "1.pdf", "id": "1", "format": [1, 2], "oracle": [1, 1], "global": [0, 0]}
        with tempfile.TemporaryDirectory() as path:
            root = Path(path)
            (root / "example").mkdir()
            for rows in [[], [entry, entry], [{**entry, "file": "2.pdf"}]]:
                with gzip.open(root / "example/per-query.jsonl.gz", "wt") as stream:
                    for row in rows:
                        stream.write(json.dumps(row) + "\n")
                with self.assertRaises(ValueError):
                    d.receipts(data, root, "example")

    def test_exact_query_cannot_retrieve_more_than_five_distinct_sources(self):
        rows = [item(str(i), "pdf", "A value?", "X") for i in range(8)]
        ranks = np.zeros((8, 6), dtype=int)
        ranks[:2, 0] = 1
        entry = next(d.exact_audit(rows, ranks, "demo"))
        self.assertEqual(entry["max_target_hits_one_ranking"], 5)
        self.assertEqual(entry["rank_collisions"], 1)
