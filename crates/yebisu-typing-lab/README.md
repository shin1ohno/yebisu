# yebisu-typing-lab

Records real programs on a real, private herdr-core, replays the recordings
behind a simulated network and scores predicted echo. What is measured and why
is in [docs/typing-lab.md](../../docs/typing-lab.md). A host tool for Linux;
the app does not contain it.

    cargo build --release -p yebisu-typing-lab

    yebisu-typing-lab record --script bash.json --out bash.jsonl
    yebisu-typing-lab replay --net rtt50,rtt200-lossy --files recordings/
    yebisu-typing-lab explain --net rtt100 bash.jsonl | less

## record

`--hc` (`YEBISU_LAB_HC`) is the herdr-core binary, `--programs`
(`YEBISU_LAB_PROGRAMS`, default `tools/typing-lab/programs`) holds
`<program>/run.sh` and `mock_llm.py`, `--typists` (`YEBISU_LAB_TYPISTS`) holds
`<id>_keystrokes.txt` of Dhakal et al. (CHI 2018), which are never committed.

Each run has its own home, state, socket and core under `/tmp/yl<pid>-0`, and
ends only what it started, including processes that outlive their terminal. A
`run.sh` gets `LAB_RUN_DIR` (empty), `LAB_MOCK_URL`, `LAB_VARIANT`,
`LAB_VERSION` and `LAB_PROGS`; `mock_llm.py` is started for it unless
`LAB_MOCK_URL` is set. `--uplink <net>` holds the keys back by that network's
jitter, loss and stalls, so that the program sees the bursts.

Do not record on a busy host: the program then answers late, and the host is
what gets measured. `BUSY HOST` in the result and `busy_ms` in the header say
that it happened.

`tools/typing-lab/scripts/*.py <outdir>` write the scripts of the development set
and of the public page. A script is one JSON object:

| Field | Meaning |
| --- | --- |
| `name`, `program` | Required. `program` names `<programs>/<program>/run.sh` |
| `argv` | A program of its own instead of `run.sh` |
| `version`, `variant` | For the header, and `LAB_VERSION`, `LAB_VARIANT` |
| `env` | Added last; `{RUN_DIR}` is the run's empty directory |
| `mock` | `MOCK_*` settings of `mock_llm.py` |
| `cols`, `rows`, `lang` | 100, 30 and nothing by default |
| `ready` | Required. A regular expression the screen must match first |
| `timeout_ms` | For `ready` and every wait; 15000 by default |
| `typist` | Whose rhythm to use where a step names nobody: an ID, a path, or `lognormal:<median ms>:<sigma>` for a rhythm that belongs to nobody |
| `steps` | In order; each has exactly one of the fields below |

| Step | Meaning |
| --- | --- |
| `{"sentence": 3, "typist": "100124"}` | What this person typed as their sentence 3 (from 0): characters, typos, corrections and times as they were. Pauses are cut to 4 s |
| `{"type": "ls -la"}` | This text, one character at a time, with the person's own intervals |
| `{"keys": ["ctrl+a", "shift+enter", "up"]}` | Named keys: `ctrl+`, `alt+`, `shift+` before `enter esc tab backspace delete insert left right up down home end pageup pagedown space f1`..`f20` or a character |
| `{"commit": ["日本語の", "文章を"]}` | Input method commits; each comes after the time the person needs for two keys for each character and two more |
| `{"paste": "a\nb"}` | One paste |
| `{"resize": [80, 24]}` | The viewer's new size |
| `{"host_send": "text"}` | `hc send` from the host, not waited for |
| `{"wait_screen": "^\\$$"}` | Until the screen matches; `^` and `$` match at every line, rows have no trailing spaces |
| `{"wait_quiet_ms": 300}` | Until nothing came for this long |
| `{"pause_ms": 1500}` | The person waits |

