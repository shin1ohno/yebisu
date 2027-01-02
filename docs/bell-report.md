# The report: did every question arrive?

`yebisu-bell report` compares what the hosts wrote down with what the devices
received, one question and one device at a time. The owner judges the project by
it after a week of real use with the iPad app closed. This document fixes the
rules and the JSON. The code is `crates/yebisu-bell-core/src/report/`: pure
functions without files, clocks or network, so the command, the test runner and
the try-it page compute the same numbers.

When a rule has to choose, it chooses the result that looks worse for the
program. What the records cannot tell is called `uncertain` or listed as a
fault. Nothing is left out in silence.

## What goes in

- **The hub's record.** Only it has the pairings, the pushes and the receipts.
  It also has copies of its satellites' `wait`, `resolved`, `resumed` and
  `proved` lines, with their times on the hub's clock, so it is enough for the
  rows.
- **The record of every satellite.** Only it has the commits and hand-overs
  there, which the audit needs; without it the audit is not complete
  (`no_record`). It also knows how a question ended while the link was down to
  the millisecond, where the hub's copy has the time at which the link was back.

Give every file of a record, oldest first, as it is on disk:

```rust
let mut hub = Record::new(Role::Hub, "pro-dev");
for file in files {            // 2026-12.jsonl, 2027-01.jsonl, ...
    hub.read(&bytes_of(file)); // or push(line) for lines read elsewhere
}
let report = compare(&[hub, mini], &Options { since_ms, ..Options::default() });
print!("{}", text(&report));   // or report.to_json()?
```

`since_ms` and `until_ms` choose questions by the time they were asked, and
answers in the audit by the time they were accepted. Lines outside the range
still count as evidence, so give the whole record even for one week. Of a record
longer than 500,000 lines the oldest go, except for pairings, and the fault
`too_many` says how many.

Records are copied at different moments, so set `until_ms` to a minute before the
first copy was made. Then every line that the range needs is in every copy.
Without it, a question asked after the hub's copy looks as if the hub had never
sent it, and a satellite's copy that is older than the hub's lacks the end of
answers that the hub passed on. The audit notices the second and says that it is
not complete.

## What counts as a question

Every `wait` line is one question, whoever asked and however it ended. Two are
left out and counted separately in `excluded`:

| Left out | Known by |
|---|---|
| `test`: made with `yebisu-bell ask-test` | `source` of the wait, or its agent, is `ask_test` (`ask-test` reads the same) |
| `trial`: asked while the test runner drove the program | the `start` line of that run has a version with the build part `trial`, as in `0.1.1+trial` |

A question that devices can show but not answer is a real question: the owner
still has to be told that the agent waits. `answerable` is false in its rows.

The wait begins at `seen_ms`, when the agent's question was first seen, and not
when the line was written. If `seen_ms` is after the line, or more than a day
before it, it cannot be a time on the same clock, and the line's time is used.

Somebody at the agent's terminal gets a head start (`present_delay_seconds`).
The wait line then has `held_ms`, and every time of the question counts from
that much later: from the moment the devices were to be told. A held question
that ended before is not needed (`ended_before_sent`).

## Which devices get a row

Every device that was paired and not revoked when the question was asked.

- A device paired later gets no row for the question, even if it showed it.
- For a question of a satellite, "when it was asked" lies somewhere in the hub's
  record: not after the first line of the hub that names the question, and not
  before the line that the satellite's clock points to. Every device that was
  paired at any time in between gets a row. So a device the hub pushed the
  question to at once has one, however wrong the satellite's clock is. Lines the
  hub wrote while its own clock was wrong, a week ahead or in 1970, are not used
  to find the place: only the longest series of lines whose times never go back.
- A device that is in use without a pairing line counts from the first damaged
  place of the record on, or from its start. That gives too many rows rather
  than too few, and the fault `no_pairing`.
- An old installation stays paired until it is revoked. Until then it gets a
  `never` for every question, so revoke it.
- **A watch** shows the notices of its iPhone. The hub sends it nothing and it
  sends no receipt, so nothing about it can be measured. It has rows only if the
  hub has ever pushed a question to it. Other watches are counted in
  `mirroring`. Answers given on the watch are counted like all others.

A question asked while no device was paired has no row and is counted in
`without_device`.

## The classes

