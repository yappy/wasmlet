#!/bin/bash
set -euo pipefail

cd -- "$(dirname -- "$0")" || exit 1

mkdir -p ./mc2
for input in ../../original/mc2/game*.html; do
    filename=${input##*/}
    num=${filename#game}
    num=${num%.html}
    iconv -f SHIFT_JIS -t UTF-8 "$input" | ./html2toml.py > "./mc2/$num.toml"
done
