"""Controls for independent CAD evidence. No corpus labels or model needed."""

import json
import sys
import unittest
from pathlib import Path

import numpy as np

sys.path.insert(0, str(Path(__file__).resolve().parent))
from capture import LIMIT, bounded, fields
from evidence import Evidence, classify, probe, windows
from rank import top
from score import evaluate


def query(kind="layer", tail="", answer="Lighting"):
    return {
        "id": "test",
        "question": "Which layer contains layout Floor/A, entity 4 (LINE, decoded handle AE)?",
        "locator": "Floor/A/4/AE" + tail,
        "kind": kind,
        "answer": answer,
    }


def record(**values):
    return json.dumps({"layout": "Floor/A", "type": "LINE", "handle": "AE", "layer": "Lighting", **values})


class CadEvidence(unittest.TestCase):
    def score(self, q, passages, ranks=(0,), status="text", layer=None):
        return evaluate(q, probe(q), passages, ranks, Evidence(passages, status), layer)[0]

    def test_no_cross_entity_join_within_a_passage(self):
        text = record(layer="Gas") + "\n" + record(handle="AB")
        counts = self.score(query(), [text])
        self.assertEqual(counts["literal_only"], 1)
        self.assertEqual(counts["typed_evidence"], 1)
        self.assertEqual(counts["field_present"], 1)
        self.assertEqual(counts["linked_evidence"], 0)
        for change in ({"layout": "Floor/B"}, {"type": "ARC"}, {"handle": "AEE"}, {"parent": 1}):
            self.assertEqual(self.score(query(), [record(**change)])["linked_evidence"], 0)

    def test_provenance_and_search_ranks_are_distinct(self):
        passages = [record(handle="33"), record()]
        counts = self.score(query(), passages, (0, 1))
        self.assertEqual(counts["linked_evidence"], 1)
        self.assertEqual(counts["linked_at_1"], 0)
        self.assertEqual(counts["linked_at_5"], 1)
        self.assertEqual(self.score(query(), [], ())["questions"], 1)

    def test_shared_plain_and_json_field_rules(self):
        text = "layout=Floor/A | type=LINE | handle=AE | layer=Lighting"
        self.assertEqual(self.score(query(), [text])["linked_evidence"], 1)
        q = query("geometry", "/start", "12, 24, 0")
        evidence = self.score(q, ["LINE [12.0, 24, 0] → [0,0,0] length 14"])
        self.assertEqual(evidence["typed_evidence"], 1)
        self.assertEqual(evidence["linked_evidence"], 0)

    def test_full_coordinate_and_weak_layer_rejection(self):
        q = query("geometry", "/start", "12, 24, 0")
        for point in ([12, 24], [12, 0, 24], [12, 24, 0.000002]):
            self.assertEqual(self.score(q, [record(start=point)])["linked_evidence"], 0)
        rec = record(start=[12, 24, 0.0000001])
        self.assertEqual(self.score(q, [rec], layer="Lighting")["linked_with_layer"], 1)
        self.assertEqual(self.score(q, [rec], layer="Other")["linked_with_layer"], 0)

    def test_attribute_must_match_parent_handle_child_handle_and_tag(self):
        q = query("attribute", "/BB", "A002")
        q["question"] = (
            "For layout Floor/A, entity 4 (INSERT, decoded handle AE), what value is attached to tag PART?"
        )
        data = record(type="INSERT", attribute_BB={"tag": "PART", "value": "A002"})
        self.assertEqual(self.score(q, [data])["linked_at_1"], 1)
        for wrong in ("AE", "BB", "PART"):
            self.assertEqual(self.score(q, [data.replace(wrong, "CC")])["linked_evidence"], 0)

    def test_metadata_and_raw_group_codes_cannot_pass(self):
        for text, status in [
            ("0\nSECTION\n2\nENTITIES\n" + record(), "raw_echo"),
            ("0 SECTION 2 HEADER 9 $ACADVER 1 AC1032", "raw_echo"),
            (record(), "metadata_only"),
            ("   ", "empty"),
        ]:
            self.assertEqual(classify(text, [record()]), status)
            self.assertEqual(self.score(query(), [text], status=status)["linked_evidence"], 0)

    def test_passage_bound_and_bad_scalar(self):
        lines = list(windows("文" * 2200 + "\nend"))
        self.assertTrue(all(len(s) <= LIMIT for s in lines))
        self.assertEqual("".join(lines), "文" * 2200 + "\nend")
        records = list(bounded({"handle": "AC"}, [("description", "q" * 2000), ("length", 123)]))
        self.assertEqual([json.loads(s) for s in records], [{"handle": "AC", "length": 123}])

    def test_display_text_uses_utf8_byte_offsets(self):
        text = "電力\nLine α".encode()
        row = {"kind": "MTEXT", "blocks": [0, 1]}
        data = dict(fields(row, {}, [{"start": 7, "end": len(text)}], text))
        self.assertEqual(data["text"], "Line α")

    def test_cosine_ranking_ties_have_deterministic_ordinals(self):
        q = np.asarray([[1.0, 0.0], [0.0, 1.0]])
        p = np.asarray([[1.0, 0.0], [0.0, 1.0], [1.0, 0.0]])
        self.assertEqual(top(q, p), [[0, 2, 1], [1, 0, 2]])
        self.assertEqual(top(q, []), [[], []])


