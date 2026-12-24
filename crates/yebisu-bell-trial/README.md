# yebisu-bell-trial

A black-box test runner for `yebisu-bell`. It starts the real program with a
private state directory and pretends to be everybody else:

- **Claude Code**: runs `yebisu-bell hook claude` as a child process, writes the
  event to its standard input and keeps every byte that comes back. These bytes,
  not the program's own word, are the truth about what the agent received.
- **iPhone, iPad and Apple Watch**: software P-256 keys, their own wrong clocks,
  sealed pushes, digests, signed answers, receipts.
- **Apple**: a push service that is as strict as Apple's documentation and can be
  slow, overloaded, deaf, or call a token gone.
- **An attacker**: forged pushes, moved and foreign signatures, stolen sessions
  and texts, broken requests, guessed pairing codes.

The runner was written from `docs/bell.md`, `docs/bell-contract.md` and the
research notes about hooks and Apple's platform. It does not use, and its author
did not read, `yebisu-bell` or `yebisu-bell-core`. Keep it that way: a shared
misreading of the contract can only show up between two separate readings.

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

`--jobs N` runs several schedules at the same time, each with its own program.
`--json FILE` writes the complete result, `--evidence DIR` everything that was
seen, `--keep` leaves the programs' directories. `--slow` adds random schedules
that wait for an expiry; the program counts lifetimes in minutes, so each of
them, and the built-in `expiry`, takes over a minute.

| Exit code | Meaning |
|---|---|
| 0 | everything was right |
| 1 | a fault without a wrong answer: a missing, invented or wrong record line, a wrong reason, an agent left waiting, a push or card that differs from the contract |
| 2 | WRONG: an answer reached a wrong or outdated question, was changed on the way, had an effect it must not have, or an attacker got in |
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
   digest, choices and trust, and compares. Where two things happened at the same
   time it allows both outcomes, but the agent's bytes, the results and the
   record must still tell one story.
4. The host record is compared line by line with Apple's log, the answers and
   the receipts. Tests take recorded runs, remove one line, change one field or
   repeat one line, for every line in turn; the oracle has to notice each. Two
   things are excused: a repeated line of an event that may honestly occur twice,
   and Apple's last answers around a restart.
5. `committed` has to be in the file at the moment the agent's first byte
   arrives, so the runner reads the record right then.

## What the runner assumes

The contract does not fix the following. All of it stands in one place,
`src/profile.rs`, and `--profile FILE` changes it without a new build. The file
holds only the fields that differ, for example
`{"pair": ["pair"], "push_body": {"token": "{token}"}}`.

| Subject | Assumption | Field |
|---|---|---|
| Commands | `serve`; `hook claude` with the event on standard input; `pair --json`; `revoke DEVICE` with the 32-digit identifier | `serve`, `hook`, `pair`, `revoke` |
| `pair` | prints the whole `https://...#t=...&fp=...` address somewhere on standard output; after the claim either prints the six digits and wants `yes` or `no`, or prints none and wants the digits; reads them from standard input that is no terminal | `digits_field`, `claim_field` |
| Fingerprint | SHA-256 of the authority's certificate or of its public key, base64url or hex; the server sends the authority's certificate along | |
| Keys in the claim | base64url of the 65-byte point | |
| `apns/config.json` | `key_id`, `team_id`, `topic` | `apns_config`, `topic` |
| `PUT /v1/push` | `{"v":1,"environment":"production","alert":TOKEN}` | `push_body` |
| Session | challenge `{"v":1,"device"}` gives `challenge`; signed are `hub`, `device`, `challenge` as framed bytes; `{"v":1,"device","challenge","signature"}` gives `token` | `challenge_body`, `session_signed`, `session_body`, `challenge_field`, `token_field` |
| `GET /v1/state` | cards may stand anywhere in the reply | |
| `GET /v1/questions/...` | some text in the reply has the hash `evidence` | |
| Holding | the hook waits although no Herdr runs beside it | |
| The terminal was faster | the hook process dies, or `PostToolUse` with the same session, tool and input, or `UserPromptSubmit` of the session | |
| Working again | `PostToolUse` after an answer writes `resumed` | `expect_resumed` |
| Record fields | `question`, `device`, `push`, `request`, `result`, `by`, `status`, `reason`, `source`, `detected_ms`; a receipt's own event in any field of its line | |
| Free text on an approval | reaches the agent as a denial with this text | |

`lifetime_key` names a setting under `[trial]` that gives a question's lifetime
in milliseconds. The program has none; the reference program has `lifetime_ms`.

Not covered: satellites and links, enrolling a watch through its iPhone, Live
Activities, terminals and typed answers, working-tree changes, Codex, `report`,
the six digits' derivation, the 60 seconds of a pairing code and the 12 hours of
a session, and everything that only a real device or Apple can show.

When the real program answers differently from a row above, change the profile
first. When it differs from the contract, the finding is the result.

