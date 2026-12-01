# P15 remote read: what is built, what proves it

The Appearance page can read the selected saved host's settings FILE, read-only,
through a new SSH connection using the authority retained from its existing connection.
The owner supplies the file path and approves the fixed reader as described in
[the host file entry guide](../p15-host-file-entry.md); only explicit read actions dispatch. It implements
`security-plan-2.md` with the retained-authority design (plan A'): the SDK,
Herdr and herdr-core are unchanged.

## Pieces

| Piece | File | Rule it holds |
|---|---|---|
| Dial that keeps a copy of the key and pins | `core/dial.rs` | Revisions are snapshotted before pins and key are read; the signer logs nothing; an exhausted owner falls back to the SDK's plain dial and reads nothing. |
| Owner of authority, revisions, selection | `host_settings/authority.rs` | One lock, one coherent snapshot. Trust, key replacement and host deletion bump a revision and drop the copy. That change, a disconnect, a new bind and every selection change also set the cancel flag of the read in flight, which the service arms under the same lock right before dispatch. Counter overflow fails closed. `Debug` prints generations only. |
| Reader exit table | `host_settings/exit.rs` | 0 present, 40 with an empty body missing (with bytes: ProtocolError), 41-46 fixed errors, 126/127 UnsupportedReader, everything else ProtocolError. The stderr tail is never bound. |
| Bounded collector | `host_settings/collector.rs` | 64 KiB total, rejected before append; 50 ms slices; EOF is not success; total deadline includes queue time; the channel always ends with `stop` and the SDK's teardown receipt. |
| Service | `host_settings/service.rs` | One worker, one pending slot, one result, no retry. Owner compared again before dispatch and before publish. An unproven teardown quarantines the process: the queued request is dropped and the worker never dispatches while quarantined. |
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
the accepted command bytes, stdin bytes, times and how the channel ended. A
command in the adapter's one shape runs as the same `/usr/bin/python3 -I -S -B`
under a Python audit hook installed before the reader starts; the recorder
appends every audit event, with the flags of each `open` and whether they could
write.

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
exec make the same oracle fail; the unmutated reader passes it again. The
oracle also refuses an untraced run, a write-capable open (`O_WRONLY`, `O_RDWR`,
`O_CREAT`, `O_TRUNC`, `O_APPEND`, `O_EXCL`) and every audit event outside the
reader's own (`compile`, `exec`, `import`, read-only `open`). Mutants that open
the leaf `O_RDWR`, rename the file onto itself or send signal 0 to the parent
change no byte or inode and still fail it. Every exec must have exactly one
traced run that ends with audit events in it; a record cut after the run start,
or missing its run, fails.

The oracle also reads the receiving `sshd`'s own VERBOSE log and files: one
accepted key and one session per exec, never two sessions open at once and none
open at the end, the same process still running by its `ps` state (a zombie or
an exited daemon fails), with no reload (`Received SIGHUP`), and
unchanged `sshd_config`, host key, `authorized_keys` and pid file. Signing is
not visible to the receiver, so the client's key counts its own signatures: at
most one in flight and as many as the daemon accepted. Two overlapping channels,
two overlapping signatures, a reader that sends SIGHUP to the daemon and a
daemon killed after the read each fail it.

Not observed on this Mac: a kernel syscall trace (no `strace`/`dtruss` without
root; the audit hook sees the reader's Python calls, not the interpreter's own C
calls), the SDK's own signing tasks beyond the signatures they produce, a Linux
peer, a real Herdr host and its daemon. The SDK's receipt covers the local SSH work only; the remote
program's end is what the receiver records, and sshd does not stop a session's
program when its channel closes, so a cancelled read's program ends when it next
writes.

## Still the owner's

- A way to enter the path and approve the reader on the iPad (today
  `Store::set_settings_file`; the page shows "no settings file path is recorded"
  until one exists).
- A real read on the owner's own host with the physical key, and the owner trust
  decisions.
