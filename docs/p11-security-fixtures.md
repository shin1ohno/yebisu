# P11 mandatory security fixtures at source stage 2

> Current status and known gaps: see `docs/p11-status.md` (supersedes UNRUN statements below).

All 26 requirements remain mandatory. This map describes authored assertions, not test execution. The Rust suite and the Simulator collector ran on the Mac mini at c8379979 (see `docs/p11-status.md`); real Keychain acceptance stays an owner gate. Run the full `just check`, `just lint-ios`, `just test` on a leased Mac; targeted case filters below are diagnostic aids, not a replacement for those gates.

| ID | Primary source | Runnable case filter / scope |
|---|---|---|
| F01 | `settings_sheet/production_tests.rs:116` | `p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts` — Actual Cancel plus retained ticket sent through same confirmation adapter; zero calls. |
| F02 | `settings/key_ops/tests.rs:67` | `f01_f02_cancel_closed_and_old_owner_tickets_cannot_submit` — Owner/view ticket A invalidated before B. Actual retained callback also replayed after new dialog in production test. |
| F03 | `settings_sheet/production_tests.rs:116` | `p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts` — Actual duplicate Confirm clicks; owner repeated flag rejection separately. Real native held-Enter acceptance remains UNRUN. |
| F04 | `settings/key_ops/tests.rs:83` | `f03_f04_f07_f08_double_busy_close_and_immediate_copy_invalidation` — Held worker, cancel/view-open/read/new-ticket refusal, one mutation. |
| F05 | `settings/key_ops/tests.rs:180` | `f05_f06_real_queue_admission_failures_consume_confirmation_without_mutation` — Actual full sync queue injected at enqueue. Production start owns a fresh one-slot queue, so overflow adapter not fabricated. |
| F06 | `settings/key_ops/tests.rs:180` | `f05_f06_real_queue_admission_failures_consume_confirmation_without_mutation` — Disconnected queue before enqueue: NotStarted and zero calls, distinct from submitted Unknown. |
| F07 | `settings_sheet/production_tests.rs:116` | `p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts` — Replacement worker held across actual modal close/reopen; busy asserted before release. |
| F08 | `settings/key_ops/tests.rs:262` | `f08_old_view_read_finishes_owner_without_publishing_into_reopened_view` — Held old-view read discarded. Concurrent replacement during read is inadmissible; production pending Add Host copy/read consult same owner. |
| F09 | `settings/key_ops/tests.rs:201` | `f09_f12_lost_or_wrong_reply_is_unknown_after_join` — Real receiver with lost/wrong-success/wrong-failure replies. Old worker channels are dropped at join; no global late-reply dispatcher. |
| F10 | `settings/key_ops/tests.rs:105` | `f10_f11_f14_commit_error_watchdog_requires_termination_and_reconciliation` — Replace error/Unknown/read-fail/read-success, one mutation. Slot fake models committed side effect in F15/16; actual SDK fault injection unverified. |
| F11 | `settings/key_ops/tests.rs:388` | `f11_late_success_still_needs_worker_termination_and_explicit_reconcile` — Held worker times out then returns success; Unknown until termination plus explicit current read. |
| F12 | `settings/key_ops/tests.rs:297` | `f12_panicked_worker_is_joined_but_never_retried_implicitly` — Actual provider panic joined; no implicit retry; explicit read recovers. Child-process panic sink test is F24. |
| F13 | `settings/key_ops/tests.rs:414` | `f13_f23_committed_replacement_malformed_output_is_unknown_until_read` — Counted replacement returns malformed/oversize raw; Format/Unknown/no copy; explicit read only. |
| F14 | `settings/key_ops/tests.rs:105` | `f10_f11_f14_commit_error_watchdog_requires_termination_and_reconciliation` — Read retry failure/success does not replace again; production UI reconciliation failure plus shared display exercised separately. |
| F15 | `settings/key_ops/tests.rs:326` | `f15_f16_injected_slot_faults_reconcile_authoritative_key_only` — Injected active/retired/promotion/rollback model only, not executed SDK storage failure. |
| F16 | `settings/key_ops/tests.rs:326` | `f15_f16_injected_slot_faults_reconcile_authoritative_key_only` — Injected cleanup-failure model; current read authoritative. Unknown retained after successful replacement per plan2. |
| F17 | `settings/key_ops/tests.rs:132` | `f13_f17_f23_raw_format_and_provider_failures_never_become_copyable` — Typed failure enum and exact read/replacement call counts. Provider cryptographic point validation belongs to SDK and remains unverified. |
| F18 | `settings_sheet/production_tests.rs:116` | `p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts` — Actual Add Host read/copy controls while replacement held; clipboard control unchanged, read count one, same owner. |
| F19 | `settings_sheet/publication_tests.rs:11` | `f19_h1_modal_cancels_after_validation_before_actual_publication` — Actual UI stamp admission then async held publication; modal cancellation, same live target, SDK publish, receiving FIFO. Core queued-command cancellation has separate f19_core test. SDK core postcheck/final-writer race remains OPEN. |
| F20 | `settings_sheet/tests.rs:5` | `modal_rejects_native_commits_composition_actions_and_clipboard` — Actual EntityInputHandler query/edit callbacks plus key edges; modal receiving before/after/barrier test separate. F22 repeats per changed target. |
| F21 | `settings_sheet/observer_qa.rs` + `p11_observer.rs` | `testP11ObserverModal` — Provisional SDK11 actual Entry/Outcome + sheet callbacks; None/Some policy routes, both origins, receiver ack. Historical feature-off qa.rs and 0/4 failure preserved; unsupported phases and native acceptance OPEN. |
| F22 | `settings_sheet/tests.rs:232` | `f22_current_destination_rechecked_after_host_generation_boot_and_pane_change` — Each host/generation/boot/pane change followed immediately by actual query/edit/key/paste/copy/action callbacks; late paste completion awaited, receiving FIFO and correct pane asserted; new-host fresh input on second peer. |
| F23 | `keys/tests.rs:61` | `f23_delimiter_valid_bidi_is_sanitized_and_control_bytes_are_rejected` — Valid bidi comment sanitized; controls rejected; F13 malformed replacement path, existing formatter prefix/name-limit tests retained. |
| F24 | `diagnostics/tests.rs:159` | `f24_aggregate_actual_process_stderr_and_diagnostic_file` — Actual child stdout/stderr plus observation/diagnostic file writers, full/disconnected queue, panic suppression and same-detector negatives. Native all-sink manifest scanner authored; native collection UNRUN. |
| F25 | `settings_sheet/production_tests.rs:116` | `p11_f01_f03_f07_f18_f24_f25_actual_buttons_single_owner_and_nonsecret_receipts` — Selected host A before injected owner action; worker held across B selection. Provider API has no host parameter. No live trust/authentication calls authorized. |
| F26 | `settings/key_ops/tests.rs:239` | `f26_wrong_identity_refuses_even_supported_provider` — Supported wrong identity/default unsupported rejected. Actual-object preflight separately refuses non-injected and disabled/full/disconnected log sinks. |

