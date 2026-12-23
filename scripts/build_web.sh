#!/bin/sh
# Build the WebAssembly frontend into crates/mac-web/web/pkg.
# Needs: rustup target add wasm32-unknown-unknown
#        cargo install wasm-bindgen-cli --version <same as the wasm-bindgen crate in Cargo.lock>
set -eu
cd "$(dirname "$0")/.."
cargo build --release -p mac-web --target wasm32-unknown-unknown
# The build output may be outside the repository (.cargo/config.toml).
target=$(cargo metadata --no-deps --format-version 1 | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
wasm-bindgen --target web --out-dir crates/mac-web/web/pkg \
    "$target/wasm32-unknown-unknown/release/mac_web.wasm"
echo "Built. Serve with: python -m http.server -d crates/mac-web/web 8080"
