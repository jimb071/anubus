#!/bin/sh
# Run the tests that boot real ROMs and system software, with every file
# they need required: a missing ROM or disk fails its test instead of being
# skipped, so a green run means nothing was left out.
#
#   scripts/fixture-tests.sh                      # the whole workspace
#   scripts/fixture-tests.sh -p mac-classic       # one crate
#   scripts/fixture-tests.sh -p mac-classic --test boot_quadra800
#   scripts/fixture-tests.sh --check              # only check the disk images
#
# The files are looked for in the checkout's roms/ and disks/, then, for
# what is not there, in $ANUBUS_FIXTURES_DIR (a collection kept elsewhere,
# by the path under roms/ or disks/). A disk image with a golden copy, the
# same path under disks/golden/ or $ANUBUS_FIXTURES_DIR/golden/, is read
# from that copy first. Other reasons to skip (no GPU adapter) still skip
# and are printed. Extra arguments go to `cargo test`; arguments after
# `--` go to the test programs.
#
# Before building, the disk images listed in scripts/fixture-hashes.sha256
# (the ones the app's profiles boot in place, and so change) are checked:
# the copy the tests would read must match its hash, or the script stops
# and says which image changed.
#
# Set ANUBUS_REQUIRE_FIXTURES=0 to let missing files skip as in a plain
# `cargo test`, ANUBUS_SKIP_FIXTURE_HASHES=1 to run against images that do
# not match the list (a collection of your own), and PROFILE=fast to build
# without link-time optimisation.
#
# The Vulkan loader's implicit layers (Steam's overlay and Fossilize,
# MangoHud, gamescope) are turned off for the tests with
# VK_LOADER_LAYERS_DISABLE=~implicit~: on a Linux desktop they crashed test
# programs that set up the GPU on many threads (docs/testing.md). Set
# VK_LOADER_LAYERS_DISABLE yourself to run with them (an empty value keeps
# them all). The Vulkan loader on Windows reads it too; Metal does not.
set -eu
cd "$(dirname "$0")/.."
: "${ANUBUS_REQUIRE_FIXTURES:=1}"
export ANUBUS_REQUIRE_FIXTURES
VK_LOADER_LAYERS_DISABLE=${VK_LOADER_LAYERS_DISABLE-"~implicit~"}
export VK_LOADER_LAYERS_DISABLE

# The first hash tool there is: GNU coreutils (Linux, Git Bash), else Perl's
# shasum (macOS).
sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1"
    else
        shasum -a 256 "$1"
    fi | sed 's/[ *].*//; s/^\\//'
}

# Where the tests find disks/<rest>, as mac_core::fixtures::locate does:
# the golden copies, the checkout, then the collection. Empty if nowhere.
resolve() {
    for f in "disks/golden/$1" \
        ${ANUBUS_FIXTURES_DIR:+"$ANUBUS_FIXTURES_DIR/golden/$1"} \
        "disks/$1" \
        ${ANUBUS_FIXTURES_DIR:+"$ANUBUS_FIXTURES_DIR/$1"}; do
        if [ -f "$f" ]; then
            printf '%s\n' "$f"
            return
        fi
    done
}

check_images() {
    bad=0
    cr=$(printf '\r')
    while read -r want name; do
        case $want in '' | \#*) continue ;; esac
        name=${name%"$cr"}
        rest=${name#disks/}
        file=$(resolve "$rest")
        if [ -z "$file" ]; then
            if [ "$ANUBUS_REQUIRE_FIXTURES" != 0 ]; then
                echo "fixture-tests: missing $name (nor under a golden/ folder)" >&2
                bad=1
            fi
            continue
        fi
        got=$(sha256 "$file")
        if [ "$got" != "$want" ]; then
            cat >&2 <<EOF
fixture-tests: $name has changed (the tests would read $file)
  expected sha256 $want
  found    sha256 $got
EOF
            bad=1
        fi
    done <scripts/fixture-hashes.sha256
    if [ "$bad" != 0 ]; then
        cat >&2 <<'EOF'

The app's profiles boot these images in place, and a session changes them.
Put a clean copy of each one named above where the tests read it first,
$ANUBUS_FIXTURES_DIR/golden/<name> (or disks/golden/<name>), and make it
read-only (chmod 0444; on Windows, attrib +R) so that nothing changes it.
A golden copy that no longer matches was changed after it was made: copy it
again from a clean image. To run against these images anyway, set
ANUBUS_SKIP_FIXTURE_HASHES=1. No tests were run.
EOF
        exit 1
    fi
}

if [ "${ANUBUS_SKIP_FIXTURE_HASHES:-0}" = 0 ]; then
    check_images
    checked="the disk images match scripts/fixture-hashes.sha256"
else
    checked="ANUBUS_SKIP_FIXTURE_HASHES is set: the disk images were not checked"
fi
if [ "${1:-}" = --check ]; then
    echo "fixture-tests: $checked"
    exit 0
fi

profile=${PROFILE:-release}
if [ $# -eq 0 ]; then
    set -- --workspace
fi
exec cargo test --profile "$profile" --no-fail-fast "$@"
