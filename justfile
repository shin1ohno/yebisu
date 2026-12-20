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
    # The same unittest discovery, one process per test module in parallel.
    python3 -I -B scripts/run-python-tests.py scripts/tests scripts/ios
    # Trial only, reverted in the next commit: record the E1b and E1c negative controls.
    python3 scripts/guarded.py python3 -I -B crates/yebisu-et/scripts/mutations.py proto-unknown-type proto-unknown-status wire-short-ciphertext wire-oversize handshake-missing-challenge handshake-missing-challenge-session handshake-proof-ignored handshake-proof-ignored-session handshake-new-client handshake-new-client-session handshake-reset handshake-reset-session handshake-replay backed-data-cap backed-catchup-budget backed-catchup-entry-cap backed-sequence-reset backed-sequence-reset-session backed-sequence-ahead backed-catchup-unavailable backed-backup-trim backed-backup-trim-session backed-catchup-skip backed-initial-first backed-initial-once backed-type-rewrite backed-flag keepalive-missed keepalive-poll-extends session-role session-start-order session-first-loss session-stderr-apart session-stderr-bound session-sequence-dup session-handshake-timeout session-keepalive-missed session-keepalive-missed-600 session-input-bound session-output-bound session-reader-stall session-retry-limit stream-redial bootstrap-suffix bootstrap-placeholder bootstrap-bound crypto-opener-advance crypto-nonce-reuse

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

# Validate this branch against the release changelog rules.
check-commits:
    python3 scripts/release/check-commit-messages.py range origin/main..HEAD
