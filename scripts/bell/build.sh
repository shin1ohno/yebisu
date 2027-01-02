#!/usr/bin/env bash
# Builds the yebisu-bell of a release and packs it: scripts/bell/build.sh TARGET OUT
# Its version ends in GITHUB_RUN_NUMBER (scripts/bell/release.py).
set -euo pipefail
cd "$(dirname "$0")/../.."
target=${1:?usage: build.sh TARGET OUT}
out=${2:?usage: build.sh TARGET OUT}
version=$(python3 -I -B scripts/bell/release.py version)
case $target in
*-musl)
    # For the C parts of ring, on a host of the same processor.
    variable=CC_${target//-/_}
    export "$variable=${!variable:-musl-gcc}"
    export CARGO_PROFILE_RELEASE_STRIP=symbols
    ;;
esac
YEBISU_BELL_VERSION=$version cargo build --locked --release --package yebisu-bell --target "$target"
program=${CARGO_TARGET_DIR:-target}/$target/release/yebisu-bell
case $target in
*-musl)
    # It must run on any distribution, so it may ask for no loader and no library.
    if readelf --program-headers --dynamic --wide "$program" | grep -E 'INTERP|NEEDED'; then
        echo "error: $program is not static" >&2
        exit 1
    fi
    ;;
*-apple-darwin)
    # An Apple silicon Mac kills a program without a valid signature. The linker
    # makes one without an identity, which is enough for a file curl has loaded.
    codesign --verify --strict "$program"
    ;;
esac
python3 -I -B scripts/bell/release.py pack --program "$program" --target "$target" \
    --version "$version" --out "$out"
