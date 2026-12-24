#!/bin/bash
# build.sh [FOLDER] : DocTwill as WebAssembly. Writes doctwill.wasm, the same packed with brotli and gzip, the scripts of
# js/ and the licences into FOLDER (bindings/web/dist by default).
#
# It needs, and says so where one is missing:
#   rustup with the toolchain below, its component rust-src and its target wasm32-wasip1
#   the wasi-sdk (https://github.com/WebAssembly/wasi-sdk), in $WASI_SDK_PATH: libdeflate is written in C
#   node 22 or newer
# The reader catches faults of its libraries by unwinding, which the ready-made standard library for WASI cannot do. So
# that library is built too, from its own sources. This is a setting of cargo that is not stable yet; RUSTC_BOOTSTRAP
# allows it with the pinned toolchain.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
out=${1:-$here/dist}
export RUSTUP_TOOLCHAIN=1.95.0
sdk=${WASI_SDK_PATH:?the folder of the wasi-sdk}
[ -x "$sdk/bin/clang" ] || { echo "no clang in $sdk/bin" >&2; exit 1; }
lib=$(rustc --print sysroot)/lib/rustlib
[ -d "$lib/src/rust/library" ] || { echo "rustup component add rust-src --toolchain $RUSTUP_TOOLCHAIN" >&2; exit 1; }
[ -d "$lib/wasm32-wasip1" ] || { echo "rustup target add wasm32-wasip1 --toolchain $RUSTUP_TOOLCHAIN" >&2; exit 1; }

export CC_wasm32_wasip1=$sdk/bin/clang AR_wasm32_wasip1=$sdk/bin/llvm-ar
export CFLAGS_wasm32_wasip1="--sysroot=$sdk/share/wasi-sysroot -O3"
export RUSTC_BOOTSTRAP=1
# Room for deep files: 16 MiB of stack in the memory of the module, and all the memory that 32 bits can name.
export RUSTFLAGS="-Cpanic=unwind -Zlocation-detail=none -Clink-arg=-zstack-size=16777216 -Clink-arg=--max-memory=4294967296"
cd "$here/../.."
# The folders of this machine do not belong into the file.
RUSTFLAGS+=" --remap-path-prefix=$PWD=doctwill --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(rustc --print sysroot)=rust"
# Named alone, because Cargo leaves the optimisation over all crates out, without a word, where a library is an rlib as well.
cargo rustc --locked --profile web -p doctwill-web --lib --crate-type cdylib --target wasm32-wasip1 \
  -Zbuild-std=std,panic_unwind -Zbuild-std-features=optimize_for_size
built=${CARGO_TARGET_DIR:-target}/wasm32-wasip1/web/doctwill_web.wasm
for path in "$PWD/" "${CARGO_HOME:-$HOME/.cargo}/"; do
  if grep -qaF "$path" "$built"; then echo "$path is in the file" >&2; exit 1; fi
done
mkdir -p "$out"
cp "$built" "$out/doctwill.wasm"
cp "$here"/js/*.js "$here"/js/*.d.ts "$here/README.md" LICENSE-MIT LICENSE-APACHE "$out/"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
sed "s/\"version\": \"[^\"]*\"/\"version\": \"$version\"/" "$here/package.json" > "$out/package.json"
cat "$here/NOTICES.txt" THIRD-PARTY-NOTICES.txt > "$out/THIRD-PARTY-NOTICES.txt"
node "$here/pack.mjs" "$out/doctwill.wasm"
