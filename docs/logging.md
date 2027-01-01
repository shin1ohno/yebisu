# Application diagnostics

`crates/yebisu/src/log-location.txt` defines the container-relative current
log path once. Rust uses `include_str!`, and `scripts/ios/device.sh` reads that
same file. The copied host artifact remains `target/ios-device/yebisu/yebisu.jsonl`.

The fork's `sheprd-diagnostics::init(targets)` cannot accept a caller-owned
path or name: `log_file()` uses the old app's state directory and fixed
`herdr-gpui.jsonl` filename. Its panic reports also include raw panic messages.
Yebisu therefore uses its own small tracing subscriber and writer, without
patching the fork or adding dependencies. The fork's bounded queue/rotation
policy is recorded as a model in PROVENANCE.tsv; no new source file was copied.

The file schema has exactly `time` (Unix seconds), `pid`, `event` (a
program-owned, allowlisted static code) and `ms`: the milliseconds since the
process wrote its first line, on the monotonic clock, so the time between two
lines (an `active` and the next `herdr2_connected`, say) does not move when the
system clock is set. The writer takes `ms` when it writes the line; the queue
adds its wait, which is short while the queue is not full. It records startup, window result,
lifecycle, the iPad's Background grace (`grace_held`, `grace_refused`,
`grace_expired`, `grace_return`, `grace_return_late`, `grace_return_stalled`,
`grace_redial_unanswered`;
docs/p5-design.md), the ET transport of Herdr 2 (`et_dialed`,
`et_dialed_outside_tailnet` for a host set to no limit,
`et_dialed_host_address` for one without an ET destination, `et_parked`,
`et_lost`, `et_revoked`, `et_pinned_ssh`, `et_refused_end` and the `et_ssh_*` reasons a dial
took SSH; docs/et-transport.md), connection transitions, the display keep-awake hold (`keep_awake_on`,
`keep_awake_off`, `keep_awake_refused`), input that was refused (`input_refused_*`, by reason:
one line for a run of refusals with the same reason, never one for each key, as that would
tell the length and the rhythm of what was typed) and error categories. It does not serialize
tracing messages, span fields, host messages, addresses, terminal output,
keys, IME, clipboard data, credentials or error bodies. A panic hook enqueues
only `panic`; it never formats the panic payload into the file. The original
stderr panic hook is preserved. Panic capture is best effort if the process
aborts before the writer runs.

Only the exact diagnostics tracing target is accepted, and even that target
cannot add fields or unknown codes to the file. Each caller uses a static
code. A 256-item synchronous channel uses `try_send`, dropping excess events
instead of waiting. One worker owns all directory, file and rotation I/O;
startup and UI callbacks never open, flush or wait on a file. Writer I/O errors
are reported as an OS error category on stderr, without payloads or paths.

The current file and one rotated file each hold at most 128 KiB (256 KiB total).
Rotation happens before a write would exceed the cap. Oversized files found
at restart are discarded. Existing yebisu records are retained across normal
launches, so use PID and timestamp to distinguish this launch. This is bounded
local diagnostics, not a durable audit log: queue overflow, I/O failure,
suspension or process termination can lose records.

Device collection makes up to six attempts, each with a 5-second devicectl
command timeout and 1-second retry intervals. Missing-file CoreDevice 7000 is
summarized plainly without dumping its raw error. A later-created file is
copied; other transfer errors remain visible. Empty successful transfers are retried and reported as empty after the bound.
Copy failures remove partial
host artifacts and preserve the independently observed app process state.