## Testing the runner

`yebisu-bell-reference` is a small program that follows the contract.
`BELL_REFERENCE_MUTANT` makes it break one rule. `mutants` runs each broken
program against the schedule that has to notice it; a program that is not caught
fails the command. The reference shares this crate's reading of the signed and
sealed bytes, so `tests/vectors.rs` checks those against values from another
library (`tests/vectors.py`).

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
| `never-expires` | `expiry` | Wrong `outdated_applied` |
| `derives-the-question` | `identical-questions` | Fault `question_reused` |
| `picks-the-next` | `choose` | Wrong `wrong_answer` |
| `reply-as-allow` | `reply` | Wrong `wrong_answer` |
| `widens-permission` | `allow-once` | Wrong `wrong_answer` |
| `bare-allow` | `choose` | Fault `ineffective_answer` |
| `ignores-single-choice` | `not-offered` | Wrong `not_offered_applied` |
| `ignores-signature` | `attack-signatures` | Wrong `unauthorised_applied` |
| `accepts-revoked` | `revoked-device` | Wrong `unauthorised_applied` |
| `everyday-as-presence` | `attack-presence` | Wrong `unauthorised_applied` |
| `ignores-need` | `attack-presence` | Wrong `trust_applied` |
| `allows-cut-text` | `attack-presence` | Wrong `card_need` |
| `allows-locked` | `allow-once` | Fault `card_need` |
| `keeps-sessions` | `revoked-device` | Wrong `old_session` |
| `keeps-long-polls` | `revoked-device` | Wrong `long_poll_survives` |
| `needs-no-session` | `attack-sessions` | Wrong `no_session` |
| `reuses-challenge` | `attack-sessions` | Wrong `challenge_twice` |
| `session-unsigned` | `attack-sessions` | Wrong `stranger_session` |
| `types-without-presence` | `attack-sessions` | Wrong `input_without_presence` |
| `reuses-pairing-token` | `attack-pairing` | Wrong `pairing_reuse` |
| `accepts-any-pairing-token` | `attack-pairing` | Wrong `pairing_guess` |
| `pairs-without-consent` | `attack-pairing` | Wrong `paired_unconfirmed` |
| `forgets-requests` | `retry-same-request` | Fault `repeat_differs` |
| `remembers-refusals` | `attack-request-numbers` | Fault `refused_open` |
| `trusts-the-clock` | `clocks-wrong` | Fault `refused_open` |
| `accepts-malformed` | `attack-malformed` | Fault `malformed_accepted` |
| `dies-of-long-bodies` | `attack-malformed` | Fault `crashed` |
| `claims-applied` | `nobody-reads` | Fault `applied_unheard` |
| `confuses-reports` | `late-tool-report` | Fault `agent_abandoned` |
| `holds-hooks` | `terminal-first` | Fault `agent_left_waiting` |
| `digest-without-body` | `allow-once` | Fault `card_digest` |
| `keeps-direction-marks` | `deceptive-text` | Fault `card_deceptive` |
| `cuts-the-evidence` | `evidence` | Fault `evidence` |
| `shows-the-text-to-apple` | `allow-once` | Fault `push_aps` |
| `seals-for-activity` | `allow-once` | Fault `push_sealed` |
| `wrong-collapse` | `allow-once` | Fault `push_header` |
| `repeats-seq` | `allow-once` | Fault `push_seq` |
| `never-gone` | `two-devices-one-instant` | Fault `no_gone` |
| `never-retries` | `apple-trouble` | Fault `never_arrived` |
| `drops-any-token` | `token-renewed-in-flight` | Fault `never_pushed` |
| `pushes-to-revoked` | `revoked-device` | Fault `push_to_revoked` |
| `commits-late` | `allow-once` | Fault `not_committed_first` |
| `records-the-text` | `allow-once` | Fault `record_leak` |
| `logs-the-text` | `allow-once` | Fault `log_leak` |
| `opens-the-record` | `allow-once` | Fault `file_mode` |
| `skips-a-number` | `allow-once` | Fault `record_order` |
| `writes-twice` | `allow-once` | Fault `record_twice` |
| `wrong-cause` | `allow-once` | Fault `record_field` |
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
| `forgets-applied` | `allow-once` | Fault `record_missing` |
| `forgets-unknown` | `nobody-reads` | Fault `record_missing` |
| `forgets-resolved` | `allow-once` | Fault `record_missing` |
| `forgets-resumed` | `allow-once` | Fault `record_missing` |
| `forgets-receipt` | `allow-once` | Fault `record_missing` |
| `forgets-device-paired` | `allow-once` | Fault `record_missing` |
| `forgets-device-revoked` | `revoked-device` | Fault `record_missing` |
| `forgets-start` | `allow-once` | Fault `record_missing` |
| `forgets-stop` | `allow-once` | Fault `record_missing` |
<!-- /mutants -->
