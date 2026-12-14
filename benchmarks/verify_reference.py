"""Run selected public reference suites with imports mapped to the new package."""

import argparse
import subprocess
import sys
from pathlib import Path
from tempfile import TemporaryDirectory


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("reference", type=Path)
    root = parser.parse_args().reference.resolve()
    with TemporaryDirectory() as temp:
        suite = Path(temp) / "tests"
        suite.mkdir()
        (suite.parent / "sample_documents").symlink_to(root / "sample_documents", target_is_directory=True)
        (suite.parent / "eval").symlink_to(root / "eval", target_is_directory=True)
        (suite / "conftest.py").write_text(
            (root / "tests" / "conftest.py").read_text().replace("from doc2mark", "from doctwill")
        )
        for name in (
            "contextual",
            "layout_graph",
            "workbook",
            "mime_mapper",
            "text_formats",
            "basic",
            "output_paths",
            "batch_parallel",
            "batch_save_images",
            "simple",
        ):
            file = root / "tests" / f"test_{name}.py"
            (suite / file.name).write_text(
                file.read_text()
                .replace("from doc2mark", "from doctwill")
                .replace("import doc2mark", "import doctwill")
            )
        return subprocess.call(
            [
                sys.executable,
                "-m",
                "pytest",
                "-q",
                "--tb=short",
                "-W",
                "ignore::pytest.PytestUnknownMarkWarning",
                str(suite),
            ],
            cwd=suite.parent,
        )


if __name__ == "__main__":
    raise SystemExit(main())
