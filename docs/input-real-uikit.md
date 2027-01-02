# Typing on real UIKit

`crates/yebisu-input-lab` proves the input core against a model of UIKit. This suite plays orders of the same kind
on UIKit itself: hardware key events in the iPad Simulator, into the real app, connected over SSH to a host that
writes down every byte its terminals receive. One file of scenarios runs on several builds of the app, and one table
says, per scenario and language, what arrived where in each build and whether that is what a person expects.

**A Simulator proves nothing about an iPad.** There is no Magic Keyboard, no real Bluetooth timing, no dictation, no
Mac. A pass here is a reason to try it on a device, not a replacement for that. A failure here is worth more: the
order can happen.

## Start it

| | |
|---|---|
| Both builds, the public suite | Actions, **Real input**, Run workflow, `builds`: `old=2c5fd08 new=HEAD` |
| One build | `builds`: `new=<commit or branch>` |
| A file that is in the repository | `suite`: its path |
| A file that is not | `suite_text`: the whole file as text |
| Some scenarios only | `only`: parts of their ids, for example `ja.,find` |
| Without the button | change `scripts/ios/real-input/run.json` (the same three settings) and push to `claude/bold-franklin-h02sqp` or a branch named `real-input/...` |

GitHub shows the button once the workflow is on the default branch. The API starts it on any branch that has it:

```sh
gh api -X POST repos/shin1ohno/yebisu/actions/workflows/real-input.yml/dispatches \
  -f ref=claude/bold-franklin-h02sqp -f 'inputs[builds]=old=2c5fd08 new=HEAD' \
  -f "inputs[suite_text]=$(cat my-suite.json)"
```

`HEAD` is the commit of `ref`. The inputs of a run hold 65,535 characters together; put a larger file on a branch. A run
by hand waits for no other run. A push waits for the run of an earlier push that has begun, and replaces one that has
not. Macs are few: GitHub gives up on a job that found none in about 20 to 50 minutes ("not acquired by Runner"); start
it again with `gh api -X POST repos/shin1ohno/yebisu/actions/runs/RUN/rerun-failed-jobs`.

The job summary has the table. The artifact `real-input-table` has it as `table.json` for a page, and
`real-input-<build>` has the evidence: `results.json`, `host.jsonl` (every byte with its time and connection),
`callbacks/` (every key and every call of UIKit), and the logs. What did not pass also has a screenshot, `qa.state` with
the accessibility tree, and the app's typing record (`*.typing.txt`, not from the old build). A build of one commit is
made once and kept in the Actions cache.

On a Mac with Xcode 27.2, xcodegen and Python 3.9 or newer:

```sh
python3 scripts/ios/real-input/suite.py my-suite.json
python3 scripts/ios/real-input/test_build.py TREE     # a clean checkout of the commit to test; edits it
app=$(cd TREE && bash scripts/ios/bundle.sh --release --package yebisu --bin yebisu | tail -1)
python3 scripts/guarded.py python3 scripts/ios/real-input/run.py --app "$app" --build old \
  --suite my-suite.json --out target/real-input/evidence
```

It makes its own Simulator and deletes it, and it starts its own SSH servers on 127.0.0.1.

## The file

```json
{
  "format": 1,
  "name": "my-suite",
  "scenarios": [
    {
      "id": "ja.find.commit",
      "about": "A word in Find, then one in the terminal.",
      "language": "ja",
      "surface": "find",
      "host": "herdr1",
      "steps": ["open:find", "type:nihon", "key:return", {"field": "find:0", "shows": "にほん"},
                "close", "type:ai", "key:return"],
      "expect": {"terminals": {"A": ["あい"]}}
    }
  ]
}
```

| Key | Meaning |
|---|---|
| `id` | Lower-case letters, digits, dots and dashes; unique in the file |
| `about` | One sentence for the reader; may be left out |
| `note` | What a reader of the table has to know, shown beside the name; may be left out |
| `language` | `en`, `fr`, `ja` (romaji), `ja-kana`, `zh-pinyin`, `zh-zhuyin`, `ko`; or a list of up to three, the first one in use at the start |
| `surface` | What the scenario is about, for the table: `terminal`, `find`, `palette`, `search` (of the sidebar), `hosts` (Add host), `new-space`, `forward`, `rename`, `settings` |
| `host` | `herdr2` (default) or `herdr1`. Find, popups and a focus moved from outside exist on Herdr 1 only |
| `start` | The tab that is on the screen: `A` (default) or `B` |
| `pace` | `person` (default): seven keys a second, each held 60 ms; `pauses` in `results.json` says how much longer the pauses really were; after a touch the scenario goes on when the app shows its effect. `fast`: every key right after the last, and nobody waits for anything |
| `steps` | What happens, in order |
| `expect` | What has to be true at the end |

