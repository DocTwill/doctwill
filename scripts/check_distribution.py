"""Validate archives and smoke-test an installed wheel outside the checkout."""

import argparse
import importlib.metadata
import tarfile
import zipfile
from pathlib import Path


def inspect(folder: Path, version: str):
    for path in folder.iterdir():
        if path.suffix == ".whl":
            with zipfile.ZipFile(path) as archive:
                names = archive.namelist()
            assert any(x.endswith((".so", ".pyd")) for x in names)
            assert "doctwill/py.typed" in names
        elif path.name.endswith(".tar.gz"):
            with tarfile.open(path) as archive:
                names = archive.getnames()
            for member in (
                "Cargo.lock",
                "crates/cli/Cargo.toml",
                "bindings/python/src/lib.rs",
                "pyproject.toml",
            ):
                assert f"doctwill-{version}/{member}" in names, member
        else:
            raise ValueError(path)
        assert path.name.startswith(f"doctwill-{version}-") or path.name == f"doctwill-{version}.tar.gz"
        assert not any({".venv", ".git", "target", "__pycache__"} & set(Path(n).parts) for n in names)
        for note in ("LICENSE-MIT", "LICENSE-APACHE", "THIRD-PARTY-NOTICES.txt", "DOC2MARK-LICENSE.txt"):
            assert any(n.endswith("/" + note) for n in names), note
        print(path.name, "checked")


def smoke(version: str):
    import doctwill

    assert importlib.metadata.version("doctwill") == doctwill.__version__ == version
    doc = doctwill.load_bytes("stock.csv", b"sku,stock\nA1,7\n")
    assert "A1" in doc.content and doc.tables[0]["headers"] == ["sku", "stock"]
    assert "hello" in doctwill.load_bytes("sample.txt", b"hello").content
    print("Installed extension OK", version)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("version")
    parser.add_argument("--folder", type=Path)
    parser.add_argument("--installed", action="store_true")
    args = parser.parse_args()
    # Maturin writes Cargo's -dev.N as .devN in filenames and Python metadata.
    version = args.version.replace("-dev.", ".dev")
    if args.folder:
        inspect(args.folder, version)
    if args.installed:
        smoke(version)
