# SSH options on saved hosts: contract C2 (fork API)

This page is part of [the SSH options contracts](ssh-options.md). It holds
C2, the API between the Herdr fork (`shin1ohno/herdr-gpui`) and yebisu. The
decisions, C1, the test ids and the sources are on that page.

C2 code is in the fork. `herdr-ssh` items land in F1, `sheprd-client` items in
F2. Paths are fork paths at the pinned rev `1e7dbcc` unless marked yebisu.
Every new error variant goes inside the enum's `keep-sorted` region.

## C2.1 Pin names (F1)

```rust
/// The name a host's keys are pinned under in known_hosts.
pub struct PinName(String);
impl PinName {
	pub fn alias(text: &str) -> Result<Self>; // Err(Error::InvalidAlias { reason })
	pub fn as_str(&self) -> &str;
}
impl Target {
	pub fn pin_name(&self) -> PinName; // replaces known_hosts_name()
}
impl KnownHosts {
	pub fn pins(&self, name: &PinName) -> Result<Pins>;
	pub fn trust(&self, name: &PinName, keys: &[HostKey]) -> Result<()>;
	pub fn forget(&self, name: &PinName) -> Result<()>;
	pub fn forget_if_matches(&self, name: &PinName, expected: &Pins) -> Result<()>;
}
```

Invariants:

- A `PinName` is built only by `Target::pin_name` (`host` on port 22, else
  `[host]:port`) or by `PinName::alias`.
- It is always lower-case ASCII. It never holds `,`, `!`, whitespace, a pattern
  character or a control character, so `trust` writes it verbatim.
- `PinName::alias` accepts the Target host-name grammar (`target.rs:139-170`):
  letters, digits, `-` and `.`; labels of 1-63 bytes; at most 253 bytes. It
  lower-cases and removes one trailing dot. A dotted IPv4 address passes.
- `PinName::alias` refuses IPv6, brackets, a port, whitespace, control
  characters, `,` `!` `*` `?` `|` `@` `#` `[` `]`, and the empty string. An
  alias therefore names only a port-22-style pin; `[box]:2222` is a v1 limit.
- `KnownHosts` takes no `&Target` and no `&str`. Writes keep running under the
  process-wide `WRITE_LOCK`. `trust` keeps refusing a name that gained a pin
  since the scan (`PinnedMeanwhile`). `forget_if_matches` keeps refusing when
  the pins differ from `expected`.

Proof: FT-13.

## C2.2 Legs and routes (F1)

```rust
pub const MAX_JUMPS: usize = 3;
/// One session of a route: its target and the keys its host may show.
pub struct Leg { target: Target, pins: Vec<HostKey> }
impl Leg {
	pub fn pinned(target: Target, pins: &Pins) -> Result<Self>;
	pub fn target(&self) -> &Target;
}
/// The jumps before the destination, first contacted first (`-J a,b`: a, then b).
pub struct Route { jumps: Vec<Leg> }
impl Route {
	pub fn direct() -> Self;
	pub fn through(jumps: Vec<Leg>) -> Result<Self>;
	pub fn jumps(&self) -> &[Leg];
}
pub fn exec_via(route: &Route, target: &Target, key: &ClientKey, pins: &Pins, command: &str)
	-> Result<(UnixStream, Tunnel)>;
pub fn scan_via(route: &Route, target: &Target, pins: &Pins, key: &ClientKey, stop: &AtomicBool)
	-> Result<Scan>;
impl Forward {
	pub fn connect_via(route: &Route, target: &Target, key: &ClientKey, pins: &Pins) -> Result<Self>;
}
```

`exec`, `scan` and `Forward::connect` keep their signatures. They are the
direct route; `scan` takes no key.

| Rule | Error |
|---|---|
| `Leg::pinned` with `Pins::None` or an empty key list | `Error::Failure(Failure::HostKeyUnknown)` |
| `Route::through` with 0 or more than `MAX_JUMPS` legs | `Error::InvalidRoute { reason }` |
| `Route::through` with a repeated (host, port) | `Error::InvalidRoute { reason }` |
| `*_via` with the destination's (host, port) equal to a jump's | `Error::InvalidRoute { reason }` |

What happens at each leg. Legs 0 to n-1 are jumps; leg n is the destination.

