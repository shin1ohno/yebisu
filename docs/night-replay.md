# Night replay and total recall

A program on each host records what every terminal shows. The iPad replays any
moment of it, searches all of it without a connection, and opens the morning
with a report whose every line is backed by a recording. Herdr is not modified.

This file is the contract between the parts. Code that disagrees with it is wrong,
or this file changes in the same commit.

## Parts

| Crate | Runs on | Responsibility |
| --- | --- | --- |
| `yebisu-recall` | host, iPad, WebAssembly | The formats and everything computed from a recording: masking, replay, text, search index, report. No sockets, no threads, no clock, no GPUI. |
| `yebisu-recorder` | host (Linux, macOS) | Watches herdr-core, writes recordings, serves them over stdio, installs itself as a user service. |
| `yebisu-recall-web` | WebAssembly | A thin C interface over `yebisu-recall` for the public try-it page, so the page runs the shipped code. |
| `yebisu` (`recordings`, `shell/night`) | iPad | Pulls recordings over SSH, keeps them, and draws the report, the player and the search. |
| `yebisu-seal` | a host the working agents do not use | Sets real nights aside, keeps questions and answers, returns scores only. |

## Rules that hold everywhere

1. **Observe only.** The recorder attaches with `observe: true`. It never sends DATA,
   RESIZE, FOCUS or FACTS, never calls a method that changes a terminal, and never
   starts a core: it connects only to sockets that already answer.
2. **A gap is a fact.** When bytes may be missing the recorder writes a `Gap` with its
   cause and bounds. Silence about a possible loss is the worst defect this system can have.
3. **Masked before stored.** No secret value reaches a disk, on the host or the iPad.
4. **Evidence or nothing.** A report line whose evidence does not replay is not shown.
5. **Untrusted input.** Terminal bytes, core messages, session records and files from a
   host are all untrusted: every length is bounded before it is allocated.
6. **Deletion deletes.** Forgetting a terminal destroys its key and its files, rewrites
   every index that held its text, and reaches the iPad on the next sync.

## Identity and time

- A **terminal** is `TerminalUid`: the first 16 bytes of SHA-256 over the recorder's host id,
  the core id, the address and the creation time. An address reused after `hc rm` is another uid.
- A **moment** is milliseconds since the Unix epoch on the recording host. When the wall clock
  steps back, the recorder keeps the last value and writes a `Clock` event.
- An **event** has a sequence number that starts at 0 per terminal and grows by one. The
  numbers have no holes: a missing number is a damaged recording, not a gap.
- A **place** is `(uid, moment, seq)`. Search hits, report evidence and the player all use it.

## Recorder

### Finding terminals

Each herdr-core session has a state directory `${XDG_STATE_HOME:-~/.local/state}/herdr-core/<session>/`.
Its `core.lock` holds the socket path. The recorder lists those files every 2 seconds and connects
to sockets that answer. It never runs `hc` (which starts a core), never locks `core.lock`, and
never touches a `*.holder.*.sock` (a hello there evicts the core).

Addresses with `/` belong to another machine and are left to that machine's recorder.

### Attaching without a trace

herdr-core 0.1.13 applies the size rule when an observer attaches or leaves (`viewers.rs:75`). A
terminal whose size is not the configured `headless` size and that has no typing viewer, which
happens only after the core restarted, would be resized by an observer. Therefore:

| Core | Record size | Attach |
| --- | --- | --- |
| offers `size_control`, or the 0.1.23 rule (only a typing viewer claims size) | any | `observe: true` |
| older | equals `headless` | `observe: true` |
| older | differs | `observe: false, resumed: true`, the record's own size, no display facts. Nothing is ever sent on it. When a `size` event shows that somebody else leads, or the size equals `headless`, it is replaced by an observer. |

`headless` comes from `~/.config/herdr-core/config.toml`, default `200x120`.

### Staying complete

- One framed connection per core. Subscribe first, then attach every live local terminal of the
  snapshot, then each `created` or `restarted` one at once with the largest history.
- A reader thread per core drains the socket into bounded memory and returns credit at once. The
  core drops output after about 4.25 MiB unread per terminal, 65 ms of a program printing flat out.
- A terminal that finished before it could be attached is read once with `terminal.read`. One
  that is already gone (`--rm`) is recorded as existing with a `Gap`.
- `terminal.read` is called with `lines: 0` only, except for a finished terminal: with lines it
  scrolls a live full-screen program.

These are possible losses. Each leads to a `Paint` and, unless the recorder proves that nothing is
missing, to a `Gap`:

