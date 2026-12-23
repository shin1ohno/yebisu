# SSH options on saved hosts: contracts C1 and C2

Status: W0, frozen 2026-12-10. The fork side (F1, F2) is pinned; the yebisu
model, storage, pin ownership and routing (M1) are built; the Hosts sheet UI
(U1) is not.

This page is the reference that the fork PRs F1 and F2 (`shin1ohno/herdr-gpui`)
and the yebisu PRs V1, M1 and U1 build against. It states names, types,
invariants, error cases and the tests that prove them. It does not explain the
design; the plan and its reviews do (Sources, at the end).

- **C1** is yebisu-internal: options, routes, pin ownership, storage, jump
  lines, messages, call sites and `qa.state`.
- **C2** is the API between the fork and yebisu: every new fork type and
  function, the route table, failures, deadlines and teardown. It is on
  [its own page](ssh-options-c2.md).

A PR that needs a different name, type or rule changes these pages in the same
PR and says so in its body. Test ids are defined in "Test ids" at the end. A
`[推測]` mark is a value or behaviour not yet proven; the named test or probe
settles it.

## Decisions this page records

### Owner decisions (2026-12-10)

| Id | Decision |
|---|---|
| Q1 | An arbitrary connect command (the `hc machine add --via` equivalent) is not built. Nothing here runs a user-written command anywhere. `-o ProxyCommand=` is refused (C1.1) |
| Q2 | The Herdr fork (`herdr-ssh`, `sheprd-client`) is changed to run `-J` in the in-process SSH client |
| Q3 | The app shows and copies each jump host's `restrict,port-forwarding,permitopen` line (C2.6, C1.5) |
| Q4 | v1 includes multi-hop `-J` and `HostKeyAlias` |
| derived | Jump hosts are saved SSH hosts |
| merge | Claude opens each PR of this change (W0, F1, F2, V1, M1, U1) and merges it once every required check is green. U1 merges alone. Device checks follow U1 through TestFlight |

### Controller decisions (2026-12-10)

| Id | Decision |
|---|---|
| B2/Q6.3 | A hop is `user@host[:port]` only. Display names are never accepted as hops and never shown for hops |
| B1 | Stranded pins are forgotten automatically on alias change or removal and on Delete, under a shared-owner check (invariant P, C1.3) |
| B3 | The Scan arm reads pins through the pending (unsaved) options, not saved data (C1.7) |
| T1 | No `permitlisten`. Exec on jumps stays allowed in v1. Probes L1 and L2 settle the sshd behaviours |
| Q6.1-followup | A forced-command jump-only line is deferred to v2. It needs a jump-only host kind |
| russh-rekey | russh 0.65 does not call `check_server_key` on rekey. Recorded as a fork TODO ("Not in v1") |
| F-4 | A job carries its target's saved state from its start. `Store::commit` refuses with `ChangedMeanwhile` on a mismatch. `Pending::Saved` also saves with `options: None` (C1.3, C1.7) |
| F-5 | Key-level disjointness is in v1: no route may pin a jump's key for its destination (C2.7, C1.2, C1.3) |
| F-2 | F1 owns the fork consumers its API change breaks, and the CI steps that compile them (C2.10). The fork compiles at every merge |
| F-6 | M1 does not sweep unowned pins at Load. A follow-up diagnostic covers both sources of unowned pins (C1.4 "Downgrade") |
| others | F-1, F-3, F-7, F-8, F-9, F-10 and F-11 of the second review apply as written |

### Override of `AGENTS.md:3`

`AGENTS.md:3` says "Do not modify Herdr." Owner decision Q2 overrides it for
F1, F2 and the pin bump V1 of this change only. Any other change to Herdr
needs its own owner decision.

## C2: fork API

C2 is on its own page, [SSH options contract C2](ssh-options-c2.md). Its
sections, referred to below by number:

- C2.1 Pin names: `PinName`, `Target::pin_name`, `KnownHosts` by `PinName`.
- C2.2 Legs and routes: `MAX_JUMPS`, `Leg`, `Route`, `exec_via`, `scan_via`,
  `Forward::connect_via`; the implementation hook `exec.rs:199-279`.
- C2.3 Failures and attribution: `JumpFailure`, `TunnelExit::Jump`,
  `Error::{InvalidAlias, InvalidRoute, Jump}`, `forward::Error::Jump`.
- C2.4 Deadlines: per-leg deadlines, `JUMP_ALLOWANCE`.
- C2.5 Teardown contract.
- C2.6 Jump line: `PermitOpen`, `PermitSet`, `JUMP_LINE_LIMIT`,
  `JumpLineError`, `ClientKey::jump_line`, `ssh::jump_line`.
- C2.7 Route table and resolution: `Hop`, `RouteSpec`, `MAX_ROUTED_HOSTS`,
  `RouteTableError`, `set_routes`, `route_jumps`, `Resolved`, `resolve`; the
  table states.
- C2.8 Routed scan and probe: `RoutedScan`, `scan_host_key_routed`,
  `probe_host_routed`, `NewHostKey::pin_name`. yebisu calls
  `scan_host_key_routed` from the Scan and Authenticate arms of `setup.rs`
  and from the connect-time check of a saved host with jumps or a
  HostKeyAlias (`shell/hosts_sheet/connect_scan.rs`, C1.7), which the
  Herdr 1 connect (`terminal_view.rs`), the Herdr 2 connect (`core.rs`) and
  a forward (`forwards/worker.rs` `SshConnector::trusted`) make before they
  dial. `scan_host_key(target)` reads no route table: it scans the target
  itself under the target's own pin name, so yebisu calls it only for a
  host without jumps and without an alias.
- C2.9 `ssh::Error::{Jump, JumpLine, RouteKeyShared, RouteUnknown}`.
- C2.10 Consumers and fork CI.

## C1: yebisu

C1 code is in `crates/yebisu/src/` and lands in M1 unless marked U1 or V1.

### C1.1 SSH options: types, grammar and codes

