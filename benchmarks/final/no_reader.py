"""Run a script of the repository where no build of DocTwill can be called (decided on 17 December 2026: no build
of DocTwill takes part in a reference or a witness).

  python -I no_reader.py SCRIPT [ARGS ...]

comparison/references.py imports DocTwill through cross_format/real.py and capture.py, and calls it for none of the
formats of the unseen set. Here `doctwill` is a module of which every name stops the run: a witness that used a
build of DocTwill could not be written, so that the rule is shown, not assumed. The script runs unchanged, as
__main__, with its own arguments. The module is a file in a folder of its own at the head of sys.path, so that every
process of the script's pool gets it, forked or spawned: a forked process keeps the module, and a spawned one (the
way of macOS) imports the script again with the same sys.path, which finds this module before any build. A process
that the script started with subprocess and a Python that has a build would still reach DocTwill; the scripts run
here start none. The guard covers DocTwill only: the other readers are kept out by the code, which calls none of
them, and none is installed in the environment that runs it.
"""

from __future__ import annotations

import atexit
import runpy
import shutil
import sys
import tempfile
from pathlib import Path

MODULE = '''"""doctwill without a build (benchmarks/final/no_reader.py): any name of it but the module's own stops the run."""


def __getattr__(name):
    if name.startswith("__") and name.endswith("__"):
        raise AttributeError(name)
    raise SystemExit(f"doctwill.{name} was used: a build of DocTwill took part in a witness")
'''


def install():
    """Put the module without a build first on sys.path and import it; returns its folder, removed at exit."""
    folder = Path(tempfile.mkdtemp(prefix="no-reader-"))
    atexit.register(shutil.rmtree, folder, True)
    (folder / "doctwill").mkdir()
    (folder / "doctwill" / "__init__.py").write_text(MODULE, encoding="utf-8")
    sys.path.insert(0, str(folder))
    sys.modules.pop("doctwill", None)
    import doctwill

    if Path(doctwill.__file__).parent.parent != folder:
        raise SystemExit(f"doctwill comes from {doctwill.__file__}, not from the module without a build")
    return folder


if __name__ == "__main__":
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    install()
    script = sys.argv[1]
    sys.argv = sys.argv[1:]
    runpy.run_path(script, run_name="__main__")
