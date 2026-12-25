# Terminal scrollback (Herdr 2)

How much terminal history the iPad keeps and asks for, why, and what the real-device
check must show before the policy ships. The policy lives in
`crates/yebisu/src/core/history.rs`; nothing here is a setting and nothing is persisted.

## Policy

| Name | Value | Meaning |
| --- | --- | --- |
| `CORE_SCROLLBACK_LINES` | 50,000 | Rows of history each attached terminal keeps in its local emulator (was 10,000). |
| `CORE_ATTACH_HISTORY_LINES` | 10,000 | Rows of server history requested on every attach: tab return, reconnect, first attach (was 0, no replay). |

Both are **physical rows** (a wrapped line is several rows). One factory,
`core::history::backend`, builds the backend for production (`core::connect`) and for the
private peer (`core_mock`), so the Simulator and the host tests send the same wire request
as the iPad.

The fork (`sheprd-core-client`, pinned in `Cargo.toml`) bounds both again and no cap is
raised here:

- local history: at most 100,000 rows and 10,000,000 cells, so
  `effective_local = min(50,000, 100,000, 10,000,000 / width)`;
- a replay: at most 10,000 rows and 2,000,000 cells, so
  `replay_rows = min(requested, effective_local, 10,000, 2,000,000 / width)`, and `0` is no
  replay. A wider terminal therefore asks for fewer rows.

| Width (columns) | Local rows kept | Rows asked on attach |
| --- | --- | --- |
| 80 | 50,000 | 10,000 |
| 120 | 50,000 | 10,000 |
| 200 | 50,000 | 10,000 |
| 201 | 49,751 | 9,950 |
| 400 | 25,000 | 5,000 |
| 4,096 | 2,441 | 488 |

An observer clamps by the wider of its own view and the terminal's reported width, and
never types or resizes.

## What the user gets

- While attached, a terminal's history grows to the local cap; older rows are dropped. At 200
  columns the 10,000,000-cell cap equals 50,000 rows; raising `CORE_SCROLLBACK_LINES` adds
  nothing at that width or wider.
- A tab return or reconnect attaches a **new** emulator and replays **up to** the requested
  rows the server still holds, then the screen. It does not recreate rows the server dropped
  (a server with a 5 MiB history budget holds roughly 3,260 rows at 200 columns) and it does
  not bring back the rows beyond the newest 10,000. So 50,000 local rows are reachable only
  while the terminal stays attached; after a return the user has the replayed tail plus
  whatever arrives next.
- Only the main screen has history. The alternate screen (an editor, a pager) has none.
- Attaches cover every pane of the active tab, including panes a narrow layout hides, so
  memory and transfer scale with attached panes, not painted ones.

## Truncation, oversized replay and fallback

The server (herdr-core 0.1.13) holds a first paint in a 4 MiB pending-output queue and
drops a larger one **without error**: the attach succeeds and no bytes follow. The fork
handles it on its worker thread: when a positive-history attach delivers no byte for **5 s**
it detaches that channel and attaches the same terminal, role and size once with history 0;
if that attach also delivers nothing for 5 s the terminal ends with `FirstPaintTimeout`.
A terminal that answered with its first bytes, a close or an error never retries.

Limits that stay:

- The fallback restores the **live screen**, not the oversized history; that history is
  lost to this attach.
- Live output arriving after a dropped paint cannot be told apart from that paint on this
  protocol, so an idle terminal is the only case the retry detects.
- A heavily styled or hyperlinked history can exceed 4 MiB at 10,000 rows (a synthetic
  3-bytes-per-cell terminal at 200 columns is about 6 MB). Replay of arbitrary content is
  not promised. A stronger guarantee needs a herdr-core change, which is out of scope.

## Cost estimates

All figures are `[推測]` static models, not measurements. The check below replaces them.

- iPad grid, per attached terminal: `rows × (24 × width + 32)` bytes. A full 50,000 rows is
  about 138.9 MiB at 120 columns and 230.4 MiB at 200; four panes at 200 columns are about
  921.6 MiB before spare rows (up to ~1,000 per terminal), extras and rendering. A freshly
  replayed 10,000 rows is about 46.1 MiB at 200 columns (four panes: 184.3 MiB). The replay
  fills part of the same grid; it is not a second one.
