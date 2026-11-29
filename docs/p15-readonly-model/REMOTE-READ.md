# P15 remote read: what is built, what proves it

The Appearance page reads the selected saved host's settings FILE, read-only,
over one exec channel of the connection the app already dialed. It implements
`security-plan-2.md` with the retained-authority design (plan A'): the SDK,
Herdr and herdr-core are unchanged.

## Pieces

| Piece | File | Rule it holds |
|---|---|---|
| Dial that keeps a copy of the key and pins | `core/dial.rs` | Revisions are snapshotted before pins and key are read; the signer logs nothing; an exhausted owner falls back to the SDK's plain dial and reads nothing. |
| Owner of authority, revisions, selection | `host_settings/authority.rs` | One lock, one coherent snapshot. Trust, key replacement and host deletion bump a revision and drop the copy. Counter overflow fails closed. `Debug` prints generations only. |
| Reader exit table | `host_settings/exit.rs` | 0 present, 40 missing, 41-46 fixed errors, 126/127 UnsupportedReader, everything else ProtocolError. The stderr tail is never bound. |
| Bounded collector | `host_settings/collector.rs` | 64 KiB total, rejected before append; 50 ms slices; EOF is not success; total deadline includes queue time; the channel always ends with `stop` and the SDK's teardown receipt. |
| Service | `host_settings/service.rs` | One worker, one pending slot, one result, no retry. Owner compared again before dispatch and before publish. An unproven teardown quarantines the process: no further exec. |
| Page text | `host_settings/display.rs` | Fixed strings; a reply for another host or generation is not shown. |
| Owner-entered path | `hosts/settings_file.rs` | `yebisu-host-settings-files.json`: absolute plain path and the owner's approval of the one reader profile, per saved host. Nothing is discovered. |
| Tunnel end | `tunnel_end.rs`, `core.rs` | A core link's tunnel ends with `Tunnel::stop` then `wait_teardown`; only `core_teardown_complete` / `core_teardown_unproven` are recorded. |

A connection with no retained copy (every Herdr 1 bridge, a replaced key, a
changed trust) says "this connection cannot authorize a read-only settings
request" and sends nothing.

## What the receiving fixtures prove, and what they cannot

`host_settings/receiving_tests.rs` runs the real service, collector, reader and
SSH client against private, non-root `sshd` receivers started by
`receiving_support.rs` with a software key (no Keychain, no real host). The
receiver is `scripts/p15-receiving/recorder.py`, the `ForceCommand`: it records
the accepted command bytes, stdin bytes, times and how the channel ended.

```
P15_RECEIVING=1 just guarded cargo test --package yebisu -- host_settings --include-ignored --test-threads=1
```

`p15_settings_view::receiving_tests` is the same against the page: it opens
Settings and the Appearance page by clicks, with a retained key for peer A, and
reads A's file; then the owner connects to peer B, and the page never shows A's
value for B and ends showing B's own.

Observed per case: the exec count and exact command bytes, an unchanged tree of
the peer's files and a sentinel directory outside them (bytes, inode, mode,
mtime and ctime), the result the page would show. Mutants that write identical
bytes, rename away and back, create a file outside the tree, or run a second
exec make the same oracle fail; the unmutated reader passes it again.

Not observed on this Mac: the reader's `open(2)` flags (no `strace`/`dtruss`
without root), a Linux peer, a real Herdr host. Open flags are argued from the
reader source and from the no-follow and file-type negatives that fail when the
flags are wrong. The SDK's receipt covers the local SSH work only; the remote
program's end is what the receiver records, and sshd does not stop a session's
program when its channel closes, so a cancelled read's program ends when it next
writes.

## Still the owner's

- A way to enter the path and approve the reader on the iPad (today
  `Store::set_settings_file`; the page shows "no settings file path is recorded"
  until one exists).
- A real read on the owner's own host with the physical key, and the owner trust
  decisions.
