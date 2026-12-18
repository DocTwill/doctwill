"""A forked child owns only workers it creates after the fork."""

import os
import subprocess
import sys

import pytest

SCRIPT = """
import os, sys, doctwill
paths = [sys.argv[1]] * 50
api = sys.argv[3]
read = doctwill.Loader().batch_files if api == "batch" else getattr(doctwill, api)
parent = read(paths, workers=3, max_batch_bytes=1)
first = next(parent)
assert first.path == paths[0]
pid = os.fork()
if pid == 0:
    if sys.argv[2] == "new":
        try:
            next(parent)
        except RuntimeError as exc:
            assert "fork" in str(exc)
        else:
            raise AssertionError("inherited iterator returned a result")
        parent.close()
        assert len(list(read(paths, workers=2))) == len(paths)
    sys.exit(0)
assert os.waitpid(pid, 0)[1] == 0
assert len(list(parent)) == len(paths) - 1
"""


@pytest.mark.skipif(not hasattr(os, "fork"), reason="requires POSIX fork")
@pytest.mark.parametrize("mode", ["exit", "new"])
@pytest.mark.parametrize("api", ["batch", "convert_all", "ingest"])
def test_child_of_a_live_batch(tmp_path, mode, api):
    path = tmp_path / "page.txt"
    path.write_text("texte")
    subprocess.run([sys.executable, "-I", "-c", SCRIPT, str(path), mode, api], timeout=20, check=True)
