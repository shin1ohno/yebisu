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
scripts/ux-lab/web/              the same app in a browser; the comparison page
scripts/ux-lab/fit.py            the person fitted to the owner, from runs and timings
  fitting.py foretell.py         the most likely numbers; how well they foretell unseen runs
  gaps.py gaps.json              what happens between two touches
  recording.py watching.py       timings out of a screen recording, on the owner's machine
  touching.py                    which changes of the picture were touches
  owners.py                      made-up owners and films, to test the above
scripts/ux-lab/measured.py       both screens compared, out of what the app wrote down
  measure_check.py               how far that is off, with the lab's people
scripts/ux-lab/sealed.py         tasks no designer has seen: totals only, five runs
  jail.py submission.py vault.py the room, the lines to read, the private folder
  situations.py example_…py      how a private set is written (both public)
.github/workflows/ux-lab.yml     the night on 20 machines; before/after on a pull request
crates/yebisu/src/ux_lab/        compiled only with cfg(ux_lab)
  fleet.rs agent.rs face.rs      agents on a plan, their keys and their looks
  world.rs host.rs               the machines and the log; a machine on a socket
  screen.rs sight.rs hands.rs    launch and pictures; what is visible; touch and keys
  search_view.rs                 stand-in for UIKit's search panel
  web.rs                         the browser's entry, compiled only there
  person/                        timing, noticing, reading, slips, decisions
  mind/                          what the person knows, sees, chooses and does
  tasks/                         fleets from a seed, tasks, the practice, one run, its score
  trace.rs                       the touches of a run, and its film
  catchup.rs                     checks of the summary, the finder and lost hosts
crates/yebisu/src/shell/design.rs   the switchable design; default = today's app
  design/new_screen.rs switch.rs    the proposed one in the app; Settings changes to it
```

### Rules for every part

1. A commit without the lab (2c5fd08) is built with the same lab files. No task,
   person or score may know which design it is looking at.
2. The person learns about the world, and about the design, only through `Look`
   (what is drawn) and what the person already did, in the run and in a practice
   before it. Ground truth (`World`) is for scoring only.
3. A practised user knows what a control *does* from its name (`Knows` table in
   `mind/knows.rs`) but must first *see* it: found by eye at a cost, large and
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
 "answers":[{"kind":"allow","seconds":4.0,"touches":2}],
 "steps":[["look",0.4],["tap",0.6]]}
```

`YEBISU_UX_JOBS` names a file with one job per line, `{design, task, device,
person, seed}` and, when wanted, `name` (what the record calls the design),
`pictures` (a folder for the first and the last screen), `person_file` (below),
`repeats` (the share of repeated questions, below),
`fresh` (the app as a launch leaves it and no practice, as on the comparison page),
`touches` (adds every touch and step to the record), `film` (`trace.rs`) and
`measure` (a folder for what the app itself writes down, `measure_check.py`). Each job gets an app
of its own and prints one line `RECORD {..}`; a job that breaks prints a record
with `error` and ends the process.

- `done`: the world is as the goal wants it. A wrong answer ends its question
  too, so it counts here and is told in `errors`.
- `idle_seconds`: the part of `seconds`, before the last question, in which
  nobody could be answered (nobody asked, or the host was away). No design can
  shorten it.
- `answers`: what each answer cost since the one before, by kind: `allow` (let an
  agent do something or not), `choose` (between explained ways), `write`. The
  report shows the kinds one by one.
- `answer_seconds`: from each question, or the start of the task, to its right
  answer. `notice_seconds` is what the person says; this is the fleet's log.
- `missed`: questions open for ten seconds or more at the end that the person
  neither answered nor noticed; after a catch-up, agents missing from the
  report or with a wrong state in it. A name cut by its row counts when what is
  left of it, with the place if that was read too, fits one agent alone.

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
| `clear-ten` | ten wait on at least four hosts, every kind of question; three more begin | all thirteen are answered, so that no design gains by what it puts last |
| `morning` | 7 wait, 5 failed, 14 finished since last night | the report is given |
| `find-back` | two half-remembered words of one title, and who is on the screen now | it was shown, and the first terminal is again |
| `compare` | two agents of one tab | both were shown at once, one alone at the end, no new terminal left |
| `start-agent` | a host and a program | it runs in a new space there |
| `prompt-ja` | a long Japanese prompt, a screenshot on the clipboard | the named agent got both |
| `copy-line` | an identifier in an agent's output | its line is on the clipboard |
| `open-link` | part of an address in an agent's output | the app opened it |
| `recover` | the shown host goes away for 8 to 20 s; an agent asks meanwhile | it is answered |