- Transfer per attach: about `(width + 2) × rows` bytes of plain text, 2.0 MB at 200
  columns, 8.1 MB for four panes; 20 returns of that tab are about 161.6 MB.
- Server (set up separately): Herdr 1 `scrollback_limit_bytes = 52428800`, Herdr 2
  `history_mb = 50.0` on pro-dev. A paint of P bytes costs the server about 2P transiently.

## Ship gate: real iPad

Simulator and host tests prove retention and the wire request, not device memory, jetsam or
the hardware keyboard. Before delivery, on the owner's iPad:

The `ipad-history` owner install step is implemented. The coordinator is under construction
and currently refuses to run; no device result has been collected. For an existing owned run directory, inspect status with
`python3 -I -B scripts/ios/history-device.py status --run-dir target/history-runs/<run-id>`.
Status reports the missing or uncalibrated Activity Monitor, process-list, systemCrashLogs inventory and report samples. The controller
must allocate the disposable host/core session, confirm its effective `history_mb = 50.0`,
assign the mini build and M5 slots, select the device identifiers and provide the literal host
and device execution prefixes plus the explicit `device_machine`. It also supplies the host's
owner-only runtime and state directories, exact allocated socket, protected-session list and
the allocated core's observed ID, PID and holder ID; an absent socket or changed core boot
invalidates the run. The main recorder's allocation includes a limit from 1 to 7,200 seconds
and a post-gate reserve from 600 to 7,200 seconds. The owned fixture lifetime is the recorder
limit plus that reserve plus 60 seconds, capped at 14,400 seconds. The allocation also includes
literal run/read/status/remove prefixes. It exits naturally at that limit; a live recorder
at the limit plus 60 seconds is left for the controller to inspect. If the actual Activity
Monitor export has no physical-footprint column, the controller chooses the supported metric
before the run. A real calibration sample of each kind is required; synthetic fixtures do not
calibrate a physical parser.

When the helper is ready, the owner uses `just ipad-history <run-id>` on the allocated mini,
then follows the status prompts. The owner connects to the allocated target once, waits during
fill, then performs exactly 20 away/back pairs (40 tab selections), waiting for each measured
completion. Additional physical QA comprises one disconnect/reconnect cycle, touch scrolling
and Jump to bottom, one extra away/back pair for an actual live editor, one Japanese
composition/commit and a hardware-keyboard input sequence, plus confirmation of interaction
feel and candidate/cursor alignment. After the primary gate the helper prepares the other five
matrix cases: one, two and four panes at 120 columns and one and two panes at 200 columns.
For each fresh case, after its trace and pre-attach baseline are ready, the owner taps the exact
allocated host once in the Hosts list: **five additional host taps** in total. QA launch seeds the
allocated session in memory; the helper does not connect by itself.
The primary four-pane, 200-column case is the sixth. Only after the primary trace, process
inspection and crash-report collection are complete may the helper end its own verified app
process and launch a fresh run for the next case. If the process exit cannot be verified,
the remaining cases stay unrun; the helper does not force termination or retry. Each case has
its own run and case identity, and none is a physical result until its evidence is collected.
The helper records the measurements,
markers and reports; the owner does not enter metrics by hand.

For physical confirmations, the controller watches the allocated owner-only host run directory.
After the primary gate, the helper writes `qa-<kind>-request.json` and a sealed binding for each
kind `scroll`, `editor` or `input`. The request carries the run ID, gate receipt SHA-256, a unique
nonce and the exact yes/no questions. The controller asks those questions through its own interface,
then atomically creates (mode 0600, without replacing an existing file) `qa-<kind>-response.json`:
`version: 1`, the same `run_id`, `kind` and `nonce`, `source: "controller"`, an `answers` object
with exactly the request's question keys and boolean values, the absolute `decision_path`, its
lowercase `decision_sha256`, and the host-clock `answered_ns`. The helper retains that reference
without reading the controller's state directory. A stale, changed, duplicate, malformed or late
response leaves the item incomplete; a `false` answer records failure and is not retried. The helper
keeps its request-seal identity in the active process; interruption requires inspection rather than
silently resuming or issuing another question. While waiting it checks that the same app and fixture
remain live and foregrounded. No measurement or metric is requested from the owner.