| Sign | Proof that nothing is missing |
| --- | --- |
| The connection ends (core restart or crash) | The history replayed after attaching again overlaps the last lines known |
| The 160-byte paint prefix inside a stream, followed by the core's own `?9001` trailer | The same, by attaching again with history |
| `missed` on the event channel | The snapshot in it accounts for every terminal and state |
| The recorder itself restarts | The same overlap, from the last recorded screen |
| Newlines counted differ from `printed` in the core's `terminals.json` when a terminal finishes | None: an `Unexplained` gap |
| The recorder's screen differs from `terminal.read lines: 0` | None: an `Unexplained` gap and a fresh paint |

The last two are audits. They read private or live state, so they may be unavailable; the recording
then says that it was not audited, never that it is complete.

### Effect on the host

Budget with 20 terminals at agent rates: at most 2% of one core and 200 MB of memory, and no
measurable change in the programs. A program printing flat out runs 19 to 34% longer with any
viewer attached to 0.1.13, the recorder included (measured, 53 MB of output); at 64 KB/s for each of
20 terminals the core's extra work was 0.06 CPU seconds in 8 seconds.

## Masking

Recorded bytes stay replayable, so a secret is overwritten in place: every character of it becomes a
character of the same width and byte length (`*`, or `＊` for a wide one).

1. The recorder runs its own emulator, in which each cell remembers which input byte drew it.
2. Before a cell is overwritten, erased or scrolled away, and when a line settles, its logical line
   (soft wraps joined, box frames stripped for program-made wraps) goes through the rules.
3. Output waits in memory until every line it touched has settled, at most 10 seconds. Then the marks
   are applied to all of it, the drafts of a growing secret included, and only then is it stored.
4. A value found by a rule with a known shape is remembered in memory, so that its fragments are
   masked wherever they appear later.

Rules are `ccs-redact` r1 of `session-search`, used as a pinned dependency, plus our own set `t1` for
what terminals show and session records do not. The rule set's name is stored in every segment.
Titles, status messages, working directories, arguments and hyperlinks are masked as text.
Clipboard writes (OSC 52) are dropped. Keystrokes are never recorded.

Without the HMAC key the recorder refuses to record: it never stores unmasked output.

## Storage on the host

Root: `${XDG_STATE_HOME:-~/.local/state}/yebisu-recorder/`, mode 0700, every file 0600.

```
host.json                 host id, format version
key                       32 random bytes, base64; wraps the terminal keys
mask.key                  HMAC key of the masking tags
config.toml               retention, size limit, excluded paths, names and sessions
terminals/<uid>/key       this terminal's random key, wrapped by `key`
terminals/<uid>/meta      its record and state, sealed
terminals/<uid>/<n>.seg   sealed segments, n = 0, 1, 2 ...
terminals/<uid>/live      the unfinished segment: sealed blocks, appended
text/<span>.idx           search index files, sealed with `key`
journal                   the recorder's own life: starts, stops, heartbeats, losses, deletions
control.sock              for `status`, `pause`, `resume`, `forget`
```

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
  costs its own append alone: what is intact before and behind it still reads. **Whole appends missing at
  the end do not show**, and a crash of the host can leave just that. Therefore every restart leads to a
  `Gap` up to the restart, also when `live` is undamaged; the overlap of the history alone can say that
  nothing is missing. The gap starts at the last moment read, or at a later one up to which the journal
  says that everything was synced. When `live` is damaged the journal's word does not count.
- What is recorded is in `live` within 1 second and synced within 5. The journal names the moment up to
  which that is done.
- The head read without the body is a claim. With the body, its positions, keys and raw bytes are checked.
- A record, a status or a foreground program is at most 1 MiB of JSON. A longer one is shortened, never
  refused: a text that was cut ends in `…`, and `…+3` stands for three arguments or labels left out.
- Forgetting a terminal removes `key` first. Everything sealed with it is unreadable from then on.

Defaults until the owner chooses: keep 400 days of text, 30 days of replay, at most 50 GB per host.
When the limit is reached the oldest replay goes first, then the oldest text, and the journal says so.

## Command line

| Command | Does |
| --- | --- |
| `run` | The daemon. |
| `install [--dry-run]`, `uninstall [--forget-everything]` | The user service, keys and safe defaults; one command, no root. |
| `status [--json]` | What is recorded, how much is stored, the losses of the last 24 hours. |
| `pause`, `resume`, `forget` `<terminal>` | One terminal, by address, name or uid. |
| `terminals [--from T] [--to T] --json` | One line each: uid, record, first and last moment, segments, gaps. |
| `report --from T --to T [--json]` | The report, as text or as JSON. |
| `search [--limit N] --json -- <words>` | One line per hit: `uid, at, seq, until, text, from, to`. |
| `screen <uid> <at> [<seq>]` | The replayed screen at that place, as text. |
| `export <uid> <dir>` | Segments in the clear, for tests and for the public page. |
| `verify [--json]` | Reads everything: digests, missing numbers, undeclared holes. |
| `import [--dry-run]` | Takes in existing session records now instead of in the background. |
| `serve` | The sync service on stdin and stdout. |