At the start the app is connected to one host with the tabs A and B, and a second host has the terminal `other`.
Nothing has been typed or touched: the first key must arrive without a tap.

### Steps

The words are those of the lab (`crates/yebisu-input-lab/src/web.rs`), with real letters.

| Step | |
|---|---|
| `press:K` `lift:K` | A key goes down, a key comes up |
| `key:K` | Both |
| `type:TEXT` | Every character of the text as a key |
| `switch-source` `switch-source:LANG` | Control-Space until the next, or that, source is in use |
| `soft:TEXT` `soft-return` `soft-delete` `soft-space` `hide-keyboard` | Touches on the software keyboard |
| `band-control` | A touch on Control in the band above it |
| `open:SURFACE` `close` | Opens a surface by touch; closes the one opened last |
| `tap-field:N` | Touches field N of the open surface |
| `tap-terminal` `menu` `menu-paste` `menu-gone` | Touches on the terminal and its menu |
| `clipboard:TEXT` | TEXT is on the clipboard, once per scenario and from the start of the app |
| `switch-tab:A` `switch-tab:B` `switch-host` | The other tab, the other host, by touch |
| `drop` `redial` | The network goes; it comes back and the app connects again |
| `hold-frames` `frame` | The host draws nothing until `frame` |
| `remote-focus:B` `popup` `popup-gone` | Somebody else moves the focus; a program opens a popup (Herdr 1) |
| `output:TEXT` `report-all` | The program in A prints; it asks for every key and its release |
| `background` `foreground` `resize` | The home screen and back; the iPad is turned |
| `wait:MS` `settle` | Time passes; until nothing more arrives. Between keys the pause is exact to a few ms and comes on top of what the pace leaves after a key |
| `{"field": "find:0", "shows": "abc"}` | Looks at a field now. Fields count from 0 |

