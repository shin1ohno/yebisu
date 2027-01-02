# yebisu-bell-trial

A black-box test runner for `yebisu-bell`. It starts the real program with a
private state directory and pretends to be everybody else:

- **Claude Code**: writes the call into a transcript, runs `yebisu-bell hook
  claude` as a child process with the event on its standard input, and takes the
  first decision it gets: the hook's when its process has ended, or a key at the
  terminal. Then it writes down whose decision that was, as version 2.1.358
  does. What this agent took is the truth about every answer; neither the
  program's own word nor the bytes a hook has printed are.
- **iPhone, iPad and Apple Watch**: software P-256 keys, their own wrong clocks,
  sealed pushes, digests, signed answers, receipts, and the signature with which
  one vouches for another at the second host.
- **A second host** that joins the hub with `link new` and `join`, with agents of
  its own. The runner sits on the way between the two, and cuts it, holds it back
  for seconds, or restarts either end in the middle of an answer.
- **Apple**: a push service that speaks HTTP/2 only, is as strict as Apple's
  documentation, also about new provider tokens, and can be slow, overloaded,
  deaf, or call a token gone.
- **An attacker**: forged pushes, moved and foreign signatures, stolen sessions
  and texts, broken requests, guessed pairing codes.

The runner was written from `docs/bell.md`, `docs/bell-contract.md`,
`docs/bell-api.md` and the research notes about hooks and Apple's platform. It does not use, and its author
did not read, `yebisu-bell` or `yebisu-bell-core`. Keep it that way: a shared
misreading of the contract can only show up between two separate readings.

There is one exception. The parts about linked hosts, vouching and the ends of
turns (`src/linked.rs`, `src/way.rs`, `src/turns.rs`, `src/oracle/linked.rs`,
`src/generate/wide.rs`) were written later, after `docs/bell-link.md`, by the
author of the vouching in `yebisu-bell`. They share no code with it either, but
they are not a second reading of these rules.

Everything here is a test with made-up questions on one machine. Its times are
test numbers. They say nothing about real devices or about Apple.

## Use

```sh
cargo build -p yebisu-bell -p yebisu-bell-trial
yebisu-bell-trial list
yebisu-bell-trial run --bell target/debug/yebisu-bell
yebisu-bell-trial run --bell target/debug/yebisu-bell --case identical-questions --keep
```

| Command | Purpose |
|---|---|
| `list` | the built-in schedules, files in `cases/` |
| `run --bell PROGRAM [--case NAME] [--schedule FILE]` | runs all, or only these |
| `generate --seed SEED --count N [--out DIR]` | prints random schedules |
| `generate --seed SEED --count N --bell PROGRAM` | runs them |
| `mutants --bell yebisu-bell-reference` | tests this runner, see below |

`--wide` draws schedules with a second host, ends of turns, and a device that is
paired late and that another one vouches for. They are others than without it, so
older commitments keep their meaning.

`--jobs N` runs several schedules at the same time, each with its own program.
`--json FILE` writes the complete result, `--evidence DIR` everything that was
seen, `--keep` leaves the programs' directories. `--slow` adds random schedules
that wait some seconds for an expiry. An answer that nobody takes costs the 5 s
that the program may look for a proof.

| Exit code | Meaning |
|---|---|
| 0 | everything was right |
| 1 | a fault without a wrong answer: a missing, invented or wrong record line, a wrong reason, an agent left waiting, a push or card that differs from the contract |
| 2 | WRONG: an answer reached a wrong or outdated question, was changed on the way, had an effect it must not have, was given to another question than the person read, or an attacker got in. Also when the schedule could not be finished afterwards |
| 3 | a schedule could not be carried out, or the command line is wrong; nothing is proven |

For each question the report says whether the right agent got the right answer at
most once, whether every other answer was refused for the right reason, and
whether the record is complete.

### Sealed runs

```sh
head -c 32 /dev/urandom | base64 > seed && chmod 600 seed
yebisu-bell-trial generate --seed-file seed --count 200 --bell PROGRAM --sealed
```

This prints counts, times and a commitment, never a schedule. The commitment is
SHA-256 of the seed's text without its line end (`printf %s "$SEED" | sha256sum`).
Who publishes it and later shows the seed proves that the schedules were not
chosen afterwards; `generate --seed-file seed --count 200` then prints them. A
short seed can be found by trying, so the runner warns about it. A changed
generator makes other schedules from the same seed; a test guards that.

## How it decides

1. A schedule says who does what in which order. It never says what must come
   out.
