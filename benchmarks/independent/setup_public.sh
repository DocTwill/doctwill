#!/bin/bash
# The environments, scorers and data of the public benchmarks in benchmarks/independent/PUBLIC-BENCHMARKS.md.
#
#   bash benchmarks/independent/setup_public.sh TARGET [readers] [opendataloader] [parsebench] [office]
#
# Everything goes below TARGET; nothing is changed in the benchmarks. `readers` installs the six readers with the setup
# script and the pins of the timing run (benchmarks/speed/setup.sh), DocTwill from its published wheel. `opendataloader`
# and `parsebench` fetch each benchmark at its fixed revision and install its scorer with the versions of its own lock
# file. `office` fetches the programs, questions and files of Microsoft's benchmark (3.1 GB), a Tika server and the
# answering model's tokenizer; the model itself runs elsewhere. Run it again to repair: finished parts are kept.
set -euo pipefail
W=$(cd "$(dirname "$0")/../.." && pwd)
T=${1:?give a target folder}
shift
mkdir -p "$T"
T=$(cd "$T" && pwd)
export PATH="$HOME/.local/bin:$PATH"
export BENCH_TARGET=$T/bench
export UV_CACHE_DIR=${UV_CACHE_DIR:-$T/uv-cache} UV_PYTHON_INSTALL_DIR=${UV_PYTHON_INSTALL_DIR:-$T/python}

ODL_REPO=https://github.com/opendataloader-project/opendataloader-bench
ODL_COMMIT=7af1d8f4d0c09f51ea1a5c6ba5f66e993286d109
PB_REPO=https://github.com/run-llama/ParseBench
PB_COMMIT=09780b9130c55c89f9973491929803cdf09fee96
PB_DATA=llamaindex/ParseBench-2
PB_REVISION=861fc05269f23628d3089921c0274d719491f233
OCB_REPO=https://github.com/microsoft/OfficeComprehensionBench
OCB_COMMIT=af9a3e15b36718fa049193ca93bf226df0a9a1ea
OCB_DATA=https://huggingface.co/datasets/microsoft/OfficeComprehensionBenchmark/resolve/f0af07f52481e7b2ad7381fcbbfd6c7a5204841d/data

readers() {
  local name hash
  case "$(uname -s)-$(uname -m)" in
    Linux-aarch64) name=doctwill-0.4.0-cp310-abi3-manylinux_2_28_aarch64.whl
      hash=3f5c0fd57ef50e72c8aa23d590e65c9f5155bab3feb3c93b9b877b3b762f113c ;;
    Linux-x86_64) name=doctwill-0.4.0-cp310-abi3-manylinux_2_28_x86_64.whl
      hash=0c5d65093405a57597fc1d1352259238b0fd6d6a845e5e442e33cb1b092d64fb ;;
    *) echo "No wheel named here for $(uname -sm)" >&2; exit 1 ;;
  esac
  mkdir -p "$T/wheel"
  [ -f "$T/wheel/$name" ] || uvx pip download -q --no-deps --only-binary :all: -d "$T/wheel" doctwill==0.4.0
  echo "$hash  $T/wheel/$name" | sha256sum -c -
  # The commit of the tag v0.4.0, from which the wheel was built.
  DOCTWILL_WHEEL=$T/wheel/$name DOCTWILL_COMMIT=0943d96b4d83c925ee8232f5d657503cc2c1be2f DOCTWILL_MODIFIED=false \
    bash "$W/benchmarks/speed/setup.sh" controller doctwill tika xberg markitdown pymupdf4llm docling
}

checkout() {  # checkout URL COMMIT FOLDER
  [ -d "$3/.git" ] || git clone -q "$1" "$3"
  git -C "$3" checkout -q "$2"
  [ -z "$(git -C "$3" status --porcelain -uno)" ] || { echo "$3 was changed" >&2; exit 1; }
}

opendataloader() {
  # The evaluator imports four packages; the project itself would bring torch and easyocr for its own readers.
  checkout "$ODL_REPO" "$ODL_COMMIT" "$T/opendataloader-bench"
  [ -x "$T/envs/opendataloader/bin/python" ] || uv venv -q --python 3.13 "$T/envs/opendataloader"
  (cd "$T/opendataloader-bench" && uv export -q --frozen --no-hashes --no-emit-project) \
    | grep -E '^(apted|beautifulsoup4|lxml|rapidfuzz|soupsieve|typing-extensions)==' | sed 's/ *;.*//' > "$T/envs/opendataloader.txt"
  uv pip install -q --python "$T/envs/opendataloader/bin/python" -r "$T/envs/opendataloader.txt"
  cat "$T/envs/opendataloader.txt"
}

