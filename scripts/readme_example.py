"""Print the first example of a language in a Markdown file: python -I scripts/readme_example.py README.md python|rust

The release run uses it after the uploads to run the README's first Python example against the package from PyPI and
its Rust example against the crates from crates.io, as a stranger would copy them."""

import re
import sys
from pathlib import Path

text = Path(sys.argv[1]).read_text(encoding="utf-8")
blocks = re.findall(rf"^(~~~|```){re.escape(sys.argv[2])}\n(.*?)^\1[ \t]*$", text, re.MULTILINE | re.DOTALL)
if not blocks:
    sys.exit(f"no {sys.argv[2]} example in {sys.argv[1]}")
sys.stdout.write(blocks[0][1])
