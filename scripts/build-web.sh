#!/usr/bin/env bash
# Shared web (wasm32) build for any Ember game (ADR-058).
#
# Usage:
#     scripts/build-web.sh <crate> [options]
#
#   <crate>            the game's package name; its folder is games/<crate>
#                      and its wasm file <crate>.wasm (bin name = crate name)
#
# Options:
#   --crate-dir <dir>  the crate's folder       (default: games/<crate>)
#   --out <dir>        output folder, emptied first: a new one or an earlier
#                      build                    (default: <crate-dir>/dist/web)
#   --assets <dir>     copy <dir> to <out>/assets (repeatable: merged)
#   --exclude <name>   delete <out>/assets/<name> after copying (repeatable)
#   --copy <file>      copy one more file next to index.html (repeatable)
#
# Output (<out>/): a page and its module (ADR-150)
#   index.html         games/<crate>/web/index.html
#   <crate>.js         the module wasm-bindgen makes; the page imports it
#   <crate>_bg.wasm    built for size (the `web` profile), with no names of
#                      functions in it (ADR-151)
#   assets/            only with --assets
#
# A crate that runs Luau scripts (ADR-068) is built with the WASI SDK
# (crates/ember-script/web/wasi-env.sh; `make setup-wasi` installs it). Its
# page loads nothing more for it.
#
# Each game's tools/build-web.sh is a thin wrapper around this script, so
# `make web GAME=<crate>` keeps working.

set -euo pipefail

usage() {
    sed -n '2,30p' "$0" | sed 's/^# \{0,1\}//'
    exit "${1:-0}"
}

WORKSPACE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET=wasm32-unknown-unknown

[ $# -ge 1 ] || usage 1
case "$1" in -h|--help) usage 0 ;; -*) echo "ERROR: the crate comes first"; usage 1 ;; esac
CRATE="$1"
shift

CRATE_DIR="$WORKSPACE_DIR/games/$CRATE"
OUT=""
ASSETS=()
EXCLUDES=()
COPIES=()

while [ $# -gt 0 ]; do
    case "$1" in
        --crate-dir) CRATE_DIR="$(cd "$2" && pwd)"; shift 2 ;;
        --out)     OUT="$2"; shift 2 ;;
        --assets)  ASSETS+=("$2"); shift 2 ;;
        --exclude) EXCLUDES+=("$2"); shift 2 ;;
        --copy)    COPIES+=("$2"); shift 2 ;;
        -h|--help) usage 0 ;;
        *) echo "ERROR: unknown option '$1'"; usage 1 ;;
    esac
done

