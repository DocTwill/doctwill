"""Generate and verify nested arrays in three different extrusion planes."""

import argparse
import json
from pathlib import Path

PLANES = {"valve": (0, 0, 1), "mirror": (0, 0, -1), "plane": (0, 1, 0)}


def generate(root):
    import ezdxf

    root.mkdir(parents=True, exist_ok=True)
    for name, normal in PLANES.items():
        doc = ezdxf.new("R2018", setup=True)
        doc.units = 4
        doc.layers.add("Fixture")
        guide = doc.blocks.new("Guide", base_point=(1, 2, 0))
        guide.add_line((1, 2, 0), (7, 2, 0))
        guide.add_circle((2, 3, 0), 0.5)
        assembly = doc.blocks.new("Assembly", base_point=(10, 10, 0))
        inner = assembly.add_blockref(
            "Guide", (14, 10, 0), dxfattribs={"rotation": 90, "xscale": 2, "yscale": 1}
        )
        array = doc.modelspace().add_blockref(
            "Assembly",
            (90, 30, 12),
            dxfattribs={"rotation": 90, "layer": "Fixture", "extrusion": normal, "xscale": 2, "yscale": 3},
        )
        array.grid(size=(2, 3), spacing=(20, 35))
        # Apply both matrices to the actual endpoints. Decomposing into a new INSERT
        # first can lose shear or swap effective axes under nonuniform scaling.
        points = [
            [list(item.matrix44().transform(inner.matrix44().transform(v))) for v in ((1, 2, 0), (7, 2, 0))]
            for item in array.multi_insert()
        ]
        (root / f"{name}.matrix.json").write_text(json.dumps(points))
        doc.saveas(root / f"{name}.dxf")
        doc.saveas(root / f"{name}-binary.dxf", fmt="bin")


def rounded(v):
    return tuple(round(x, 5) for point in v for x in point)


def check(root):
    import doctwill

    for name in PLANES:
        reference = sorted(map(rounded, json.loads((root / f"{name}.matrix.json").read_text())))
        assert len(reference) == 6
        for suffix in (".dxf", "-binary.dxf", ".dwg"):
            path = root / (name + suffix)
            doc = doctwill.load(path)
            scene = doc.cad
            assert scene and scene["partial"] is False
            lines = [item for item in scene["occurrences"] if item["kind"] == "LINE"]
            coords = sorted(rounded([item["world"]["start"], item["world"]["end"]]) for item in lines)
            assert coords == reference, path
            assert all(
                item["layer"] == "Fixture" and abs(item["world"]["length"] - 36) < 1e-8 for item in lines
            )
            assert all(
                item["world"]["radius"] is None for item in scene["occurrences"] if item["kind"] == "CIRCLE"
            )
            print(path.name, "six placed line endpoints verified")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("mode", choices=("generate", "check"))
    a = parser.parse_args()
    (generate if a.mode == "generate" else check)(a.root)
