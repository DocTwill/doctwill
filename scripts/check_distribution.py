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


def complete(folder: Path, version: str):
    """A release's whole set: the source distribution and the five abi3 wheels of the version, nothing else."""
    names = sorted(p.name for p in folder.iterdir())
    wheels = [n for n in names if n.startswith(f"doctwill-{version}-cp310-abi3-") and n.endswith(".whl")]
    assert len(names) == 6 and len(wheels) == 5 and f"doctwill-{version}.tar.gz" in names, names
    print("complete set of", version, "checked")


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
    parser.add_argument(
        "--complete", action="store_true", help="the folder must hold exactly the six files of a release"
    )
    args = parser.parse_args()
    # Maturin writes Cargo's -dev.N as .devN in filenames and Python metadata.
    version = args.version.replace("-dev.", ".dev")
    if args.folder:
        inspect(args.folder, version)
        if args.complete:
            complete(args.folder, version)
    if args.installed:
        smoke(version)
