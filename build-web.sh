#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

if ! command -v wasm-pack >/dev/null; then
    echo "Install wasm-pack with: cargo install wasm-pack --locked" >&2
    exit 1
fi

rustup target add wasm32-unknown-unknown
wasm-pack build rust/rsmasao --target web --dev --out-dir ../../web/pkg -- --locked
cp -- res/jclass/mc2/MasaoConstruction.class web/pkg/

echo "Serve the built page from the repository root with:"
echo "  ./serve-web.sh"
echo "Open http://127.0.0.1:8000/"
