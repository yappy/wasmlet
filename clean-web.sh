#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
cargo clean --manifest-path rust/Cargo.toml
rm -rf -- dist