## Remaining dependency and runtime gates

Herdr2 input is no longer cancelled by the consumer: `docs/input-core.md` sends what was typed for a terminal to that terminal, whatever opened since, and `p11-publication-reproducers.md` records what that gave up. No SDK source is edited here.

The H1 async fixture yields after UI stamp validation. On release it still runs the live target check and actual SDK publication. Modal-only cancellation leaves the live target unchanged, so the receiving barrier checks cancellation propagation rather than only a stale-target refusal. A test-only OS-thread pause is used for the separate core worker queue case. Neither seam exists in production builds.

Every Simulator QA/observation mode requires current Owner provider provenance before read/copy/confirm. Startup/view/operation receipts contain tags and booleans only. Disabled/full/disconnected observation admission refuses operations. Runtime preflight requires the emitted receipt and displayed `QA injected key provider` before a key probe; synthetic fixture success never substitutes for that runtime observation.

## F24 native collection contract

Use `python3 scripts/ios/p11-privacy-check.py MANIFEST.json` after a controller-leased run. Manifest schema=1 includes exact head, run_id, collection_directory and sinks mapping roles to actual path+sha256. Required roles: observation JSONL, diagnostics JSONL, native_stderr, runner_stdout. Collect rotated diagnostics and all other .log/.jsonl files under the collection directory as additional roles. Missing, empty, digest-mismatched or omitted sinks fail closed. The scanner checks actual provider, diagnostic startup, native stderr and runner positive controls, plus literal and encoded fake-public/private sentinels. It does not manufacture native capture or accept an empty glob. Existing `scripts/ios/sim.sh --out` collects actual OS stdout/stderr; a subsequent XCTest relaunch needs its own native capture, not reuse of the first launch files. The new `p11-observer-check.py` collector and `p11_observer/capture.rs` author per-launch actual fd capture; all native collection remains UNRUN. See `p11-sdk11-adoption.md` for exact-head isolation and unsupported final drain gates.

No worker real key read/replace/copy, host-trust edit, signing or device operation is authorized. Unknown/one-worker/termination-plus-explicit-reconcile remain unchanged.