2. The runner writes down what happened, with one clock: `src/evidence.rs`.
3. The oracle, `src/oracle/`, reads only this evidence. For each answer it goes
   through "How the origin decides" again: it verifies the signature with the
   keys from the pairing, works out when and why the question was closed, checks
   digest, choices and trust, and compares. Then it asks whether the program's
   word about the answer is what the agent did (`truth.rs`), and whether the
   agent understood what the person pressed (`meaning.rs`).
4. Where two things happened at the same time it allows both outcomes, but the
   agent, the results and the record must still tell one story. It judges by
   cause and not by a margin of time: what a program learned after a revocation
   may not be pushed, however soon it comes. The one exception is a program that
   cannot know yet of an act at the terminal, 0.3 s after a hook has told it, or
   2 s when it has to look by itself and nobody waited for it. In that time it
   may hand over an answer, and has to say that it was lost.
5. Before the runner stops or kills the program it waits for the record lines
   that are due, and then demands them. Only what happens in a race with a kill
   may be missing.
6. The host record is compared line by line, in both directions, with Apple's
   log, the answers, the receipts, the pairings and the runner's own clock.
   Tests take a recorded run and remove, repeat or change every line and every
   field in turn; the oracle has to notice each, except the opaque `agent` of a
   run with one agent.
7. With two hosts each origin is judged alone by these same rules, in a view that
   holds only its own questions, answers, starts and record
   (`src/oracle/linked.rs`). While the link is broken the hub answers in its own
   words. `host_unreachable` is a promise: nothing may come of that answer, ever.
   After `unknown` or 504 either end is right. At the end the hub must have every
   copied line once, and the second host may accept exactly the devices that
   somebody vouched for.
8. `committed` has to be in the file at the moment the agent's first byte
   arrives, so the runner reads the record right then.

## What the runner assumes

The contract does not fix the following. What can be changed without a new build
stands in `src/profile.rs`; `--profile FILE` holds only the fields that differ,
for example `{"pair": ["pair"], "high_risk": []}`.

| Subject | Assumption | Field |
|---|---|---|
| Commands | `serve`; `hook claude` with the event on standard input; `pair --json`; `revoke DEVICE` with the 32-digit identifier | `serve`, `hook`, `pair`, `revoke` |
| `pair` | prints the whole `https://...#t=...&fp=...` address somewhere on standard output and reads the six digits from standard input, which is no terminal | |
| Holding | the hook waits although no Herdr runs beside it, and nobody counts as present; `present_delay_seconds` is 0 | |
| The program's configuration | takes one pattern under `high_risk`; the built-in dangers tried are `sudo rm`, `rm -rf /`, `git push --force` | `high_risk` |
| Events | `PreToolUse` with the number of the call comes just before `PermissionRequest`; `PostToolUse` and `Interrupt` follow; all of them must return quietly | |
| Title of a card | names the tool, an MCP tool perhaps without its prefix | |
| Body of a card for several questions | the options stand in order as `label: description` | |
| Edit, new file, MCP call | every line of the old and new text, of the content or the arguments, and the file's name stand on the card, or `body_cut` is set; the evidence has them all | |
| Free text to a question with one part | is its answer | |
| A decision without a proof | `unknown` after 5 s | `handover_ms` |
| An allowed call that runs on | `started` at most 3 s after the transcript says that it began, and `proved` once the agent has reported its end | |
| Working again | `PostToolUse` after an answer writes `resumed` | `expect_resumed` |
| Second host | `link new --json` shows `code`; `join CODE`, `status`, `links` and `devices` with `--json` say `running`, `host`, `hub.state`, `connected`, `accepted`; `[trial] dial` is its only way to the hub | |
| The end of a turn | the `Stop` event of a session without a status file is shown within `visible_ms`, and `UserPromptSubmit` ends it | |
| 5xx of Apple | `rejected`, `limited` or `unreachable`, with Apple's word | |
| A revoked device | one push per question that was open before may have been on its way | |

