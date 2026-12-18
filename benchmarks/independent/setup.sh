#!/bin/bash
# olmOCR-bench at a fixed data revision, and its scorer at a fixed commit, for benchmarks/independent/olmocr_bench.py.
#
#   bash benchmarks/independent/setup.sh [DATA]       DATA defaults to ~/code/doctwill/dist/independent/olmOCR-bench
#
# The scorer environment (olmocr[bench] and the Chromium that Playwright uses to render formulas with KaTeX) goes to
# target/bench/envs/olmocr of this worktree; the data to DATA. Nothing is changed in either.
set -euo pipefail
W=$(cd "$(dirname "$0")/../.." && pwd)
B=${BENCH_TARGET:-$W/target/bench}
DATA=${1:-$HOME/code/doctwill/dist/independent/olmOCR-bench}
REVISION=54a96a6fb6a2bd3b297e59869491db4d3625b711
SCORER=f7cfe4c22098b154c76b6ec950d1c0a464eecf8d
export UV_CACHE_DIR=${UV_CACHE_DIR:-$B/uv-cache} UV_PYTHON_INSTALL_DIR=${UV_PYTHON_INSTALL_DIR:-$B/python}
export HF_HOME=$B/hf PLAYWRIGHT_BROWSERS_PATH=$B/playwright
mkdir -p "$B"
# Linters and searches skip the installed environments: a copy without .git (made by rsync) cannot apply .gitignore.
printf '*\n' > "$B/.ignore"
ENV=$B/envs/olmocr
[ -x "$ENV/bin/python" ] || uv venv -q --python 3.12.12 "$ENV"
# The scorer imports numpy for its bootstrap intervals, which olmocr[bench] does not install.
uv pip install -q --python "$ENV/bin/python" "olmocr[bench] @ git+https://github.com/allenai/olmocr@$SCORER" huggingface_hub numpy==2.5.5
uv pip freeze -q --python "$ENV/bin/python" > "$B/pins/olmocr.frozen"
"$ENV/bin/python" -m playwright install chromium
"$ENV/bin/python" -I -c "
from huggingface_hub import snapshot_download
snapshot_download('allenai/olmOCR-bench', repo_type='dataset', revision='$REVISION', local_dir='$DATA')
"
# A formula must render, or every math test of the scorer fails to load.
"$ENV/bin/python" -I -c "
from olmocr.bench.katex.render import render_equation
print('katex render ok' if render_equation(r'\frac{a}{b}') else 'katex render FAILED')
"
find "$DATA/bench_data/pdfs" -name '*.pdf' | wc -l | sed 's/^/pages: /'