```rust
// hosts/ssh_options.rs, the boundary
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SshOptions {
	pub jumps: Vec<String>,                // saved target strings, 0..=MAX_JUMPS
	pub host_key_alias: Option<PinName>,   // never the target's own pin name
}
pub(crate) fn parse(text: &str, saved_targets: &[String], host: &str) -> Result<SshOptions, OptionError>;
pub(crate) fn render(options: &SshOptions) -> String;
// setup.rs
pub(crate) enum Pending { Saved, Typed(SshOptions) }
```

- `SshOptions::default()` means no options: a direct connection with no alias.
- `parse` receives saved target strings only. It has no access to display
  names, by type (B2).
- `host` is the typed Host field. `parse` uses it for the self-jump rule and to
  store an alias equal to the host's own pin name as absent.
- `Pending::Saved` means "what is saved for the target, or no options".
  `Pending::Typed` carries the field's parsed options (U1).
- `render` gives `-J <t1>,<t2> -o HostKeyAlias=<name>`, with saved target
  strings, and the empty string for no options.
- `parse(render(x), ..) == x` for every valid `x`.

`OptionError` is an enum with one variant per row of the refusal table. Each
variant has `code(&self) -> &'static str` (the `qa.state` code) and
`text(&self) -> String` (the reason shown). Variants that show a token carry it
as a field (`UnknownOption { token }`, `HopNotTarget { hop }`, `UnknownHop {
hop }`, `AmbiguousHop { hop, a, b }`, `Repeat { target }`, `RepeatPinName {
pin_name }`, `Twice { option }`).

**Text rules.**

- One line of at most 512 bytes. Tokens split on ASCII space and tab.
- Empty or blank text is no options.
- A quote (`"` `'`), a backslash, a control character or a non-ASCII byte is
  refused. U+3000 gets its own reason.
- `-o Keyword=value` and `-oKeyword=value` are both accepted. The keyword is
  ASCII-case-insensitive.
- `-o Keyword value` (value as a separate token) is refused.
- Each accepted row appears at most once, counted across all its forms
  (`-J a -o ProxyJump=b` is given twice).

**Accepted.**

| Form | Meaning |
|---|---|
| `-J <list>`, `-J<list>`, `-o ProxyJump=<list>` | `<list>` is 1-3 hops joined by `,`. Each hop parses as a Target (`user@host[:port]`, IPv6 as `user@[addr]:port`) and equals exactly one saved target by parsed Target: user byte-exact, host normalized, port. It is stored as that saved target string |
| `-o HostKeyAlias=<name>` | `PinName::alias(<name>)` |
| `-T`, `-o BatchMode=yes`, `-o ConnectTimeout=10` | no-ops: the fixed policy already. Dropped from `render` |

**Refused.** Each row is one `OptionError` variant.

| Input | Reason shown | `qa.state` code |
|---|---|---|
| `-i`, `-o IdentityFile=` | "This iPad signs with its own device key; key files are not used." | `identity-file` |
| `-o ProxyCommand=` (owner Q1) | "Running a command to connect is not supported; use -J with saved hosts." | `command` |
| `-A`, `-o ForwardAgent=` | "This iPad has no agent to forward." | `agent` |
| `-L`, `-R`, `-D`, `-W` | "Use Forward port… for a port; other forwarding is not supported." | `forwarding` |
| `-l`, `-o User=` | "Write the user in the Host field: user@host." | `user` |
| `-p`, `-o Port=` | "Write the port in the Host field: user@host:port." | `port` |
| `-o BatchMode=no`, `-o ConnectTimeout=<other>` | "This iPad never prompts and always waits 10 s." | `fixed-policy` |
| `-o Keyword value` | "Write -o Keyword=value." | `option-form` |
| any other `-o` key or token; `ssh://…` | "Not supported here: {token}." | `unknown-option` |
| `-J none`, `-o ProxyJump=none` | "Leave SSH options empty for a direct connection." | `none` |
| a hop that is not `user@host[:port]` | "A jump is written as user@host[:port]: {hop}." | `hop-not-target` |
| a hop that matches no saved target | "{hop} is not a saved host. Add it in Hosts first." | `unknown-hop` |
| a hop that matches two saved targets | "{hop} matches more than one saved host ({a}, {b}). Delete the extra one in Hosts." | `ambiguous-hop` |
| invariant 3 | "Too many jumps (the limit is 3)." | `too-many-jumps` |
| invariant 2 or 4 (a repeat) | "This route repeats {target}." | `repeat` |
| invariant 4 (the host itself) | "The jump cannot be the host itself." | `self-jump` |
| invariant 5 (pin names) | "Two hosts in this route share the key name {pin name}." | `repeat-pin-name` |
| an alias outside the grammar | "HostKeyAlias must be a host name such as work-pro.home.local." | `invalid-alias` |
| a row given twice | "{option} is given twice." | `twice` |
| more than 512 bytes | "SSH options are limited to 512 bytes." | `too-long` |
| a quote, backslash or control character | "Quotes and backslashes are not used here." | `quote` |
| U+3000 | "Use an ASCII space between options (an ideographic space was typed)." | `ideographic-space` |
| other non-ASCII | "SSH options are ASCII only." | `non-ascii` |

`parse` reports what it can see from the text, the target list and `host`.
The chain-level invariants (C1.2) come from `routes::spec` over the pending
options. Both map to the codes above.

**The typed hop is shown as the saved target.** A typed hop that equals a
saved host is replaced by that saved target string everywhere it is shown and
stored. Typing `-J sh1@Pro-Dev.Home.Local.` with `sh1@pro-dev.home.local` saved
gives the summary "Through sh1@pro-dev.home.local", and `render` gives
`-J sh1@pro-dev.home.local`. Display names never appear in a summary, the Hosts
list, a message, a jump-line row or the Delete text.

Proof: YT-1 (every row, the B2 rows and the name-fallback NC), YT-1b, YT-2,
YT-11.

### C1.2 Routes