[ -n "$OUT" ] || OUT="$CRATE_DIR/dist/web"
SHELL_HTML="$CRATE_DIR/web/index.html"
# Where cargo builds: it reads CARGO_TARGET_DIR from the workspace.
TARGET_DIR="${CARGO_TARGET_DIR:-target}"
case "$TARGET_DIR" in /*) ;; *) TARGET_DIR="$WORKSPACE_DIR/$TARGET_DIR" ;; esac
WASM_SRC="$TARGET_DIR/$TARGET/web/$CRATE.wasm"

[ -f "$CRATE_DIR/Cargo.toml" ] || { echo "ERROR: no crate at $CRATE_DIR"; exit 1; }
[ -f "$SHELL_HTML" ] || { echo "ERROR: missing HTML shell $SHELL_HTML"; exit 1; }

# The output folder is emptied before the new build goes in. So it holds
# nothing yet, or an earlier build, and none of the folders built from.
# In cargo's target folder everything is a build's: what a CI cache kept
# of an earlier one may have lost its page.
if [ -d "$OUT" ]; then
    OUT_AT="$(cd "$OUT" && pwd -P)"
    for dir in "$WORKSPACE_DIR" "$CRATE_DIR" "$TARGET_DIR" "${HOME:-/}" ${ASSETS[@]+"${ASSETS[@]}"}; do
        case "$(cd "$dir" 2>/dev/null && pwd -P)/" in
            "${OUT_AT%/}"/*)
                echo "ERROR: --out $OUT would be emptied, and $dir is in it."
                exit 1 ;;
        esac
    done
    FOUND="$(ls "$OUT")"
    for dir in "$WORKSPACE_DIR/target" "$TARGET_DIR"; do
        [ -d "$dir" ] || continue
        case "$OUT_AT" in "$(cd "$dir" && pwd -P)"/*) FOUND="" ;; esac
    done
    if [ -n "$FOUND" ] && ! grep -q -e '^index\.html$' -e '\.wasm$' <<< "$FOUND"; then
        echo "ERROR: --out $OUT would be emptied, and it is no web build: it has no index.html."
        echo "  Give a new folder, or empty this one first."
        exit 1
    fi
fi

# A page from 0.5.0 or earlier loads the older player's scripts, which are
# no longer made.
if grep -q 'mq_js_bundle\.js' "$SHELL_HTML"; then
    echo "ERROR: $SHELL_HTML is a page for the player of 0.5.0 or earlier: it loads"
    echo "  mq_js_bundle.js. Start again from crates/ember-player/web/index.html"
    echo "  (docs/guides/export-web.md, \"Coming from 0.5.0 or earlier?\")."
    exit 1
fi

# A crate that runs Luau (mlua in its wasm dependencies) builds Luau's C++
# with the WASI SDK.
if (cd "$WORKSPACE_DIR" && cargo tree -p "$CRATE" --target "$TARGET" -e normal --prefix none 2>/dev/null) \
    | grep -q '^mlua '; then
    # shellcheck source=/dev/null
    if ! source "$WORKSPACE_DIR/crates/ember-script/web/wasi-env.sh"; then
        echo "  (make setup-wasi installs it)"
        exit 1
    fi
    echo "→ Luau scripts: building with the WASI SDK at $WASI_SDK_PATH"
fi

# ─── 1. The wasm32 target ───
if ! rustup target list --installed | grep -q "$TARGET"; then
    echo "→ Installing the $TARGET target…"
    rustup target add "$TARGET"
fi

# ─── 2. The build ───
echo "→ Building ${CRATE} for ${TARGET}…"
(cd "$WORKSPACE_DIR" && cargo build --profile web --target "$TARGET" -p "$CRATE")
[ -f "$WASM_SRC" ] || { echo "ERROR: wasm binary not found at $WASM_SRC"; exit 1; }

# ─── 3. Fresh output folder ───
rm -rf "$OUT"
mkdir -p "$OUT"

# ─── 4. The module and its page ───
#
# The tool must be the exact version the crate was built with. It is built
# once, into target/tools.
WB_VERSION="$(awk '/^name = "wasm-bindgen"$/{getline; gsub(/[^0-9.]/,"",$3); print $3; exit}' \
    "$WORKSPACE_DIR/Cargo.lock")"
WB="$WORKSPACE_DIR/target/tools/bin/wasm-bindgen"
if [ "$("$WB" --version 2>/dev/null)" != "wasm-bindgen $WB_VERSION" ]; then
    echo "→ Building the wasm-bindgen tool $WB_VERSION into target/tools…"
    (cd "$WORKSPACE_DIR" && env -u CARGO_TARGET_DIR cargo install wasm-bindgen-cli \
        --version "$WB_VERSION" --locked --root target/tools)
fi
# A stack trace in the console then has no names of functions; a script's
# error and a panic say their own file and line, and keep them.
"$WB" --target web --no-typescript --remove-name-section --remove-producers-section \
    --out-name "$CRATE" --out-dir "$OUT" "$WASM_SRC"
cp "$SHELL_HTML" "$OUT/index.html"

for f in ${COPIES[@]+"${COPIES[@]}"}; do
    [ -f "$f" ] || { echo "ERROR: --copy $f: no such file"; exit 1; }
    cp "$f" "$OUT/"
done

# ─── 5. Assets (optional) ───
for dir in ${ASSETS[@]+"${ASSETS[@]}"}; do
    [ -d "$dir" ] || { echo "ERROR: --assets $dir: no such folder"; exit 1; }
    mkdir -p "$OUT/assets"
    cp -R "$dir/." "$OUT/assets/"
done
for name in ${EXCLUDES[@]+"${EXCLUDES[@]}"}; do
    rm -rf "${OUT:?}/assets/$name"
done

# ─── 6. Report ───
echo ""
echo "✅ Web bundle ready: $OUT"
du -sh "$OUT"
ls -la "$OUT"
