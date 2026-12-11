#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"

if [[ $# -ne 1 ]]; then
    echo "Usage: ./build-web.sh (debug|release)" >&2
    exit 2
fi

profile=$1
case "$profile" in
    debug) build_flag=--dev ;;
    release) build_flag=--release ;;
    *)
        echo "Usage: ./build-web.sh (debug|release)" >&2
        exit 2
        ;;
esac

if ! command -v wasm-pack >/dev/null; then
    echo "Install wasm-pack with: cargo install wasm-pack --locked" >&2
    exit 1
fi

output_dir="$PWD/dist/$profile"
mkdir -p -- "$output_dir"
cp -a -- web/. "$output_dir/"

rustup target add wasm32-unknown-unknown
wasm_pack_version=$(wasm-pack --version)
WASM_PACK_VERSION="$wasm_pack_version" \
    wasm-pack build rust/rsmasao --target web "$build_flag" --out-dir "$output_dir/pkg" -- --locked

echo "WASM code size:"
ls -lh -- "$output_dir/pkg/rsmasao_bg.wasm"
echo

echo "Serve the built page from the repository root with:"
echo "  ./serve-web.sh $profile"
echo "Open http://127.0.0.1:8000/"
