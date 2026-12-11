#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")"
if [[ $# -ne 1 || ( "$1" != debug && "$1" != release ) ]]; then
    echo "Usage: ./serve-web.sh (debug|release)" >&2
    exit 2
fi

exec python3 -m http.server --bind 127.0.0.1 --directory "dist/$1" 8000