With `repeats` (0 when missing; `tournament.py ... --repeats 0.2`) that share of the
thirteen questions of `clear-ten` is asked by two or three agents in the very same
words, all from the start: 3 questions at 0.2, 5 at 0.4, the most there is. They
take the place of other commands, and the rest of the fleet stays as it is.
**Nobody knows how many questions of real work are the same**, so results are
given for several shares and none of them is the result. What agents repeat is
made up too (`SAMES`, `SPLITS` in `tasks/questions.rs`): of seven commands five are
harmless, one the owner would allow for good, and one the app marks; in one
group of four the command is wrong in the folder of its last agent, and only the
agent's place says so. Real agents often give their own reason for the same
command; then the questions are not the same, and the share is smaller than
the share of the commands.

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
  waited and there was nothing to do. A record without it counts whole.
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

## How the person decides

After every look the person (`mind/`) lists the ways it can see towards the next
step: answer the question on the terminal, answer on a card, open a row, a card,
"Next" or a space, go back to the cards behind the number of those who wait, wait
for what comes by itself, open a closed list, look further. Each has the seconds
a daily user expects of it: finding it, the way of the finger, the screen's
reply. The shortest is taken. The expectations are corrected in the run: how long
a terminal takes to come, how often a card held the whole question, how long one
took there and in its terminal, whether the keyboard and the next agent come by
themselves.

**What a daily user has learned of a design** is not written anywhere: nobody
tells the person what a design does. Before its first run on a device a process
lets a person answer two questions with it in another fleet (`tasks/practice.rs`).
From there come the first expectations, whether the next agent opens by itself,
and whether the top of the list shows who waits. Where it does not, as in
today's app with its hosts above the agents, the list was left at the agents
before the task began, for the app keeps its place. Not after a return
(`clear-ten`, `morning`), and not by the newcomer, who has had no practice.

What a daily user knows beforehand is the same for every design:

- `knows.rs`: what each control does, which words mean waiting, and that lists of
  agents have those who wait first, so that a row that does not wait ends the search
  (and that the list goes back to its top after it). When only the one just
  answered is left there, the person looks whether it goes;
- `label.rs`: "Allow", "Yes, proceed" and "Yes" are one answer, so are "Always
  allow" and "Yes, and don't ask again", "Deny" and "No". Words are compared whole;
- what the programs and the cards say in the same words every time (`FIXED` in
  `knows.rs`) takes one fixation, and lines without a letter or digit none; only
  what differs is read. Terminal and card are read in the same way, from the line
  next to the answers upwards until it is clear what to answer;
- a tap that changed nothing is repeated; a clock or a spinner is no change. A
  finger beside an answer sees what came of it, also when it answered another card;
- a page or a sheet opened by a finger gone astray is closed again;
- of a split tab, the pane with the coloured frame takes the keys;
- an agent opened from AGENTS stands alone; its space shows both panes, once the
  keyboard, and in a narrow window the list, are out of the way;
- a card is cut off when one of its edges is out of sight, and not because it is
  the last one in view; it is moved into view, or the software keyboard is put away;
- a question cut off by a low terminal: with an answer pad the keyboard goes, which
  nobody needs then; without one the page is moved, because the answer is a key.
  Nobody leaves a question that is before the eyes for another one;
- nobody stops while somebody is seen to wait, whatever the count says, and nobody
  waits on when two rounds through the lists show that nobody is left;
- a button of the answer pad is taken when its words are the right ones, and its
  digit, if it has one; else the person looks twice and uses the keyboard.
  Explained options are read before one is taken, wherever the explanations stand;
- a name of which a row leaves less than some twelve letters is not enough to
  report an agent: then its place is read too;
- the page that greets a return is put aside before a task that is no return;
- a narrow control beside one that closes an agent is left alone if there is another way;
- whose question it is, where the folder decides and its words do not name it
  (`Meant::by_place`): from the title, the row that was opened or the card, for one
  look at it. Who takes the agent for another mostly answers by the command alone;
- a card for several agents is read from its answers upwards too, every agent on it
  and then what they ask; who must not have the answer of the others is left out
  with a tap, and where no answer is for all the card is taken apart. One row in
  five is taken for the one that was read before it (`overlooks_row`, judgement):
  this is how a card for several is answered for one that should be refused. On
  a card of its own nobody overlooks the folder that stands there, so this counts
  against the shared card alone.

**A question that was answered for another agent a moment ago** costs less in every
design, and most in those that ask it again and again, as today's app does: it is
recognised. Its words are passed over 1.9 times as fast as new ones (readers who
look for something in a text they have just read: 162 and then 85 ms a word; 1.6
times in ordinary reading), and the thought before the answer is a choice among
known answers, 0.3 s in place of 1. The last is judgement: judgements of half a
second get only 12 to 16 % faster the second time, and the keystroke-level model
drops a thought that the one before has done. The short end is taken, because
the less the second answer costs, the less a design gains by asking once. Where
the folder decides, the same command in another folder is no known question.

