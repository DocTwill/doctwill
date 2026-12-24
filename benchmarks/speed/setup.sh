#!/bin/bash
# Install the environments of the timing run below target/bench of this worktree, on Linux or macOS (arm64 or x86).
#
#   bash benchmarks/speed/setup.sh [ENGINE...]      engines: controller doctwill tika xberg markitdown pymupdf4llm docling
#                                                   and, only when named, doctwill-before: the DocTwill release before,
#                                                   from the wheel DOCTWILL_BEFORE_WHEEL
#
# One CPython 3.12.12 environment per engine. The competitors come from the pins in benchmarks/engines/versions/,
# DocTwill from a wheel built here from this worktree, Tika from its pinned zip on a complete Temurin runtime, and
# Docling's two models from its own download command. Every download is checked against a SHA-256 written here or
# published beside it; a mismatch stops the script. Run it again to repair: finished parts are kept.
set -euo pipefail
W=$(cd "$(dirname "$0")/../.." && pwd)
B=${BENCH_TARGET:-$W/target/bench}
ENVS=$B/envs PINS=$B/pins HOMEDIR=$B/home
export UV_CACHE_DIR=${UV_CACHE_DIR:-$B/uv-cache} UV_PYTHON_INSTALL_DIR=${UV_PYTHON_INSTALL_DIR:-$B/python}
PY=3.12.12
# Tika 4 is a zip with a small jar and its libraries beside it. Maven Central has the jars one by one, Apache the zip;
# a newer release moves it from the first address to the second.
TIKA_ZIP=tika-app-4.3.0.zip
TIKA_ZIP_SHA256=274a0766f9ffc98e28d7e5fa0f2e4f8165d24b8bbd71ef3e8145bdb5974e980b
TIKA_FROM="https://dlcdn.apache.org/tika/4.3.0 https://archive.apache.org/dist/tika/4.3.0"
JRE_RELEASE=https://github.com/adoptium/temurin25-binaries/releases/download/jdk-25.0.5.1%2B2
HERON_SHA256=00333a43451945aaf89db8ca9c0a17e75d1537c17db60fdb91aa95f4c7929e0c
TABLEFORMER_SHA256=2a7d6c924b3cd12fb99a09280ca9c33a89c5d60b93253617d2e088c1a40374d9
ODFDO=odfdo==3.28.0
EXIFTOOL_DEB=libimage-exiftool-perl=12.76+dfsg-1
EXIFTOOL_DEB_SHA256=4e9c3d6c9804a4ffb19721be60f67ed9b58fb9807cc267f54223f3c05fd3c11f
mkdir -p "$ENVS" "$PINS" "$HOMEDIR/tmp" "$B/wheels" "$B/downloads"
# Linters and searches skip the installed environments: a copy without .git (made by rsync) cannot apply .gitignore.
printf '*\n' > "$B/.ignore"
cd "$W"

sha256() { if command -v sha256sum >/dev/null; then sha256sum "$1" | cut -d' ' -f1; else shasum -a 256 "$1" | cut -d' ' -f1; fi; }
check() {  # check FILE SHA256
  local got; got=$(sha256 "$1")
  [ "$got" = "$2" ] || { echo "SHA-256 of $1 is $got, expected $2" >&2; exit 1; }
}
venv() { [ -x "$ENVS/$1/bin/python" ] || uv venv -q --python "$PY" "$ENVS/$1"; }
install() {  # install ENGINE PINFILE
  uv pip install -q --python "$ENVS/$1/bin/python" -r "$2"
  uv pip freeze -q --python "$ENVS/$1/bin/python" > "$PINS/$1.frozen"
  echo "ok $1: $(wc -l < "$PINS/$1.frozen" | tr -d ' ') packages"
}

# beside every DocTwill wheel: the optional utilities that ingest() uses for workbooks and slides
UTILITIES=(chardet==7.7.0 et-xmlfile==2.0.0 lxml==6.2.1 openpyxl==3.1.5 pillow==13.0.0 psutil==7.2.2
  python-pptx==1.0.2 typing-extensions==4.16.0 xlsxwriter==3.3.6)

controller() {
  venv controller
  printf 'psutil==7.2.2\n' > "$PINS/controller.txt"
  install controller "$PINS/controller.txt"
}

