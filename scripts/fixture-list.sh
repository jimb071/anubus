#!/bin/sh
# List every ROM, disk and CD image the test suites ask for, and whether
# it was found here: runs `cargo test` in a release build with
# ANUBUS_FIXTURES_LOG set (see crates/mac-core/src/fixtures.rs), then
# prints one line per file, sorted:
#
#   found    disks/System_7.0.1.hda
#   missing  roms/68040/MacQuadra650_F1ACAD13.rom
#
#   scripts/fixture-list.sh                  # the whole workspace
#   scripts/fixture-list.sh -p mac-classic   # one crate
#
# Missing files skip as in a plain `cargo test` (the run is not strict), so
# one run lists them all. A file is "found" when it is in the checkout's
# roms/ or disks/ or, by the same path, under $ANUBUS_FIXTURES_DIR. The test
# output goes to target/fixture-list.log, the list to standard output.
set -eu
cd "$(dirname "$0")/.."
target=$(cargo metadata --format-version 1 --no-deps | sed 's/.*"target_directory":"\([^"]*\)".*/\1/')
mkdir -p "$target"
log="$target/fixture-requests.txt"
rm -f "$log"
if [ $# -eq 0 ]; then
    set -- --workspace
fi
ANUBUS_REQUIRE_FIXTURES=0 ANUBUS_FIXTURES_LOG="$log" \
    cargo test --profile "${PROFILE:-release}" --no-fail-fast "$@" \
    > "$target/fixture-list.log" 2>&1 || echo "note: some tests failed; see $target/fixture-list.log" >&2
# A file found once (another test may have asked for it under the same
# name before it existed) counts as found.
sort -u "$log" | awk -F '\t' '
    { state[$1] = (state[$1] == "found" || $2 == "found") ? "found" : "missing" }
    END { for (f in state) printf "%-8s %s\n", state[f], f }' | sort -k2