**What the person does not know** is that a design leaves something out. A card
that says so ("3 more lines", "…", no answers) is opened. When the folder or the
change is missing without a word, four of five people answer by the command or
the file alone (judgement), and are wrong as often as that is wrong.

A change is noticed by its size, colour, motion and distance from the eye; every
30 s the person looks the app over anyway. A tone (`ux_lab::sounded`, only one
named `request`) is heard unless the iPad is muted; then the person looks for
who calls as after a glimpse. A tone names nobody. A dock that pushes the page
away is noticed by that, before a tone could matter: runs of docks say nothing
about the use of a tone.
What the edge of sight takes in is one event a moment: as large as its largest
part, coloured when any part is. A page that is pushed away or covered while it
is read is noticed at once.

**Judgement, not data** (marked in `priors.json`, or beside the number in the code): how often the person looks
the app over (30 s), how many put the software keyboard away before they read
(0.7), how often the iPad is muted (0.35 to 0.7 by kind; 0.54 of notifications came
to silent phones), a tone missed (0.05), patience with the screen (1.5 s), the
fourfold patience with a tap that does nothing, the size a badge must have, the
slowing of crowded rows, the letters that tell a name, how many miss what a
card left out (0.8), and a row of a list that is overlooked (0.2). A result that turns when one of these is halved or
doubled is no result.

**Known failures of most designs.** `open-link` cannot be finished where another
agent of the tab prints: the app takes the card of the link away at each change of
the tab, also of a pane that is not shown, sooner than it can be tapped. With
`steady_link` it can.

## Fitting to the owner

`person/` starts from `ux_lab/person/priors.json` (each value with its source).
Until the owner has played, every report says "public timing data".

What the owner does. The first two lines are what counts; the recording is extra:

1. On the iPad used every day, open the published comparison page and play its three tasks twice or more on both designs: ten minutes. There is nothing to send.
2. In yebisu, turn on Settings › Sidebar › Measure and work as always, for hours or days. In the Files app, under On My iPad › yebisu › measure, choose the files and share them with whoever fits the person. They hold times, places on the glass and names of controls, and no text.
3. Only when somebody asks for it, a recording: turn on a Focus, start Screen Recording from Control Center with the microphone off, work for 30 minutes over the whole screen, and send the video to the Mac by AirDrop. It shows terminal text: it goes nowhere else. There, `brew install ffmpeg uv`, `uv run scripts/ux-lab/recording.py VIDEO --out ~/work.json --hold-back 0.25 --sealed ~/held.json`, read `work.json`, attach it, keep `held.json` for the keeper of the sealed runs, and delete the video.

Whoever fits the person exports the collection `results` of the page's database
to a file outside the repository, as JSON or one document a line, and runs
`uv run scripts/ux-lab/fit.py results.jsonl work.json --out owner.json`, with
`work.json` from `measured.py FILES --fit work.json` or from `recording.py`. The page
offers no export of its own, and opened anywhere but at its published address it
keeps its runs in that browser alone.

**The finger is not in the video.** iPadOS has no switch for it: none was found up to
iPadOS 27 (December 2026). AssistiveTouch draws only gestures replayed from its
menu; the pointer of a trackpad is filmed. So the app itself writes its touches
down (Measure), and `recording.py` infers touches from what only a
touch does (a list follows the finger, a key turns dark, another terminal is
shown) and marks each as inferred with how far off it may be. Round marks count
as fingers only when most of these touches had one under them, and a mark that
travels while no list follows is a pointer. With a hardware keyboard no key is
seen, and a tap that changes little is not found.

**What the file cannot tell.** No place is written but the region of the app that
answered, no change as small as a key can make (5 % of its region, and never less
than twice the space bar of the small keyboard), no tap whose mark went back at
once, and of keys typed one after the other only the first and the last. So three
texts of 5, 7 and 10 letters typed in the same time leave the same file, on a docked
keyboard and on a floating one over any part of the app (`tests/test_recording.py`).
How long the typing took is told, and typing that redraws much of the screen with
every key, as the search does, shows its rhythm.

| File | Holds |
|---|---|
| a run of the page | `job`, `which`, `round`, `seconds`, `size`, `touches`: `[ms since the start, tap/key/scroll/asked/answered/answered-wrong, x, y, control or host/agent]`; a list `asked` or `answered` beside it is read too |
| `round` in it | how many results of this task on this design the page had before, so it counts from 0; the questions are those of `makeFleet(job, round + 1)`. This number from 1 on is the `fleet` of `fit.py` and `gaps.json` |
| `recording.py` | `touches`, `changes`, `pauses`, `parts`, all described by `--help`; it refuses to write any word that is not on its list |
| `measured.py --fit` | the same, out of what the app wrote down: every touch the app got, `seen` and not inferred, with the region `dock` for an answer on a card and a change of the terminal when another agent was shown |
| `gaps.json` | what the lab's typical person does between two touches, by kind of gap and fleet, who asks in each fleet, and how many questions were found late: made by `owners.py table`, no real person's data |
| `owner.json` | `priors.json` with one type, `owner`; a job names it with `"person": "owner", "person_file": "/path/owner.json"`. It describes a person and stays out of the repository |

