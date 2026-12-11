#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

case "${WEB_PROFILE-debug}" in
    debug) build_flag=--dev ;;
    release) build_flag=--release ;;
    *)
        echo "WEB_PROFILE must be debug or release." >&2
        exit 2
        ;;
esac

if ! command -v wasm-pack >/dev/null; then
    echo "Install wasm-pack with: cargo install wasm-pack --locked" >&2
    exit 1
fi

rustup target add wasm32-unknown-unknown
wasm-pack build rust/rsmasao --target web "$build_flag" --out-dir ../../web/pkg -- --locked

echo "WASM code size:"
ls -lh web/pkg/rsmasao_bg.wasm
echo

echo "Serve the built page from the repository root with:"
echo "  ./serve-web.sh"
echo "Open http://127.0.0.1:8000/"
