#!/usr/bin/env bash
# Builds the spike into dist/ (see FINDINGS.md).
#
# Usage:
#     ./build.sh [features]      features: "luau", "gfx", "luau,gfx" (default)
#                                or "luau,webgpu" (WebGPU first, then WebGL2)
#     STRIP=1 ./build.sh …       dist/ gets the wasm without its name section
#
# Needs: Rust with the wasm32-unknown-unknown target; for "luau", the WASI
# SDK (wasi-env.sh). The wasm-bindgen CLI is installed into .tools/ at the
# version Cargo.lock names (nothing global).

set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"

FEATURES="${1:-luau,gfx}"
TARGET=wasm32-unknown-unknown
WASM="target/$TARGET/release/web_wgpu_luau.wasm"

# Luau's C++ needs the WASI SDK's compiler, libraries and linker flags.
case ",$FEATURES," in *,luau,*) source ./wasi-env.sh ;; esac

[ -f Cargo.lock ] || cargo generate-lockfile
WBG_VERSION="$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/[^0-9.]/, ""); print; exit }' Cargo.lock)"
if [ "$(.tools/bin/wasm-bindgen --version 2>/dev/null | awk '{print $2}')" != "$WBG_VERSION" ]; then
    echo "→ Installing wasm-bindgen-cli $WBG_VERSION into .tools/…"
    # Without the web build's flags: the CLI is a native program.
    env -u LUAU_CXXFLAGS cargo install wasm-bindgen-cli --version "$WBG_VERSION" --root .tools --locked
fi

echo "→ cargo build ($FEATURES)…"
cargo build --release --target "$TARGET" --no-default-features --features "$FEATURES"

echo "→ wasm-bindgen…"
# Twice: with the name section (function names in stack traces) and
# without it. dist/ gets the first, or the second with STRIP=1.
# No wasm-opt on this machine.
BINDGEN=(.tools/bin/wasm-bindgen --target web --no-typescript)
STRIPPED_DIR="target/$TARGET/release/stripped"
rm -rf dist "$STRIPPED_DIR"
"${BINDGEN[@]}" --out-dir dist "$WASM"
"${BINDGEN[@]}" --remove-name-section --remove-producers-section --out-dir "$STRIPPED_DIR" "$WASM"
STRIPPED="$STRIPPED_DIR/web_wgpu_luau_bg.wasm"
if [ "${STRIP:-0}" = 1 ]; then
    cp "$STRIPPED" dist/web_wgpu_luau_bg.wasm
fi
cp index.html control-webgpu.html dist/

for f in "$WASM" dist/web_wgpu_luau_bg.wasm "$STRIPPED" dist/web_wgpu_luau.js; do
    printf '%10d bytes  %10d gzip  %s\n' "$(wc -c < "$f")" "$(gzip -9 -c "$f" | wc -c)" "$f"
done