class NewTexts(unittest.TestCase):
    """rank.py over the new texts: the other readers from full.py's ledger, DocTwill from the page's own run."""

    def test_the_answers_come_from_the_ledger_and_the_run_and_a_capture_of_another_build_is_refused(self):
        import csv
        import hashlib
        import tempfile

        import rank

        identity = rank.identity()
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            (tmp / "bundle/output/tika").mkdir(parents=True)
            (tmp / "bundle/corpus").mkdir(parents=True)
            (tmp / "bundle/corpus/manifest.jsonl").write_text('{"file": "0a.dxf"}\n')
            (tmp / "bundle/output/tika/worker-0.jsonl").write_text(
                json.dumps({"file": "0a.dxf", "status": "ok", "sha": "s"}) + "\n"
            )
            (tmp / "full").mkdir()
            with (tmp / "full/full-files.csv").open("w", newline="") as f:
                w = csv.writer(f)
                w.writerow(["engine", "file", "format", "status", "ms", "output_sha256"])
                w.writerow(["tika", "0a.dxf", "dxf", "ok", "", "s"])
                w.writerow(["doctwill", "0a.dxf", "dxf", "ok", "", "old"])  # never the page's DocTwill
            identity.write(
                tmp / "full", "full.py", "dev", ["0a.dxf"], texts=identity.texts(tmp / "bundle/output")
            )
            (tmp / "run/text").mkdir(parents=True)
            (tmp / "run/run.json").write_text(
                json.dumps({"commit": "c", "native_sha256": "n", "modified": False})
            )
            with (tmp / "run/documents.csv").open("w", newline="") as f:
                w = csv.writer(f)
                w.writerow(["file", "format", "status", "ms", "output_sha256"])
                w.writerow(["0a.dxf", "dxf", "ok", "1", hashlib.sha256(b"x").hexdigest()])
            found = rank.read_log(tmp / "full", tmp / "run")
            self.assertEqual(found["0a.dxf", "tika"]["output_sha256"], "s")
            self.assertEqual(found["0a.dxf", "doctwill"]["folder"], str(tmp / "run/text"))
            self.assertEqual(found["0a.dxf", "doctwill"]["output_sha256"], hashlib.sha256(b"x").hexdigest())
            (tmp / "cap").mkdir()
            (tmp / "cap/capture.json").write_text(json.dumps({"version": "v", "native_sha256": "n"}))
            made = rank.source(
                tmp / "bundle", tmp / "cap/native.jsonl.gz", tmp / "full", tmp / "run", "dev", {"0a.dxf"}
            )
            self.assertEqual(made["doctwill"], {"commit": "c", "native": "n", "modified": False})
            self.assertEqual(made["texts"], identity.texts(tmp / "bundle/output"))
            (tmp / "cap/capture.json").write_text(json.dumps({"version": "v", "native_sha256": "other"}))
            with self.assertRaises(SystemExit) as stop:
                rank.source(
                    tmp / "bundle", tmp / "cap/native.jsonl.gz", tmp / "full", tmp / "run", "dev", {"0a.dxf"}
                )
            self.assertIn("captured by another build", str(stop.exception))
            (tmp / "bundle/output/tika/worker-0.jsonl").write_text(
                json.dumps({"file": "0a.dxf", "status": "ok", "sha": "t"}) + "\n"
            )
            with self.assertRaises(SystemExit) as stop:
                rank.source(
                    tmp / "bundle", tmp / "cap/native.jsonl.gz", tmp / "full", tmp / "run", "dev", {"0a.dxf"}
                )
            self.assertIn("was not made from the texts", str(stop.exception))
