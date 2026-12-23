#!/bin/sh
# Download the SingleStepTests/m68000 suite (native .json.bin files) into
# test_data/m68000/v1 (git-ignored). Pass file-name prefixes to fetch a subset,
# e.g.: scripts/fetch_harte_tests.sh NOP MOVE.w
set -eu
cd "$(dirname "$0")/.."
dest=test_data/m68000/v1
mkdir -p "$dest"
api=https://api.github.com/repos/SingleStepTests/m68000/contents/v1
raw=https://raw.githubusercontent.com/SingleStepTests/m68000/main/v1
names=$(curl -sSfL "$api" | grep '"name"' | sed 's/.*: "\(.*\)",/\1/' | grep '\.json\.bin$')
for n in $names; do
    if [ $# -gt 0 ]; then
        keep=0
        for p in "$@"; do
            case "$n" in "$p"*) keep=1 ;; esac
        done
        [ "$keep" = 1 ] || continue
    fi
    [ -f "$dest/$n" ] || { echo "fetching $n"; curl -sSfL -o "$dest/$n" "$raw/$n"; }
done