| Step | Leg 0 | Leg i (1 ≤ i ≤ n) |
|---|---|---|
| Pre-flight | Every jump leg is a `Leg`, so it has pins before any packet. Nothing connects for an unpinned jump (extends `tunnel.rs:221-238`). The destination needs pins for exec, as today; scan may run unpinned | the same |
| Transport | TCP to (host, port), as `exec.rs:212-223` | `channel_open_direct_tcpip(host, port, "127.0.0.1", 0)` on session i-1. `host` is `Target.host`, the literal the jump line's `permitopen` names. The stream is `Killable::new(channel.into_stream(), switch_i)` |
| Key exchange | `connect_stream` with a client holding leg 0's pins and `authenticate = true`. Only pinned key types are negotiated | the same with leg i's pins. On a mismatch no user name is sent and nothing is signed at that leg |
| Authentication | public key, as leg 0's user, with the device key | public key, as **leg i's own user** |
| What runs | a jump opens exactly one channel: the `direct-tcpip` to the next leg. No session channel, exec, PTY, env, agent or forward request | the destination opens the exec channel, as `exec.rs:178-191` |

The one device key signs at every leg as that leg's user. Each signature
covers that leg's session identifier, whose key exchange was checked against
that leg's pins first.

Implementation hook: `exec.rs:199-279` (`connect`). Its TCP socket becomes the
leg transport; legs 1 to n pass the channel stream to the same code.

Proof: FT-1, FT-2, FT-3, FT-5, FT-6, FT-7, FT-10, FT-12.

## C2.3 Failures and attribution (F1)

```rust
/// Why a route failed at jump `leg` (0 = the jump this device connects to).
pub enum JumpFailure {
	Session(Failure),  // that jump's own session failed
	Prohibited,        // it refused the direct-tcpip channel: administratively prohibited
	NextUnreachable,   // it accepted but could not connect to the next host
	ChannelRefused,    // it refused the channel for another reason
	ChannelTimeout,    // no answer within the next leg's connect deadline
}
pub enum TunnelExit { Ssh(Failure), Jump { leg: usize, failure: JumpFailure }, Remote { .. } }
// herdr_ssh::Error gains: InvalidAlias { reason }, InvalidRoute { reason }, Jump { leg, failure }.
// herdr_ssh::forward::Error gains: Jump { leg, failure }.
// Failure is unchanged.
```

- `TunnelExit::Ssh(Failure)` keeps its meaning: the destination failed, or the
  caller cancelled (`Ssh(Cancelled)`).
- Channel-open failures map from russh's typed reason, as
  `forward/session.rs:226-236` does: AdministrativelyProhibited →
  `Prohibited`, ConnectFailed → `NextUnreachable`, any other → `ChannelRefused`.
  No answer within leg i's connect deadline → `ChannelTimeout` at leg i-1.
- Classes come from russh's typed results only (`classify.rs:1-3`), never from
  server text.

**Attribution rule.** The reported leg is the lowest-index leg that failed or
ended. A lower leg's end ends every higher leg. On the first observed end the
tunnel task waits up to `SESSION_END_WAIT` (1 s, `exec.rs:36`) for lower legs to
report, then records one exit:

| What ended first (lowest index) | Exit |
|---|---|
| a jump leg | `TunnelExit::Jump { leg, failure }` |
| the destination | `TunnelExit::Ssh(failure)` |
| a caller stop | `TunnelExit::Ssh(Failure::Cancelled)` |

A jump that closes the next leg's channel cleanly is reported as the
destination. That is a misattribution, not a security issue.

Proof: FT-3, FT-4, FT-9.

## C2.4 Deadlines (F1, F2)

- Per leg, unchanged constants (`config.rs:16-19`, `exec.rs:62-84`): transport
  and key exchange 10 s; authentication 20 s. The destination's exec channel
  shares the destination's 20 s.
