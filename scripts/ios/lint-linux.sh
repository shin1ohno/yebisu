#!/usr/bin/env bash
# iOS clippy on a host without Xcode (stub-sdk/README.md). Arguments name the
# targets; the default is both. A separate target directory keeps the stub
# objects away from any build that links.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
if [[ $(uname -s) == Darwin ]]; then
  echo "error: use 'just lint-ios' on a Mac; it checks against the real SDK" >&2
  exit 1
fi
export SDKROOT="$root/scripts/ios/stub-sdk/iPhoneOS.sdk"
export CARGO_TARGET_DIR="${YEBISU_IOS_LINT_TARGET:-$root/target/ios-lint}"
archiver=$(command -v llvm-ar || compgen -c llvm-ar- | sort -V | tail -1)
targets=("$@")
((${#targets[@]})) || targets=(aarch64-apple-ios aarch64-apple-ios-sim)
# yebisu-bell runs on the owner's hosts, never on a device (lint.sh).
for target in "${targets[@]}"; do
  name=${target//-/_}
  export "CC_$name=clang" "AR_$name=$archiver"
  cargo clippy --locked --workspace --exclude yebisu-bell --exclude yebisu-bell-trial --all-targets --target "$target" -- -D warnings
done
