#!/usr/bin/env bash
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
source scripts/ios/lib.sh
ios_export_deployment_target
# yebisu-bell runs on the owner's hosts, never on a device; phone.yml lints it on
# Linux and macOS.
for target in aarch64-apple-ios aarch64-apple-ios-sim; do
  cargo clippy --locked --workspace --exclude yebisu-bell --exclude yebisu-bell-trial --all-targets --target "$target" -- -D warnings
done
# The guided device session is built for a real iPad only by `just ipad-session`,
# on the owner's Mac, so nothing else would notice that it does not compile.
cargo clippy --locked --package yebisu --features device-check --target aarch64-apple-ios -- -D warnings
