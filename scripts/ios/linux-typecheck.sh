#!/usr/bin/env bash
# Type-checks the iOS code of this checkout on Linux, where no Apple SDK is.
#
#   bash scripts/ios/linux-typecheck.sh                                    Simulator build
#   bash scripts/ios/linux-typecheck.sh --features test-support --all-targets   its QA code and tests
#   TARGET=aarch64-apple-ios bash scripts/ios/linux-typecheck.sh           device build
#   CMD=clippy bash scripts/ios/linux-typecheck.sh -- -D warnings          lints
#
# C dependencies are not compiled: stub tools stand in for Apple's compiler and
# archiver and leave empty files. Nothing is linked or run. So this proves types,
# borrows and lints of the Rust code, and nothing about UIKit, the C code or the
# final binary; scripts/ios/lint.sh on a Mac stays the check before a merge.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
cd "$root"
target=${TARGET:-aarch64-apple-ios-sim}
out=${CARGO_TARGET_DIR:-$root/target}/linux-typecheck
tools=$out/tools
mkdir -p "$tools/path" "$tools/sdk"

cat >"$tools/cc" <<'STUB'
#!/usr/bin/env bash
# Leaves an empty object where the compiler was asked for one.
previous=
for argument in "$@"; do
  case "$argument" in
    -E) exec clang -E -x c "${@: -1}" ;;
    --version | -v) echo "Apple clang version 17.0.0"; exit 0 ;;
    -dumpmachine) echo arm64-apple-ios; exit 0 ;;
  esac
  if [[ $previous == -o ]]; then : >"$argument"; fi
  previous=$argument
done
STUB
cat >"$tools/ar" <<'STUB'
#!/usr/bin/env bash
for argument in "$@"; do
  if [[ $argument == *.a ]]; then printf '!<arch>\n' >"$argument"; fi
done
STUB
cat >"$tools/path/xcrun" <<'STUB'
#!/usr/bin/env bash
case "$*" in
  *show-sdk-path*) echo "$SDKROOT" ;;
  *show-sdk-version*) echo 26.0 ;;
esac
STUB
chmod +x "$tools/cc" "$tools/ar" "$tools/path/xcrun"

# The build scripts read these for the target only; the host's own compiler
# still builds the build scripts.
name=${target//-/_}
export SDKROOT=$tools/sdk IPHONEOS_DEPLOYMENT_TARGET=26.0 CMAKE=true
export "CC_$name=$tools/cc" "CXX_$name=$tools/cc" "AR_$name=$tools/ar" "RANLIB_$name=$tools/ar"
PATH=$tools/path:$PATH CARGO_TARGET_DIR=$out \
  exec cargo "${CMD:-check}" --locked --package yebisu --target "$target" "$@"
