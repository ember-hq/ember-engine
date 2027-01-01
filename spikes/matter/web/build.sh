#!/bin/sh
# Builds the page: both wasm builds, put inside one HTML file.
set -e
cd "$(dirname "$0")/.."
T=target/wasm32-unknown-unknown/release/matter_spike.wasm
mkdir -p web/dist target/web
cargo build --release --lib --target wasm32-unknown-unknown
cp $T target/web/plain.wasm
RUSTFLAGS="-C target-feature=+simd128" cargo build --release --lib --target wasm32-unknown-unknown --target-dir target/simd
cp target/simd/wasm32-unknown-unknown/release/matter_spike.wasm target/web/simd.wasm
node web/pack.mjs
