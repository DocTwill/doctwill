"""Independent controls for the CAD assembly scorer."""

import tempfile
import unittest
from pathlib import Path

import doctwill
import ezdxf
from cad_assembly import audit, declared_units, validate


class TestCadAssembly(unittest.TestCase):
    def test_header_must_be_present(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "units.dxf"
            for sep in ("\n", "\r\n"):
                path.write_bytes(
                    sep.join(
                        (
                            "0",
                            "SECTION",
                            "2",
                            "HEADER",
                            "9",
                            "$INSUNITS",
                            "70",
                            "4",
                            "0",
                            "ENDSEC",
                            "0",
                            "EOF",
                            "",
                        )
                    ).encode()
                )
                self.assertEqual(declared_units(path), 4)
            path.write_bytes(b"0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n")
            self.assertIsNone(declared_units(path))

    def test_wrong_handle_and_coordinates_do_not_pass_strict_comparison(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "nested.dxf"
            doc = ezdxf.new("R2013")
            doc.blocks.new("Device").add_attdef("MODEL", insert=(3, 1), text="007", dxfattribs={"flags": 2})
            doc.blocks.new("Cabinet").add_blockref("Device", (5, 1))
            doc.modelspace().add_blockref("Cabinet", (2, 3)).grid((1, 2), (10, 20))
            doc.saveas(path)
            cad = doctwill.load(path).cad
            score = audit(path, cad)["independent"]
            self.assertEqual(score["strict_paths"], 4)
            self.assertEqual(score["strict_attributes"], 2)
            outer, inner, _, _ = cad["assembly"]["instances"]
            inner["attributes"][0]["position"][0] += 1
            self.assertEqual(audit(path, cad)["independent"]["strict_attributes"], 1)
            cad["occurrences"][outer["id"] - 1]["handle"] = outer["handle"] = "BAD"
            score = audit(path, cad)["independent"]
            self.assertEqual(score["strict_paths"], 2)
            self.assertEqual(score["paths_without_handles"], 4)
            outer["children"].clear()
            with self.assertRaisesRegex(ValueError, "Child edge"):
                validate(cad)
