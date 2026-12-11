# Upstream tracking

P9 pins herdr-uikit to main merge commit `b2fa7811fa9fad9592f47b06d851fc0c33facb16` (PR #7). Historical entries below retain the revisions originally measured.

`PROVENANCE.tsv` keeps the original `source_repository`, `source_commit`
and `source_path` immutable. Separate `upstream_repository`, `upstream_ref`
and `upstream_path` columns track `https://github.com/penso/herdr-gpui` on
`main`, including later moves. The initial upstream cursor is
`9855311562a23e1f32f6284ba4d69e72648a0ea4`, the merge base of the copied
fork revision `398c132a06723a0cc1494842a34666d173ec0200` and upstream main.
This is an explicit migration from a fork cursor to an upstream cursor;
the copy revision remains unchanged. Changes after this baseline remain due
for review, including `3a1b61753` in the registered `terminal.rs`.

`just triage-upstream` clones/fetches that upstream/ref into a URL/ref-specific
cache under target, and compares every row from its upstream cursor. It refuses
backwards or divergent positions before writing the ledger or review log.
`HERDR_GPUI_REPO` may select an existing read-only checkout with the requested
`refs/remotes/origin/<upstream_ref>`; it does not change the watched repository.
It reads each commit's full diff without a path filter, oldest first (including merged branch commits), so renames
are followed. It updates `upstream_path` and `last_triaged` only after writing
the commit and affected-path list below. Review every listed change and record
`apply` or `skip` with a reason before closing the entry. Inspect all diffs,
security scopes and the watched repository's GitHub Security Advisories;
security changes must be applied regardless of the commit subject.

`just bump-fork REV` updates every declared yebisu dependency on the Herdr
fork to the same full revision. It updates only lockfile packages from that
fork, one package at a time, then verifies locked Cargo metadata. It does not
run a blanket Cargo update. Run `just check`, `just lint-ios`, `just test`, and
the device contract checks before accepting a fork bump. Inspect the lock diff
by git source IDs, registry resolution after patch removal, and GPUI changes.
Run the depended-on fork crates' own `cargo test --locked` in a separately
authorized fork checkout; consumer tests do not execute dependency-crate tests.
Then run consumer contract regressions (including P3 negatives when present)
and physical connection/IME checks. An on-device regression that cannot be
fixed within one working day must be reverted.

The bump parses TOML declarations (inline, table, target and workspace forms),
checks every fork rev plus resolved fork lock SHA, and restores every manifest
and the lockfile byte-for-byte if Cargo or the revision checks fail. Python
3.11+ uses `tomllib`; the supported Xcode stock Python 3.9 uses pip's bundled
`tomli` parser. No dependency is installed by the recipe.

## Fork bump: `1e7dbcc` to `23a1c60` (V1 of the `-J` change, 2026-12-12)

`just bump-fork 23a1c60596547623b9cd06d712ae5790bb50fd8a` moved every Herdr
fork dependency from `1e7dbccdec9cfc0215b2f1168eb4d713466a92ea` to the merge
of shin1ohno/herdr-gpui#32. The lock diff changes only the ten fork packages'
git source IDs: no registry package and no GPUI package changed.

The range holds three fork merges:

- #30 `900641db1`: `sheprd-core-client` stream reads no longer end early on a
  stale wake. It is a fork fix outside the `-J` change and comes with the rev.
- #31 `f80c48c` (F1) and #32 `23a1c60` (F2): contract C2
  ([ssh-options-c2.md](ssh-options-c2.md)).

yebisu migrates the changed fork APIs with no behaviour change. It publishes
no route table, so every SSH entry point resolves the direct route under
`target.pin_name()`, as before (C2.7, "unpublished").

| Fork API | yebisu change |
|---|---|
| `KnownHosts::{pins, trust, forget}` take `&PinName`; `Target::known_hosts_name` is now `pin_name` | `hosts.rs`, `hosts/delete.rs` and the tests pass `target.pin_name()`; `scripts/tests/test_p15_wiring.py` reads the delete fence at `.forget(&parsed.pin_name())` |
| `TunnelExit::Jump` | `host_settings/exit.rs`: `Exit::Failed(Error::Transport)` |
| `forward::Error::Jump` | `forwards/error.rs`: `Reason::ConnectTimeout`, as for any other connection that did not come up |
| the pinned rev itself | `scripts/ios/p15-check.py` expects the new `herdr-ssh` rev in the Simulator build's provenance, as every bump does (`test_p15_check.py` compares it with `Cargo.toml`) |

The fork's Linux CI ran green on both PRs. Its macOS jobs (the iOS type check,
`herdr-ssh` and `sheprd-client ssh` on macos-15) were cancelled: no hosted
macOS runner was acquired, and the owner chose to merge at Linux green
(2026-12-11). yebisu's CI on this bump is the first iOS compile of C2.