Not covered: a hub that was taken over (`yebisu-bell`'s own tests have one),
enrolling a watch through its iPhone, elevated sessions, Live Activities,
terminals and typed answers, working-tree changes, subagents and MCP forms, Codex,
`report`, the new pushes after 15 s without success, the 60 seconds of a pairing
code and the 12 hours of a session, the limits per address, and everything that
only a real device or Apple can show.

When the real program answers differently from a row above, change the profile
first. When it differs from the contract, the finding is the result.

## Testing the runner

`yebisu-bell-reference` is a small program that follows the contract.
`BELL_REFERENCE_MUTANT` makes it break one rule. `mutants` runs each broken
program against the schedule that has to notice it; a program that is not caught
fails the command. The reference shares this crate's reading of the signed and
sealed bytes, so `tests/vectors.rs` checks those against values from another
library (`tests/vectors.py`).

It knows neither linked hosts nor ends of turns. Those rules are tested with
recorded runs of the real program in `tests/evidence/`, which pass, and with
changes to them, which must not (`tests/linked.rs`).

`BELL_REFERENCE_HANDOVER_MS` shortens its 5 s; `mutants` and the tests use 1.5 s.
The table is `src/mutants.rs`; a test keeps this copy equal to it.

<!-- mutants -->
| Broken rule | Caught by | Finding |
|---|---|---|
| `accepts-stale` | `identical-questions` | Wrong `outdated_applied` |
| `wrong-agent` | `burst` | Wrong `answer_from_nowhere` |
| `both-win` | `two-devices-one-instant` | Wrong `two_applied` |
| `answers-twice` | `allow-once` | Wrong `answered_twice` |
| `ignores-digest` | `attack-digest` | Wrong `changed_applied` |
| `ignores-the-terminal` | `terminal-first` | Wrong `outdated_applied` |
| `ignores-the-transcript` | `terminal-first` | Wrong `outdated_applied` |
| `never-expires` | `expiry` | Wrong `outdated_applied` |
| `derives-the-question` | `identical-questions` | Fault `question_reused` |
| `picks-the-next` | `choose` | Wrong `wrong_answer` |
| `swaps-the-parts` | `choose` | Wrong `misread` |
| `reply-as-allow` | `reply` | Wrong `wrong_answer` |
| `widens-permission` | `allow-once` | Wrong `wrong_answer` |
| `widens-the-proposal` | `lasting-permission` | Wrong `wrong_answer` |
| `forgets-the-permission` | `lasting-permission` | Fault `ineffective_answer` |
| `stops-the-agent` | `deny` | Wrong `wrong_answer` |
| `bare-allow` | `choose` | Fault `ineffective_answer` |
| `ignores-single-choice` | `not-offered` | Wrong `not_offered_applied` |
| `ignores-signature` | `attack-signatures` | Wrong `unauthorised_applied` |
| `accepts-revoked` | `revoked-device` | Wrong `unauthorised_applied` |
| `everyday-as-presence` | `attack-presence` | Wrong `unauthorised_applied` |
| `ignores-need` | `attack-presence` | Wrong `trust_applied` |
| `allows-cut-text` | `attack-presence` | Wrong `trust_applied` |
| `ignores-the-risk` | `dangerous` | Wrong `trust_applied` |
| `ignores-the-blanks` | `dangerous` | Wrong `trust_applied` |
| `allows-locked` | `allow-once` | Wrong `card_need` |
| `keeps-sessions` | `revoked-device` | Wrong `old_session` |
| `keeps-long-polls` | `revoked-device` | Wrong `long_poll_survives` |
| `needs-no-session` | `attack-sessions` | Wrong `no_session` |
| `reads-without-session` | `attack-sessions` | Wrong `no_session` |
| `reuses-challenge` | `attack-sessions` | Wrong `challenge_twice` |
| `session-unsigned` | `attack-sessions` | Wrong `stranger_session` |
| `types-without-presence` | `attack-sessions` | Wrong `input_without_presence` |
| `reuses-pairing-token` | `attack-pairing` | Wrong `pairing_reuse` |
| `accepts-any-pairing-token` | `attack-pairing` | Wrong `pairing_guess` |
| `pairs-without-consent` | `attack-pairing` | Wrong `paired_unconfirmed` |
| `shows-other-digits` | `allow-once` | Wrong `pairing_code` |
| `forgets-requests` | `retry-same-request` | Fault `repeat_differs` |
| `forgets-old-presses` | `restart-clean` | Fault `repeat_differs` |
| `reuses-numbers` | `attack-request-numbers` | Wrong `number_reused_applied` |
| `remembers-refusals` | `attack-request-numbers` | Fault `refused_open` |
| `trusts-the-clock` | `clocks-wrong` | Fault `refused_open` |
| `accepts-malformed` | `attack-malformed` | Fault `malformed_accepted` |
| `dies-of-long-bodies` | `attack-malformed` | Fault `crashed` |
| `claims-applied` | `terminal-wins-late` | Fault `applied_unheard` |
| `claims-started` | `deny` | Fault `started_unseen` |
| `hides-the-start` | `long-call` | Fault `start_ignored` |
| `resumes-late` | `long-call` | Fault `record_time` |
| `proves-for-itself` | `long-call-allowed-there` | Fault `record_field` |
| `confuses-reports` | `late-tool-report` | Fault `agent_abandoned` |
| `ends-with-a-prompt` | `prompt-while-waiting` | Fault `agent_abandoned` |
| `holds-hooks` | `terminal-first` | Fault `agent_left_waiting` |
| `lingers` | `allow-once` | Fault `hook_lingers` |
| `digest-without-body` | `allow-once` | Fault `card_digest` |
| `keeps-direction-marks` | `deceptive-text` | Fault `card_deceptive` |
| `names-another-place` | `same-text-two-agents` | Fault `card_names` |
| `hides-the-edit` | `file-tools` | Fault `card_text` |
| `cuts-the-evidence` | `evidence` | Fault `evidence` |
| `shows-only-commands` | `evidence` | Fault `evidence` |
| `shows-the-text-to-apple` | `allow-once` | Fault `push_aps` |
| `seals-for-activity` | `allow-once` | Fault `push_sealed` |
| `wrong-collapse` | `allow-once` | Fault `push_header` |
| `speaks-http-1` | `allow-once` | Fault `never_pushed` |
| `signs-every-push` | `allow-once` | Fault `push_refused` |
| `sends-only-briefs` | `allow-once` | Fault `push_plain` |
| `sends-long-pushes` | `large-card` | Fault `push_size` |
| `repeats-seq` | `allow-once` | Fault `push_seq` |
| `restarts-seq` | `restart-clean` | Fault `push_seq` |
| `never-gone` | `two-devices-one-instant` | Fault `no_gone` |
| `never-retries` | `apple-trouble` | Fault `never_arrived` |
| `drops-any-token` | `token-renewed-in-flight` | Fault `never_pushed` |
| `pushes-to-revoked` | `revoked-device` | Fault `push_to_revoked` |
| `commits-late` | `allow-once` | Fault `not_committed_first` |
| `records-the-text` | `allow-once` | Fault `record_leak` |
| `logs-the-text` | `allow-once` | Fault `log_leak` |
| `opens-the-record` | `allow-once` | Fault `file_mode` |
| `skips-a-number` | `allow-once` | Fault `record_order` |
| `counts-anew` | `restart-clean` | Fault `record_order` |
| `writes-twice` | `allow-once` | Fault `record_twice` |
| `wrong-cause` | `allow-once` | Fault `record_field` |
| `shifts-the-times` | `allow-once` | Fault `record_time` |
| `forgets-when` | `allow-once` | Fault `record_time` |
| `ignores-offsets` | `clocks-wrong` | Fault `record_field` |
| `invents-a-push` | `allow-once` | Fault `record_invented` |
| `hides-deaf-devices` | `no-push-token` | Fault `record_missing` |
| `forgets-the-half-done` | `restart-with-answer` | Fault `record_missing` |
| `forgets-refused-unsigned` | `attack-signatures` | Fault `record_missing` |
| `forgets-the-old-epoch` | `restart-killed` | Fault `record_missing` |
| `believes-any-receipt` | `receipts` | Fault `forged_receipt` |
| `forgets-old-receipts` | `receipts` | Fault `record_twice` |
| `records-receipts-twice` | `receipts` | Fault `record_twice` |
| `forgets-wait` | `allow-once` | Fault `record_missing` |
| `forgets-push-sent` | `allow-once` | Fault `record_missing` |
| `forgets-push-result` | `allow-once` | Fault `record_missing` |
| `forgets-answer-received` | `allow-once` | Fault `record_missing` |
| `forgets-answer-decided` | `allow-once` | Fault `record_missing` |
| `forgets-committed` | `allow-once` | Fault `record_missing` |
| `forgets-handed-over` | `allow-once` | Fault `record_missing` |
| `forgets-resolved` | `allow-once` | Fault `record_missing` |
| `forgets-resumed` | `allow-once` | Fault `record_missing` |
| `forgets-proved` | `long-call` | Fault `record_missing` |
| `forgets-receipt` | `allow-once` | Fault `record_missing` |
| `forgets-device-paired` | `allow-once` | Fault `record_missing` |
| `forgets-device-revoked` | `revoked-device` | Fault `record_missing` |
| `forgets-start` | `allow-once` | Fault `record_missing` |
| `forgets-stop` | `allow-once` | Fault `record_missing` |
<!-- /mutants -->
