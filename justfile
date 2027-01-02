export PATH := env_var("HOME") + "/.cargo/bin:" + env_var("PATH")

set shell := ["bash", "-euo", "pipefail", "-c"]

# All fetch and build commands pass a running 6 GiB guard.
guarded +command:
    python3 scripts/guarded.py {{command}}

disk:
    python3 scripts/guarded.py df -g /System/Volumes/Data

check:
    cargo fmt --check --all
    bash scripts/check-file-size.sh
    python3 scripts/check-sorted.py
    python3 scripts/check-provenance.py

lint-ios:
    python3 scripts/guarded.py bash scripts/ios/lint.sh
    # P13's opt-in Simulator query probe, so its QA code compiles at the exact head.
    python3 scripts/guarded.py bash -c 'source scripts/ios/lib.sh && ios_export_deployment_target && cargo clippy --locked --package yebisu --all-targets --target aarch64-apple-ios-sim --features p13-native-probe -- -D warnings'

test:
    python3 scripts/guarded.py cargo test --locked --workspace
    # The try-it page's judge is a workspace of its own and follows yebisu-check.
    python3 scripts/guarded.py cargo check --locked --manifest-path device-check/page/judge/Cargo.toml --target-dir target/page-host
    # The same unittest discovery, one process per test module in parallel.
    python3 -I -B scripts/run-python-tests.py scripts/tests scripts/ios

# The Python tests that skip outside macOS; `just test` runs them too.
test-mac-only:
    python3 -I -B scripts/run-python-tests.py --macos-only scripts/tests scripts/ios

bump-fork REV:
    python3 scripts/bump-fork.py {{REV}}

triage-upstream:
    python3 scripts/triage-upstream.py

ios-sim wait="5":
    python3 scripts/guarded.py python3 scripts/ios/smoke-check.py --wait {{wait}}

# Issue 140: a port forward to a private sshd on this Mac, read in the Simulator's Safari.
ios-forward:
    python3 scripts/guarded.py python3 scripts/ios/forward-check.py

# L5 (ssh -J): a forward to a private sshd through a second one as the jump host, in the Simulator.
ios-jump:
    python3 scripts/guarded.py python3 scripts/ios/jump-check.py

ios-p2:
    python3 scripts/guarded.py python3 scripts/ios/p2-check.py

ipad:
    python3 scripts/guarded.py env CARGO_INCREMENTAL=1 bash scripts/ios/device.sh --device M5 --bundle-id com.shin1ohno.yebisu --team AL9567565U

# The app with the guided device session in it (docs/device-session.md); same identifier, hosts and keys as `just ipad`.
ipad-session:
    python3 scripts/guarded.py env CARGO_INCREMENTAL=1 bash scripts/ios/device.sh --session --device M5 --bundle-id com.shin1ohno.yebisu --team AL9567565U

# What the sessions on the iPad recorded, into target/device-check/.
ipad-session-results:
    bash scripts/ios/device.sh --session-results "$PWD/target/device-check" --device M5

# The throw-away host of the visit with a prepared host: made on this Mac and told to the iPad.
ipad-session-host *args:
    bash scripts/device_check/host.sh prepare --out "$PWD/target/device-check/host.json" {{args}}
    bash scripts/ios/device.sh --session-host "$PWD/target/device-check/host.json" --device M5

# What the prepared host received, into the newest collected session, and then all of it away.
ipad-session-host-end:
    bash scripts/device_check/host.sh log --into "$(ls -d "$PWD"/target/device-check/*/ | tail -1)"
    bash scripts/device_check/host.sh remove
    echo '{}' >"$PWD/target/device-check/host.json"
    bash scripts/ios/device.sh --session-host "$PWD/target/device-check/host.json" --device M5
    rm -f "$PWD/target/device-check/host.json"

# Once: the identifier of the app that yebisu replaces, and its last signed bundle. Kept in target/ only.
ipad-session-old-app id bundle="":
    python3 -I -B scripts/ios/device_session.py old-app "$PWD/target/device-check" {{id}} {{bundle}}

# On the Mac, after `just mac`: what its runs did, and four questions about the dialogs macOS showed.
mac-results:
    python3 -I -B scripts/ios/device_session.py mac "$PWD/target/device-check" --log "$PWD/target/disk.log"

ipad-history $RUN_ID:
    python3 scripts/guarded.py python3 scripts/ios/history-device.py install --root "$PWD/target/history-runs" --run-id "$RUN_ID" --device "${HERDR_IOS_DEVICE:-M5}" --team "${HERDR_IOS_TEAM:-AL9567565U}"

# This Mac as an iPad app ("Designed for iPad"): provision, build, sign, launch.
mac wait="5":
    python3 scripts/guarded.py env CARGO_INCREMENTAL=1 bash scripts/ios/mac.sh --bundle-id com.shin1ohno.yebisu --team AL9567565U --wait {{wait}}

# The owner's one-time registration of this Mac with team AL9567565U; no build.
mac-register:
    python3 scripts/guarded.py bash scripts/ios/mac.sh --bundle-id com.shin1ohno.yebisu --team AL9567565U --register-device --register-only

graphs:
    mkdir -p target/graphs
    cargo tree --locked --target aarch64-apple-ios -e normal,build > target/graphs/device.txt
    cargo tree --locked --target aarch64-apple-ios-sim -e normal,build > target/graphs/simulator.txt
    cargo tree --locked -e normal,build,dev > target/graphs/host.txt

# Private wire peer, density switch, orientation attempt and colour oracle.
ios-p3:
    python3 scripts/guarded.py python3 scripts/ios/p3-check.py

# Private Herdr 2 wire, UIKit callbacks, split identities and reattachment.
ios-p9:
    python3 scripts/guarded.py python3 scripts/ios/p9-check.py

# N panes: SmokeQA testPanesCore on the mock Herdr 2 core, then its wire receipts.
ios-panes:
    python3 scripts/guarded.py python3 scripts/ios/panes-check.py

# Native lifecycle, atomic settings persistence and process restart.
ios-p10:
    python3 scripts/guarded.py python3 scripts/ios/p10-check.py

# Input mode indicator at the terminal cursor (#139); Simulator only, not IME proof.
ios-input-mode:
    python3 scripts/guarded.py python3 scripts/ios/input-mode-check.py

# Sidebar native search: panel, gate, filter, result taps, terminal restore.
ios-search:
    python3 scripts/guarded.py python3 scripts/ios/search-check.py --out target/ios-search --label local

# Close the window and open it again, twice, as a Mac does (docs/mac-check.md).
ios-reopen:
    python3 scripts/guarded.py python3 scripts/ios/reopen-check.py

# The guided device session under the Simulator's UIKit (docs/ci-simulator.md); no item of the device checks changes.
ios-session:
    python3 scripts/guarded.py python3 scripts/ios/session-check.py

# Validate this branch against the release changelog rules.
check-commits:
    python3 scripts/release/check-commit-messages.py range origin/main..HEAD