**Method.** The time between two touches is the sum of what the lab's person
does in such a gap (`gaps.json`): the app's wait, search and reading, thought,
noticing, and the finger's way by Fitts. The page asks the same in the same
round, so the table knows each fleet by itself. A run gets these rows only when
the agents that asked are the table's; else the rows of any fleet, and `fit.py`
says so. When `fleets.js` or the code of the simulated person has changed since,
`fit.py` asks for a new table (`owners.py table`, about 90 runs of a lab built from
the same commit). It scales five numbers to the person: `a` and `b` of the hand,
the speed of the eyes, the time of a thought, the time to notice. The public value
and the published spread between people are the prior (empirical Bayes, the spread
taken from the studies), so a number moves as far as the runs support and no
further. Errors
are heavy-tailed, a share of the gaps may be anything, and each kind of gap may
differ from the lab's by some 12 %; in real work, which has a scatter of its own,
by half and more, as nobody knows what was read. The intervals are the curvature
at the best point. Slips, typing, scrolling and the scatter of the finger stay
public. After a change of `priors.json` fit again: the file holds all of its
fields.

**What the fit leaves out, and counts aloud.** A question of `one` whose first touch
comes 2.5 times later than after noticing was not noticed but found by looking
around. The same holds for every question of a fleet that nobody in the lab
noticed. On today's design a row of a space is all that changes on the first
screen of the page, and the lab's person misses it in a quarter of the runs (8 of
32; on the new design never). Neither says how
fast somebody notices; how often one looks around stays a judgement
(`check_every_s`), because on the page the owner waits for the question and at
work does not. A question that was there before the page's clock started has no
noticing in it either: its gap counts from the start, with less trust. Gaps of
more than 60 seconds are breaks.

**Check.** Each task in turn is left out and foretold by a fit of the others,
then each fleet. `fit.py` prints two errors beside the public person's: of the
steps the lab knows, without late questions and breaks, and of the whole seconds
the page showed. It writes no person file, and ends with 1, unless all left-out
runs together are foretold better than by the public person and within 50 %, and
the page's times scatter at most 1.5 times as much as the lab's person's;
`--unchecked` overrules it. `--judge` tries a finished person file on files no
fit has seen, the sealed runner's part. `owners.py test` plays made-up owners
with known numbers:

| 24 made-up owners, 8 runs each (2 rounds of `one` and `ten` on both designs) | Error of the fit | Of the public person |
|---|---|---|
| speed of the eyes (log) | 0.13 | 0.25 |
| time of a thought (log) | 0.24 | 0.37 |
| time to notice (log) | 0.30 | 0.36 |
| `a` and `b` of the hand (log) | 0.18, 0.18 | 0.20, 0.19 |
| steps of a run of `ten`, fitted without `ten` | 7 % (the true numbers: 5 %) | 14 % |
| steps of a run of `one`, fitted without `one` | 13 % (13 %) | 16 % |
| whole seconds of a run of `one`, fitted without `one` | 18 % (17 %) | 20 % |
| seconds in the lab when the person file plays all of it itself, 5 owners | 11 % | 22 % |

These numbers are of the person and the table of December 2026 and were not
measured again since. The 90 % intervals held the truth in 79 to 96 % of the owners. For `one` the fit
was better than the public person in only 16 of 24. The program refused 2 of the 24,
who were close to the public person, and all of 480 sets of 8 or 16 runs whose
times were drawn at random or shuffled. Of 60 owners drawn from the table instead
of played in the lab it refused 27, and 19 after 16 runs: being wrong on that side
only leaves the public person in use. These owners are the lab's own persons, so
they look around as it does: whether a real owner finds a hidden question after a
minute too, and how well whole seconds of `one` are foretold then, is not known.
The page hardly shows the hand: a gap of seconds holds less
than half a second of finger. A recording of real work alone teaches these
numbers next to nothing, however long, because it does not say what was read; its
use is to show how real days look and to be the sealed runner's share.

