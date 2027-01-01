#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
source scripts/ios/lib.sh
ios_export_deployment_target
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo clippy --locked --workspace --all-targets --target "$target" -- -D warnings
done
# The guided device session is built for a real iPad only by `just ipad-session`,
# on the owner's Mac, so nothing else would notice that it does not compile.
cargo clippy --locked --package yebisu --features device-check --target aarch64-apple-ios -- -D warnings
