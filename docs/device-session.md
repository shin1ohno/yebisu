# Device session: one guided hour instead of 310 written steps

The written device checks (`docs/*device-check.md` and the owner sections of
other documents) are split into single observations. Each observation gets a
dated result from the cheapest evidence that proves its exact wording. What
only a hand on a real iPad can produce is asked for once, inside the app, in an
order that changes the hardware as rarely as possible. The app watches what
happens and writes the result itself.

## Rules

1. A result names its environment: `device`, `simulator`, `host-test` or
   `browser`. An observation about Japanese input, a hardware keyboard, touch
   feel, the Pencil or a trackpad accepts `device` only. `report.py` refuses any
   other environment for it, whatever the file says.
2. A check answers `pass` only after it saw the stimulus it is about. Without
   the stimulus it stays `pending` and ends as `not_observed`, never as a pass.
3. What a terminal received is read on the receiving side (the practice host),
   never from what the app meant to send.
4. A question to the owner is a choice between descriptions and never says which
   one is right.
5. The session records text only from its own practice hosts and from its own
   prompts. A saved host is never recorded, and the log in `docs/logging.md`
   keeps its rule of static codes only.
6. The recorder, the practice hosts and the session screen exist only in builds
   with the `device-check` feature. TestFlight and `just ipad` builds have none
   of them.

## Parts

| Name | Responsibility | Input | Output | Relation to what exists |
|---|---|---|---|---|
| `device-check/inventory/*.json` | Every written step and its single observations, with the verbatim quote and line range | the documents | items with stable ids | replaces no document; `inventory.py` fails when a quoted line changes |
| `device-check/proofs/*.json` | For each item, how it is proven and by what | tests, CI checks, session checks | proof records with a deliberate break and a reviewer's verdict | points at existing tests and checks by name |
| `crates/yebisu-check` | Event format, checks, catalog of gestures, session state, result format. No GPUI, no UIKit, no clock | events, answers, time | progress, results | new; used by the app, the host tests and the try-it page |
| `crates/yebisu/src/device_check/recorder` | Turns input callbacks, key routing, geometry, focus and lifecycle into events | taps in the input path | bounded queue of events | additive calls that compile to nothing without the feature |
| `crates/yebisu/src/device_check/practice` | Herdr 1 and Herdr 2 hosts inside the app with a small shell; can delay, refuse, switch panes, show a popup or drop on cue | the real client wire | receipts as events | same wire crates as `mock_peer` and `core_mock` |
| `crates/yebisu/src/device_check/view` | The card with the current instruction, the running evidence, the questions and the way out ("cannot do this now") | session progress | answers | never takes text focus; never changes the terminal's size |
| `crates/yebisu/src/device_check/store` | `Documents/device-check/<session>/events.jsonl`, `results.json`, resumed after a relaunch | results, events | files | off the UI thread, bounded queue |
| `scripts/device_check/*.py` | Merge results into the state of every item, plan the smallest session for a diff, turn a failure into a host test | inventory, proofs, results | `device-check/status.json`, the page | new |

## Events

One JSON object per line: `ms` (monotonic, from the session's start), `seq`
(grows by one) and `k` (the kind), then the fields of the kind in
`crates/yebisu-check/src/event.rs`. The same file replays through
`yebisu-check` and, for its input events, through the real app view in a host
test, so a failure on the iPad can be worked on without asking the owner again.

## A gesture

A gesture is one thing the hand does, for example "type this sentence, move to
the middle clause, turn the iPad twice, confirm". It has

- `prepare`: what the app arranges first (open a practice host, set an option);
- `cues`: what the practice host does when something happens (switch the pane
  from outside when a composition starts), which replaces a second person;
- `claims`: the observations it settles, each with one or more checks;
- `questions`: what the app cannot see, such as where iPadOS drew the candidate
  window.

A gesture ends when all its claims are settled and nothing more arrived for its
quiet time. A text the practice host receives that the running gesture did not
ask for fails the session's `no stray input` claim, so a late or doubled
delivery cannot hide between two gestures.

## Order

Conditions that need the owner's hands on something else come once each:
hardware keyboard on, off and on again, software keyboard docked, floating and
split, one or two windows, Wi-Fi off, lock, Home, force quit. The stages in the
catalog follow that order.

## What still needs a person outside the hour

The signing keychain, the install, and a disposable host for the claims about a
real SSH server and a real Herdr. `scripts/device_check/host.sh` prepares that
host. Hosts named in the older documents are examples and are not used.