The first rule that fits decides. "The limit" is 10 seconds after the wait
began. An *alert* is a `received` receipt for a push that asked this question.

| Class | Rule |
|---|---|
| `twice` | the device reported two or more different alerts for the question, in time or not |
| `arrived` | one alert, and it was certainly within the limit |
| `late` | one alert, and it was certainly after the limit |
| `uncertain` | one alert, but its possible error reaches across the limit (`clock`); or a receipt names a push whose line is missing (`push_line_missing`) |
| `not_needed` | no alert, and one of the four rules below |
| `never` | everything else |

Two alerts are different when their push or their time on the device differs. A
receipt that was sent again is one alert, and so is a push with several
attempts: Apple gets the same number each time, so a device that alerted for
both cannot be told apart from one that alerted once.

### When no notice was needed

1. `ended_before_sent`: the question ended by itself within the limit, and at
   that moment Apple had not yet answered about any push for it. This is no
   excuse when no push could have come: when the hub noted that it could not send
   one to this device (`attempt` 0, for another reason than that the question had
   ended), or when the hub was not running or not linked to that host. A quick
   owner at the terminal does not mend the way, and one dead token would
   otherwise hide in the questions that were answered fast.
2. `ended_on_the_way`: it ended by itself within the limit, Apple had accepted a
   push, and the device reported only the later note that the question was gone.
   Apple keeps one notice per question and replaced the first with the second.
3. `device_revoked`: the device was removed within the limit.
4. `replaces`: somebody came back to the terminal of a subagent. Its question
   ended there and then for the devices, and the same question, which now only
   the terminal can answer, took its place. Or any terminal of Codex was closed,
   and until it is known again who shows the question, only the terminal can
   answer it. The hub does not alert for it again and says so in the record
   (`attempt` 0, `skipped`, `replaces`).

"By itself" means answered (at the terminal or on another device), expired, or
the agent is gone. It does not include a program that stopped, restarted,
missed changes, or had no place for one more open question (`no_room`): then the
agent may still have waited, and nobody was told. A
withdrawn question counts as the program's doing when the program noted a `gap`
of the same source or of all of them (`sources`) within a second, or stopped
within the next ten seconds: `stop` is the last line of a run, and before it the
hub still tells the devices that their questions ended.

| Example | Class |
|---|---|
| Asked at 0 s, answered at the terminal at 0.2 s, Apple accepts at 0.3 s, no receipt | `not_needed` |
| Asked at 0 s, Apple accepts at 0.3 s, answered at the terminal at 2 s, no receipt | `never`: the push was out, and the device should have reported it |
| The same, and the phone comes back online after a minute and reports only the note | `not_needed` |
| Asked at 0 s, the hub sends nothing, answered at the terminal at 25 s | `never`: the notice was due at 10 s |
| Asked at 0 s, Apple refuses at 0.3 s, answered at 2 s | `never`: the way was broken |
| Asked at 0 s, the hub notes `token_gone`, answered at 2 s | `never`: the way was broken |
| Asked on a satellite whose link is down, answered there at 2 s | `never`: the hub could not hear of it |
| Answered at 0.2 s, and the notice arrives all the same at 1 s | `arrived` |

### Why a notice never came

| `reason` | Meaning |
|---|---|
| `accepted_by_apple` | Apple accepted the push and no receipt came. The device may have been off, offline, or unable to run the extension. Apple does not say which, so the report does not guess |
| `no_alert_receipt` | the same, but the device displayed the question or the owner answered it there. It was in use; only the alert is missing |
| `refused_by_apple` | the token is dead, or Apple limited or rejected the push; `push_reason` has Apple's word |
| `apple_unreachable` | Apple did not answer the hub |
| `no_result` | the push was sent, but no line has the result |
| `not_sent` | the hub sent nothing to this device; `push_reason` says why if it is known, such as `no_token` (`attempt` 0 in the record) |
| `hub_down`, `link_down` | the same, for a question of a satellite: the hub was not running, or the link was down |
| `program_stopped` | the program gave the question up within the limit, before Apple had a push |
| `no_room` | the same, because 256 questions were open; its agent waited on at the terminal |
| `not_opened` | the device alerted but could not open the question, so the owner saw a notice without content |
| `only_gone` | only the note that it had ended arrived, and that was after the limit |