Steps that type also take `every_ms` (a fixed interval), `secret` (nothing may
be predicted; the recorder stops if the terminal shows what such a step typed,
and a replay does not score that step; leave the mark away for what is typed
before a password prompt shows, because the kernel echoes some of it and the
terminal's own flags say which keys are secret) and `input` (whether an input line has the caret; Enter and Esc
alone are `false`, everything else `true`; set it for Vim commands and for an
Enter that adds a line). Waits take `timeout_ms`.

## replay

`--net` takes a list or `all`. `rtt<ms>` is clean. `-lossy` adds jitter and
loses 1 % of the packets, each costing the round trip and 200 ms. `-stall` adds
stalls of 1 to 3 s every 8 to 20 s. `@<seed>` gives other random numbers.

`--engine` is `predict` (default), `none`, `oracle` or `liar`. The oracle draws
the truth: if it is not at 100 % visible and 0 wrong, the scorer is too strict.
The liar is the oracle with one wrong letter about every 50 keys: `LIES found`
must be all that were told, or the scorer is too lenient.
`--app new` adds one 120 Hz frame (8.3 ms) before a change is on the display.
`--app old` also adds what the polling app adds: U(0,8) + U(0,10) ms to a key
and U(0,33) ms to a frame. `--app 1,2` or `1,2,0` gives key, frame and display
delays in ms. `--no-receipts` stops the answers for `Engine::received`;
`--no-hints` also keeps the program's name, bracketed paste and the alternate
screen from the engine, as on Herdr 1.
`--files` lists every recording, `--json` prints everything.

`numbers --net all <files>` prints one JSON for the public table: the old app
(`--app old`, no engine) beside the new one, by group of programs and network.

| Column | Meaning |
| --- | --- |
| `input` | Input keys (docs/typing-lab.md) |
| `vis<10ms` | Judged keys that were right 10 ms after the press |
| `wrong/k`, `caret/k` | Keys with a wrong guessed cell, and with only a wrong caret, for 1,000 input keys |
| `unjudged` | Keys that the server answered together with later ones, and nothing says what the screen was after them (below) |
| `leak` | Keys at a password prompt that showed something |
| `first` | Press to first correct pixel |
| `repair` | Most frames, and time, that a wrong cell outlived the server's answer |
| `group` | Input keys judged together with a later key |
| `silent`, `withheld` | The engine's own counts for input keys |
| `final` | Cells of the last screen that a guess still changes |

Behind the line: `stale-suggestion` keys were right, but the grey text after the
caret was still the old one; `stray` guesses came before any key; `never` keys
never stood on the screen; `emulator-not-server` cells differ between this
emulator and `hc read`, without any guess (variation selectors are ignored);
`MOSTLY-UNSCORED-SESSIONS` have 20 or more typed characters of which fewer than
half became input keys, usually because no caret was found: stderr names them,
and their score says little.

A program that is given several keys at once redraws once, so the server never
showed what the keys before the last one did. If only plain text follows a key,
and that text stands right before the caret in the last screen with nothing
after it, then the screen after the key is the last one without that text, and
a guess must equal it. Otherwise (an Enter at the end of a burst, a wrap, text
after the caret, or text from before the burst that moved) the key is `unjudged`: only a letter that stands nowhere near
the line and was not typed is still called wrong.
With `YEBISU_LAB_TRACE=1` both commands also print the engine's own view after
every event (`Engine::trace`): how far the line is trusted, and what it holds
of each pending key. It shows no text.

Start `record` without a shell's `&`, or through `env --default-signal=INT`: a
job in the background ignores Ctrl-C, and Python and Node inherit that.

## Limits

- Loss and stalls on the way up change what the program does. A replay cannot
  invent that: record with `--uplink`. A replay only adds jitter to the keys.
- A key's answer is found by time and by its effect on the caret's line, since
  the server does not say. Keys closer together than the program's redraw time
  (`redraw_ms` in the JSON) share a truth.
- Only the caret's row and guessed cells are compared. A menu below the line
  is not.
- A resize is replayed as a frame of the new size that arrives with the
  server's output. The app changes its own copy at once.
- The delay from the display's frame to light is not modelled.
