#!/bin/bash
# setup.sh FOLDER [ENGINE...] : one environment for each reader. No test file is opened here.
# "doctwill" builds the sources next to this script. REVISION names that state of the sources.
set -euo pipefail
dest=${1:?Pass a private directory for the environments}
shift
mkdir -p "$dest"
dest=$(cd "$dest" && pwd)
sources=$(cd "$(dirname "$0")/../.." && pwd)
pins=$sources/benchmarks/engines/versions
if [ "$#" = 0 ]; then set -- 0.1.1 xberg markitdown pymupdf4llm tika docling; fi
for engine in "$@"; do
    env="$dest/$engine"
    if [ "$engine" = doctwill ]; then env="$env-${REVISION:?Name the revision of the sources}"; fi
    [ -x "$env/bin/python" ] || uv venv --quiet --python /usr/bin/python3.12 "$env"
    case "$engine" in
        doctwill)
            rm -rf "$dest/wheels-$REVISION"
            (cd "$sources" && maturin build --locked --release -q -i "$env/bin/python" -o "$dest/wheels-$REVISION")
            ls "$dest/wheels-$REVISION"/doctwill-*.whl > "$env/pins.txt" ;;
        0.1.1)
            # The tagged release may not have wheels on the host's package index.
            mkdir -p "$dest/release" "$dest/wheels"
            if [ -n "${RELEASE_ARCHIVE:-}" ]; then
                tar -xzf "$RELEASE_ARCHIVE" -C "$dest/release"
            else
                git archive v0.1.1 | tar -xf - -C "$dest/release"
            fi
            (cd "$dest/release" && maturin build --locked --release -q -o "$dest/wheels")
            ls "$dest"/wheels/doctwill-0.1.1-*.whl > "$env/pins.txt" ;;
        tika)
            printf '%s\n' 'jdk4py==25.0.5.1' 'jpype1==1.8.1' 'packaging' > "$env/pins.txt"
            jar="$env/tika-app-3.3.1.jar"
            [ -f "$jar" ] || curl -fsSL --max-time 300 -o "$jar" \
                https://repo.maven.apache.org/maven2/org/apache/tika/tika-app/3.3.1/tika-app-3.3.1.jar
            echo "0e8ee9795ac4244feab466f4a5a9c3b94675af392848243842cb6e1e69d27103  $jar" | sha256sum -c - ;;
        xberg|markitdown|pymupdf4llm|docling)
            sed '/^doctwill==/d' "$pins/$engine.txt" > "$env/pins.txt"
            if [ "$engine" = docling ]; then echo 'odfdo==3.28.0' >> "$env/pins.txt"; fi ;;
        *) echo "Unknown engine $engine" >&2; exit 2 ;;
    esac
    extra=()
    if [ "$engine" = pymupdf4llm ]; then extra+=(--only-binary :all:); fi
    uv pip install --quiet --python "$env/bin/python" "${extra[@]}" -r "$env/pins.txt"
    uv pip freeze --python "$env/bin/python" > "$env/frozen.txt"
    echo "$engine installed"
    if [ "$engine" = docling ]; then
        HOME="$dest/home" "$env/bin/python" -I "$env/bin/docling-tools" models download layout tableformer
    fi
done
