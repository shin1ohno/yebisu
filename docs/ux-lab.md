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
scripts/ux-lab/sealed.py         tasks no designer has seen: totals only, five runs
  jail.py submission.py vault.py the room, the lines to read, the private folder
  situations.py example_…py      how a private set is written (both public)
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

A second set of fleets, tasks and seeds is held by a separate session and is
never in this repository. That session builds the submitted commit itself, runs
it and 2c5fd08 on its own tasks, and gives back totals. A design that wins here
but not there (its verdict is neither "better" nor "the goal is shown") is out: it
learnt the open tasks and not the work.

```
sealed.py make --folder P --situations P.py --lab-from REV    the set, and 2c5fd08's runs on it
sealed.py seal --folder P --to FILE --key K --new-key         a copy for outside the container
sealed.py run  --folder P --commit REV --design JSON --last HASH
sealed.py log  --folder P
sealed.py open --from FILE --folder P --key K                 back from the copy
```

### How the separate session works

1. It checks out the commit whose lab it trusts and stays on it; `git fetch` alone
   brings the submissions. It needs root on Linux on x86_64 (`sudo python3 -I -B
   scripts/ux-lab/tests/room.py` says whether the room of `jail.py` holds there), the
   crates in Cargo's cache (`cargo fetch` in the checkout; a submission with other
   crates does not build until it fetched those too), and `YEBISU_UX_WORK` of its own.
2. It writes a situations file outside every repository: at least 12 kinds, each a
   function that takes a fleet of the lab (from a seed nobody knows) and changes it
   with `situations.py`. `example_situations.py` shows the form with 14 kinds; it is
   public, so a set made from it is worthless and `make` wants `--throwaway` for it.
   Hosts, times, questions, words, goals, devices and persons are data: another
   mix of situations needs no change in Rust.
3. `make` writes 20 fleets of each kind (`--seeds`, 5 at least), runs 2c5fd08 on all of
   them with two people each (`--people`), and shows this session alone how the simulated
   user copes and how many of the words are public. The line it prints may be published:
   `commitment` fixes the set and tells nothing of it. A run took 18 s of one core, so
   the 480 runs of 12 kinds take about 40 min on four free cores, once for 2c5fd08 and
   once for each submission. Fewer do not answer the question: with the error rates of
   the public example, "no more errors" is shown for a design that makes just as many
   as 2c5fd08 in 8 % of resamplings with 70 runs, 22 % with 140, 40 % with 280 and
   72 % with 560.
4. It seals the folder after `make` and after every run, and stores file and key in
   two places outside the container (AES-256 by openssl, with a MAC).
5. It runs what it is given and passes on standard output, nothing else.

### What an answer holds

Time and touches against 2c5fd08 as ratios with bounds (`stats.py`: one-sided
90 %, whole seeds drawn), errors and missed agents a run on both sides, all with
two digits and none above 3.0, which means "three or more"; the number of runs, whether each part of the goal is shown (a third of
the time, half the touches, no more errors within 0.05 a run), a verdict, how
many of the five runs are used, and the hash of the log. Situations are weighed
like the open task with their goal, and those of one goal share its weight. The
bounds are about other fleets and people in *these* kinds of situations; they
say nothing of kinds nobody wrote.

### Rules the program keeps

- **The lab is the trusted commit's.** Tasks, person, score, GPUI patch, clock,
  Cargo's configuration and the toolchain come from `--lab-from`, compared by content;
  the submission gives the product, and that is `PRODUCT` in `lab.py`: `crates/`, `assets/`,
  the two Cargo files and what the sources take in from elsewhere, byte for byte as Git
  has them. No other file of it is there when the lab is built, so what decides the build
  is either the trusted commit's or on the list of `submission.py`. The program refuses to work from
  any other version of itself. The lab uses a few names of the product (`shell::design`, the app's own
  controls), so a set gets old: a product that renamed them no longer builds in it.
- **Five runs in all.** The first record of a submission makes the run count, also
  when it breaks off afterwards; what ends before (no build, unknown design, 2c5fd08
  not repeating its records) does not. The same commit and design again gives the
  old answer. `make --continues OLD` carries the count to a new set.
- **The log is a chain**: each line has the hash of the line before, the commit, the
  design's hash, the time and the totals.

### What it protects against, and what not

| Against | How | Not covered |
|---|---|---|
| Designs fitted to the open tasks, by plan or by accident | the set is written and drawn elsewhere, five looks, totals with two digits | five answers are still a little to learn from; a set close to the public example is no secret |
| A submission that reads the set, while it is built or run | it is compiled and run in a room (`jail.py`): no network, no variable of the session, another user without rights, only system folders, crates and its own program to see; tasks come through pipes, so no file of the set exists there | the tasks it is being given are in its own memory; a hole in the kernel |
| A submission that leaves a note for its next process or run | each room has a file system, processes and a network of its own; what no namespace covers is forbidden by a filter of system calls: keys of the kernel, sockets to the host of a virtual machine, `io_uring`, new user namespaces | programs of one machine can still tell each other something by its load, by locks on system files and by which files are in memory; the last can outlast a room |
| A submission that prints or sends the set | no network; output is searched for RECORD lines and thrown away; a record that no lab writes (numbers without measure, below zero, no numbers) is a failed run | a submission that makes up its records can choose the eight numbers of its answer: some 60 bits, seven letters, with each run |
| A submission that brings its own compiler, or a file that rewrites its sources | nothing but `PRODUCT` is taken from it, no attribute of Git is applied, and the trusted commit names the compiler | what `submission.py` lists (`Cargo.toml`, a build script) and the reader lets pass |
| A made-up record | the lab names each job with a random word for that process; a record without it ends the run as failed | product and lab are **one program**: code that goes through its own memory or replaces standard output can change its record |
| A submission that behaves differently in the lab | `submission.py` lists every changed line that names the lab, asks for its surroundings, touches files or the network, prints, or goes around the compiler, in every file of Rust and wherever it stands between comments; without `--read` nothing is built | **it can tell that it is in the lab, and that it is in the room.** The list points at the usual ways, it proves nothing; a purpose hidden in ordinary code, or a call to older code that does such things, is found by reading the commit or not at all |
| A log that was improved afterwards | the chain shows a changed or missing line; `--last` with the hash of the last answer refuses an older copy | the separate session owns its folder: it can write a new chain, or run outside of the program. Only the hashes in earlier answers would show it |
| A lost container | the sealed copy | runs after the last copy; without the key the set is gone |
| A changed set | `commitment` covers every file that decides a result | a poor set: whoever writes the situations decides what is asked |

The owner's recordings that are held back lie in `recordings/` of the private
folder and are sealed with it; no command uses them yet.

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
| `agents_first`, `oldest_first`, `by_need`, `host_list`, `ask_on_row` | the sidebar and the rail |
| `next_bar`, `counts` | who is next, and how many, at every width |

These hold for every design, so no score can buy them away: an answer is typed
only into the question it was read with; a card that has just moved or changed
takes no tap; nothing moves under a finger; an answer that outlives its question
says so on its button. `cut_answers` alone switches a rule off, to measure what
it costs: answers stand only beside a question the card shows whole.

`lab.py build --tests` keeps the app's own tests in the lab's program; run it
without the virtual clock. `ux_lab/cards.rs` tests the cards against hosts.