parsebench() {
  # Two environments from the package's lock file: `parsebench` scores. `parsebench-run` reads, and differs by the
  # docling-core of Docling 2.159.0, because the older one of the lock file cannot open that Docling's documents.
  checkout "$PB_REPO" "$PB_COMMIT" "$T/ParseBench"
  UV_PROJECT_ENVIRONMENT=$T/envs/parsebench uv sync -q --frozen --no-dev --extra fast --extra docling --extra local --python 3.12 --project "$T/ParseBench"
  UV_PROJECT_ENVIRONMENT=$T/envs/parsebench-run uv sync -q --frozen --no-dev --extra docling --extra local --python 3.12 --project "$T/ParseBench"
  uv pip install -q --python "$T/envs/parsebench-run/bin/python" docling-core==2.110.0
  for name in parsebench parsebench-run; do
    uv pip freeze -q --python "$T/envs/$name/bin/python" > "$T/envs/$name.frozen"
  done
  # Hugging Face lets a caller without an account fetch about 3,000 files in five minutes, so this waits twice.
  HF_HOME=$T/hf "$T/envs/parsebench/bin/python" -I -c "
from huggingface_hub import snapshot_download
snapshot_download('$PB_DATA', repo_type='dataset', revision='$PB_REVISION', local_dir='$T/parsebench-2', max_workers=16)
"
  find "$T/parsebench-2" -name '*.test.json' | wc -l | sed 's/^/cases: /'
}

download() {  # download SHA256 FILE URL
  [ -f "$2" ] || curl -fsSL --retry 3 -o "$2" "$3"
  echo "$1  $2" | sha256sum -c -
}

office() {
  local py=$T/envs/office/bin/python
  checkout "$OCB_REPO" "$OCB_COMMIT" "$T/OfficeComprehensionBench"
  [ -x "$py" ] || uv venv -q --python 3.12 "$T/envs/office"
  uv pip install -q --python "$py" --exclude-newer 2026-12-23 pandas pyarrow requests python-dotenv 'tokenizers<1'
  mkdir -p "$T/office/queries"
  download 099ef42b6ba1af99c0f2cf84cd09051b4c47a7f7855ebfa932a9ad4d89450394 "$T/office/questions.parquet" "$OCB_DATA/ocb_qna_data.parquet"
  download e4b717e0b15725ca356b21c6c6804a770b6596002b1f4aae1592483d69e863d8 "$T/office/sources.parquet" "$OCB_DATA/ocb_source_urls.parquet"
  # Tika 4 is a zip: java -jar "$T/office/tika-server-4.3.0/tika-server-standard-4.3.0.jar"
  download 3a5b5599ff570ccb5cffd13a8d2bda15c4e8f6ca46f09f43dcd55fc2eda5c674 "$T/office/tika-server-standard-4.3.0.zip" \
    https://archive.apache.org/dist/tika/4.3.0/tika-server-standard-4.3.0.zip
  if [ ! -d "$T/office/tika-server-4.3.0" ]; then
    mkdir "$T/office/tika-server-4.3.0"
    "$py" -I -m zipfile -e "$T/office/tika-server-standard-4.3.0.zip" "$T/office/tika-server-4.3.0"
  fi
  download 0997f410c57a1f4e53b09e4be8f4a172d90edd9564368fb0847030937229b9f3 "$T/office/tokenizer.json" \
    https://huggingface.co/Qwen/Qwen3.8-Flash-Next/resolve/main/tokenizer.json
  (cd "$T/OfficeComprehensionBench" && "$py" -I generate_query_ndjson.py --parquet "$T/office/questions.parquet" --output-dir "$T/office/queries")
  "$py" -I "$W/benchmarks/independent/office_files.py" "$T/OfficeComprehensionBench" "$T/office/sources.parquet" "$T/office/files"
}

parts=("$@")
[ ${#parts[@]} -gt 0 ] || parts=(readers opendataloader parsebench office)
for part in "${parts[@]}"; do
  case $part in
    readers | opendataloader | parsebench | office) "$part" ;;
    *) echo "unknown part $part" >&2; exit 2 ;;
  esac
done