`settled` is false while a receipt could still arrive and change the class. That
is so as long as a push that may have reached the device has no receipt: a
`never` or a `not_needed` can become `arrived` or `late`, and an `arrived` with a
second push on its way can become `twice`. A device keeps its receipts until the
hub has them and sends them together. So once it has reported something that
happened more than 10 seconds after the push was sent, in a line behind the push
in the hub's record, a receipt that is still missing will not come. Pushes that
Apple refused or the hub never sent keep nothing open, and neither does a removed
device.

## Time

Every length of time has three numbers: `ms` is the best estimate, `low_ms` and
`high_ms` are the bounds the truth cannot leave. The class uses the bounds.

**Two lines of one host.** The longer of the wall clock and the monotonic clock.
NTP can set the wall clock back, and the monotonic one stands still while a Mac
sleeps. Neither can make a delay look shorter. Across a restart only the wall
clock is left.

**A receipt.** The device's time plus `offset_ms` is the time at the hub. The
error is `error_ms`, half the round trip, plus 10 parts per million of the time
between the alert and the arrival of its receipt, for the drift of the device's
clock: 0.9 s for a day, 2.6 s for three days.

**The order of lines is stronger than any clock.** A device cannot alert before
the hub sent the push, nor after the hub had the receipt. The bounds are cut to
that. If nothing is left, the device's clock was wrong: the two lines alone give
the bounds and `clock_conflict` is true.

| Delay as computed | Class |
|---|---|
| 1.4 s ± 0.1 s | `arrived` |
| 9.9 s ± 0.2 s | `uncertain`: probably in time, not certainly |
| 1.0 s ± 12 s, receipt after an hour | `uncertain`: the error is larger than the limit |
| any clock, but the receipt reached the hub 3 s after the wait began | `arrived`: the lines prove it |
| 3 hours ± 12 s | `late` |

**A satellite.** Its clock is taken to agree with the hub's within one second,
because both use NTP. The order of lines corrects this for each UTC day: the hub
cannot push a question before it was asked, and a satellite cannot receive an
answer before the hub had it. If that proves the clocks are further apart, only
the proven bounds count, the delays of that host become `uncertain` unless both
sides are bounded, and the fault `host_clock` names the host. An error that
stays undetected can flatter a delay by at most the time the fastest question of
that day took from the satellite to the hub. A satellite whose clock is slow
makes delays look longer.

## Restarts, gaps and damage

- A question of a run that is over ended with that run (`program`), at its `stop`
  or at the first line of the next run. Receipts for it still count.
- `gap` lines and withdrawn questions within a second of each other belong
  together: the program gave the question up. The `source` of a gap is that of
  its questions, `sources` for all of them at once, or `record` when the program
  could not write some lines.
- `seq` has no holes. A hole is `missing`, a line that does not parse is
  `unreadable`, both with the last good number before them, and the record is no
  longer `whole`. The rows use what is left. A receipt in a hole therefore shows
  as `never`.
- A line cut off by a crash whose number was used again is `torn`. Lines are
  synced before their effect, so what it described never happened, and the record
  stays whole. Only a line that is right up to a too early end counts as cut off.
  One with a damaged byte in it was written and acted on: it is `unreadable`, and
  the record is not whole, whatever became of its number.
- A file given twice is counted once (`repeated`).
- `stopped_ms` is how long the program did not run between the first and the
  last line. Questions asked meanwhile are not in any record. A crash writes no
  line, so there it counts from the last line before.

## Answers that reached a wrong or closed question

This list must be empty. It comes from a separate reading of the lines. It
shares neither the joins behind the rows nor the part of the program that
decides, so a mistake there cannot hide here; only the arithmetic of clocks is
the same. Each line is listed once, under the first rule it breaks:

| `broken` | The line says |
|---|---|
| `wrong_question` | accepted for another question than the one the device answered |
| `press_used_twice` | one press accepted for two questions |
| `no_wait` | accepted for a question that was never asked and never ended |
| `after_restart` | accepted, or handed over, by a later run. Every line names its run, so this needs no `start` line |
| `second_answer` | a second press accepted for one question |
| `after_end` | accepted after the question was resolved, or handed over after it although the agent did not drop it (`lost`) |
| `after_expiry` | accepted more than a second after its lifetime |
| `not_answerable` | accepted for a question devices could only look at |
| `revoked_device` | accepted from a removed device. Only the hub's record has removals, so for a satellite's answers the order of the hub's lines decides, or else both clocks |
| `never_received` | accepted, but no line says that a device sent it |
| `handed_without_commit` | handed to the agent without having been accepted |
| `handed_other_press` | another press handed over than the accepted one |
| `handed_twice` | handed over twice |
| `applied_without_commit` | the device was told `applied` or `started`, but nothing was accepted |
| `question_reused` | the same identifier asked twice |