- `pub const JUMP_ALLOWANCE: Duration = Duration::from_secs(2);` in
  `sheprd-client` (F2) [推測; U1's perf box measures it].
- `sheprd-client` adds `JUMP_ALLOWANCE × route_jumps(target)` to every fixed
  budget it applies: `run_ssh_command`'s timeout (`in_process.rs:126-164`) and
  the bridge ready path. yebisu's side channels need no change.
- yebisu adds the same allowance to the P15 total
  (`host_settings/service.rs:243`) in M1.

## C2.5 Teardown contract (F1)

1. `Started` becomes a per-leg list (`Vec<LegStarted>`), each entry with its
   transport kill switch and session. Teardown runs from the destination
   outwards: leg n, then n-1, down to leg 0.
2. One `SignTracker` per tunnel, shared by every leg's signer. Teardown
   condition 3 (`teardown.rs:19`) then covers every leg.
3. `TEARDOWN_DEADLINE` (5 s, `exec.rs:40`) applies in total to the route. Each
   leg gets `min(DISCONNECT_GRACE, remaining)` (1 s, `exec.rs:43`) before its
   transport is cut. Signing closures then get their separate 5 s, as today.
4. `Teardown::Complete` requires every leg's session task joined, or cut with
   its stream seen dropped, and conditions 1-4 of `teardown.rs:3-31` for the
   tunnel, extended to every leg.
5. Nothing is reused across tunnels. Every tunnel, scan and forward owns its
   whole chain. Consumers redial the whole route from leg 0.
6. No tracing event of a routed tunnel contains any leg's user or host
   (`LogTarget` mutant, `exec/close.rs:25-32`, extended to every leg).

Proof: FT-8 with its three mutants, FT-9, FT-11; `check-receipt-forgery.sh`.

## C2.6 Jump line (F1 types, F2 entry point)

```rust
/// One permitopen value: a leg's host and port exactly as this client sends
/// them in its direct-tcpip request (`host:port`, IPv6 as `[addr]:port`).
pub struct PermitOpen(String);
impl PermitOpen {
	pub fn to(target: &Target) -> Self;
	pub fn localhost_any() -> Self; // "localhost:*"
	pub fn as_str(&self) -> &str;
}
/// A non-empty, sorted set of PermitOpen.
pub struct PermitSet(BTreeSet<PermitOpen>);
impl PermitSet {
	pub fn new(set: BTreeSet<PermitOpen>) -> Option<Self>; // None when empty
	pub fn with_localhost_any(&self) -> Self;
	pub fn iter(&self) -> impl Iterator<Item = &PermitOpen>;
}
pub const JUMP_LINE_LIMIT: usize = 8191; // bytes, without the newline
pub enum JumpLineError { TooLong { bytes: usize } }
impl ClientKey {
	pub fn jump_line(&self, comment: &str, permits: &PermitSet) -> Result<String, JumpLineError>;
}
// sheprd-client (F2, iOS): the device key and this device's comment.
pub fn jump_line(permits: &PermitSet) -> Result<String>; // ssh::Error::JumpLine on TooLong
```

The line, made only by `ClientKey::jump_line`:

```
restrict,port-forwarding,permitopen="<n1>",permitopen="<n2>",… ecdsa-sha2-nistp256 <base64> <comment>
```

Invariants:

- Each `<ni>` is `PermitOpen::to(next)`: the normalized `Target.host`, a colon
  and the port, or `[addr]:port` for IPv6. It is the literal the client sends
  in its `direct-tcpip` request.
- The entries are in `BTreeSet` order, so the same set gives a byte-identical
  line.
- The key fields and the comment come from the same private code as
  `authorized_keys_line` (`client_key.rs:74-85`). The comment is graphic ASCII.
- The result is always exactly one line. No function takes a line string to
  rewrite.
- No quoting is done or needed: a `PermitOpen` comes only from a parsed
  `Target`.
- A line longer than `JUMP_LINE_LIMIT` bytes is `Err(TooLong { bytes })`.
- `permitlisten` is never added (controller T1).

What the line permits on the jump host, for this iPad's key:

| Request | Answer | Status |
|---|---|---|
| `session` + `exec` | allowed, as today's `restrict` line | documented |
| `direct-tcpip` to a listed `host:port` | allowed | documented |
| `direct-tcpip` to a listed literal that resolves to the jump itself (`localhost`, `127.0.0.1`, `127.1`, `2130706433`, `0x7f000001`) | that loopback port is reachable; the destination's own pin check still applies | documented |
| `direct-tcpip` to any unlisted literal | prohibited | documented |
| `direct-tcpip` to any loopback port, with the second Copy (`localhost:*`) | allowed | documented |
| `tcpip-forward` (`-R`) on any address the jump's `GatewayPorts` allows | allowed: `port-forwarding` re-enables it | documented; L1 records sshd's answer |
| `streamlocal-forward@openssh.com`, `direct-streamlocal@openssh.com` | **UNPROVEN** | L1 records sshd's answers; this row is corrected before U1 merges |
| `pty-req`, `auth-agent-req@openssh.com`, X11, `~/.ssh/rc` | denied | documented |

sshd uses the first line whose key matches [L2 proves it]. The user therefore
replaces this iPad's existing line on the jump with the copied one.

The line is hygiene, not a boundary. Anyone who can make this key sign can run
`nc <host> <port>` on the jump. The boundary is the jump host's account.

Proof: FT-14, FT-14b, FT-15, FT-16, FT-17 (L1, L2, L3).

## C2.7 Route table and resolution (F2)

New module `crates/sheprd-client/src/ssh/routes.rs`. The types compile on all
targets. The functions are `cfg(target_os = "ios")`; their cores are
`cfg(any(target_os = "ios", all(test, unix)))` and take an explicit
known_hosts path and scanner.

```rust
/// One hop of a resolved route: where its leg connects and the name its pins are under.
pub struct Hop { target: Target, pin_name: PinName }
impl Hop {
	pub fn new(target: Target, pin_name: PinName) -> Self;
	pub fn target(&self) -> &Target;
	pub fn pin_name(&self) -> &PinName;
}
/// A fully resolved route for one target. yebisu resolves it; the SDK only checks it.
pub struct RouteSpec { target: Target, pin_name: PinName, jumps: Vec<Hop> }
impl RouteSpec {
	pub fn new(target: Target, pin_name: PinName, jumps: Vec<Hop>) -> Result<Self>;
	pub fn target(&self) -> &Target;
	pub fn pin_name(&self) -> &PinName;
	pub fn jumps(&self) -> &[Hop];
}
pub const MAX_ROUTED_HOSTS: usize = 32;
pub enum RouteTableError { TooMany { count: usize }, KeyMismatch, Duplicate }
pub fn set_routes(entries: Vec<(String, RouteSpec)>) -> Result<(), RouteTableError>;
pub fn route_jumps(target: &str) -> usize;
pub struct Resolved { pub route: herdr_ssh::Route, pub target: Target, pub pin_name: PinName, pub pins: Pins }
pub fn resolve(target: &str) -> Result<Resolved>;
```

`RouteSpec::new` refuses with `herdr_ssh::Error::InvalidRoute { reason }`:

- more than `MAX_JUMPS` jumps;
- a repeated (host, port) among the jumps and the target;
- a repeated pin name among the jumps and the target (invariant 5).

`set_routes` validates every entry: at most 32 entries, each key parses to its
spec's target, no duplicate key. It replaces the table atomically. On a
refusal it installs an **empty published** table and returns the error; it
never truncates. On targets other than iOS it is `Ok(())` and a no-op.

Table states:

| State | When | `resolve(target)` |
|---|---|---|
| unpublished | before the first `set_routes` (a V1 build, or the instant before Load) | the direct route under `target.pin_name()`, pin-checked |
| published | after an accepted `set_routes` | absent `target` → `Err(ssh::Error::RouteUnknown)`; present → the steps below |
| refused | after a refused `set_routes` | every target is absent → `Err(ssh::Error::RouteUnknown)` |

`resolve` for a published, present target:

1. Read each jump's pins under its hop's `pin_name`. None →
   `Err(ssh::Error::Jump { leg, failure: JumpFailure::Session(Failure::HostKeyUnknown) })`.
2. Read the destination's pins under `spec.pin_name()`.
3. **Key disjointness (F-5).** If the destination's pins share a key with any
   jump's pins, refuse with `Err(ssh::Error::RouteKeyShared { leg })`, where
   `leg` is the lowest such jump. Nothing is connected.
4. Return `Resolved { route: Route::through(legs)?, target, pin_name, pins }`.

The SDK never computes a pin name and never follows a route recursively. It
reads pins only under the names a published or explicit `RouteSpec` carries.
Every iOS SSH entry point that takes a saved target string (Herdr 1 `spawn`,
`run_ssh_command`, `exec_ssh_stream`, `probe_host`, `forward_connect`) resolves
through the table.

Proof: FT-20, FT-21, FT-25.

## C2.8 Routed scan and probe (F2)

```rust
/// What one routed scan found. Trusted and Changed carry the fingerprints of
/// the pins THIS scan compared against, read once under spec.pin_name().
pub enum RoutedScan {
	New(NewHostKey),
	Trusted { pinned: Vec<HostKeyFingerprint> },
	Changed { pinned: Vec<HostKeyFingerprint>, offered: Vec<HostKeyFingerprint> },
	Refused(SshFailure),
}
pub fn scan_host_key_routed(spec: &RouteSpec) -> Result<RoutedScan>;                 // iOS
pub fn probe_host_routed(session: &str, spec: &RouteSpec) -> Result<HostProbe>;      // iOS
impl NewHostKey { pub fn pin_name(&self) -> &PinName; }                              // iOS
```

- **F-8.** Neither function takes a target besides the spec. The target is
  `spec.target()`, so the two cannot disagree. (Plan-3 had a `target: &str`
  first parameter; it is dropped.)
- They work for a saved or an unsaved host: the spec is explicit, not read
  from the table.
- The scanner is called exactly once per scan, with the spec's jumps. The
  destination is never scanned directly.
- Both refuse a spec whose destination pins share a key with a jump's pins,
  as `resolve` step 3 does (`ssh::Error::RouteKeyShared { leg }`).
- `NewHostKey::pin_name() == spec.pin_name()`. `trust_host_key` pins under it.
- `forget_host_key` forgets by the change's `PinName`. yebisu never calls it.

Proof: FT-24, FT-25.

## C2.9 `sheprd_client::ssh::Error` additions (F2)

| Variant | Meaning |
|---|---|
| `Jump { leg: usize, failure: JumpFailure }` | the route failed at jump `leg`. `ipad.rs` maps `TunnelExit::Jump` to it with the same leg and class |
| `JumpLine(JumpLineError)` | `jump_line` refused the set |
| `RouteKeyShared { leg: usize }` | jump `leg` and the destination share a pinned key (F-5) |
| `RouteUnknown` | the table is published and the target is not in it |

`Error::kind` gains arms: `Jump` → by its failure, as `Refused` is today;
`RouteUnknown` and `RouteKeyShared` → `PermissionDenied`; `JumpLine` →
`InvalidInput`.

## C2.10 Consumers and fork CI (F-2, F-3)

Every exhaustive match on a changed fork type is updated in the PR that
changes the type. F1 owns these files in the fork (F-2, F-3):

| Consumer | What changes | PR |
|---|---|---|
| `sheprd-client/src/ssh/ipad.rs:65-72` | `TunnelExit::Jump` arm | F1 provisional, F2 final |
| `sheprd-client/src/ssh/in_process.rs:152-162` | `TunnelExit::Jump` arm | F1 provisional, F2 final |
| `sheprd-client/src/ssh/in_process/error.rs:28-44` | arms for `herdr_ssh::Error::{InvalidAlias, InvalidRoute, Jump}` and `forward::Error::Jump` | F1 (F-3) |
| `sheprd-client/src/ssh/in_process.rs:176`, `:192`; `ssh/host_key/pinned.rs:21`, `:49`, `:85`, `:108` | `&target.pin_name()` | F1 |
| `sheprd-gpui/src/i18n/errors/ssh.rs:24-43`, `:46-68` and the crate's Fluent locale files | arms and strings for `Error::{InvalidAlias, InvalidRoute, Jump}` and `forward::Error::Jump` | F1 (F-2) |
| `sheprd-gpui/src/core_terminals/remote.rs:57-62` | `TunnelExit::Jump` arm | F1 (F-2) |
| `sheprd-core-client/tests/remote_ssh.rs:218-223` | `&target.pin_name()` | F1 (F-2) |
| yebisu `host_settings/exit.rs:13-26` | `TunnelExit::Jump` → `Exit::Failed(Error::Transport)` | V1 |
| yebisu `forwards/error.rs:51-62` | `forward::Error::Jump` → the existing connect reason | V1 |

The provisional F1 mapping in `sheprd-client`: `Session(f)` → `ssh_failure(f)`;
the channel classes → `SshFailure::Other`. No `sheprd-client` path builds a
route before F2, so the arm is unreachable until F2 maps it to
`ssh::Error::Jump`.

Fork CI. F1's first commit adds `.github/workflows/sheprd-client-ssh.yml`,
gated by `if: github.repository == 'shin1ohno/herdr-gpui'`, with these steps:

| Runner | Step |
|---|---|
| ubuntu-24.04, macos-15 | `cargo test --locked -p sheprd-client ssh::` |
| macos-15 | `rustup target add aarch64-apple-ios`, then `cargo clippy --locked -p sheprd-client --target aarch64-apple-ios --all-targets -- -D warnings` |
| ubuntu-24.04 | `cargo test --locked -p sheprd-gpui --no-run` (compiles `i18n/errors/ssh.rs` under `all(test, unix)`) |
| macos-15 | `cargo clippy --locked -p sheprd-gpui --target aarch64-apple-ios` or a narrower iOS check of `core_terminals/remote.rs` |
| ubuntu-24.04 | `cargo test --locked -p sheprd-core-client --features integration-test --no-run` |

`herdr-ssh.yml` gains `--test sshd_route --test sshd_jump_line`.

Claim: **the fork compiles at every merge** of F1 and F2, for every crate in
this table. The workflow above is its proof (FT-22).