```rust
// hosts/routes.rs
pub(crate) fn pin_name(saved: &SavedHosts, target: &str) -> Result<PinName>;
pub(crate) fn chain(saved: &SavedHosts, target: &str) -> Result<Vec<String>, RouteError>;
pub(crate) fn validate(saved: &SavedHosts) -> Result<(), RouteError>;
pub(crate) fn validate_keys(saved: &SavedHosts, targets: &BTreeSet<String>,
	pins: &dyn Fn(&PinName) -> Result<Pins>) -> Result<(), RouteError>;
pub(crate) fn spec(saved: &SavedHosts, target: &str, options: &SshOptions) -> Result<RouteSpec, RouteError>;
pub(crate) fn table(saved: &SavedHosts) -> Result<Vec<(String, RouteSpec)>, RouteError>;
pub(crate) fn publish(saved: &SavedHosts) -> Result<()>;
pub(crate) fn affects_dials(before: &SavedHosts, after: &SavedHosts) -> bool;
pub(crate) fn pending_after(saved: &SavedHosts, target: &str, options: &SshOptions) -> SavedHosts;
```

Definitions:

- `pin_name(saved, t) = alias(t).unwrap_or(t.pin_name())`. It is the only
  pin-name function in yebisu. `spec` computes the same value over pending
  options.
- `chain(H) = []` when H has no jumps. Else, with jumps `[x1, …, xk]`,
  `chain(H) = chain(x1) ++ [x1, …, xk]`. Only the first jump's own route is
  followed, as OpenSSH does.
- `spec(saved, t, options)` resolves `options` against `saved`: the pin name
  is the pending alias or `t`'s own name; each jump's chain and pin names come
  from `saved`. The result goes through `RouteSpec::new`.
- `table(saved)` holds one `(target, spec)` per saved host, direct hosts
  included.
- `publish(saved)` calls `set_routes(table(saved)?)`. If `table` fails it
  publishes an empty table.
- `affects_dials(before, after)` is true exactly when some target saved both
  before and after has a different `spec`: its pin name, or the targets or pin
  names of its resolved chain. Adding a host, deleting a host and changing a
  display name are not.
- `pending_after(saved, t, options)` is `saved` with `t` added if absent and
  its options replaced by `options` (F-9).

**Invariants**, checked by `validate` for every saved host, and again by
`RouteSpec::new` and `set_routes` in the SDK:

1. Every jump is a saved target (exact string).
2. `chain` terminates: no cycle through first elements.
3. `|chain(H)| ≤ MAX_JUMPS` (`herdr_ssh::MAX_JUMPS`, 3).
4. The (host, port) of every element of `chain(H) ++ [H]` is distinct.
5. The pin names of `chain(H) ++ [H]` are distinct, **and their pins are
   disjoint** (F-5).

`validate` checks invariants 1-5 by name. It reads no pins, so the decode can
run it. `validate_keys` checks the key part of invariant 5 for the hosts in
`targets`: no host's pins share a key with a pin of any jump in its chain.

`RouteError` variants: `UnknownJump { target, jump }` (1), `Cycle { target }`
(2), `TooManyJumps { target }` (3), `Repeat { target }` and `SelfJump {
target }` (4), `RepeatPinName { target, pin_name }` (5, names), `KeyShared {
target, jump }` (5, keys), `Spec(herdr_ssh::Error)`. Each carries the target
whose route breaks. A write refused for another host names that host:
"Saving this would make alex@box.home.local's route 4 jumps long; the limit is
3."

Proof: YT-3, YT-3b, YT-7 (rule parity), FT-20.

### C1.3 Pin ownership

**Definitions.**

- The **pin name** of a saved host is its alias, else its target's
  `pin_name()`.
- Its **own name** is always its target's `pin_name()`.
- A name is **owned** when it is the pin name of at least one saved host.

**Invariant P.** Every name in `ssh/known_hosts` that holds pins is owned.

```rust
// hosts/pin_owners.rs (pure)
pub(crate) fn orphaned(before: &SavedHosts, after: &SavedHosts, target: &str) -> BTreeSet<PinName>;
pub(crate) fn owners<'a>(saved: &'a SavedHosts, name: &PinName) -> Vec<&'a str>;
// hosts/commit.rs
pub(crate) enum Baseline { Absent, Saved(SshOptions) } // F-4: the target's state at the job's start
impl Store {
	pub(crate) fn save_host(&self, target: &str, name: Option<&str>,
		options: Option<&SshOptions>, baseline: Option<&Baseline>) -> Result<SavedHosts>;
	pub(crate) fn save_and_trust(&self, target: &str, name: Option<&str>,
		options: &SshOptions, key: &NewHostKey, baseline: &Baseline) -> Result<SavedHosts>;
	pub(crate) fn save_with_name(&self, target: &str, name: Option<&str>) -> Result<()>; // save_host(.., None, None)
	pub(crate) fn delete(&self, target: &str, layouts: Option<&Path>) -> Result<SavedHosts>;
	pub(crate) fn fingerprints_named(&self, name: &PinName) -> Result<String>;
}
```

```
orphaned(before, after, target)
	= ({ pin_name(before, target) if target ∈ before } ∪ { own_name(target) })
	  \ { pin_name(after, t) | t ∈ after.targets }
owners(saved, name) = [ t ∈ saved.targets | pin_name(saved, t) == name ]
```

Names compare byte-exact. Every pin name is lower-cased, so this agrees with
the known_hosts reader's case-insensitive match.

**`Store::commit`, the one write path.** `save_host`, `save_and_trust`,
`save_with_name` and `delete` all call it. It holds `settings_file_guard` from
the first read to the last write and runs:

```
guard    = settings_file_guard::lock()
before   = load_hosts()
if baseline is given and Baseline::of(before, target) != baseline:
	refuse ChangedMeanwhile                       // F-4; nothing written, no bump
[delete only: target ∉ before → return before]
[delete only: target is a jump in any stored jumps → refuse JumpInUse]
[new target or delete: guard.retire(); forget_settings_file_locked(target, &guard)]
after    = before with the change applied (add / name / options / delete)
validate(after)                                   // C1.2 invariants by name
validate_keys(after, changed ∪ {target}, pins')   // F-5; skipped for delete
[Trust path: key.pin_name() == pin_name(after, target), else refuse PinNameMismatch]
orphans  = orphaned(before, after, target)
relevant = orphans ≠ ∅ or Trust path or affects_dials(before, after)
if relevant: bump_trust()                                         // (1)
for n in orphans: p = kh.pins(n); if p is Keys: kh.forget_if_matches(n, &p)
[delete only: forget Herdr 2 layouts]
write(after)                                      // owner changes land after the forget
routes::publish(after)
[Trust path only: trust_host_key(key)]            // under key.pin_name(); owner exists first
if relevant: bump_trust()                                         // (2), also after any failure
```