A key K is a character on a key cap of the language in use (`n`, `ㅎ`, `ㄋ`; for French AZERTY `^` is the dead
circumflex), one of `return escape delete tab space left right up down caps eisu kana` (the last two are 英数 and
かな beside the space bar of a Japanese keyboard), or `paste` (Command-V), `interrupt` (Control-C), `open:find`,
`open:palette`, `open:settings` (the app's shortcuts). `control-`, `option-`, `shift-` and `command-` go in front of it.
`type:` takes characters only.

One scenario uses either the hardware or the software keyboard. The Simulator hides the software keyboard for good
once a hardware key was sent, so scenarios with `soft` steps are played first, on a Simulator that has seen no key. The
Kana source takes romaji from the attached US keyboard; its kana are keys of the software keyboard: `soft:さくら`.

The lab's words for what UIKit or the app does by itself (`turn`, `accept`, `told`, `acquire`) are not steps here.
The check says what to write instead.

### What is expected

`terminals` lists what each terminal received from its first to its last byte: texts, `{"key": "return"}` and
`{"paste": "..."}`, named as in the steps, and `{"key": "left", "at-least": 3}` for a key that was held. `A`, `B`,
`popup` and `other` are the names. **A terminal that is not listed must receive nothing**, so text in the wrong place
always fails. `fields` lists fields that are open at the end, like the check in between: `{"find:0": "abc"}`.

Where the input source may write a word in two ways, both can be right: `{"one-of": ["にほん", "日本"]}` in a terminal's
list, `["にほん", "日本"]` as what a field shows. iPadOS converts Japanese while one types (Live Conversion), after a
delay of its own, so nearly every Japanese word needs this.

Write what a person expects who looks at the screen. The file knows nothing of the inside of the app. What UIKit does
in its own text fields is right by definition: ん at the end of a word is typed `nn` (`nihon` and Return commit にほn),
and Escape has to be pressed twice before a Japanese word is gone. In 2c5fd08 the sidebar search and Rename still are
UIKit's own fields: `ja.search.fast` shows there what UIKit itself does with keys that come without a pause.

A file is checked completely before anything runs; every mistake is named with its scenario and step.

## Results

| | |
|---|---|
| pass | Everything as expected |
| **FAIL** | Something was lost, doubled or somewhere else, in both tries |
| **FAIL** (one of two tries) | It happened once in two tries: the order decides |
| not driven | A touch found no control, or the app never got as far. It says nothing about the input |
| not played | The job's time was over |

What did not pass is played a second time, from a fresh start of the app. A failed try does not count if
the Simulator left a key down for more than 400 ms that the scenario only typed: UIKit repeats such a letter, and no
person held it. After five tries of that kind the scenario is not driven. "A line editor would show it right" means
that the program got wrong characters and then Delete keys that take them back: a shell shows the right word, a program
that acts on every key does not.

To see why a scenario failed, read its callbacks and its bytes side by side:

```sh
python3 scripts/ios/real-input/callbacks.py callbacks/ja.palette.open-in-word-1.jsonl
```

Each line has the time, the calls it happened inside of, and the text UIKit typed or marked; a press that waited says
for how long. `to UIKit` is a press the view handed on. `marked` in `results.json` is what UIKit had marked when a
shortcut went down, which is what the screen showed.

The new build also writes down who asked whether text is marked (`--questions` shows it). herdr-uikit asks once about
every press, and the app answers none there so that its core hears of the key; UIKit has to get the truth. An answer that
went to the wrong one is a `WRONG ANSWER` line, and `wrong_answers` in `results.json`. It does not fail a scenario by
itself.

## How it works

| File in `scripts/ios/real-input` | |
|---|---|
| `suite.py` | The format and its check |
| `run.py`, `play.py` | Plays a file; carries out the steps of one scenario |
| `keyboard.py`, `layouts.py` | Keys, their timing, and which key types what in a language. The events go through CoreSimulator (`uikit-probe/hid/simkeys.m`), key-down and key-up apart |
| `bench.py`, `ui/` | The Simulator, the app's saved state, and a UI test that touches and reads |
| `watch/Watch.m`, `callbacks.py` | A library that is loaded into the app of any build and writes down every key and every call between UIKit and the view that has the keyboard |
| `screen.py` | Which controls open, close and switch what. The only file that knows a build's screens |
| `fixture_host.py`, `core_wire.py` | The host with Herdr 2, played by this program |
| `herdr1_host.py`, `herdr1_wire.py` | The host with Herdr 1 |
| `sshd.py`, `relay.py`, `gate.py` | The Mac's own sshd on 127.0.0.1, which runs nothing but the relay; and the network that `drop` cuts |
| `received.py`, `table.py` | Bytes into keys and texts; results into the table |
| `test_build.py` | What a test build adds to a commit |
| `plan.py`, `run.json` | What a run of the workflow does |

The app is not told that this is a test beyond a few environment variables. It reads its saved hosts, opens the last
connection as after any launch, and reaches the host over its own SSH client with its own device key and pinned host
key. On Herdr 2 the bytes are those the core would write to the program's PTY. Herdr 1 takes keys by name; there the
bytes are what Herdr writes for a program without a keyboard protocol.

`test_build.py` adds to a commit, and refuses a tree it does not fit: the saved connection opens although the QA layer
is on, what `clipboard:` names is on the clipboard, `qa.state` gets `texts`, and some controls get QA identifiers. A
build whose core hears of every key also gets `real_input.rs`, which writes down answers and hands out the typing
record. Apart from the one line that writes an answer down, the code that takes keys or text is not touched. A tree that mentions `YEBISU_REAL_INPUT` is taken as it is, and has
to bring the same itself:

- a launch with `YEBISU_REAL_INPUT` in the environment opens the saved connection (`launch_restore.rs`), and one with
  `YEBISU_REAL_INPUT_COPY` puts that text on the clipboard;
- `qa.state` has `texts`: per open surface the texts of its fields, a composition included, named `find`, `palette`,
  `add-host`, `forward`, `settings`, and `search` and `rename` if they are not UIKit's own fields any more;
- the identifiers in `screen.py`.

## What it cannot do

- A Magic Keyboard, Bluetooth, a Mac: other timing, and on a Mac another way for text to arrive.
- Dictation, press-and-hold accents and the character picker: nothing in the Simulator starts them.
- The exact turn of UIKit's run loop between two events. A scenario gives an order and a pace; the lab gives every
  order. A pass means that this order came out right at this speed.
- A paste of what another app copied: iPadOS asks first, and the Simulator refuses without showing the question. Here
  the app itself put the text on the clipboard.
- Kana typed on a Japanese keyboard: the Simulator has a US keyboard. Kana by touch works.
- The software and the hardware keyboard in one scenario.
- A paste that fails, and a host that refuses a switch.
