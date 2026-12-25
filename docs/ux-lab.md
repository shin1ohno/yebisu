# UX lab: measured designs of the complete app

The lab runs the complete yebisu app on Linux without a display, against a
simulated fleet of 50 agents, in simulated time, and lets simulated users carry
out fixed supervising tasks on many designs. It exists to choose which designs
to refine, and to give every later UI change a before/after report in taps,
time, errors and missed agents.

**Simulated scores choose; they are never the result.** The result is the
owner's own time, taps and mistakes on a real iPad, old build against winner.

## What is real and what is modelled

| Part | In the lab |
|---|---|
| Views, layout, hit testing, gestures, input path, Herdr 2 client, connection worker (8 ms), status poll (1 s), UI poll (33 ms), document sync | the app's own code, unchanged |
| Pixels | GPUI's own renderer on software Vulkan |
| Terminal font | the app's own SauceCodePro files |
| UI font, Japanese font | **stand-ins**: Inter for SF, Noto Sans CJK JP for Hiragino. Apple's fonts may not be used here |
| Time | a virtual clock under every thread (`scripts/ux-lab/virtual_clock.c`): waits keep their length and cost no real time; the same seed gives the same run |
| Hosts and agents | simulated at the socket: herdr-core's framing and documents, invented content |
| Software keyboard, its row of keys, IME, edit menu, search panel | UIKit on the iPad, so **modelled** (`ux_lab/hands.rs`) and labelled so in every report |
| The person | modelled from public timing data until the owner's recordings arrive (`ux_lab/person/`) |

Nothing here proves real IME, hardware keyboard or VoiceOver behaviour
(AGENTS.md says the same of the Simulator).

## Parts

```
scripts/ux-lab/lab.py            build a lab from the working tree or any commit; run it
scripts/ux-lab/virtual_clock.c   simulated time for every thread
scripts/ux-lab/gpui-lab.patch    exposes what a frame drew; behaviour unchanged
scripts/ux-lab/tournament.py     a night, or two commits compared: the commands
  genome.py space.json designs/  what a design is, its values, the written-down ones
  jobs.py night.py               lab processes; rounds, shards, ranking
  stats.py report.py             bounds, veto, effects; Markdown and JSON
.github/workflows/ux-lab.yml     the night on 20 machines; before/after on a pull request
crates/yebisu/src/ux_lab/        compiled only with cfg(ux_lab)
  fleet.rs agent.rs face.rs      agents on a plan, their keys and their looks
  world.rs host.rs               the machines and the log; a machine on a socket
  screen.rs sight.rs hands.rs    launch and pictures; what is visible; touch and keys
  person/                        timing, noticing, reading, slips, decisions
  tasks/                         fleets from a seed, tasks, one run, its score
  catchup.rs                     checks of the summary, the finder and lost hosts
crates/yebisu/src/shell/design.rs   the switchable design; default = today's app
```

### Rules for every part

1. A commit without the lab (2c5fd08) is built with the same lab files. No task,
   person or score may know which design it is looking at.
2. The person learns about the world only through `Look` (what is drawn) and what
   the person already did. Ground truth (`World`) is for scoring only.
3. A practised user knows what a control *does* from its name (`Knows` table in
   `person/knows.rs`) but must first *see* it: found by eye at a cost, large and
   clear enough, not covered. A design that hides or shrinks something pays.
4. Every touch lands with a finger's scatter and is hit-tested by the app itself.
   Misses, wrong rows and rows that moved are the app's own reaction, not a formula.
5. All randomness comes from the run's seed; designs in one comparison share seeds.

### Records

One run = one design x task x device x person x seed, one JSON line:

```json
{"design":"…","task":"clear-ten","device":"pro13","person":"desk_expert","seed":7,
 "done":true,"seconds":41.2,"idle_seconds":0,"taps":21,"keys":10,"scrolls":2,
 "errors":{"wrong_answer":0,"wrong_agent":0,"stray_keys":0,"dead_taps":1,"wrong_taps":0},
 "missed":0,"notice_seconds":[3.1],"answer_seconds":[4.0],
 "steps":[["look",0.4],["tap",0.6]]}
```

`YEBISU_UX_JOBS` names a file with one job per line, `{design, task, device,
person, seed}` and, when wanted, `name` (what the record calls the design) and
`pictures` (a folder for the first and the last screen). Each job gets an app
of its own and prints one line `RECORD {..}`; a job that breaks prints a record
with `error` and ends the process.

- `done`: the world is as the goal wants it. A wrong answer ends its question
  too, so it counts here and is told in `errors`.
- `idle_seconds`: the part of `seconds` before the first question could be
  answered (nobody had asked, or the host was away). No design can shorten it.
- `answer_seconds`: from each question, or the start of the task, to its right
  answer. `notice_seconds` is what the person says; this is the fleet's log.