The editor check joins the owned editor's captured alternate-screen entry, the returned pane's
nonblank zero-history observation and the owner's physical confirmation. The emulator's own
alternate-screen mode after reattachment is **unverified**: the pinned revision does not expose
it. The owner decides whether that unverified element is acceptable; the helper never marks it
as a pass.

The intended run retains the same-emulator census and independently emitted fixture markers,
the raw app/host receipts, process and crash inventories, build/install identity and a single
continuous trace. Its fixed windows are three seconds before attaching, after full fill and
after each completed replay; the maximum target-PID sample in each window is used, and the
whole trace supplies a sampled peak with its measured cadence. Transfer bytes mean inbound
terminal DATA payload for the target attachment channels, excluding the initial live fill,
parking pane, RPCs and outbound typing; framed/control traffic is kept separately. A missing
receipt, uncalibrated parser, dropped observation or incomplete process/crash collection is
unverified, never a zero-crash result.

Capture facilities probed on the build Mac (Xcode 27.2): `xcrun xctrace record --device
<name|UDID> --template 'Activity Monitor' --attach <pid|name> --time-limit <t> --output
<file>.trace` records per-process memory on the device (`Allocations` and `Leaks` templates
exist too); `xcrun xctrace export <file>.trace --xpath <expr>` exports the table;
`xcrun devicectl device info processes --device <name|UDID>` lists the app's pid. The exact table and column
that hold the chosen metric are confirmed on the first real capture and written into the
bundle's `memory.metric`. The arm64 `Cell` and `Row` sizes (models above: 24 and 32 bytes)
are read on the device and recorded too; if they differ, recompute the table above before
approving.

The helper will assemble the evidence into a JSON bundle and save the unchanged validator's
output. For independent inspection, the same validator is:

```
python3 scripts/ios/history-check.py bundle.json --app-sha <build git sha> [--fork-sha <sha>]
```

`--fork-sha` defaults to the revision `Cargo.toml` pins. The validator exits 1 and names the
first failure unless every field below is present and the gate is met.

```
{
  "schema": 2,
  "device":   {"kind": "physical", "name": "", "model": "", "os": ""},
  "app":      {"bundle_id": "com.shin1ohno.yebisu", "git_sha": "<40 hex>"},
  "fork":     {"revision": "<40 hex>"},
  "host":     {"name": "", "history_mb": 50.0},
  "scenario": {"panes": 4, "columns": 200, "filled_rows": 50000},
  "fill":     {"connection_kept": true, "memory_bytes": 0,
               "panes": [{"terminal": "", "columns": 200, "history_rows": 50000,
                          "oldest_expected": "", "oldest_seen": "",
                          "newest_expected": "", "newest_seen": "",
                          "contiguous": true, "duplicates": 0}]},
  "memory":   {"metric": "", "tool": "", "arm64_cell_bytes": 0, "arm64_row_bytes": 0,
               "baseline_bytes": 0, "peak_bytes": 0},
  "returns":  [{"index": 1, "history_rows": 0, "memory_bytes": 0, "transfer_bytes": 0,
                "markers_ok": true}],
  "markers":  {"oldest_expected": "", "oldest_seen": "", "newest_expected": "",
               "newest_seen": "", "contiguous": true, "duplicates": 0},
  "transfer": {"attaches": 0, "total_bytes": 0},
  "crash":    {"terminated": false, "jetsam": false, "crash_reports": 0}
}
```

