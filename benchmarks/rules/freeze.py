"""Maintainer utility. Pack generated non-image sources. Never bundle a VBA project."""

import argparse
import hashlib
import io
import re
import sys
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZipFile, ZipInfo

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "accuracy"))
from formats import IMAGES, INDUSTRIES, supported_formats


def inert(data):
    output = io.BytesIO()
    with ZipFile(io.BytesIO(data)) as source, ZipFile(output, "w", ZIP_DEFLATED) as dest:
        for name in source.namelist():
            if name.endswith("vbaProject.bin"):
                continue
            payload = source.read(name)
            if name.endswith(".rels"):
                payload = re.sub(rb"<Relationship [^>]*vbaProject[^>]*/>", b"", payload)
            if name == "[Content_Types].xml":
                payload = re.sub(rb"<Default [^>]*vbaProject[^>]*/>", b"", payload)
            dest.writestr(name, payload)
    return output.getvalue()


def pack(folder, path):
    supported = supported_formats() - set(IMAGES)
    with ZipFile(path, "w") as archive:
        for industry in INDUSTRIES:
            for fmt in sorted(supported | {"dxfb"}):
                source = folder / f"{industry}.{fmt}"
                raw = source.read_bytes()
                if fmt == "xlsm":
                    raw = inert(raw)
                if raw.startswith(b"PK"):
                    with ZipFile(io.BytesIO(raw)) as z:
                        if any("vbaproject" in n.lower() or b"/Users/" in z.read(n) for n in z.namelist()):
                            raise ValueError(f"Unexpected embedded data in {source.name}")
                if b"/Users/" in raw:
                    raise ValueError(source.name)
                archive.writestr(ZipInfo(source.name), raw, compress_type=ZIP_DEFLATED, compresslevel=9)
    print(hashlib.sha256(path.read_bytes()).hexdigest())


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("folder", type=Path)
    p.add_argument("dest", type=Path)
    args = p.parse_args()
    pack(args.folder, args.dest)