- `missed`: questions open for ten seconds or more at the end that the person
  neither answered nor noticed; after a catch-up, agents missing from the
  report or with a wrong state in it.

`taps` are touches on the glass outside the software keyboard; `keys` are touches
on the software keyboard or its row and presses of a hardware key. Both are
reported; the goal counts taps + software keys together, because both are taps
to the owner. An error is anything that reached the wrong agent, a wrong answer,
input nobody asked for, or a waiting agent left unnoticed at the end.

### Tasks

Every fleet has five hosts, two to four spaces each, 50 agents (Claude Code,
Codex, Gemini) and five shells, with invented names that resemble each other,
in English and Japanese. The same seed gives the same fleet.

| Task | What the owner is given | Done when |
|---|---|---|
| `notice-one` | reads one agent; 5 to 45 s later another one asks | it is answered |
| `clear-ten` | ten wait on at least four hosts, every kind of question; three more begin | ten are answered |
| `morning` | 7 wait, 5 failed, 14 finished since last night | the report is given |
| `find-back` | two half-remembered words of one title | it was shown, and the first terminal is again |
| `compare` | two agents of one tab | both were shown at once, one alone at the end, no new terminal left |
| `start-agent` | a host and a program | it runs in a new space there |
| `prompt-ja` | a long Japanese prompt, a screenshot on the clipboard | the named agent got both |
| `copy-line` | an identifier in an agent's output | its line is on the clipboard |
| `open-link` | part of an address in an agent's output | the app opened it |
| `recover` | the shown host goes away for 8 to 20 s; an agent asks meanwhile | it is answered |

Two agents of `clear-ten` ask for the same command in two folders, right in one
and wrong in the other. The status report has the words the real integrations
send, which seldom hold the command, so a design has to show the terminal's.

### Score

For each task the ratio of a design to 2c5fd08 on the same seeds: geometric mean
of time and of taps, difference of error rates. Tasks weigh as `tasks/weights`
says (the daily chain notice-read-answer weighs most). A design with more errors
or more missed agents than 2c5fd08 (one-sided 90 % bound) is out whatever its time.

### Bad designs that must lose

`hidden-waiting` (waiting agents get no mark) and `tiny-targets` (14 pt buttons)
are in every tournament. If either is not clearly worse than 2c5fd08, the night's
ranking is void: the simulated user is not failing the way a person fails.

## A night

```
lab.py build --fast --name after; lab.py build --fast --name before --commit 2c5fd08
tournament.py night --lab W/after --baseline-lab W/before --folder F --designs 1000 --minutes 60
tournament.py compare --before-lab W/a --after-lab W/b --before REV --after REV --folder F
```

| Round | Designs | Settings (task x device x person x seed) |
|---|---|---|
| 1 | 1,000 and more: today's app, `designs/*.json`, last night's best with changes and mixtures, random ones | 2 tasks x 2 devices, 4 seeds |
| 2, 3 | the best quarter, then the best sixteenth | every task on 2, then 6 new seeds; device and person rotate |
| 4 | 12 finalists, today's app, the controls, and the best one without each of its fields | every task on 24 seeds no ranking ever used; the best one and today's app on 48 more |

- A design is the fields that differ from `Design::default()`; its id is a hash
  of them. The lab is asked for its fields and refuses what it does not know:
  a switch needs no entry in `space.json`, a number or a choice does.
- Time is `seconds` less `idle_seconds`, the part of a run in which no agent
  waited yet and there was nothing to do. A record without it counts whole.
- Ranking: half the way to a third of the time, half the way to half the taps
  (both in logs; what goes beyond a goal counts a quarter), less 2 for each
  error and each missed agent more per run.
- Bounds are one-sided 90 %, from a bootstrap over whole seeds, widened for few
  seeds. Errors and missed agents share the 10 % risk of the veto; the rank
  rounds take a design out only at 99 %. "No more errors" means: at most 0.05 more
  a run, by the upper bound.
- Only the first of the ranking can be proposed, and only when the fresh seeds
  show it better than 2c5fd08 and than today's app. The other finalists start
  the next night.
- A run that crashes, stands still or does not reach its goal counts as three
  times the baseline and as an error. A run the time did not allow counts as
  not run, and the report says how many.
- The ranking is also void when a run gives another record on its second try, or
  when the simulated user fails half of the baseline's runs.

## Sealed runs

A second set of tasks, fleets and seeds, and part of the owner's recordings, are
held by a separate runner and are never in this repository. The runner builds the
submitted commit itself, returns totals only, and logs and limits its runs. A
design that wins here but not there is out.

## Fitting to the owner