- `Baseline::of(before, target)` is `Absent` when `target` is not saved, else
  `Saved(options)` with its stored options or `SshOptions::default()`.
- `changed` is the set of targets saved before and after whose `spec` differs.
- `pins'` reads `KnownHosts::pins`. On the Trust path it returns the offered
  keys for `key.pin_name()`.
- `JumpInUse`, `ChangedMeanwhile`, `PinNameMismatch`, the C1.2 refusals and
  `KeyShared` are checked before bump (1). A refusal writes nothing and bumps
  nothing.
- `forget_settings_file_locked` runs before the target is pushed to
  `after.targets` (new target) and before `write` (delete). `guard.retire()`
  runs before `forget_settings_file_locked`.

**Two orderings** make P hold at every instant, crashes included:

1. A pin's owner is written before the pin (Trust path: `write`, then
   `trust_host_key`).
2. A name's pins are forgotten before its last owner goes (`forget`, then
   `write`).

A crash between steps can leave a saved host without pins. It then fails
closed as untrusted. It never leaves a pin without an owner.

**Bump order.** bump (1) → forget… → write → publish → [trust] → bump (2). A
dial snapshots its revisions before it reads pins or the table
(`core/dial.rs:20-22`), so a dial whose snapshot precedes bump (2) is never
bound, and a dial whose snapshot follows it reads the new table and pins.
`relevant` keeps today's behaviour where no dial changes: a name-only save does
not bump; deleting a host whose pin another host keeps does not bump; Trust
always bumps.

**Failure outcomes.**

| Failure | State left | Outcome |
|---|---|---|
| a forget fails | stops before the hosts file is written; owners unchanged; some pins may be gone | fail closed; bump (2) runs |
| the hosts-file write fails after forgets | old owners, fewer pins | fail closed; bump (2) runs |
| `set_routes` refuses | empty published table; `route_table_refused` | every saved-host dial refuses |
| `trust_host_key` fails after the write | the host saved without pins under its name | the sheet shows the error; Scan again reads `New` |

**Trust-path checks.** `save_and_trust` refuses before any write:

