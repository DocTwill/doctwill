"""The version of the package, which importing it does not read."""

from importlib.metadata import version
from subprocess import run
from sys import executable

import doctwill


def test_the_version_is_read_when_it_is_asked_for():
    code = (
        "import sys\nbefore = 'importlib.metadata' in sys.modules\nimport doctwill\n"
        "assert ('importlib.metadata' in sys.modules) is before and '__version__' not in vars(doctwill)\n"
        "print(doctwill.__version__)\nassert vars(doctwill)['__version__'] is doctwill.__version__"
    )
    found = run([executable, "-c", code], capture_output=True, text=True, check=False)
    assert found.stdout.strip() == version("doctwill") == doctwill.__version__, found.stderr