`T` is milliseconds since the epoch or `YYYY-MM-DDTHH:MM`. JSON output is one object per line and only
grows fields. Exit code 0 is success, 1 a refusal with a reason on stderr, 2 a wrong command line.

## Text

`extract` turns a recording into **lines a person saw**: once, in order, whole, with the place they first
appeared.

- A line is written when it scrolls away, is erased or overwritten, or has stood still for a second.
- Soft-wrapped rows are one line. Rows a program wrapped itself stay rows; search joins them.
- A line that grew (`Hel`, `Hello wo`, `Hello world`) is written once, at its last form.
- A redraw of lines already written, in the same order, writes nothing.
- A line that changes only in its numbers and spinner is written at each distinct wording while it
  stood; every wording that was on screen long enough to be read stays findable.

`normal` maps both text and query before they meet: NFKC, case folding, then every blank, line break,
box-drawing character and prompt gutter removed. A phrase broken across rows is found because
the break is not in the text. A hit is checked against the text itself, so matches are exact substrings
of what was shown.

## Search

Text goes into immutable index files, newest first. Each is searched alone, so new text is a new small
file and files merge in the background on the host; the iPad only receives and reads them.

- A result is a line with its place, the terminal's title and program, and the matched part.
- Budget: 100 ms per keystroke with a year of text on the iPad, at most 300 MB of memory.
- Imported session records (Claude Code, Codex) are text with origin `claude_record` or `codex_record`.
  They open as text, not as a replay. When a terminal recording shows the same words, it comes first.

## Report

`report::night(from, to)` reads events and text and returns rows. A row is
`(outcome, task, sentence, place, evidence)`.

| Outcome | From |
| --- | --- |
| waits for you | a `blocked` status that was not followed by work; an unanswered dialog on the last screen |
| failed | exit code other than 0; an `error` status; a last turn that ends in a failed build, test or limit message |
| finished | exit code 0; a `done` or `idle` status after work, with commits, pull requests or passed tests in its text |
| stopped | work that ended without any of the above, and terminals that ended by signal |
| still working | the rest |

- **Supervision**: a terminal that started others is their supervisor. When it shows nothing for 30 minutes
  while one of them works, that stretch is a row of its own, above all others.
- **Recording gaps** are shown in the report, never left out.
- Evidence is `(place, quote)`. Before a row leaves the host the place is replayed and the quote must be on
  that screen. A row that fails is dropped and counted in the report's foot.

## Sync

The iPad runs `yebisu-recorder serve` over its own SSH exec channel (`sheprd_client::exec_ssh_stream`)
and pulls. Frames are `length u32 LE, kind u8, payload`; requests are JSON, file data is raw.

| Request | Answer |
| --- | --- |
| `hello {version}` | host id, recorder version, now, state |
| `report {from, to}` | the report, first of all requests in the morning |
| `list {after}` | changes since the cursor: files added, files gone, terminals forgotten |
| `get {file, offset, len}` | at most 256 KiB, in the clear inside SSH |
| `control {pause, resume, forget, terminal}` | the new state |

- Order: report, index files newest first, then segments of last night, then what the owner opens.
- Every answer can be asked for again. The iPad's cursor moves only after the bytes are on its disk.
- `serve` ends when stdin closes and after 120 seconds without a request.

## iPad

Files live in `state_dir()/recordings/<host id>/`, sealed again with a key that only this iPad's Keychain
holds, and are excluded from backup. Forgotten terminals are deleted before anything new is fetched.

Three screens replace the terminal area while they are open, so nothing is resized and no key reaches a
host: **Night Report** (⌘⇧R), **Search Everything** (⌘⇧F) and the **player**.

## Herdr 1 panes

Herdr 1 offers no raw output, so its panes are recorded by asking, not by listening. The recorder
polls each `herdr.sock` four times a second at most and reads only what changed.

- `pane.copy_motion` gives a content revision that moves with every read of the program's output. A
  pane whose revision stands still is left alone.
- New history comes from `pane.selection.read` by absolute row, starting 80 rows before the last known
  one. The last five stored lines must be found in it; if they are not, a `Gap` is written.
- The screen comes from `pane.read` with `source: recent`, `format: ansi` and at most the visible
  rows, and is stored as a `Paint { Redrawn }`, or as the difference to the last one.
- **`pane.read` with `format: text` and more rows than the screen types mouse input into an agent.**
  The recorder never sends it, never calls `agent.read`, never attaches as a client and never
  controls a terminal session: each of these can type into, resize or refocus a pane.
- What Herdr 1 cannot give is said once per terminal: no exit codes, screens between two polls are
  not kept, and the output between the last poll and the end of a pane is unverified.