- `Error::PinNameMismatch` ("The SSH options changed after the scan. Scan
  again.") when `key.pin_name() != routes::pin_name(&after, target)`.
- `Error::Route(RouteError::KeyShared { target, jump })` ("{jump} answered with
  its own key for {target}.") when an offered key is pinned for a jump in the
  pending route (F-5).
- `Error::ChangedMeanwhile` ("The host changed while signing in. Scan again.")
  on a baseline mismatch (F-4).

**Two owners.** A name with two owners is kept until the last owner changes
away or is deleted. Examples: two users on one host (`a@mac`, `b@mac`, today's
rule); `sh1@work-pro.home.local` and `sh1@100.126.36.47` with alias
`work-pro.home.local`. The Delete sheet says "The key stays pinned: also used
by {targets}". An Edit that moves away from a shared name says "The old key
stays pinned for {targets}". A changed key on a shared name fails closed for
every owner and is resolved by deleting every owner.

**Edit that changes the Host field.** Saving a target string that is not saved
adds a new host and keeps the one the sheet opened for. The old host keeps its
pin name, and `orphaned` runs for the new target only.

**Single writer.** No yebisu code outside `hosts/commit.rs` calls
`trust_host_key`, `forget_host_key`, `KnownHosts::trust`, `::forget` or
`::forget_if_matches`. `changed_host_key` is not called at all.
`Store::fingerprints` is called only in `hosts.rs` and the Load arm of
`setup.rs`.

**Source fences** (`scripts/tests/test_p15_wiring.py`, F-1). Each check fails
when its call is removed or moved behind the step it fences. V1 and M1 move
them with the code:

| Fence | Today | After |
|---|---|---|
| Trust revision | `setup.rs` `Job::Trust`: bump < `trust_host_key` < bump < propagate | M1: `hosts/commit.rs`: bump (1) < `write` < `trust_host_key` < bump (2) < propagate |
| Delete revision | `hosts/delete.rs`: bump < `.forget(&parsed)` < bump < propagate | V1: re-anchored on `.forget(&parsed.pin_name())`. M1: `hosts/commit.rs`: bump (1) < `forget_if_matches` < `write` < `routes::publish` < bump (2) |
| Dial order | `core/dial.rs`: `owner.revisions()` < `.pins(host)` < `DeviceKey::load_or_create` < `owner.retain(` | M1: `owner.revisions()` < `resolve(` < `DeviceKey::load_or_create` < `owner.retain(` |
| Settings-file retirement | `hosts/delete.rs`: `guard.retire()` < `forget_settings_file_locked` < `self.write(&hosts)`; `hosts.rs`: `forget_settings_file_locked` < `hosts.targets.push` | M1: the same order in `hosts/commit.rs`, for a new target and for Delete |
| Load publication (F-7) | none | M1: `Job::Load` holds the guard from `load_hosts` to `routes::publish` |

Positive control for every moved check: it fails when its call is removed.

Proof: YT-5a to YT-5m, NC-1 to NC-3, YT-8, the moved fences.

### C1.4 Storage

`yebisu-hosts.json` stays `"version": 1` and gains one top-level key:

```json
{"version":1,
 "targets":["sh1@pro-dev.home.local","alex@box.home.local","sh1@100.126.36.47"],
 "selected":"alex@box.home.local",
 "names":{"sh1@pro-dev.home.local":"pro-dev"},
 "ssh_options":{
   "alex@box.home.local":{"jumps":["sh1@pro-dev.home.local"]},
   "sh1@100.126.36.47":{"host_key_alias":"work-pro.home.local"}}}
```

`SavedHosts` gains `ssh_options: BTreeMap<String, SshOptions>`. An absent key
means no options.

**Decode** (strict, fail closed). Any failure refuses the whole file, as an
invalid target does (`hosts.rs:198-205`):

- every key of `ssh_options` is a saved target;
- each entry is an object with only `jumps` (an array of 1-3 strings) and
  `host_key_alias` (a string), each optional;
- an unknown key inside an entry refuses the file;
- every alias passes `PinName::alias`;
- `routes::validate` passes.

Unknown top-level keys stay ignored, as today.

**Write.**

- Only `Store::commit` writes the file (plus the legacy-target cleanup in
  delete), under `settings_file_guard`.
- `ssh_options` holds only targets with non-empty options, in sorted order.
  The key is omitted when no target has options.
- `save_host(.., options: None, ..)` keeps the stored options.
  `Some(&SshOptions::default())` clears them.
- `save_with_name` stays as a wrapper (`save_host(.., None, None)`), so
  existing callers and tests compile unchanged.

**Migration.** None. `hosts/fixtures/hosts-v1-origin-main.json` loads
unchanged.

**Delete.**

- Deleting a host named in any stored `jumps` is refused: "{target} is a jump
  for {targets}. Remove it from their SSH options first."
- Deleting removes the host's `ssh_options` entry.
- Pins: the orphans of its old pin name and its own name (C1.3).

**Not the Keychain.** Options live in the container file. The Keychain holds
only the device key (`AGENTS.md:16`).

**Downgrade** (F-6, F-11).

| From → to | What happens |
|---|---|
| this build → a build before M1 | The old build reads four keys (`hosts.rs:182-225`) and ignores `ssh_options`. It dials a routed host directly, still pin-checked (on a LAN usually unreachable). For an aliased host it looks under the own name, finds no pins (P forgot them) and fails as untrusted. Its next save drops `ssh_options`. The alias pins then have no owner (F-6) |
| a build before M1 → this build again | The alias pins are unowned. An Add of the alias name meets `Changed` with no owner to delete, until a commit touches that name. No sweep runs at Load in v1 (controller F-6) |
| a later build → this build | A later build may write an entry key this build does not know. The strict decode then refuses the whole hosts file: nothing loads or saves until the app is upgraded again (F-11). This is deliberate: a later build's security option is never dropped silently |

Unowned pins therefore have two sources: a pre-M1 Trust whose save failed
after the pin write (`setup.rs:150-155`), and the downgrade above. Follow-up,
not v1: add `KnownHosts::pinned_names()` in the fork and a Load-time diagnostic
code `pins_unowned` that covers both sources, then decide with the owner on a
one-time sweep. First step: count such names on the owner's iPad through the
diagnostic.

Bumping to `"version": 2` was rejected: old builds would refuse every saved
host.

Proof: YT-4.

### C1.5 Jump lines

```rust
// hosts/jump_lines.rs
pub(crate) fn next_hops(saved: &SavedHosts) -> BTreeMap<String, PermitSet>; // jump target → its set
```

- For every saved host H with `chain(H) = [j1, …, jn]`: add
  `PermitOpen::to(j_{i+1})` to `j_i`'s set for i < n, and `PermitOpen::to(H)`
  to `j_n`'s set.
- Each jump's set is the union over all routes through it, as a `BTreeSet`.
  The same routes always give a byte-identical line. At most 31 entries.
- The sheet computes lines from the saved hosts plus the pending route. The
  app cannot read what is installed on a jump.
- Example: box via pro-dev2 via pro-dev. pro-dev gets
  `permitopen="pro-dev2.home.local:22"`; pro-dev2 gets
  `permitopen="box.home.local:22"`.

**Copy buttons** (U1), per jump in route order:

| Button | Line |
|---|---|
| Copy | `jump_line(&set)` |
| Copy with Forward port… | `jump_line(&set.with_localhost_any())`; label: "also opens every local port of {jump}" |

**Shown notes** (U1):

| When | Text |
|---|---|
| under every jump line | "This line also lets this iPad run commands on {jump}, as the line you installed for Herdr does." |
| each jump row | "Line for {jump} — forwards to {next list}" |
| `jump_line` returns `TooLong` | "The line for {jump} is too long for sshd (over 8 KB). Route fewer hosts through {jump}." |
| a save adds an entry to a jump's set | "Install the new line on {jump}", then the line |
| a save only removes entries | "{jump}'s line can drop {entry}" |
| before saving a first jump of other routes | "Also changes how {targets} are reached" |
| Edit host of a jump host | its current jump line, always |

Proof: YT-6, FT-14.

### C1.6 Messages and diagnostic codes

U1 builds each text from the typed failure and the route's hop targets. It
never uses server text or a display name. `{jump}` and `{next}` are the hop's
saved `user@host[:port]`.

| Failure | Text |
|---|---|
| jump, `Session(HostKeyUnknown)` | "{jump} has no trusted host key on this iPad. Open {jump} in Hosts and trust its key." |
| jump, `Session(HostKeyChanged)` | "{jump}'s host key changed. Nothing was sent past {jump}." |
| jump, `Session(Auth)` | "{jump} refused this iPad's key." |
| jump, `Session(Unreachable)` | "{jump} is unreachable{from}." ({from} is empty for leg 0, else " from {previous}") |
| jump, `Session(Timeout)` | "{jump} did not answer in time{from}." |
| jump, `Prohibited` | "{jump} does not allow forwarding for this iPad. Install the line for {jump} shown under SSH options." |
| jump, `NextUnreachable` | "{jump} could not reach {next} ({host}:{port})." |
| jump, `ChannelRefused` | "{jump} refused the connection to {next}." |
| jump, `ChannelTimeout` | "{jump} did not open the connection to {next} in time." |
| `RouteUnknown` | "This host's route is not loaded. Close and reopen Hosts." |
| `RouteKeyShared { leg }` (F-5) | "{jump} has the same host key as {target}. This route is refused." [推測: wording] |
| `RouteError::KeyShared` at Trust (F-5) | "{jump} answered with its own key for {target}." |
| `ChangedMeanwhile` (F-4) | "The host changed while signing in. Scan again." |
| `PinNameMismatch` | "The SSH options changed after the scan. Scan again." |
| destination, any | today's text, followed by " (through {last jump})" |

The Hosts sheet and the sidebar status show the same text.

Diagnostic codes are static `&'static str` values passed to
`diagnostics::record` (`diagnostics.rs:155-157`). M1 adds each to `CODES`
(`diagnostics.rs:24`); an unlisted code is dropped:

- `pins_forgotten_unowned`
- `route_jump_auth`
- `route_jump_channel`
- `route_jump_host_key`
- `route_jump_next_unreachable`
- `route_jump_prohibited`
- `route_jump_unreachable`
- `route_key_shared` (F-5)
- `route_options_invalid`
- `route_table_refused`
- `route_unknown`

No code carries a host, user, port, alias or line.

Proof: YT-10.

### C1.7 Call sites and job data flow

**Publication points.**

- `Job::Load` takes `settings_file_guard::lock()`, reads the hosts file, and
  publishes `routes::table(hosts)` before it drops the guard and before it
  replies. `loaded` gates startup dials (`setup.rs:202-206`,
  `launch_restore.rs:195-200`), so no startup dial precedes the publish.
- On **any** Load error (decode, IO, `SettingsFileGuard`, `table`), Load
  publishes an empty table (F-7). Every saved-host dial then refuses.
- Every `Store::commit` publishes after its write and before bump (2).
- `Reply::Hosts` goes through `set_hosts` (`setup.rs:218-228` changes), which
  also stores the saved options for the sheet.

**Job signatures.**

```rust
Job::Scan(String, Pending)
Job::Trust(String, NewHostKey, Option<String>, Pending)
Job::Authenticate(String, Option<String>, Pending)
Reply::Scanned(String, SshOptions, HostKeyScan, String)
Reply::Mismatch { target: String, options: SshOptions, expected: String, seen: String }
```

**The Scan arm (B3, F-9).**

```
execute(Job::Scan(target, pending)):
	saved   = store()?.load_hosts()?             // jumps, their pin names and chains only
	options = match pending { Typed(o) => o, Saved => saved.options_of(&target) or default }
	routes::validate(&routes::pending_after(&saved, &target, &options))?   // F-9, before any scan
	spec    = routes::spec(&saved, &target, &options)?
	reply   = setup::scan_reply(target, options, spec, ssh::scan_host_key_routed)
scan_reply (cfg(any(target_os = "ios", test)); no Store; ONE scanner call):
	RoutedScan::New(key)                    → Reply::Scanned(target, options, HostKeyScan::New(key), join(key.fingerprints))
	RoutedScan::Trusted { pinned }          → Reply::Scanned(target, options, HostKeyScan::Trusted, join(pinned))
	RoutedScan::Changed { pinned, offered } → Reply::Mismatch { target, options, expected: join(pinned), seen: join(offered) }
	RoutedScan::Refused(f)                  → Reply::Scanned(target, options, HostKeyScan::Refused(f), "")
	Err(ssh::Error::Jump { leg, failure })  → Err(Error::Route { text: C1.6 text with spec.jumps()[leg] })
```

- `setup.rs:124` (`changed_host_key`) and `setup.rs:139`
  (`store()?.fingerprints(&target)`) are removed. `scan_reply` has no `Store`,
  so it cannot read pins under any other name.
- A `validate` refusal of the would-be `after` returns the C1.2 error before
  any scan, so no signing happens at the jumps for options the commit would
  refuse.

**Baseline (F-4).** The Trust and Authenticate arms read
`Baseline::of(store.load_hosts()?, &target)` as their first step, before any
network call. They pass it to `save_and_trust` or `save_host`. A job that the
sheet abandoned (sheet closed, scan cancelled) keeps running, and its commit is
then refused with `ChangedMeanwhile` if the target changed meanwhile. The
reply is dropped as today.

**Save rules (N11, F-4).**

| Arm | Pending | Save |
|---|---|---|
| Trust, Add or Edit | `Typed(o)` | `save_and_trust(&target, name, &o, &key, &baseline)` |
| Trust | `Saved` | `save_and_trust(&target, name, &saved_options, &key, &baseline)` |
| Authenticate | `Typed(o)` | `save_host(&target, name, Some(&o), Some(&baseline))`, only after sign-in. A failure keeps the old options |
| Authenticate | `Saved` | `save_host(&target, name, None, Some(&baseline))`: the stored options are kept (F-4 option B) |
| Delete | n/a | `store.delete(&target, layouts)`, through commit |

Trust saves the options in Add and in Edit: a pin needs its saved owner first.
The Trust reply's fingerprints are read with
`store.fingerprints_named(key.pin_name())`.

**Call-site table.**

| Call site (c3124af) | With routes |
|---|---|
| `setup.rs:103-117` Load | the same reads; `Store::fingerprints` resolves the saved pin name; `routes::publish` under the guard before replying |
| `setup.rs:121-143` Scan | the flow above: one `scan_host_key_routed(&spec)` with the pending spec |
| `setup.rs:144-160` Trust | `save_and_trust` (C1.3) and `fingerprints_named(key.pin_name())` |
| `setup.rs:161-177` Authenticate | gate on `scan_host_key_routed(&spec)` = `Trusted`; `probe_host_routed("default", &spec)`; save per the table above |
| `setup.rs:178-181` Delete | `store.delete`, through commit |
| `terminal_view.rs:203-213` Herdr 1 | the connect-time check below, then `connect` through the SDK table. U1 maps `ssh::Error::{Jump, RouteUnknown, RouteKeyShared}` of the connect to C1.6 text here |
| `core.rs:902-918` | the connect-time check below, then `core/dial.rs` |
| `shell/hosts_sheet/connect_scan.rs` connect-time check (fix after M1) | `check(target)`: `store()?.load_hosts()?`; a target whose saved `chain` is empty and that has no `host_key_alias` (no options, or not saved) gets `scan_host_key(target)` and `authentication_gate` as before; one with jumps or an alias gets ONE `scan_host_key_routed(&routes::spec(&saved, target, &saved.options_of(target)))` and is never scanned directly (an alias alone: a spec with no jumps, checked under the alias where Add host pinned the key). A scan failure has the C1.6 text from the saved `chain`. `Trusted` passes; `New`, `Changed` and `Refused(HostKey)` are `UntrustedHost`; any other `Refused(f)` is `Error::Ssh(through(f, chain))`, not a key failure. A saved route that no longer holds is `Error::Route` before any scan. Each connect still checks the pins again when it dials |
| `core/dial.rs:18-55` | revisions first (unchanged), then `sheprd_client::ssh::resolve(host)` and `herdr_ssh::exec_via(&r.route, &r.target, &key, &r.pins, command)`. `Retained` holds the `Resolved` |
| `host_settings/collector.rs:48-54`, `authority.rs:20-51` | `exec_via` with the retained `Resolved`; the `service.rs:243` total gains `JUMP_ALLOWANCE × jumps` |
| `core.rs:829-832`, `:860-863`; `core/discovery.rs:44-50`; `core/vacate.rs:135`; `shell/herdr2_frame/names.rs:82`; `actions/herdr_keys/host.rs:334`; `shell/herdr2_frame/new_space.rs:225-226`; `forwards/scan.rs:91` | no change (the SDK table; the allowance is applied inside the SDK) |
| `forwards/worker.rs:84-93` | `SshConnector::trusted`: the connect-time check above; `forward_connect` through the SDK table. `Reason::from_gate` keeps `UntrustedHost` → `Untrusted` and any other error → `ConnectTimeout` |
| `hosts.rs:122-138` `pins`, `fingerprints` | V1: `&target.pin_name()`. M1: under `routes::pin_name(&saved, target)`; plus `fingerprints_named` |
| `hosts/delete.rs:26-60` | jump-reference refusal, then commit (C1.3, C1.4) |
| `setup.rs:276-277` comment | "forgotten with its saved host, or when a write leaves its pin name without a saved owner (`hosts/commit.rs`)" |

Proof: YT-7, YT-7b, YT-8, YT-9a to YT-9f, YT-5l, YT-12a to YT-12d and the
YT-12 fence.

### C1.8 `qa.state` fields (U1)

| Field | Values |
|---|---|
| `options` | `ok`, or `error:<code>` with a code from C1.1 |
| `jumps` | the number of jumps in the resolved chain, `0` to `3` |
| `alias` | `set`, `none` |
| `step` | `address`, `trust`, `sign-in` |
| `compared` | `true`, `false` |

QA ids (U1): `qa.hosts.options-field`, `qa.hosts.options-summary`,
`qa.hosts.jump-line.<n>`, `qa.hosts.compared`.

Sheet rules the fields observe:

- The summary updates on every keystroke from `parse` and `routes::spec`, with
  no I/O. It shows the resolved chain as saved targets and "key checked as
  {pin name}".
- Editing options clears the scan. A scan reply is bound to (target, canonical
  options); a stale one is dropped.
- A routed first contact keeps Trust disabled until `compared` is `true`
  ("I compared this fingerprint on {target} itself"). A direct first contact
  does not need it.
- The Hosts list row is `name · user@host[:port] · via {hop} → {hop}`, hops as
  saved targets. The alias is not shown in the row.
- While a setup job runs (Scan, Trust, Sign in, Delete), no field of the Hosts
  or Add host sheet holds the window focus. The frame that first draws the
  job blurs the focused field, and the next frame blurs a field that gets the
  focus while the job runs (`shell/hosts_sheet/job_focus.rs`). The reply
  gives no focus back. The keyboard stays down after Scan until the user taps
  a field. Before this rule, the field kept the focus and took text again at
  the reply. herdr-uikit resigned its text view when the job started and took
  it back at the reply, and an iPad crashed inside UIKit while it took the
  view back (build 55 of main 25e045d, 2026-12-18). The UIKit cause is not
  confirmed on a device.

Proof: YT-9e, YT-11, YT-13.

## Optional jump hardening

The jump line cannot close `-R` or Unix-socket forwarding for a key holder
(C2.6). If either must be closed on a jump, set it in that jump's
`sshd_config`:

```
Match User <jump user>
	PermitListen none
	AllowStreamLocalForwarding local
```

This is optional and outside the app. It does not stop a key holder from
running commands on the jump.

## Not in v1

- **Fork TODO, russh rekey.** russh 0.65 does not call `check_server_key` on
  rekey. The rekey branch (`client/mod.rs:2043-2061`) installs new keys
  without a host-key check; the initial key exchange calls it
  (`:2063-2078`) [推測 from a grep of `client/kex.rs`]. A pinned host could
  present another host key it holds at rekey. A jump cannot reach this path:
  leg i+1 is encrypted end to end. First step: a fork test that rekeys a
  private sshd with a second host key and observes whether the session
  continues. F1's PR body repeats this TODO.
- A forced-command jump-only line (v2, with a jump-only host kind).
- `HostKeyAlias` with a port (`[box]:2222`).
- A Load-time sweep of unowned pins (C1.4 "Downgrade").

## Evidence for the design (F-10)

- The plan's own model (`115ec3fef34445cf/scratch/model_plan3.py`) is a wording
  check. It reduces options to an alias and has no jumps, crash, concurrency
  or bump order.
- The design-level evidence is the second review's independent model
  `bedabf1c912c4260/repro/review2_model.py` (55/55): crash injection at 28
  points, 210 dial interleavings, NC-3, Edit to a new target, and the F-4, F-5
  and F-6 attacks.
- Neither model proves the Rust code. YT-5, YT-9 and FT-24 with their negative
  controls do.

## Test ids

Fork tests run in fork CI (`herdr-ssh.yml`, private OpenSSH on ubuntu-24.04,
and `sheprd-client-ssh.yml`). yebisu tests run in CI `check-linux` (`just check`,
`just test`), `check-ios` (`just lint-ios`), main's `check-mac-tests` (`just test`) and `simulator-smoke`. The full row text of
FT-1 to FT-24 and YT-1 to YT-11 is in plan-3 §5.4. Ids marked "new" were added
for the second review's changes.

| Id | PR | Proves |
|---|---|---|
| FT-1 | F1 | `Route::through` and `Leg::pinned` refusals; no TCP for an unpinned jump (mutant `ConnectBeforePinCheck`) |
| FT-2 | F1 | `exec_via` through one jump, stdout byte-exact, remote exit status |
| FT-3 | F1 | a wrong pin at a jump or the destination: no user name and no signature sent |
| FT-4 | F1 | `Prohibited` and `NextUnreachable` attribution |
| FT-5 | F1 | two jumps, one "Accepted publickey" per leg as that leg's user |
| FT-6 | F1 | `scan_via` New, Trusted, Changed through a jump |
| FT-7 | F1 | `Forward::connect_via` |
| FT-8 | F1 | teardown order and the three mutants (C2.5) |
| FT-9 | F1 | middle-leg drop reported at the jump |
| FT-10 | F1 | jump legs open no session |
| FT-11 | F1 | no leg's user or host in logs |
| FT-12 | F1 | backpressure |
| FT-13 | F1 | `PinName::alias` grammar; alias and target-name pins independent |
| FT-14, FT-14b | F1 | `jump_line` exact strings, one line, `TooLong`; the longest line authenticates (L3) |
| FT-15 | F1 | IPv6 brackets in `permitopen` (L3) |
| FT-16 | F1 | each request type against the jump line (L1) |
| FT-17 | F1 | first-match line order (L2) |
| FT-20 | F2 | `set_routes` refuses, never truncates; `RouteSpec::new` invariants |
| FT-21 | F2 | `resolve` reads pins under the spec's names; table states |
| FT-22 | F1, then every fork PR | the `sheprd-client-ssh.yml` steps of C2.10 pass |
| FT-23 | F2 | `TunnelExit::Jump` → `ssh::Error::Jump` |
| FT-24 | F2 | routed scan core: one scanner call, pins under `spec.pin_name`, `NewHostKey::pin_name` |
| FT-25 (new, F-5) | F2 | `resolve`, `scan_host_key_routed` and `probe_host_routed` refuse a spec whose destination pins share a key with a jump's pins (`RouteKeyShared`). NC: remove the check and the row fails |
| YT-1, YT-1b, YT-2 | M1 | grammar rows, B2 rows, names independence, `render` round trip |
| YT-3 | M1 | `chain` and `validate`, invariants 1-5 by name |
| YT-3b (new, F-5) | M1 | `validate_keys`: a destination pin name that holds a jump's key is refused, naming the host. NC: drop the key check |
| YT-4 | M1 | storage decode, write and the frozen pre-M1 decoder |
| YT-5a to YT-5k | M1 | pin ownership rows of plan-3 §5.4, with NC-1 to NC-3 |
| YT-5l (new, F-4) | M1 | an orphaned Authenticate or Trust that ends after an Edit plus Trust is refused with `ChangedMeanwhile`; the Edit and its pins are kept. NC: the commit without the baseline check reverts the Edit |
| YT-5m (new, F-5) | M1 | `save_and_trust` with an offered key pinned for a jump of the pending route is refused; nothing written |
| YT-6 | M1 | `next_hops` |
| YT-7 | M1 | publication points; rule parity with the SDK |
| YT-7b (new, F-7) | M1 | a Load IO error publishes an empty table; `Job::Load` holds the guard from `load_hosts` to `routes::publish` (source fence) |
| YT-8 | M1 | `dial` retains the `Resolved`; the collector uses it |
| YT-9a to YT-9e | M1, U1 | Scan arm through pending options and the sheet flow |
| YT-9f (new, F-9) | M1 | a pending option that breaks another host's invariants is refused before the scanner is called. NC: scan first |
| YT-10 | M1, U1 | messages: every row of C1.6, no display name, no server text |
| YT-11 | U1 | Simulator XCUITest by QA id and `qa.state` |
| YT-12a (new, fix) | after M1 | the connect-time check of a host with jumps makes one `scan_host_key_routed` with the saved jump and pin name (an alias too) and no direct scan; a host with an alias and no jump makes one with no jumps under the alias. NC: `ConnectScanDirect` scans each directly and the rows fail |
| YT-12b (new, fix) | after M1 | a jump failure of that check has its C1.6 text; an unreached destination names the last jump (an alias host with no jump: its own failure text) and is not "Host key mismatch"; `New`, `Changed` and `Refused(HostKey)` are. NC: `ConnectRefusalAsKey` reads every refusal as a key and the row fails |
| YT-12c, YT-12d (new, fix) | after M1 | a host without jumps and without an alias, or not saved, keeps one direct scan and today's gate; a saved route that no longer holds is refused before any scan |
| YT-12 fence (new, fix) | after M1 | `scripts/tests/test_connect_scan_wiring.py`: the three connect sites go through `connect_scan::check`, and no other source calls `scan_host_key(` (NC: a site that scans on its own fails) |
| YT-13a to YT-13e (new, fix) | after M1 | `shell/hosts_sheet_tests/job_focus.rs`: with the host and `-J` typed, Scan from the SSH options field or the Host field leaves no field taking text while the job runs and after its reply; a field focused while the job runs loses the focus; a tap after the reply takes a field again; Trust and Sign in release the focus as Scan does. NC: `JobKeepsFocus` leaves the focus on the field and the 13a and 13b rows fail, the field taking text again at the reply |
| fences | V1, M1 | `scripts/tests/test_p15_wiring.py` checks of C1.3 "Source fences" |

Live probes L1 to L6 (plan-3 §5.5) use the line the app's code path produces.

## Sources

- Plan: `/home/shin1ohno/.local/state/chief-of-staff/115ec3fef34445cf/plan-3.md`
  (revision 3; §3 design, §4 security, §5 build).
- Second adversarial review:
  `/home/shin1ohno/.local/state/chief-of-staff/bedabf1c912c4260/review-2.md`,
  §7 "Plan changes that clear each finding" (binding over the plan).
- Owner decisions: `/home/shin1ohno/.local/state/chief-of-staff/host-via-2026-12-10/owner-decisions-1.json`,
  `owner-decisions-2.json` in the same directory.
- Controller decisions: `controller-decisions-1.json` and
  `controller-decisions-2.json` in the same directory.
- Code read at yebisu `c3124af` and fork `1e7dbcc` (yebisu `Cargo.toml:15-22`).
