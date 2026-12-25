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