doctwill() {
  # The reader of this worktree, built as users get it (release, the locked dependency versions), with the optional
  # utilities that ingest() uses for workbooks and slides.
  # DOCTWILL_WHEEL: a wheel built before (the frozen build of the final run), taken as it is instead of a new build.
  venv doctwill
  rm -f "$B"/wheels/doctwill-*.whl
  if [ -n "${DOCTWILL_WHEEL:-}" ]; then
    cp "$DOCTWILL_WHEEL" "$B/wheels/"
  else
    (cd "$W" && maturin build --release --locked -q -o "$B/wheels")
  fi
  ls "$B"/wheels/doctwill-*.whl > /dev/null
  { ls "$B"/wheels/doctwill-*.whl; printf '%s\n' "${UTILITIES[@]}"; } > "$PINS/doctwill.txt"
  uv pip install -q --python "$ENVS/doctwill/bin/python" --reinstall-package doctwill -r "$PINS/doctwill.txt"
  uv pip freeze -q --python "$ENVS/doctwill/bin/python" > "$PINS/doctwill.frozen"
  # The commit of the build, beside the wheel: a copy without .git (made by rsync) must be given DOCTWILL_COMMIT.
  local commit=${DOCTWILL_COMMIT:-$(git -C "$W" rev-parse HEAD 2> /dev/null || true)}
  [ -n "$commit" ] || { echo "No commit for DocTwill's wheel: give DOCTWILL_COMMIT" >&2; exit 1; }
  # Whether the tree was changed: from git, else as the caller states it in DOCTWILL_MODIFIED (true or false), else
  # unknown, which the page refuses.
  local modified=null
  if git -C "$W" rev-parse HEAD > /dev/null 2>&1; then
    if [ -n "$(git -C "$W" status --porcelain -uno)" ]; then modified=true; else modified=false; fi
  elif [ "${DOCTWILL_MODIFIED:-}" = true ] || [ "${DOCTWILL_MODIFIED:-}" = false ]; then
    modified=$DOCTWILL_MODIFIED
  fi
  printf '{"commit": "%s", "modified": %s, "wheel": "%s", "sha256": "%s"}\n' "$commit" "$modified" \
    "$(basename "$B"/wheels/doctwill-*.whl)" "$(sha256 "$B"/wheels/doctwill-*.whl)" > "$B/wheels/doctwill.json"
  echo "ok doctwill: $(ls "$B"/wheels/doctwill-*.whl)"
}

doctwill_before() {
  # The release before the one that is measured, as published, in an environment of its own beside it: the run on all
  # public files times both, so that the changelog compares them on the same machines and files.
  local wheel=${DOCTWILL_BEFORE_WHEEL:?the published wheel of the release before}
  mkdir -p "$B/wheels/before"
  rm -f "$B"/wheels/before/doctwill-*.whl
  cp "$wheel" "$B/wheels/before/"
  venv doctwill-before
  { ls "$B"/wheels/before/doctwill-*.whl; printf '%s\n' "${UTILITIES[@]}"; } > "$PINS/doctwill-before.txt"
  uv pip install -q --python "$ENVS/doctwill-before/bin/python" --reinstall-package doctwill -r "$PINS/doctwill-before.txt"
  uv pip freeze -q --python "$ENVS/doctwill-before/bin/python" > "$PINS/doctwill-before.frozen"
  printf '{"commit": "%s", "modified": false, "wheel": "%s", "sha256": "%s"}\n' "${DOCTWILL_BEFORE_COMMIT:-}" \
    "$(basename "$wheel")" "$(sha256 "$wheel")" > "$B/wheels/doctwill-before.json"
  echo "ok doctwill-before: $(ls "$B"/wheels/before/doctwill-*.whl)"
}

tika() {
  # jdk4py's runtime lacks jdk.charsets (Word files in Big5 and other extended sets fail), so the worker takes the
  # complete Temurin runtime in <env>/jre.
  venv tika
  printf 'jdk4py==25.0.5.1\njpype1==1.8.1\npsutil==7.2.2\npackaging\n' > "$PINS/tika.txt"
  install tika "$PINS/tika.txt"
  if [ ! -d "$ENVS/tika/tika-app-4.3.0" ]; then
    for from in $TIKA_FROM; do
      [ -s "$B/downloads/$TIKA_ZIP" ] || curl -fsSL -o "$B/downloads/$TIKA_ZIP" "$from/$TIKA_ZIP" || true
    done
    check "$B/downloads/$TIKA_ZIP" "$TIKA_ZIP_SHA256"
    mkdir "$ENVS/tika/tika-app-4.3.0"
    "$ENVS/tika/bin/python" -I -m zipfile -e "$B/downloads/$TIKA_ZIP" "$ENVS/tika/tika-app-4.3.0"
  fi
  if [ -z "$(find "$ENVS/tika/jre" -path '*/bin/java' -type f 2>/dev/null | head -1)" ]; then
    case "$(uname -s)-$(uname -m)" in
      Darwin-arm64) name=OpenJDK25U-jre_aarch64_mac_hotspot_25.0.5.1_2.tar.gz ;;
      Darwin-x86_64) name=OpenJDK25U-jre_x64_mac_hotspot_25.0.5.1_2.tar.gz ;;
      Linux-aarch64) name=OpenJDK25U-jre_aarch64_linux_hotspot_25.0.5.1_2.tar.gz ;;
      Linux-x86_64) name=OpenJDK25U-jre_x64_linux_hotspot_25.0.5.1_2.tar.gz ;;
      *) echo "No Temurin runtime known for $(uname -sm)" >&2; exit 1 ;;
    esac
    curl -fsSL -o "$B/downloads/$name" "$JRE_RELEASE/$name"
    curl -fsSL -o "$B/downloads/$name.sha256.txt" "$JRE_RELEASE/$name.sha256.txt"
    check "$B/downloads/$name" "$(cut -d' ' -f1 "$B/downloads/$name.sha256.txt")"
    mkdir -p "$ENVS/tika/jre"
    tar -xzf "$B/downloads/$name" -C "$ENVS/tika/jre"
  fi
  java=$(find "$ENVS/tika/jre" -path '*/bin/java' -type f | head -1)
  "$java" --list-modules | grep -q '^jdk.charsets@' || { echo "The Java runtime lacks jdk.charsets" >&2; exit 1; }
  echo "ok tika: $("$java" -version 2>&1 | head -1)"
}