The gate (owner decision, 2026-11-29): `peak_bytes - baseline_bytes` at most 1,073,741,824.
`fill` lists exactly four distinct terminals, each measured at 200 columns with exactly
50,000 published history rows, matching oldest and newest markers, contiguous and without
duplicates, filled while the connection was kept, with `fill.memory_bytes` between the
baseline and the peak: a bundle that only declares the scenario fails. At least 20 returns,
each replaying the same number of rows (at least 10,000: compare like-for-like histories,
never an empty history with a filled one), all `markers_ok`; the returns must stabilize once B is full: the
largest and smallest `memory_bytes` of the returns differ by at most 16 MiB, and the last
return is not above the first by more than 16 MiB (owner decision, 2026-11-29: the allowance
for allocator noise; it is not an OS limit, and the 1 GiB cap is unchanged), so an early high
sample cannot hide a later rise; `transfer.total_bytes` at least the sum of the returns; no termination, jetsam or
crash report. If the memory limit is exceeded or
jetsam happens, stop and return a revised policy (for example 25,000 local rows) to the
owner. Do not lower the value silently and do not raise a fork cap.

### Device QA record (not yet run)

Nothing below is filled in: no device run has happened for this change.

| Item | Result |
| --- | --- |
| Device, OS | |
| App build git SHA | |
| Fork revision | |
| Herdr 2 host and `history_mb` | |
| Memory metric and tool | |
| arm64 `Cell` / `Row` bytes | |
| Baseline, peak, increase (bytes) | |
| Bundle accepted by `history-check.py` | |

- [ ] One, two and four panes at 120 and 200 columns, with the full local fixture
- [ ] Four panes filled to 50,000 rows each while attached: rows, markers and memory recorded
- [ ] 20 tab returns of the four-pane tab: markers, memory, transfer recorded
- [ ] SSH reconnect: the replayed tail has no duplicates
- [ ] Touch scrolling and Jump to bottom on a replayed terminal
- [ ] A live editor (alternate screen) after a return
- [ ] Japanese input after a replay, and the hardware keyboard
- [ ] Cursor and IME candidate bounds still match the drawn cursor

## Tests and mutations

`core/history_tests.rs` drives the real fork terminal through `core_mock/history.rs`, an
opt-in fixture that keeps numbered marker lines per terminal across connections, caps what it
retains, answers `terminal.attach` with the newest rows it holds in fragmented DATA frames and
delivers later lines in order. Oracles are retained markers and the published
`ScrollPosition`, read by paging from the top: 12,000 rows kept in full while attached (a
checkpoint every run reaches) and replayed as the newest 10,000 plus the screen on a fresh
attach, 50,000-row cap at 120 and 200 columns, 25,000 at 400, evicted markers absent, the
outgoing `history` field at each width, tab return and reconnect with no duplicate rows,
lines injected into the old connection (before and after the reconnect) never shown by the new
one, a server that holds less returning only its tail, and the worker's published scroll
metrics and boot/revision after a tab return and after a detach and reconnect.
`scripts/ios/test_history_check.py` covers the evidence validator, including the one-byte
boundary at 1,073,741,824, the four-pane fill measurement and the stabilization of the returns (including an early-high-then-rising bundle).

## Rollback

Revert the yebisu policy commit (or ship the prior build): the next attach asks for no
history and keeps 10,000 rows. The server keeps its history. Do not lower the fork pin
while the code still calls `with_attach_history`.

## Find on Herdr 2 (issue 89)

A core has no search. The find bar's first search attaches a second, observing
view of the terminal (`core/find.rs`): it types nothing, leaves the size alone,
asks for the same 10,000 rows as a normal attach and ends with the bar. Rows
older than that are not searched, even while the drawn view still holds them.
The drawn view scrolls to a match with the wheel, so a terminal whose program
reads the mouse shows the count but does not move. Letter case counts only when
the query has a capital letter.

All in the bar searches every live terminal of each connected Herdr 2 (issue
1633, `core/find_all.rs`): one after another, the last 2,000 rows of at most 64
terminals per connection, by an observing view that ends at once. Only that tap
reads them. A Herdr 1 daemon answers only for the pane it draws, so its host is
listed as not searched, as is a terminal that does not answer within 3 s.