`recording.py` on films of the lab (four runs, 4.5 minutes, 61 touches: 30 taps
and scrolls and 21 keys on today's design, 10 answers on cards):

| | Found | Not found | Too many |
|---|---|---|---|
| today's design, finger not drawn | 48 of 51, within 75 ms | 3 taps that changed nothing | none |
| today's design, finger drawn | 48 of 51, within 33 ms | the same 3 | none |
| cards, finger drawn or not | 1 of 10, as a scroll | 9: no answer on a card is found as a tap | none |
| today's design, a pointer that comes and goes 1 to 6 times, or presses every tap | 22 of 24 | 2 taps that changed nothing | none |

The pointer and the keyboards of these tests are drawings. No real iPad video, and
no real pointer, has been read yet.

## On the owner's iPad

One TestFlight build has both screens: Settings › Sidebar › Screen, "As before"
or "New". The choice is drawn at once; connections, terminals and what is typed
stay (`shell/design/switch.rs`). "New" is `shell/design/new_screen.rs`, and
`ux_lab/switch.rs` holds it against its file in `designs/`.

**Measure**, the row below, is off until the owner turns it on. The app then
writes down its own touches and when agents wait (`crates/yebisu/src/measure.rs`),
and a red mark at the upper edge says so. Every On begins a file, also when it
is on, and so does every launch, which goes on with the round before. They are in
the Files app under On My iPad › yebisu › measure, at most 4 MB each and 100 in
all, for 30 days; "Delete files" in Settings deletes them. `python3
scripts/ux-lab/measured.py FILES` compares.

| A line says | With |
|---|---|
| `tap`, `scroll` | when, where, and the QA identifier of the control |
| `key` | never which. Of all that is typed until the next touch, another terminal or a rest of 20 s, `n` tells how many up to four, whatever agents do meanwhile. For a waiting agent `until` is the moment of the last key: **how long the typing took is told**, how many letters it had is not |
| `asks`, `stops` | an agent, as a number that is new in every file; when only a list told of it, `after` is the last moment at which it was not so. `away`: the connection to its host ended, and nobody here could answer it; `back`: it waits when the host is back |
| `question` | `allow`, `choose` or `write`, and how many others ask the identical thing |
| `sent`, `shows` | a touch, or a key after the four, answered an agent that waited; whose terminal is shown |
| `screen`, `device`, `front` | New or As before; window and keyboard; whether the app is in front |
| `begin`, `lost`, `full`, `end` | when, and whether the owner `pressed` On or the app was launched; lines that the queue had no room for; the file is over |

**Both screens are measured alike**, though one reads the list of agents once a
second and the other hears of a change at once. While Measure is on, every connection
hears its host's events and the questions are read, whichever screen is drawn;
an answer is at its last touch, not when the app learned of it. Held against the
lab's people and hosts (`measure_check.py`, 48 runs, 240 answers), the seconds of nine
of ten answers are within 0.08 s on either screen, the worst 0.46 s on a far host;
touches are exact, except the keys of a text; and a gain of x0.694 is
measured as x0.694. A host that tells of no change leaves up to a second of
doubt, the same on both screens, and the file says so.

An answer counts when the agent went on within 5 s of the last touch or key that
went to it; `measured.py` names the others. It belongs to the screen it was given
on, and the time in which a host was away is nobody's wait.

**Work of every day** comes first: change the screen each morning for two weeks.
Each stretch with one screen is a round, however often the app was launched or On
was pressed in it: answers of one day are alike, and launches drawn as rounds made
a difference out of nothing in one comparison of three. `measured.py` compares the
same kinds of questions and says when there is too little: it takes three such
stretches on each screen. Days differ more than screens do, so only a large
difference shows.

**Ordered rounds** show a smaller one. A round is the same three tasks with the
same agents, two and a half minutes:

| Task | From | To |
|---|---|---|
| Notice and answer one: the owner reads in another agent | the agent asks, 10 to 50 s after the start | its answer |
| Clear what waits: five agents on two hosts or more; `x` gets a No | the fifth one asks | the last answer |
| Find back: the agent on the round's line of the sheet, then the one before | the last answer | the one before is shown again |

Four pairs have one round on each screen. Which one is first is drawn, each
twice: `python3 -c "import random as r; print(r.sample(['New first'] * 2 + ['As
before first'] * 2, 4))"`. In Settings, the screen and then On begin a round. With
a round too many, or the two of a pair on two days, `measured.py` takes the files for
work of every day. iPad, orientation, text size, keyboard and open sidebar stay as
they are; a pair on the day before tries the preparation and does not count. The
tasks, the drawn order and the limits below are written into the pull request before
the first round, and whoever hands over the build does not say which result is
expected.

**The questions** have to come alike on both screens, so they are ordered. The
agents of the rounds run in `~/ux` of each host, where three files are:

```
# did ROUND NAME SECONDS      (what the agents ask for)
echo "$1 $2 runs" >> ~/ux/runs
# wait      (a hook of the agent: it holds the question back until its second)
set -- $(sed -n 's/.*ux\/did \([0-9]*\) \([a-z]*\) \([0-9]*\).*/\1 \2 \3/p'); [ $3 ] || exit 0
until [ -s ~/ux/go-$1 ] && [ $(date +%s) -ge $(($(cat ~/ux/go-$1) + $3)) ]; do sleep 1; done
# .claude/settings.json
{"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [
  {"type": "command", "command": "sh ~/ux/wait", "timeout": 3600}]}]}}
```

Each agent is told its rounds at once: run `sh ~/ux/did 1 a 75`, when it is done
`sh ~/ux/did 2 a 75`, and so on up to 8, one at a time. The one to notice has
another time in every round, the others have 75, and `x` has 70. `x` stops at its
No and gets its next round on the Mac. `date +%s > ~/ux/go-1` on every host, from
the Mac, starts round 1; the clocks of the hosts have to agree to the second. A
question takes "Yes" for once or "No": the answer that switches to auto mode ends
the questions of its agent.

The agent asks at once and the hook lets the question through in its second after
the start, so neither the time the agent thinks nor the limit of its commands moves
it. Claude Code 2.1.358 with a stand-in for its model showed its question within a
second of it, also after 200 s in the hook. Another agent program takes part only
after the same test. Herdr was not in it: the pair on the day before has to show that
an agent counts as working while its hook waits. After that pair, on every host,
`rm -f ~/ux/go-* ~/ux/runs`: with an old start the agents ask at once.

**Mistakes are not in the files**: the app does not know what an answer should have
been. `x runs` in `~/ux/runs`, or any answer twice, is one; the owner says after
a round how often a tap did nothing and who was opened in vain. A screen
recording is an extra for a round that surprises. `recording.py`'s own count is not
comparable: it found 48 of 51 touches on the one screen and none of 11 answers
in the dock of the other.

**What counts.** For each number the ratio of New to As before over all pairs, its
interval (nine of ten) and the ratio in each pair; `measured.py` prints them, and
the word below from four pairs on. A pair in which one round lacks the number is
left out whole. The limits are judgement, not data.

| | Limit |
|---|---|
| better | at most 0.8, below 1 in every pair, and the interval below 1 |
| worse | at least 1.25, above 1 in every pair, and the interval above 1 |
| the same | the interval between 0.8 and 1.25 |
| open | everything else, whatever it feels like |

With made-up rounds of eight answers that differ by a third from each other, four
pairs called screens that are alike better or worse in 9 of 100 comparisons, and
found a New that takes half the time in 67 of 100: open is not the same.

**What refutes the new screen**, each alone: an answer that reached an agent it
was not meant for, or `x runs`, on New; more mistakes in all on New; neither
noticing nor clearing better in seconds; any task worse in seconds or touches.
Then "As before" stays the default and the lab's person is wrong about this
owner: the round that shows it is the next task for the lab. Better, but by
less than a third of the time or half the touches, refutes the goal and not the
screen.

Twenty minutes of one person show a large difference or none. They say nothing
of other days, of rare mistakes, or of how New is after a month: the owner has
used the other one for longer.

## Contract between tasks, person and screen

- `ux_lab/goal.rs` holds what a person sets out to do (`Goal`), what the person
  believes at the end and did on the way (`Outcome`).
- `tasks/` makes a fleet and a `Goal` from a task's name and a seed, scores the
  `Outcome` against the fleet's own log, and writes the record.
- `Meant::after_reading` are words as the terminal shows them, each in one row
  from 54 columns on. Compare them without spaces: the terminal sets Japanese
  characters apart, and Japanese beside Latin letters is read as two texts.
- `mind/` pursues a `Goal` through `Screen` alone:
  `pursue(&mut Screen, &mut Person, &Goal, limit: f64, Habits) -> Outcome`. `Habits`
  come from `practise`, or are `Habits::none()`; `settle_in` leaves the app as its
  owner left it, within the warm-up, so that each task begins at the same second.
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
| `risk_mark` | a command that destroys, publishes or runs a download says so in words on red (`core/ask/risk.rs`, which reads it as a shell or PowerShell does: `core/ask/shell.rs`) |
| `alert`, `status_events` | the request sound, and a flash, when an agent of Herdr 2 begins to wait; its status as soon as the host tells of it |
| `whole_tab` | an agent opened from a list comes with the other panes of its tab |
| `same_once` | agents that ask the very same thing share a card (`attention/together.rs`) |
| `reason_first` | in the facts form the agent's reason stands above the folder, so that the folder is next to the command |
| `steady_link` | the card of a link stays while its pane shows that link (`terminal_links/steady.rs`) |
| `agents_first`, `oldest_first`, `by_need`, `host_list`, `ask_on_row` | the sidebar and the rail |
| `next_bar`, `counts` | who is next, and how many, at every width |

These hold for every design, so no score can buy them away: an answer is typed
only into the question it was read with; a card that has just come, moved or
changed, or that a sheet or a menu covered until now, takes no tap; nothing
moves under a finger; an answer that outlives its question says so on its
button. `cut_answers` alone switches a rule off, to measure what it costs:
answers stand only beside a question that was shown whole.

- What a card leaves out it counts, and it offers "Show all to answer". Then a
  card in a list has every line. In the dock the name, the verb and the mark
  stand still and the words scroll: it says how many lines are above and below,
  and the answers come when its reader has gone to its end, into room that was
  kept for them, so that no line moves.
- Whether the docked card has room for all of its question beside all of its
  answers is not estimated: it is laid out with both before it is drawn
  (`attention/fitting.rs`). Where even five lines of the question have no room
  beside the answers, it says "No room here for all of it" and has one way,
  "Open to reply"; the card of the shown agent goes.
- A question of which the terminal hides a part, or of which nobody can tell where
  it begins on a full screen, says "This may not be all of it" and has one way,
  "Open to reply", and no answers.
- The spaces before and in a row and the empty rows of a command or a change are
  those of the terminal, and a difference in them is another question. A gap of
  more than 24 columns is told in words: "‹40 spaces›".
- A terminal does not tell why a row ended (`core/ask/rows.rs`). On one line a
  `↵` stands at the end of every row, and a command of which a row may have gone
  on below has no answers there. A label or a sentence that was broken where a
  word may go on keeps that break: `-v /` and `srv/www` may be one path or two.
- Whether words fit is measured with the text system that draws them
  (`shell/measure.rs`).
- The mark of `risk_mark` stands on every card and pad, also where the command
  has no room. No mark never means that a command is safe.

### One card for the same question

With `same_once` the card says "3 agents ask this", shows what they ask once, has a
row for each agent with its folder (and its host, where they differ), and one tap
on "Yes, for all 3" or "No, for all 3" answers them. The rule is that no wrong answer may
become easier than with a card for each:

- Only permission prompts share of which every part is known and every row is the
  same, space for space (`core/ask/together.rs`). In terminals of two widths a short
  command has the same rows; one that is broken elsewhere is asked alone. The
  folder may differ and is listed: from the prompt when it names one, else the
  folder in which the host says the program runs, which a single card does not
  show at all.
- Never shared: what has a risk mark, what its program warns of or counts, what a
  low terminal may have cut, a command that may go on in the next row, a change
  that is not on the screen (Codex shows none), a folder or a file of which the
  program cut the path (Claude Code puts "…" in the middle of a long one, and two
  can look the same), choices, plans and whatever takes words. The lasting
  answers are never offered.
- Two hosts can have one short name. Where both are on a card, their rows have
  the whole address.
- **Where the folder decides.** `rm -rf dist`, `git clean` and their like are marked, so
  each is asked for itself. But no list of risks knows `make seed`. So the rows
  stand between the command and the answers, where no one gets to an answer
  without passing what tells one folder from the other; what the folders have in
  common is told once, under the title, where a single card has its place; a tap
  on a row leaves its agent out, which then asks on a card of its own; and "One by
  one", at the place of a single card's lasting answers, takes the card apart.
- Each answer goes the way of a single one: the terminal is read again just before,
  and one that asks something else by now gets nothing. Its card says so, and how
  many of the others were answered.
- A tap never answers an agent that joined the card less than `guard_ms` ago: who
  joins, leaves or is left out makes the card stand anew, and so does a row that
  says another folder or host than before.
- Who was answered and asks the next question is answered at once, also while
  another agent of the last tap is still on a slow link.
- A dock over the software keyboard has no room for the list: there each asks for
  itself. So it does on the dense forms of a card.

What it cannot know: a slip of the finger on such a card is a wrong answer to all
of them, as likely as one slip and not as three.

**It saves 3 to 4 % of the touches and no time that could be measured.** `clear-ten`,
four devices and four kinds of person, `facts-at-one-place` with `same_once` against
the same without it, with the 95 % range; 16 fleets at share 0 and 32 at the
others. Half of those were new to everybody when they were run, and gave x0.99
and x1.01 of the time by themselves.

| Share of repeated questions | Time | Touches | Time against 2c5fd08, without it and with it | Touches |
|---|---|---|---|---|
| 0 | the same | the same | x0.72 | x0.69 |
| 0.2 | x0.98 (0.97 to 1.00) | x0.97 (0.96 to 0.99) | x0.71, x0.70 | x0.70, x0.68 |
| 0.4 | x1.00 (0.97 to 1.02) | x0.96 (0.94 to 0.98) | x0.71, x0.70 | x0.69, x0.66 |

A question known from another agent costs only 2.5 s on the dock (4.3 s in today's
app), and a shared card for 2.5 agents takes 7.9 s, more than half of it to read
what they ask and whose folders these are. With a thought that is a sixth shorter
the second time, in place of two thirds (the other end of what is published), the
gain is one percent more.

**Its own risk is to allow all without seeing the one that is different.** With a
person who reads every row no wrong answer came from a shared card, which says
nothing: such a person cannot make this mistake. With one row in five overlooked,
15 of these 64 runs had a command that was wrong in one folder, and 2 of the 15
gave a wrong answer through the shared card: one command was allowed that should
have been refused, and one the other way round. The same questions on cards of
their own gave none, where the person never overlooks a folder. How often commands are wrong in one folder (one group in four) and how
often a row is overlooked are both made up, so this is no rate of errors. It
does say what the touches are paid with.

`facts-over-the-terminal.json` with it stays behind the dock: x1.02 to x1.06 of its
time. `reason_first` saves one percent at every share.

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
it steps aside, and puts the keyboard away afterwards. It has the height of an
ordinary permission prompt with two lasting answers, whatever it asks, so that
neither the terminal nor the answers move from one agent to the next; a longer
question rises over the terminal as far as it needs, but never while somebody
types. While somebody reads back in the terminal, the dock keeps the room it had,
because another height takes a terminal to its last row: what comes lies over
the terminal, and what goes leaves its place empty. It keeps 160
points of the terminal free above the software keyboard, by taking one line
there (a tap on it puts the keyboard away) and by leaving out the title. With
`quiet_keyboard` an agent opens without the software keyboard only when it waits
for a tap.

`designs/facts-at-one-place.json` has the hosts as a line each (`host_list`), so
that the waiting agents stand in sight below them, and a title with one tap back
(`agent_back`). `whole_tab` is not in it: the card of a link goes with every
change of the tab's picture (`terminal_links/touch.rs`), so that no link could be
opened while the other agent of the tab worked.

`designs/facts-once.json` is that design with `same_once`, `reason_first`,
`steady_link` and `whole_tab`. On 12 fleets where another agent of the tab works, a
link was opened in 7 runs of `facts-at-one-place`, in 1 with `whole_tab`, and in all
12 with `steady_link`, with and without `whole_tab`. So `whole_tab` can come back:
`compare` takes x0.72 of the time and x0.77 of the touches with it, and no other
task changed.

`lab.py build --tests` keeps the app's own tests in the lab's program; run it
without the virtual clock. `ux_lab/cards.rs`, `ux_lab/facts.rs` and
`ux_lab/whole.rs` test the cards against hosts, `ux_lab/docked.rs` the design of
`facts-at-one-place.json` as it is, `ux_lab/once.rs` the shared card,
`ux_lab/switch.rs` the change from one screen to the other in the running app, and
`ux_lab/measured.rs` what the app writes down of itself; `ux_lab::whole::pictures`
draws one command on a card.

## In a browser

The complete app also runs as WebAssembly in a page, with the same simulated
fleet in the same module, so that the owner can try two designs on an iPad.

```
export YEBISU_UX_WORK=/somewhere/with/10/GB  NODE_PATH=$(npm root -g)
W=$YEBISU_UX_WORK/web
python3 scripts/ux-lab/web/build.py --name web [--commit REV] [--quick] --out $W/app
python3 scripts/ux-lab/web/site.py --app $W/app --out $W/site
node scripts/ux-lab/web/tools/posters.js $W/site        # the page's two pictures
node scripts/ux-lab/web/tools/tour.js $W/site $W/tour chromium new
node scripts/ux-lab/web/tools/play.js $W/site $W/play    # every task on both designs
node scripts/ux-lab/web/tools/stacks.js $W/site $W/link  # is link.py's list right?
```

Each finished task leaves one document in `results`: seconds, taps, mistakes,
and in `touches` at most 400 entries `[ms since the start, kind, x, y, name]`
(`cut` counts the rest). `tap`, `key` and `scroll` say when and where, in points
of the app, the finger came down and which control it hit, named as
`Screen::control_at` names it; a key never says which one. `asked`, `answered`
and `answered-wrong` carry `host/agent` as the name. They are
meant for the fitting above, before any recording of the screen exists.

- `tree.py` turns a copy of the app into the browser tree. `cfg(ux_web)` joins
  the predicates that already let host tests build the app's code. Rules do
  that, and the few edits stop the build when they no longer fit.
- `parts.py` prepares patched copies of std, GPUI's browser platform,
  herdr-gpui and alacritty_terminal at the versions the app pins
  (`web/NOTICE.md`), and downloads wasm-bindgen and Binaryen by sha256.
- The app blocks real threads; a page has one. The patched std makes every
  thread a coroutine that Asyncify can take off its stack while it waits.
- `link.py` leaves drawing code out of Asyncify, or the file is too large. That
  list is judged by name, and a wrong entry corrupts memory without a message.
  Run `tools/stacks.js` after changes to threads or to the list.
- Different from the iPad: UIKit's parts are missing or stand-ins (search panel,
  edit menu, key row, rename field), Inter stands in for SF, and the browser
  has its own keyboard. The page is for trying a design, not for IME, hardware
  keyboards or final times.