`certain` is false when something else could explain the line: a damaged place
before it, the clocks of two hosts, a satellite's record that ends too early, or
a hand-over of which the program itself does not know the end (`unknown`). Such
answers are counted in `unproven`, not in `wrong`.

`complete` is true only when the list proves something: no record is damaged,
every linked host's record was given, and none of them is older than the hub's.
A record is too old when the hub pushed a question that no record asked, or
passed on an answer of which the host's record says nothing, unless it was
refused or that record goes on for two minutes after it. When `complete` is
false, an empty list is not proof, and the text says so. Tests and trials are
audited as well: a wrong answer there is just as wrong.

Answers that came too late and were refused are the rule working. They are
counted in `refused`.

## Totals

- `by_question` takes each question once, with its best device, in the order
  `arrived`, `twice`, `uncertain`, `late`, `never`, `not_needed`. It answers "was
  I told?". `by_kind` and `by_device` answer "does this device work?".
- The share is `arrived` of all rows except `not_needed`. `twice`, `uncertain`
  and `never` all count against it.
- The 95 % interval is Wilson's. All rows of one question count as one trial,
  because the devices share the hub, the network and the owner. It assumes that
  questions are independent. A single outage that hits several questions in a row
  makes the true uncertainty larger.
- Below 20 questions there is no percentage, only the count and the interval in
  whole percent. Eight of ten means "49 to 94 %".
- `percent` is never rounded up to 100 while one is missing.
- Percentiles are values that were measured, by nearest rank. The 90th is given
  from 10 values on and the 95th from 20. Next to them stands how many could not
  be measured. A `never` has no delay, so read the times together with the share.
- `press_to_decision` runs from the press on the device to the line that accepts
  the answer, `press_to_resume` to the agent being seen at work. The press is the
  time in the signed answer, corrected like a receipt.
- An allowed call that outlasts the hand-over ends as `started`. It is counted
  by what the agent said when the call had ended (`proved`): as `applied`, or as
  `lost` when somebody at the terminal had been faster. Without such a line it
  stays `started`, a count of its own that enters neither the times nor the
  shares of the surfaces, because nothing proves that the device was the one.

## What the records cannot show

- **Raising the wrist.** No device reports it. `shown` is the app displaying the
  question. The nearest measure of the goal "about 10 seconds" is
  `press_to_resume` plus the time the owner needed to read and press.
- **Whether the owner saw or heard the alert.** A receipt proves that the
  extension ran, not that a Focus, a silent phone or a pocket let it through.
- **Whether the iPad app was closed.** The records do not have it.
- **Agents the program did not notice,** and questions asked while it did not run.
- **A device that has no push token,** as long as the hub writes nothing about
  it. Questions that ended fast then count as `not_needed` on that device, and
  only the slow ones as `never`. With a line of `attempt` 0 all of them are
  `never`.
- **An alert Apple delivered twice for one attempt number** (see above).

## JSON

`report.to_json()` is one object. All times are milliseconds. Times of day are
since 1970 in UTC. A *span* is `{"ms","low_ms","high_ms"}`: `ms`, `low_ms`,
`high_ms`. All spans of a row count from the moment the agent began to wait.
Fields that do not apply are `null`. Identifiers are hex. New fields may be
added; `v` changes when the meaning of one does.

| Field | Meaning |
|---|---|
| `v` | 1 |
| `since_ms`, `until_ms` | the range that was asked for |
| `utc_offset_minutes` | for printing |
| `limit_ms` | 10000 |
| `includes_tests` | true: tests were counted, this is not a score |
| `questions`, `without_device` | real questions; of these, without a paired device |
| `excluded` | `test`, `trial` |
| `rows` | see below; oldest question first |
| `totals` | see below |
| `audit` | `checked` accepted answers; `wrong` and `unproven` different answers in `found`; `complete` |
| `records` | one entry for each record |
| `faults` | what weakens the comparison |