competitor() {  # the pinned snapshot, without the DocTwill line some snapshots carry
  venv "$1"
  sed '/^doctwill==/d' "benchmarks/engines/versions/$1.txt" > "$PINS/$1.txt"
  install "$1" "$PINS/$1.txt"
}

docling() {
  # Docling reads ODT, ODS and ODP with odfdo, its optional extra format-opendocument (odfdo>=3.22,<4), which the
  # pinned snapshot lacks. It converts DOC, PPT, PPS, XLS and RTF with LibreOffice, which must be on the PATH.
  competitor docling
  printf '%s\n' "$ODFDO" >> "$PINS/docling.txt"
  install docling "$PINS/docling.txt"
  "$ENVS/docling/bin/python" -I -c 'import odfdo'
  command -v soffice > /dev/null || [ -x /Applications/LibreOffice.app/Contents/MacOS/soffice ] \
    || { echo "LibreOffice (soffice) is not on the PATH: Docling needs it for DOC, PPT, PPS, XLS and RTF" >&2; exit 1; }
  models=$HOMEDIR/.cache/docling/models
  if [ ! -f "$models/docling-project--docling-layout-heron/model.safetensors" ]; then
    HOME=$HOMEDIR "$ENVS/docling/bin/docling-tools" models download layout tableformer
  fi
  check "$models/docling-project--docling-layout-heron/model.safetensors" "$HERON_SHA256"
  check "$(find "$models/docling-project--docling-models" -path '*accurate*' -name '*.safetensors' | head -1)" "$TABLEFORMER_SHA256"
  "$ENVS/docling/bin/python" -I -c 'import torch; print("ok docling: torch", torch.__version__, "cuda", torch.cuda.is_available(), "mps", torch.backends.mps.is_available())'
}

markitdown() {
  # MarkItDown writes a JPEG's or PNG's metadata, such as its size, with exiftool when it has one; DocTwill writes a
  # picture's size by itself. The worker passes this exiftool as EXIFTOOL_PATH.
  competitor markitdown
  local dir=$ENVS/markitdown/exiftool
  if [ ! -x "$dir/exiftool" ]; then
    mkdir -p "$dir"
    case "$(uname -s)" in
      Linux)  # Ubuntu's package, fetched and checked by apt without root, unpacked beside the environment
        (cd "$B/downloads" && apt-get download -q "$EXIFTOOL_DEB")
        deb=$(ls "$B"/downloads/libimage-exiftool-perl_12.76+dfsg-1_all.deb)
        check "$deb" "$EXIFTOOL_DEB_SHA256"
        dpkg-deb -x "$deb" "$dir/package"
        printf '#!/bin/sh\nexec /usr/bin/perl -I"%s" "%s" "$@"\n' \
          "$dir/package/usr/share/perl5" "$dir/package/usr/bin/exiftool" > "$dir/exiftool"
        ;;
      *)
        found=$(command -v exiftool || true)
        [ -n "$found" ] || { echo "MarkItDown needs exiftool: install it (brew install exiftool)" >&2; exit 1; }
        printf '#!/bin/sh\nexec "%s" "$@"\n' "$found" > "$dir/exiftool"
        ;;
    esac
    chmod +x "$dir/exiftool"
  fi
  echo "ok markitdown: exiftool $("$dir/exiftool" -ver)"
}

engines=("$@")
[ ${#engines[@]} -gt 0 ] || engines=(controller doctwill tika xberg markitdown pymupdf4llm docling)
for engine in "${engines[@]}"; do
  case $engine in
    controller | doctwill | tika | docling | markitdown) "$engine" ;;
    doctwill-before) doctwill_before ;;
    xberg | pymupdf4llm) competitor "$engine" ;;
    *) echo "unknown engine $engine" >&2; exit 2 ;;
  esac
done
