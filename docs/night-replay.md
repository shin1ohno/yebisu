# Night replay and total recall

A program on each host records what every terminal shows. The iPad replays any
moment of it, searches all of it without a connection, and opens the morning
with a report whose every line is backed by a recording. Herdr is not modified.

This file is the contract between the parts. Code that disagrees with it is wrong,
or this file changes in the same commit.

## Parts

| Crate | Runs on | Responsibility |
| --- | --- | --- |
| `yebisu-recall` | host, iPad, WebAssembly | The formats and everything computed from a recording: masking, replay, text, search index, report. No sockets, no threads, no clock, no GPUI. For WebAssembly, `web/recall/build.py` replaces `alacritty_terminal` by a copy without its PTY and event loop; without that the crate does not build for wasm32. |
| `yebisu-recorder` | host (Linux, macOS) | Watches herdr-core, writes recordings, serves them over stdio, installs itself as a user service. |
| `yebisu-recall-web` (`web/recall`) | WebAssembly | A thin C interface over `yebisu-recall` for the owner's try-it page, so the page runs the shipped code. |
| `yebisu` (`recordings`, `shell/night`) | iPad | Pulls recordings over SSH, keeps them, and draws the report, the player and the search. |
| `yebisu-seal` (`scripts/recall-seal`) | the recorded host, from a copy outside the checkout; its data is sealed with words only the owner types | Collects its own truth beside the recorder, sets real nights aside, keeps questions and answers, returns scores only. See [night-replay-seal.md](night-replay-seal.md). |

## Rules that hold everywhere

1. **Observe only.** The recorder attaches with `observe: true`. It never sends DATA,
   RESIZE, FOCUS or FACTS, never calls a method that changes a terminal, and never
   starts a core: it connects only to sockets that already answer. No terminal changes its size
   because of the recorder, whether it stops, crashes, is killed or is refused a write.
2. **A gap is a fact.** When bytes may be missing the recorder writes a `Gap` with its
   cause and bounds. Silence about a possible loss is the worst defect this system can have.
   A gap is no wider than the possible loss: when nothing failed, at most 0.1% of the time and of
   the output lies in gaps. One in which nothing can be missing says `lines: 0`. The cause `Paused`
   is written only when the owner paused the terminal.
   A gap is written when it is over, and the audit's only when the terminal ends. A player therefore
   knows every gap at a moment only after it has read all later segments; until then it says that this
   is not known yet, never that nothing is missing.
3. **Masked before stored.** No secret value reaches a disk, on the host or the iPad.
4. **Evidence or nothing.** A report line whose evidence does not replay is not shown. A place replays
   only if its own entry was read and applied; the nearest screen is not evidence.
5. **Untrusted input.** Terminal bytes, core messages, session records and files from a
   host are all untrusted: every length is bounded before it is allocated.
6. **Deletion deletes.** Forgetting a terminal destroys its key and its files, rewrites
   every index that held its text, and reaches the iPad on the next sync.

## Identity and time

- A **terminal** is `TerminalUid`: the first 16 bytes of SHA-256 over the recorder's host id,
  the core id, the address and the creation time. An address reused after `hc rm` is another uid.
  For a session record the address is its path below Claude's project directory, or the Codex thread
  id, and the creation time is its first date, or its file's date when it has none.
- A **moment** is milliseconds since the Unix epoch on the recording host. It is at most 1 second off
  for 99 of 100 outputs, and never more than 5, as long as the host's clock is right. How long something has
  waited is measured with a clock that nobody can set.
- Moments never step back. When the wall clock does, the recorder writes a `Clock` event, and time goes on from
  the last moment at half its pace until the clock has caught up. Until then everything is dated too late, by as
  much as the clock was ahead at first. A start of the recorder goes on in the same way. When a recording is more
  than a day ahead by then, it alone does: it writes what the clock shows, and all others have the right time at
  once. A clock that was three days ahead thus leaves the terminals that still run with times that are too late for
  six days. The time between what the clock showed and that last moment has nothing in it: where that
  is more than 5 seconds, the report and `terminals` show it as an `unexplained` gap. Who asks for everything until
  now gets what has a later moment, too.
- An **event** has a sequence number that starts at 0 per terminal and grows by one. The
  numbers have no holes: a missing number is a damaged recording, not a gap. Imported session records are
  the exception: the number of a line is the byte offset of its line in the record's file. These numbers
  grow but have holes, and several lines can share one.
- A **place** is `(uid, moment, seq)`. Search hits, report evidence and the player all use it.

## Recorder

### Finding terminals

Each herdr-core session has a state directory `${XDG_STATE_HOME:-~/.local/state}/herdr-core/<session>/`.
Its `core.lock` holds the socket path. The recorder lists those files every 2 seconds and connects
to sockets that answer. It never runs `hc` (which starts a core), never locks `core.lock`, and
never touches a `*.holder.*.sock` (a hello there evicts the core).

Addresses with `/` belong to another machine and are left to that machine's recorder.

### Attaching without a trace

herdr-core 0.1.13 applies its size rule whenever a viewer comes or goes, an observer included: the size
of the last active typing viewer, or `headless` when there is none. So an observer joins a terminal only
when its size is `headless`, or when this core has sized it since it started and the settings have not
changed since; then coming and going moves nothing. Cores that offer `size_control`, or from 0.1.23 on,
may always be observed.

Any other terminal is not attached at all, until a `size` event comes or the size equals `headless`. A person
who returns at the same size after the core restarted sends no event, so that terminal stays aside until its
size changes or they leave. Meanwhile its screen is read with `terminal.read lines: 0`, which moves nothing:

- Three to four times a second while it changes, less often when looks take the core long (at least 100 times as long is
  left between two looks at one terminal; one late answer alone is this host's and changes little), and at most every 30 seconds while it stands still. `terminal.wait` with
  an empty `output` says at once when it prints again. Nobody notices that call, for it names no caller.
- What it showed between two looks is not recorded. That is a `Gap` of its own cause, `ScreensOnly`, and never one
  of the restart that came before it. It is no proof of anything that two screens run into each other.
- It is one gap however many looks there are. It ends when the kernel says that nobody has written to the terminal
  since the last look (on Linux, 8 to 20 seconds after the last output; macOS does not say), and is written with
  the last entry of each segment, so that no screen stands in a segment without its gap. Where such gaps touch they
  are one loss: in the status, the report, `terminals` and the player (`Gap::joined`).
- Its history is not read. `terminal.read` with lines turns the wheel of a full-screen program that takes the
  mouse, nothing says beforehand whether one runs, and it could begin between the question and the answer. Nor is it
  joined as a viewer of the same size: whoever leaves, also by being killed, leaves the headless size behind.
- Measured on 2027-01-01 with 0.1.13: a look takes the core 0.3 to 4 ms, depending on the history it keeps. A
  program that printed 1.5 million lines flat out took 1.73 s alone and 1.67 to 1.73 s with four looks a second;
  one that printed a line a second at 100x30 had every line in some screen.

One case remains: when the owner changes `headless` while a core runs, the end of the recorder applies the
new size to terminals it observes. `headless` comes from the settings file of the core itself, default
`200x120`.

### Staying complete

- One framed connection per core. Subscribe first, then attach every live local terminal of the
  snapshot, then each `created` or `restarted` one at once with the largest history.
- A reader thread per core drains the socket into bounded memory and returns credit at once. The
  core drops output after about 4.25 MiB unread per terminal, 65 ms of a program printing flat out.
- A terminal that finished before it could be attached is read once with `terminal.read`. One
  that is already gone (`--rm`) is recorded as existing with a `Gap`.
- `terminal.read` is called with `lines: 0` only, except for a finished terminal: with lines it
  scrolls a live full-screen program. For a finished one more than 1000 lines are asked for, or a cut
  text is called complete.
- A new terminal has no gap only when it was attached within 10 ms of being made and no row had left
  its screen, or when its screen is blank and its program has written nothing. Otherwise a
  `BeforeRecording` gap runs from its creation to the attach.
- While an interruption is open, only its gap may be written; other events wait behind it.
- What a terminal passes on is recorded, not what its program wrote. On a Mac that prints flat out a line may end in two
  carriage returns (seen on 2027-01-01 in one run, by all signs the kernel's doing); no screen shows it. And of 100
  programs that ended at once on a Mac, two left no text that could be read: that is in their gap. It has not been
  seen on Linux.
- One `Output` event holds less than a screen of lines and about 4 KiB at most, so that every line stands on the
  screen of some place. A drawing is cut in the same way, with the history in front of it: its first part is the
  `Paint`, and the others are `Output` right behind it, at the same moment. What the program printed then is not
  told by them. The core's drawing ends with `ESC [ ? 9001 h` or `l` and the states it adds; a screen that was read
  as text has no such end.

Each of these is a `Gap`. `lines: Some(0)` means that certainly nothing was printed: the kernel says that
the terminal was not written to, the core shows the same screen, whole, once and with nothing after it,
and its count of lines does not disagree. An overlap of the history alone proves nothing: it does not show
what was drawn and wiped, and a core that restarted under load may have a hole in its own history. It only
keeps rows from being recorded twice. Where the system does not tell (macOS), every interruption stays
open.

| Sign | Proof that nothing is missing |
| --- | --- |
| The connection ends (core restart or crash) | The terminal was not written to, and its screen is the same |
| The 160-byte paint prefix inside a stream, followed by the core's own `?9001` trailer | None |
| `missed` on the event channel | The snapshot in it accounts for every terminal and state |
| The recorder itself restarts | The same as for a connection that ends |
| The first paint is above 4 MiB and never comes | None |
| Newlines counted differ from `printed` in the core's `terminals.json` when a terminal finishes | None: an `Unexplained` gap |
| The recorder's screen differs from the core's drawing of it, taken by a second attach with history 0 (`terminal.read lines: 0` once it has ended) | The change of size explains it, see below: a fresh paint without a gap. Otherwise none: an `Unexplained` gap and a fresh paint |

The last two are audits. Both screens are drawn by the emulator of the replay, which does as the core's does: where
they disagree about a sequence, a screen differs and nothing is missing. (A core that came back from a crash has
a full-screen program on the main screen; what that prints when it leaves was such a case until 2027-01-01.)
Audits read private or live state, so they may be unavailable; the recording
then says that it was not audited, never that it is complete. A screen that changes and could not be
compared for three intervals gets `Compared` with 0 rows.

### Where a new size stands

0.1.13 says a new size on its stream of events, and the output comes on another one. Nothing tells which bytes were
printed before it: no offset, no number, no mark in the stream. (`size_control` of later cores is such a mark.) What
is known comes from the way it sends:

- The core passes a new size on before anything that is printed for it, and the streams take turns. So only output that
  was read while an event may still have waited can belong behind a size that comes after it. That an event did not
  wait is told by the same three facts as under "Where a gap starts".
- Such output is held until it is in order: until the next frame as a rule, or the next two answers, which come every
  second, and 2 seconds at most. It keeps its own moment, and until then nothing is proven of its terminal.
- When a new size comes meanwhile, it is recorded before what was held if the program had been silent ten times as long
  before this output as the word on the size came behind it. Otherwise it is recorded behind it.
- What was printed earlier can still come behind the new size, by as much as waited in the core. So 0.3 seconds after
  a change the screens are compared. When they differ, what came since shortly before the change (1 MiB at most) is
  drawn again with the size at the other places. One that gives the core's screen proves that every byte is there; the
  core's drawing is recorded as `Redrawn`, and there is no gap.
- On the main screen the two emulators wrap rows differently, and a program that goes up some rows to paint them again
  wipes others in each of them. Rows of the core that were all recorded, as often as they are there now, and stand
  elsewhere only, are no gap either. What is missing then can only have wiped or moved something, and 0.1.13 drops
  nothing without a new drawing unless a program has the whole screen.
- Any other difference is a loss like every other: an `Unexplained` gap since the screens were last the same.

Measured on 2027-01-01 with four recorders side by side on a busy host, each with 15 to 17 programs and 24 changes of
size: of the pages that a program at rest drew for a new size, 47 of 750 stood before that size (12 runs), and now none
of 9,000 (72 runs). Of a program that draws every 20 ms, 7 of 10,000 still do (19 before). None of these runs declared
a gap.

### Where a gap starts

At the last moment until which the terminal was certainly heard, whatever the cause: everything that was shown
before it is recorded or in another gap. An audit's gap starts where the screens were last known to be the same.

- **herdr-core.** One answer proves nothing: the core sends answers before output that waits. So the recorder asks
  `server.status` once in a second, and again as soon as the answer is read. Two answers next to each other prove
  that no stream had anything in between, for the core works in one thread. Streams take turns by their number,
  so one that was passed over had nothing, and a frame of output below 16 KiB was all its stream had. Each of
  the three holds for streams that have credit, in 0.1.10 to 0.1.13 and in 0.1.23, where I have read it; of
  another version nothing is concluded, and a gap starts at the last output that was read.
- The proof is about the moment before the first question, less one second: what a program printed can be under
  way to the core for that long.
- A proof counts once another one, or plain output, has followed it. While the core drops output there is nothing
  for some milliseconds, and then comes its drawing. For a full-screen program that takes the mouse it counts after
  45 seconds or with the next output, because `read --lines` withholds what it draws, for up to 29 seconds.
- **Herdr 1.** Everything before a poll that finds the same revision, or before a look whose events are recorded,
  less one second. What the start of a full-screen program may have cost is said when it ends, or after ten minutes.
- A gap never begins before the terminal was made. After output that the core dropped it ends with the core's
  drawing. History is asked for once more only when that drawing is read within a second: behind a flood that keeps
  the recorder busy for longer, what the core still knows is next to nothing. When the recorder's own queue is full
  (128 MB of one terminal), the next stream is asked for at once and not after what waits. 250 MB printed in 6 to 8
  seconds cost a gap of 1.2 to 1.6 s (measured on 2027-01-01; 10.5 s before).
- Nothing is proven of a terminal that is not attached, that is paused, or that has an interruption open. Of one
  that is only looked at, everything up to the last look is recorded or in the gap of the looks. A recorder that is
  killed has not written that gap yet; the next one does, up to the last screen that is there, and its own
  `recorder_down` begins behind it.
- `heard` keeps the moment for the next start. It is replaced every 10 seconds and at the stop, and says only what
  a crash of the host cannot take back: output that waits for the masks or for a sync holds the moment back.
  Each moment comes with the number of entries it needs. A recording that has fewer has lost its end; then, and
  without any word on it, the gap starts one second before the last event (four for Herdr 1). When the clock was
  set back since, the moment goes back as far; one set forward changes nothing.
- What came after that moment is not known yet. Once it is two minutes old, the report and `terminals` show a gap
  from there to now: `recorder_down` while no recorder runs, `screens_only` while the terminal is only looked at,
  otherwise `unexplained`. The terminal keeps its row:
  that gap stands at the place of the last entry, whose screen is the evidence.
- When the recorder itself was held up for more than two seconds, the journal says so (`stood`). What was printed
  then has the moment at which it went on, so a row that only stood then can be missing from the text.
- Measured on 2026-12-25 with 0.1.13 on a loaded host: a gap starts 1.4 to 2.7 s before the fault; when the recorder
  is killed 12 to 17 s before, which the masks and the file cost; 47 to 57 s for a full-screen program that takes
  the mouse. An idle terminal on Linux with some text on its screen has no open gap, unless the core crashed. The
  questions cost the core up to 0.1% of a core with 22 idle terminals, and with 20 busy ones less than the
  measurement can tell (0.4%); `heard` writes 3 KB/s.

### Effect on the host

Budget with 20 terminals: at most 2% of one core at 2 KiB/s for each, 200 MB of memory, and no measurable
change in the programs. Not met yet, measured
on 2026-12-25 with real screens of agents: 4.0 to 5.5% at 2 KiB/s, 10 to 11% at 8 KiB/s, most of it for the masks. An open
terminal of 200x120 takes about 3 MB; the service may use a quarter of the host's memory. A program printing flat
out runs 19 to 34% longer with any viewer attached to 0.1.13, the recorder included (measured, 53 MB of output); at
64 KB/s for each of 20 terminals the core's extra work was 0.06 CPU seconds in 8 seconds. With the search index, about
a quarter of the recorder's work, it was 5.1% and 10.2%, and 210 to 240 MB at the most. Faster masks brought the
processor time down the same day, in runs taken in turns: 3.6 to 2.1% at 2 KiB/s and 7.1 to 3.7% at 8 KiB/s (medians of
three runs of 25 seconds, too short to show the merging of the index). A quarter of the memory was what the allocator of
GNU/Linux keeps in a heap for each thread; since 2027-01-01 the daemon starts itself once more with one heap (under
systemd too, whose unit had set two before; that took as much), and 22
agents of a real night take 145 MB instead of 190 to 196, with the same processor time. Most of the rest is the screens,
up to 4.4 MB for each terminal that is drawing, and what was needed for all of them at once is not given back.
On the disk that is 75 and 250 MB an
hour; a simulated night of 8 hours, in which twenty terminals worked for two thirds of the time, took 120 MB, and its
report 5 seconds.

### On a Mac

Read in the code and in what is known of the system; only what a test says has been seen on one.

- Nothing says when a terminal was made or written to, or whether a program has written at all. So every interruption
  stays open, and a new terminal that is attached more than 10 ms after it was made has a `BeforeRecording` gap.
  `tests/capture/kernel.py times` prints what the device of a terminal says; if that is exact there, more can be proven.
- The settings of a core that was started with another `XDG_CONFIG_HOME` than the recorder are not found: its `headless`
  size is taken for the one in the recorder's own.
- The start of the host comes from `sysctl kern.boottime`, so a gap over a restart is `host_down` there, too.
- The agent is `Interactive`, which keeps the system from slowing it down, and may have 4,096 files open, one for each open
  terminal and some more; 256 is what an agent gets without a word. Nothing limits its memory. Its own threads all have
  the same rank: the one that works the output off does not step back behind the programs as on Linux.
- An excluded path counts for what its link leads to as well, looked up when the recorder starts: `/tmp` is `/private/tmp`.
- Each of the files that are written is made to last by a flush of the whole disk (`F_FULLFSYNC`), at most every 4.3
  seconds for each terminal. What that costs has not been measured.

## Masking

Recorded bytes stay replayable, so a secret is overwritten in place: every character of it becomes a
character of the same width and byte length (`*`, or `＊` for a wide one).

1. The recorder runs its own emulator, in which each cell remembers which input byte drew it.
2. Before a cell is overwritten, erased or scrolled away, and when a line settles, its logical line
   (soft wraps joined, box frames stripped for program-made wraps) goes through the rules. A terminal still says
   that a row goes on in the next one when that was erased and written anew, as after `clear`. Where the first
   letter below was not drawn by the byte right behind the last one above, the two are read as one line and again
   as two: nobody can tell which they are.
3. Output waits in memory until every line it touched has settled, at most 10 seconds. Then the marks
   are applied to all of it, the drafts of a growing secret included, and only then is it stored.
4. A value found by a rule with a known shape is remembered in memory, so that its fragments, and its copies
   in base64 and hex, are masked wherever they appear later, in every terminal. Nothing is stored before the masks
   have judged what every terminal had shown until half a second after it was printed. A fragment that another
   terminal showed still earlier before the whole value is stored as it was. When a terminal ends, only what was
   shown by then is judged first, and output that is let go early, because more than 4 MiB wait for one terminal,
   waits for nothing.
5. A path can have a folder with a name like a secret: 20 to 128 letters, signs and digits, with capitals and small
   letters among them, that do not read like words. That name alone is covered and remembered, whatever the folders
   around it are called, for those are the folders of everything else in the project. Only paths that stand alone
   on a line or in a title, a working directory or arguments are looked at like that; not the addresses of web pages.

Rules are `ccs-redact` r1 of `session-search`, used as a pinned dependency, plus our own set for
what terminals show and session records do not. The name of both, now `r1+t2`, is stored in every segment;
`r1+t1` marks recordings of an earlier set that let some secrets through.

Not found by any rule, and stored as shown: a random word of up to 19 letters without a label, a token with a
blank between all its letters, `pwgen` lists whose command is not visible, Japanese passphrases that read like a
remark, `od` and `hexdump` in their default word order. A random value without a label is found only alone on its
line, and not in a column of more than four long words or next to one that is no value and no path, for that is
data; a prompt such as `mika@host:~/work$` that waits below it is none. Of those that stand alone one in 800 is not
found with 40 letters, and three in 100 with 24, most of them for want of a digit (`openssl rand -base64`, measured
on 2027-01-01).

Titles, status messages, working directories, arguments and hyperlinks are masked as text.
A mask on anything but a secret hides what somebody will search for: at most 0.1% of the output.
The name of Claude's project directory is never stored or told: it spells the working directory with
other signs, in which the rules do not find a secret.
Clipboard writes (OSC 52) are dropped. Keystrokes are never recorded.

Without the HMAC key the recorder refuses to record: it never stores unmasked output.

## Storage on the host

Root: `${XDG_STATE_HOME:-~/.local/state}/yebisu-recorder/`, mode 0700, every file 0600.

```
host.json                 host id, format version; the write lock is held on it
key                       32 random bytes, base64; wraps the terminal keys
mask.key                  HMAC key of the masking tags
config.toml               retention, size limit, import, excluded paths, names and sessions
terminals/<uid>/key       this terminal's random key, wrapped by `key`
terminals/<uid>/meta      its record and state, sealed
terminals/<uid>/<n>.seg   sealed segments, n = 0, 1, 2 ...
terminals/<uid>/live      the unfinished segment: sealed blocks, appended
terminals/<uid>.<moment>.damaged/   what did not read; kept for `replay_days`, forgotten with its terminal
changes                   the list of files that `list` answers from
heard                     until when each terminal was certainly heard, and what that rests on
text/<from>-<to>-<id>.idx search index files, sealed with `key`
journal                   the recorder's own life: starts, the moments in `heard` at each start, stops,
                          heartbeats, losses, deletions
control.sock              for `status`, `pause`, `resume`, `forget`
```

The import keeps its own state file, `import`, and a lock file beside it, both 0600 and never inside `.claude` or
`.codex`. The state holds masked titles, directories and commands, and digests in place of paths. Past and new
session records are taken in, in the background and with rests, only while `import = true` in `config.toml`; the
default is `false`, and `install` says so.

An index file is `head as JSON, content`. The head stays on the host and names for every terminal in it the
segments (or the bytes of a session record) that the text is from, and the terminal's record: text is kept longer
than recordings, and has to say whose it is.

A **segment** is a stretch of one terminal that replays on its own.

```
"YRSG" version=1
head   (JSON, length-prefixed) uid, host, index, first and last (at, seq), sha256 of the previous
       segment file, mask rules, raw bytes, masked values, key index: [(byte offset, at, seq)]
body   one zstd frame of entries (`event_code`); the first is a `Record`, the second a `Size`,
       the third a `Paint { Keyframe }`; more keyframes follow every 512 KiB of output
```

- It ends at 10 minutes, 8 MiB of raw output, or the end of the terminal, whichever is first.
- The hash of the segment before it makes a lost file visible.
- At rest it is inside a **sealed file**: 64 KiB blocks, each AES-256-GCM with the file's own random
  salt, the block number and a last-block flag bound in, so blocks can be read alone and none can be
  dropped, swapped or cut off unnoticed.
- `live` is sealed in appended blocks of up to 64 KiB. One that is damaged, missing or moved shows, and
  costs its own append alone: each carries its position, and what is intact before and behind it still reads,
  with a `Gap` of cause `unexplained` and a blank screen between. **Whole appends missing at
  the end do not show**, and a crash of the host can leave just that. Therefore every restart leads to a
  `Gap` up to the restart, also when `live` is undamaged; only the proof above can say that nothing is
  missing. It starts at the moment in `heard`. The journal's signs of life do not shorten it, because they do
  not say that the recorder was still connected to this terminal's core.
- What is recorded is in `live` within 1 second and synced within 5. After a restart or a gap nothing is
  written until the gap and the drawing after it are complete, because entries without them would look
  whole. The masks can hold that drawing for up to 10 seconds. `status` names the last moment that can be
  read.
- After each opening keyframe a segment repeats the status, the title and the foreground program that hold
  at that moment.
- A keyframe is plain ANSI behind a private header, `ESC _ yebisu-keyframe;{json} ESC \`, which only our
  code reads and only in a `Paint { Keyframe }`. Addresses of hyperlinks are not part of a screen. One that
  would exceed 16 MiB holds the text alone, without history, colours and combining marks. None is written
  while a synchronized update is open: its 150 ms would begin anew.
- After an entry or a segment that does not read, the last screen before it stays and is marked as damaged
  up to the next keyframe that reads. Playing on and jumping show the same.
- The head read without the body is a claim. With the body, its positions, keys and raw bytes are checked.
- A record, a status or a foreground program is at most 1 MiB of JSON. A longer one is shortened, never
  refused: a text that was cut ends in `…`, and `…+3` stands for three arguments or labels left out.
- Forgetting a terminal removes `key` first. Everything sealed with it is unreadable from then on. An
  imported record can be forgotten also after its file is gone, or before it was found, and is never read
  again. Forgetting a session forgets its sub-agents and tool outputs. Journal and file list say it before
  anything slow begins; what is interrupted is finished by the recorder or its next start.
- Excluded paths are compared without `.`, `..` and double slashes; links are not followed. They apply to session
  records line by line, by the directory each line was written in. A tool
  output in a file of its own is left out when its session worked in an excluded path, and a record whose
  directory nobody knows is left out while any path is excluded. Git is not asked in them, also not through a link,
  and a report does not name them: it has their number, `excluded`, for commits can be missing from it. What a terminal showed
  before its path was excluded stays, with the names in it, until it is forgotten.

Defaults until the owner chooses: keep 400 days of text, 30 days of replay, at most 50 GB per host.
When the limit is reached the oldest replay goes first, then the oldest text, and the journal says so.
A clock more than a day ahead of what is expected removes nothing by age until it has held for 24 hours of
running. A segment that no index file covers yet stays as long as text does, unless the size limit takes it;
the journal says so.

## Command line

`python3 scripts/recorder/install.py` in a checkout is the one command for a host: it builds the recorder alone,
without the app's dependencies, and runs `install`. Running it again brings a new version in.

| Command | Does |
| --- | --- |
| `run` | The daemon. |
| `install [--dry-run]`, `uninstall [--forget-everything]` | The user service, keys and safe defaults; one command, no root. `uninstall` refuses while a recorder still runs. |
| `status [--json]` | What is recorded, how much is stored, the losses of the last 24 hours: gaps of a terminal that run into each other with one cause count once. The JSON has `recording` and the daemon's `pid`. |
| `pause`, `resume`, `forget` `<terminal>` | One terminal, by address, name or uid. |
| `terminals [--from T] [--to T] --json` | One line each: uid, record, first and last moment, segments, gaps. `record` has `core`, `address` and `created`; `gaps` is a list of `{cause, from, to, lines}`. A terminal known only by a gap is listed too, and with `state: text` one of which only text is left, session records included. |
| `report --from T --to T [--json]` | The report, as text or as JSON. |
| `search [--limit N] --json -- <words>` | One line per hit: `uid, at, seq, until, text, from, to`, where `from` and `to` are the bytes of `text` that matched, and `origin, replays, name`. `replays` says that the place opens as a screen: not that of a session record, nor of a terminal whose replay is over its days. What is not in an index file yet is searched too. |
| `screen <uid> <at> [<seq>]` | The replayed screen at that place, as text. Where there is no screen, and only the text is kept, that text: so every hit opens. |
| `export <uid> <dir>` | Segments in the clear, the unfinished one included, for tests and for the try-it page. |
| `verify [--json]` | Reads everything: digests, missing numbers, undeclared holes. |
| `import [--dry-run]` | Takes in existing session records now instead of in the background. A running recorder does it, also when the settings do not allow the import in the background. Only one process imports at a time; a second one is refused with a reason. |
| `serve` | The sync service on stdin and stdout. |

`T` is milliseconds since the epoch or `YYYY-MM-DDTHH:MM`. JSON output is one object per line and only
grows fields. Exit code 0 is success, 1 a refusal with a reason on stderr, 2 a wrong command line.

## Text

`extract` turns a recording into **lines a person saw**: once, in order, whole, with the place they first
appeared.

- What stood on the screen for 100 ms is written. What stood for 20 to 100 ms is written while its kind of
  row (the row without its digits) has credit: 600 lines, and 5 more each second.
- A row is decided when it scrolls away, is erased or overwritten, or has stood still for a second (three
  where the text keeps changing). Lines leave when nothing was added to their neighbours for 15 s, after
  60 s, or at 64 KiB. `publish` hands out at once what is decided and keeps back a line that is growing;
  `flush` ends a recording and writes everything.
- A row that only counts (a clock, a spinner with its seconds, a progress) is written in every state that stood for
  100 ms. Its states leave together, sorted by row and not by time, up to 10 minutes late. All of them have the
  turning sign of the first one that does not show an asterisk. Their `until` is rounded down, to at least half the time that they stood. Who reads
  lines must therefore not take them to be in the order of their places.
- The rows above and below a counting row are repeated only as far as a phrase can run from one into the other, and
  once a minute while they stand together. So the place of such a phrase is at most about a minute before any moment
  at which it was seen, and its `until` is that of the one state it was written with.
- An asterisk that stands alone before the words of a row is a sign that turns (Claude Code draws `*` between `✢` and
  `✶`) or a bullet. A row that differs in it only is not written again, and no line shows an asterisk that was not on
  the screen at its place. So a phrase that begins with that asterisk may be found without it only: search looks
  for it as it was typed, and once more without the asterisk when there is no hit at all.
- Soft-wrapped rows are one line if they stood on the screen together, up to 16 KiB; otherwise they are
  parts. `joins_next` says that the next line stood directly below: search joins the two without a break,
  and puts a break between all others. The place of a match across lines is the latest of their places.
- A line that grew (`Hel`, `Hello wo`, `Hello world`) is written once, at its last form. One that paused for
  a second, was handed out and then grew is written again, whole.
- A redraw of lines already written writes nothing. Words that come back are news and are written again with
  their own place: below all other rows of the normal screen, or after they were away for a quarter of a
  second there and for 10 s on the alternate screen, where a person pages to and fro. The same words come
  back 32 times, then once every 10 s.
- What the core or the recorder draws again after an interruption is one state, like any output that comes at one
  moment in several pieces. What was there before keeps its place, also where it is wrapped in another way or a
  panel stands beside it now, and so do rows of a taller screen that had scrolled away long before.
- `until` is the last moment a line is known to have been on the screen. If it equals the time of `place`,
  the line ran through between two reads and no moment of the replay shows it. When such a line stands later, that is
  its place; if it was handed out by then, it is written once more, with the place where it stands. What an update
  that is held back (`?2026`) drew and wiped on its way was on no screen.
- A row can be written twice with the same place, so that it stays beside its neighbours. The same place and
  text are one appearance.
- In full-screen programs rows are read whole, and what a vertical line parts is also read alone where its
  text runs on in the row below. Once one side was seen to scroll alone, the sides are panes and are read
  only one after the other. On the normal screen a sentence wrapped inside a table cell is written once more
  by itself.

`normal` maps both text and query before they meet: NFKC and case folding; then blanks, line breaks,
control and invisible characters, box-drawing, blocks, geometric shapes such as `○`, braille, bullets,
prompt arrows, spinner asterisks and private-use icons are removed, and the signs `>` and `|` wherever they
stand. None of these can be searched for by itself. A phrase broken across rows is found because the break
is not in the text. A match is an exact substring of the folded text; `signs_agree` tells whether it also
has `>` and `|` where the query has them, and those hits come first.

## Search

Text goes into immutable index files, newest first. Each is searched alone, so new text is a new small
file and files merge in the background on the host; the iPad only receives and reads them.

- Every closed segment becomes a small file. Its lines come from a new extractor that first reads the segments
  before it, at least 10 seconds of them, and leaves their lines out. In a full-screen program it follows the screen
  and reads only the last two minutes. At the end of each segment everything is
  written that is decided; what may still grow comes with the next one. A segment that nothing has followed for
  20 seconds is written whole, for its screen may stand for days.
- Sixteen files below 256 KiB become one, and 32 below 8 MiB, of at most 48 MiB and 128 MB of text. Text is thus
  written three times. Files whose text lies between that of others go with them, so that a terminal's lines stay in
  order.
- An index file takes about 20% of its text where programs count (Claude Code at work), 37% for builds and tests, and
  up to 95% for text that never repeats. An agent at work writes about 0.7 MB of text and 0.12 MB of index an hour
  (measured on 2027-01-01 with 5.3 hours of Claude Code 2.1.358; single agents 0.09 to 0.15 MB).
- A year on the iPad is 4.9 GB for 20 agents that work two thirds of 8 hours in 365 nights, and a person's shells for
  3 hours a day. The two thirds are an assumption. With one third it is 2.5 GB, without a pause and with 12 hours of
  shells 7.7 GB. Not measured: a real night, Codex, and agents that write mostly Japanese, which takes about 2 bytes
  of index for each byte of text.
- A file with the text of a forgotten terminal is written anew. In a recorder that runs this can take minutes; the
  search leaves the terminal out from the first moment on.

- A result is a line with its place, the terminal's title and program, and the matched part.
- One hit for each line in which a match ends, also when many lines came at once. The same words at the same place
  are one line: a sentence in a frame is written with the frame and without it. Hits whose signs `>` and `|` stand
  as typed come first, then the newest. Of hits whose signs stand alike, `search` puts all that terminals showed before
  all that session records say, however far apart they are. The app does so only where a record says what a terminal's
  line says, word for word.
- A match that runs over the end of a file is found once the files are merged; a file therefore ends at a line that
  does not go on.
- Budget: 100 ms per keystroke with a year of text on the iPad, at most 300 MB of memory.
- Imported session records (Claude Code, Codex) are text with origin `claude_record` or `codex_record`.
  They open as text, not as a replay. When a terminal recording has the words, it comes first.
  At most 1 GiB of one record file, unpacked, and 16 MiB of one line are read. What is missing from a known
  record is said by a line at its place; directories that could not be looked at, and files removed before
  they were read to the end, are in the journal. An edit of a record is followed when its file did not grow
  or was replaced. An edit in the middle that comes together with new lines is not noticed.

## Report

`report::night(from, to)` reads events and text, asks the agents' own records and Git, and returns rows. A row is
`(outcome, task, terminal, from, until, facts)`. A fact is structured data with evidence of its own; the
first fact is the reason for the outcome.

What stands beside the rows is in the same JSON object, and a client that does not know it skips it: `repositories`, `unread` and `excluded` (Git),
`records`, and `answered`. In the code that is `report::full`, and `report::night` is the same without it. Who takes a forgotten terminal out of a
report takes it out of these lists too (`Beside::leave_out`).

**What a fact is taken from**, the exact source first. Words on a screen decide only where nothing else exists.

| Source | Tells | When |
| --- | --- | --- |
| Events of the recording | exit codes, ends, a program's own status, waits, silence | always |
| The agent's own record of its session (Claude Code, Codex) | each prompt and its turn, every command and how it ended, pull requests, questions with their answers, interruptions, limits, and all of its closing words | only with `import = true` |
| Git | commits with id, subject and branch, which id replaced which, what is in the main branch, what is pushed, tags, what is not committed | always, unless the folder is gone or Git is missing, which the report says with its name, or it is excluded, which it only counts |
| The screen | the same as the record, as far as it was shown | for programs without a record, and without `import` |

- **Records** are read anew when a report is made, from the files of the agents: those that were written to since `from`,
  from twelve hours before it on, up to the last whole line. So a session that still runs is told up to now. Nothing of that is
  stored. Masks, exclusions and what was forgotten hold as for the import. An agent's sub-agents belong to its session: what
  they ran counts as its work.
- **A record belongs to the terminal that showed its words**: at least half of its sentences, and two or more, at the times
  at which the record has them; or its id in the arguments or on the screen and a sentence. One sentence is enough only in the same
  folder. Folder and time alone prove nothing. Where two terminals showed as much, the record belongs to neither. `records` lists
  every session with its terminal, `by_id`, and how many of how many sentences were `shown`.
- **Git** is asked about the folders of the night's terminals, of their programs and of their commands: for at most 3 seconds a
  question and 8 in all, for at most 8 MiB an answer, with fixed arguments. It writes nothing (`--no-optional-locks`), reaches for
  no network, and runs no program that a repository names (`core.fsmonitor`, hooks, filters, `textconv`, pagers, signing); the owner's own
  settings are not read either. What is told is the state when the report is made.
- **A commit** counts when Git's log of its branches says that it was made here in that time and a branch or tag still has it. One that was
  amended or rebased counts once, with its new id, and `was` has the older ones, for they stand on screens and in what agents said. It is
  given to the terminal whose command made it. Without a command that commits it is given to an agent that was at work there and
  speaks of commits, a helper before its supervisor. Otherwise it is counted, and `by` is empty. Where Git cannot be asked, commits
  count that Git's own words, a line of Claude Code or the agent's words name one by one, and the page says "at least".

| Outcome | From |
| --- | --- |
| waits for you | a `blocked` status that was not followed by work; an unanswered dialog on the last screen; closing words that leave a decision to the reader |
| failed | exit code other than 0 of a program that ended by itself, but not of a shell, which passes on that of its last command; an `error` status; a test or build that failed and that no later run of the same or a wider scope made good; an agent's limit message; closing words that say the work is not done |
| finished | exit code 0 of a command; a `done` status; an `idle` status with closing words or a visible result; a build under a shell whose whole output was recorded and has no error, for `make` and its like never fail without a word |
| stopped | a program ended by a signal; an agent that was interrupted, or closed before its turn was over, also with exit code 0 |
| ended | a command under a shell gave the prompt back, or an agent went idle, and nothing shows how it went |
| still working | the rest, up to the last recorded moment; when the recording stopped earlier, the row says since when nothing is known and is counted apart |

A failed run whose repetition was not seen stays failed, unless the agent says that the tests pass; the row
then shows both. Tests that the agent says failed before its work, or that the reader had told it to expect, do not undo the work: the
run is shown, and the page names it under "Tests that fail at the end". Who admits a slip on the way and says in the same message that
the tests pass has not failed. Commits and pull requests count only when a command of the task made them or its agent says
that it did. What happened inside a gap is given as a range.

An agent that stops and asks waits, also when its words say that something is not done; tests that fail on the
screen are a failure all the same, and the question is shown with it. When the last words only remind of a question, the one that was
asked before is shown with its ways, as long as no person has typed anything since.

- **Closing words** are told in the agent's own words: the first sentence, then those that matter by their form or the heading above
  them (what is left to do, warnings, what was found, what is advised, why it stopped, what was not done, tests), then the others as
  far as there is room. Words that were left out are counted: `…+3` at the end stands for three more points.
- **Waits that were answered** and took a minute or more are in `answered`, with their beginning, their end and what was wanted.
- **Supervision**: a terminal that started others is their supervisor. When it shows nothing for 30 minutes
  while one of them works, that stretch is a row of its own, above all others. What it started are agents, and
  programs that ran on after the turn that started them. A silence goes on across a gap when the supervisor's record has nothing
  in it, or its screen is the same before and after it; it is then as long as the clock says, and the page says how much of it was not recorded.
  A shorter one is no row, but the longest is named.
- **Recording gaps** are shown in the report, never left out. Gaps of under a second at the start of a
  terminal share one line that says how many there are and how long the longest is.
  A pause that is not over is in no recording yet and is shown all the same.
- **Evidence** is `(place, quote, by)`. Before a row leaves the host the place is replayed. With `by: screen`
  the quote must be on that screen and must contain the words of the fact. Exit codes, a program's own status
  and silence are on no screen: `by` names that source, and the quote, which may be empty, only shows what
  stood there. `by: record` and `by: git` are facts from beside the recording whose words the screen does not show: the place is the
  moment at which the turn showed it, or the command made it. A client that does not know a `by` reads it as `other`.
  A statement that fails is dropped; a row whose first statement fails is dropped and counted in
  the report's foot.
- **Order**: lines come up to ten minutes late, so what they say is put in the order of its places before it is
  given to a turn. Lines that are much older than what was read before them say nothing about the lines behind them.
  A commit that only its command shows belongs to the group of commands that ended next after it.
- **Memory**: lines are read one after the other, and at most 64 MB of them are in memory, so a program that
  printed 20 million lines costs time and no memory. Files that the recorder puts together meanwhile are looked up
  anew. Of one session record at most 128 MB are read, and 4 MB of facts are kept, the newest.
- **Size**: at most 120 KiB of JSON, which a night of 30 terminals does not reach. Quotes get shorter first, then what stands beside the rows, then finished rows, then the others. Finished rows go first and rows that
  wait for a person go last; rows left out are counted in `omitted` and stay in the counts. In the text, rows that wait stand in the order of waiting.
- **Cost**, measured on 2027-01-01 on 4 cores with a night of 24 terminals: a report took 0.7 s without these sources and 1.1 to 1.3 s with them;
  2.1 to 2.4 s and 140 MB of memory with 20 repositories of 20,000 commits each and 20 session records of 68 MB each.

## Sync

The iPad runs `yebisu-recorder serve` over its own SSH exec channel (`sheprd_client::exec_ssh_stream`)
and pulls. Frames are `length u32 LE, kind u8, payload`; requests are JSON, file data is raw.

| Request | Answer |
| --- | --- |
| `hello {version}` | host id, recorder version, now, state; `paused_terminals` names those that are paused |
| `report {from, to}` | the report, first of all requests in the morning. Unfinished segments that it points into are closed, if they are older than 20 seconds, so that the next `list` has them |
| `list {after}` | changes since the cursor: files added, files gone, terminals forgotten; and `named`, what those are called whose text is in the index files among them: name, address, program, folder, origin, first and last moment. An older iPad does not read `named`, an older host does not send it. |
| `get {file, offset, len}` | at most 256 KiB, in the clear inside SSH |
| `control {pause, resume, forget, terminal}` | the new state |

- Order: report, index files newest first, then segments of last night: those that the report points at
  before the others. Nothing older is fetched until the owner opens it, and that comes before all the rest.
  What the list names while files are being fetched takes its place in this order; the list is read every 30
  seconds, also in the middle of a long file.
- An index file that the host merged into another one stays, and is searched, until every index file the
  host has is here and reads: all text is found at any moment without a connection. When a terminal is
  forgotten, those go at once.
- What the owner asks of a terminal goes to its machine, by whichever name answers. Once the host has answered,
  it is never sent again, for somebody may have said otherwise at the host since.
- Every answer can be asked for again. The iPad's cursor counts the list, not the files: it moves only
  after what is gone or forgotten has left its disk and the list itself is on it. What the list names and
  the disk does not have is still to be fetched, so nothing is lost when the app is killed.
- `serve` ends when stdin closes and after 120 seconds without a request. A report that is being made then ends
  within about a second.
- A recorder that runs and does not answer is not waited for longer than 5 seconds: the greeting then says that
  nothing is recorded, and the report is sent without closing segments.
- The host answers one request after the other, so a report that takes long holds up everything. One that is
  not there after 20 seconds is given up on a new connection, and asked for again when all else is here,
  then with 10 minutes of patience, one host at a time. Something that the owner waits for ends that at once,
  and so does the selected host when it has waited 3 seconds for a worker.
- A host with an older recorder goes on with a report whose line was cut, and a report that is asked for anew begins
  at the start. So one that was asked for and not received, whatever the reason, is not asked for again for 2
  minutes, then 4, up to 32 (5 seconds at first, for the common quick one).
  After one that came, the next is asked for only after 30 times as long as it took, unless the owner opens the
  report. A line that ends twice during a report, or an answer that does not read, counts as one that takes too
  long: the files still come.
- At most two hosts are synced at once, the selected one always. While a terminal is in use, what nobody waits
  for has about a fifth of the line: pieces that take 50 ms, and after each a pause of four times as long, at
  least 0.1 seconds.
- A session ends when the app leaves the screen for good, and at once when the iPad's key or a pinned host
  key changes. Exit code 127 means that the host has no recorder; it is asked again after 10 minutes.
- Two saved hosts that answer with the same host id are one machine, and one of them is synced: a name that
  answers takes over from one that does not. The recordings stay as long as one of the names is saved.
- A reader whose cursor the host does not know begins from nothing. A terminal that is not named again leaves
  the last report too, for the host may have forgotten it and lost what it says about that.
- The list names closed segments only. What a running terminal showed in the last 10 minutes at most is not
  on the iPad yet.

## iPad

Files live in `state_dir()/recordings/<host id>/`, sealed again with a key that only this iPad's Keychain
holds, and are excluded from backup. Forgotten terminals are deleted before anything new is fetched.

```
hosts                       which saved host is which recorder
recent                      the queries used last
<host>/catalog              the host's list of files, the cursor, what terminals are called, and what the
                            owner asked while the host was away
<host>/report               the last report received, as far as this version reads it
<host>/text/<id>.<p>        piece p of a search index file
<host>/terminals/<uid>/key  this terminal's own random key, wrapped by the Keychain's
<host>/terminals/<uid>/<n>.<p>   piece p of segment n
```

- A piece is 256 KiB, the largest answer. The last piece of a file is written only when the SHA-256 of the
  whole is the one announced, so a file whose last piece is there is complete and checked.
- A copy that is damaged here is dropped and fetched again. A file that is not what the host announced is
  fetched three times at most. One that is, and does not read, is not fetched again until the owner presses
  "Try again". One that only a newer app reads stays, is left out of the search, and the host's line says so.
- A Keychain that is locked is waited for. One that has no key, or another one, while there are files stops
  everything until the owner says that all copies may go: a new key is never made over old files.
- At most 10 GB: the oldest replay goes first, then the oldest text. Nothing newer goes for something older
  unless the owner opened that. 2 GB of the disk stay free, and the recordings give way for that down to 500 MB.
- Dates come from the hosts, so none counts as later than now, and what one host sends takes from another only
  what that has beyond its share, the limit divided by the hosts.
- Forgetting reaches everything once the host confirms: the terminal's key and files, the search's memory and
  the answer on the screen, and the sentences of the last report that show the terminal, also when a report
  made before that arrives later. The list is read again at once, for the host wrote the index files anew.
- From the lists beside the rows go its waits, the record of its session, its name beside a folder or a commit, and
  a folder in which no other terminal was. Its commits in other folders stay, for Git tells them, and count for
  nobody. Folders that could not be read lose their names, for nobody can tell whose they were. Parts of a report that this
  version does not know are not kept.
- A report of an older recorder has no such lists and is shown without them. Of a newer one, what this version does not know is
  shown as such or left out: a fact, a source, a cause of a gap, a list. Only when its rows do not read does the
  older report stay.
- A host's recordings go when the list of saved hosts, read from its file without an error, no longer has it.
- Threads: one opens the store and tells the screens what is new, two sync, one plays each open recording,
  two to four search. The UI thread only leaves wishes and takes the latest `Arc`.
- Index files are searched where they lie. An open one keeps its directory in memory, less than 1% of its
  text, and 32 MB of unsealed blocks stay for the next letter. Directories take 64 MB at most, those used last;
  a host whose files name more than about 300,000 terminals has the rest refused. The best 500 hits are shown.
- The search says what it lacks: how much text a host still has to send, what does not read, and up to when the
  text of a host is here that cannot be reached. Only without such a lack does it say that no terminal has shown
  a phrase.
- A segment counts as covered when an index file has a line of its terminal from inside of it. So **an index
  file has whole segments**, up to the end of the last one (`Extractor::flush`).
- Segments that no index file covers are searched by reading their text out of them, about 4 MB of output a
  second, one at a time because of the memory that takes. 32 MB of such text stay in memory.
- The extractor reads a framed screen by rows and by panes, so a sentence can be there twice, with the frame
  and without. The same words of one moment are one hit, shown without the frame.
- A terminal keeps its name after its replay is over. What has no replay opens as text. An imported record has
  the name that the list tells, or that of its folder when nobody named it; files listed before the host told names
  have none until the host puts them together with others.

Three screens replace the terminal while they are open, so nothing is resized and no key reaches a
host. Herdr 1 is told that nobody looks at the terminal, so its notices come. A connection that begins meanwhile
attaches Herdr 2 terminals at the size that the iPad measured last, or else at their own. The screens are
**Night Report** (⌘⇧R), **Search Everything** (⌘⇧F) and the **player**. The first two also open from
the … menu, the palette and the first-run screen, with a connection or without.

- **Night Report**: what the numbers lack, then the numbers with their terminals and the one thing asked next: since
  when it waits, why it failed, when nobody supervised and how much of that was not recorded. Below them stands whose tests fail
  at the end. Then one block per task, each terminal's night, the gaps and how fresh each copy is.
  "Last night" starts at the last touch or key before the latest pause of 2 hours or more, at most a day ago:
  a connected host keeps the display lit, so an open app is not an app in use. Terminals with one name also say their host, or
  when they began.
- A **block** has few lines at first: the reason and at most three more facts, the closing words in one piece, and the commits in
  one line with where they are (branch, merged, pushed, the id before it was amended). Words and commits are cut to three lines at
  the window's width, and `12 more` counts the points that are left out, here or by the recorder. A touch on its head shows each sentence
  by itself, also waits that were answered, earlier words and how the program ended.
- Every sentence opens its evidence, in a closed block the first one of a line. A commit that no fact tells opens the moment at which it was made.
- ↑ and ↓ choose a sentence and Return opens it; → shows all that its task says and ← the few lines again; space, Page Up and Down, Home
  and End scroll.
- **Git** and the **records of agents** are a line each at the end of the blocks: how many commits are not pushed, what is not committed,
  and about how many folders nothing is known. A touch shows every folder.
- All words of a report are made once, by a worker. The report is shown when they are there.
- **Search Everything**: searches while typing, also the kana that are not converted yet. Recent queries are
  sealed like the recordings, for a query may be a secret. Newer hits that come later stand above what the owner
  chose or scrolled to, and a tap opens what stood under the finger when it came down.
- **Player**: the whole screen scaled to the window. Where that is under 9 pt, as with the 200x120 of an agent
  without a viewer, it opens enlarged at the marked words or the cursor, and a touch shows all of it. 1x, 8x and
  60x, the change before and after, and a time line of the whole recording. A finger that moves away from the
  line drags finer, down to 1/64. Words that ran past while one piece of output was drawn are shown where they
  stood; where no screen has them, the player says so.
- A recording without screens opens as text around the hit.
- The wording of facts, commits, folders and records is that of `report::plain`; tests render both.

Physical checks: R1-R19 in [device-check.md](device-check.md).

## Herdr 1 panes

Herdr 1 offers no raw output, so its panes are recorded by asking, not by listening. The recorder
polls each `herdr.sock` four times a second at most and reads only what changed.

- `pane.copy_motion` gives a content revision that moves with every read of the program's output. A
  pane whose revision stands still is left alone.
- New history comes from `pane.selection.read` by absolute row, starting up to 80 rows before the last known
  one. Every one of these rows must be where it was; if not, the whole history is read and compared line by
  line with what is recorded.
- The end of a history does not prove its middle. When a program wrote enough to have drawn its history again,
  the whole of it is read again as the budget allows; what is new is recorded, with a `Gap`.
- The screen comes from `pane.read` with `source: visible`, `format: ansi` and at most the visible rows
  (`recent` only while the owner has scrolled back), and is stored as a `Paint { Redrawn }`, or as the
  difference to the last one.
- One `events.subscribe` connection per server names new panes. A pane that is gone before it was read is
  recorded as existing with a `Gap`.
- When rows were replaced between two looks and lines may have run through unseen, a `Gap` is written. Opening
  or closing a full-screen program, or `clear`, can therefore cost a gap of one poll. Losses less than 2
  seconds apart are one gap.
- `Some(0)` speaks of the history alone. A full-screen program that came and went during an interruption is not
  in it.
- An exclusion ends with `Gap { Paused, lines: None }`. Lines the pane still has from that time are never
  recorded, also when a program draws them again or the recorder restarts; they show as blank rows.
- When the recorder stops it looks once more at every pane, for at most 2.5 seconds; a pane it could not read
  gets a `Gap` from its last look.
- **`pane.read` with `format: text` and more rows than the screen types mouse input into an agent.**
  The recorder never sends it, never calls `agent.read`, never attaches as a client and never
  controls a terminal session: each of these can type into, resize or refocus a pane.
- What Herdr 1 cannot give is said once per terminal: no exit codes, no popups, and the output after the last
  look at a pane that ended is unverified. Not declared, because nothing shows it: lines that came and went
  between two looks when the pane then looks as if it had only grown, and up to three replaced rows.