A row:

| Field | Meaning |
|---|---|
| `question`, `asked_ms` | identifier; time of day on the asking host |
| `host`, `host_name`, `agent`, `source`, `kind`, `answerable` | from the wait |
| `device`, `device_kind` | `phone`, `tablet`, `watch` |
| `sent`, `pushes` | span to the first push; number of pushes that asked |
| `apple`, `push_reason` | `accepted` if Apple took any, else its last answer: `gone`, `limited`, `rejected`, `unreachable` |
| `received` | how often the device alerted for them |
| `notice` | span to the first alert that could be opened; `null` for one that could not |
| `clock_conflict` | true: the time of the alert contradicts the lines, which were used instead |
| `reported` | span to the arrival of the receipt, also for an alert that could not be opened |
| `shown` | span to the app displaying it |
| `pressed`, `answer_received`, `decided` | spans of this device's answer: the accepted one, else the last |
| `outcome`, `surface` | `{"result","detail"}`: `result` and `detail` as in the contract; where the person pressed |
| `handed_over`, `handed`, `resumed` | only for the accepted answer: `applied`, `started`, `lost`, `unknown`; `resumed` is the time at which the agent was seen, not that of the line |
| `proved` | only for a `started` one: `applied` or `lost`, what the agent said about it later |
| `ended` | `by` and the span `after`; `by` is `device`, `terminal`, `expiry`, `agent_gone`, `no_room` or `program`; `null` while open |
| `class`, `reason`, `settled` | above |

`totals`:

| Field | Meaning |
|---|---|
| `notices` | tallies `by_question` and `all`; lists `by_kind` and `by_device` of `kind`, `device`, `tally`; `mirroring` watches |
| a tally | `questions`, `rows`, one count for each class, `unsettled` (a later receipt could change the class), `share` |
| a share | `count`, `of`, `percent` or `null`, `low_percent`, `high_percent` |
| `wait_to_first_notice` | one value for each question that needed a notice |
| `wait_to_notice` | one value for each row that needed a notice |
| `press_to_decision`, `press_to_resume`, `wait_to_resume` | for answers of devices; the last two only if the agent took them |
| each of these | `measured`, `unsure` (error above the limit), `missing`, `median_ms`, `p90_ms`, `p95_ms`, `max_ms` |
| `answers` | `applied`, `started`, `lost`, `unknown`, `unfinished` (no line has the end); `surfaces`; `ends`; `refused` |
| `surfaces` | `name` and `share` of the questions a person answered; `terminal` is one of them |
| `ends` | `device`, `terminal`, `expiry`, `agent_gone`, `no_room`, `program`, `open` |
| `refused` | `late`, the sum of `answered`, `answered_at_terminal`, `expired`, `withdrawn`, `unknown_question`; then `changed`, `not_offered`, `needs_more_trust`, `unauthorized`, `malformed`, `host_unreachable` |

An entry of `found` has `broken`, `certain`, `record`, `seq`, `at_ms`,
`question`, `request`, `device`.

An entry of `records` has `name`, `hub`, `host`, `lines`, `first_ms`, `last_ms`,
`starts`, `crashes`, `stopped_ms`, `gaps`, `trials`, `renumbered` (how often the
numbering started over; lines lost right before that cannot be noticed) and
`whole`.

An entry of `faults` has `what`, `record`, `after_seq` and `amount`. For each
record and each kind of damage the first 100 places are listed; the last of them
also has the amounts of all that follow.

| `what` | `amount` |
|---|---|
| `unreadable`, `missing`, `torn`, `repeated` | lines |
| `too_many` | the oldest lines, not used because the record is too long |
| `begins_late` | lines before the first one given |
| `unwritten` | times the program noted that it could not write its record |
| `disorder` | places where the numbering goes back |
| `clock_moved` | the largest step of the host's clock in ms; a host that slept looks the same |
| `host_clock` | ms by which a satellite's clock is off at least |
| `no_record`, `no_hub`, `second_hub` | 1 |
| `no_wait` | questions that are on record, but not when they were asked. A refused answer to an unknown question is not counted: a device can name any |
| `no_pairing` | devices |
| `stray_receipts` | receipts that contradict the push they name; not used |
| `device_clock` | receipts with an impossible time |