`person/` starts from `ux_lab/person/priors.json` (each value with its source).
`scripts/ux-lab/fit.py` turns a recording's event list (time, touch, place, what
was on screen) into the parameters that recordings can constrain, holds back a
part of the recordings, and reports how well the fitted user predicts the held
back times and mistakes. Until then every report says "public timing data".

## Contract between tasks, person and screen

- `ux_lab/goal.rs` holds what a person sets out to do (`Goal`), what the person
  believes at the end and did on the way (`Outcome`).
- `tasks/` makes a fleet and a `Goal` from a task's name and a seed, scores the
  `Outcome` against the fleet's own log, and writes the record.
- `Meant::after_reading` are words as the terminal shows them, each in one row
  from 54 columns on. Compare them without spaces: the terminal sets Japanese
  characters apart, and Japanese beside Latin letters is read as two texts.
- `mind/` pursues a `Goal` through `Screen` alone:
  `pursue(&mut Screen, &mut Person, &Goal, limit: f64) -> Outcome`.
- `person/` knows how long acts take and how they fail; it knows no goal.

## Designs of the waiting list

`shell/attention/` draws the agents that wait. A design chooses with these
fields of `shell/design.rs`; the others are described there.

| Field | Choice |
|---|---|
| `inbox` | `none`, `sidebar` (top of the list), `main` (over the terminal), `dock` (one at a time under it) |
| `card` | `full`, `two_lines`, `one_line` |
| `labels`, `stacked_buttons`, `first_wider` | the words and places of the answers |
| `guard_ms`, `undo_ms`, `linger_ms`, `leave_at_once` | when a tap counts, when it is typed, when its card goes |
| `question_form`, `subject_size` | `whole`, or `facts`: what a permission prompt of Claude Code, Codex or Gemini CLI wants to do, the command or file large, the folder, and every line that is not a known fixed one (`core/ask/facts.rs`) |
| `labels`: `verb` | "Allow", "Always allow" with its scope, "Deny" for the answers of those prompts, always at the same places (`core/ask/short.rs`) |
| `risk_mark` | a command that destroys, publishes or runs a download says so in words on red (`core/ask/risk.rs`, which reads it as a shell does: `core/ask/shell.rs`) |
| `alert`, `status_events` | the request sound, and a flash, when an agent of Herdr 2 begins to wait; its status as soon as the host tells of it |
| `whole_tab` | an agent opened from a list comes with the other panes of its tab |
| `agents_first`, `oldest_first`, `by_need`, `host_list`, `ask_on_row` | the sidebar and the rail |
| `next_bar`, `counts` | who is next, and how many, at every width |

These hold for every design, so no score can buy them away: an answer is typed
only into the question it was read with; a card that has just moved or changed
takes no tap; nothing moves under a finger; an answer that outlives its question
says so on its button. `cut_answers` alone switches a rule off, to measure what
it costs: answers stand only beside a question that was shown whole.

- What a card leaves out it counts, and it offers "Show all to answer". Then a
  card in a list has every line; in the dock the name, the verb and the mark
  stand still, the words scroll, and the answers come when their end was on the
  screen (`Reading` in `attention/state.rs`: what the last frame showed, not an
  estimate).
- A question of which the terminal hides a part has "Open to reply" and no
  answers, and so has one of which nobody can tell where it begins on a full
  screen.
- Whether words fit is measured with the text system that draws them
  (`shell/measure.rs`).
- The mark of `risk_mark` stands on every card and pad, also where the command
  has no room. No mark never means that a command is safe.

The faces of the agents (`face.rs`, `tasks/questions.rs`) are those of Claude
Code 2.1.358 and Codex 0.180.0, drawn by the programs themselves, and of the
sources of Gemini CLI, all of December 2026. `core/ask/prompts/` holds the
screens the reader is tested with. `core/ask/dialog.rs` finds a question by the
columns its program keeps for itself, so that no row of a command can begin or
end it. When a program changes its prompts, the reader takes them for unknown
and shows them whole until both are brought up to date.

In a low terminal Claude Code closes its empty rows, leaves out the folder
without a word (the card then says that it may be missing), then leaves out
lines at the top and says how many; Codex cuts its question from below and says
`[… 37 lines] ^a view all`. (In the lab those lines stand above the edge
instead: `face.rs` says why.)

With the facts form the dock asks first what takes a tap and then what takes
words, but always what the terminal above it asks. While its owner writes there
it steps aside, and puts the keyboard away afterwards. It keeps 160 points of the
terminal free above the software keyboard: it takes one line there, and a tap on
it puts the keyboard away.

`lab.py build --tests` keeps the app's own tests in the lab's program; run it
without the virtual clock. `ux_lab/cards.rs`, `ux_lab/facts.rs` and
`ux_lab/whole.rs` test the cards against hosts; `ux_lab::whole::pictures` draws
one command on a card.
