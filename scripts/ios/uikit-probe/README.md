# UIKit probe

A small app whose one view adopts `UIKeyInput` and `UITextInput` the way herdr-uikit's text view does. It writes
every callback UIKit makes to a JSONL file. The input core's model of UIKit is drawn from these recordings, not
from what the documentation suggests. It contains no yebisu code and no Rust.

| File | Content |
|---|---|
| `App/` | The probe app: text view, documents, recorder, and a control socket on 127.0.0.1 |
| `Tests/TyperServer.swift` | A UI test that types what it is told to, by `typeKey` or by touches |
| `hid/simkeys.m` | Hardware key events through CoreSimulator, with separate key-down and key-up |
| `scenarios.py` | What is typed and what the app does in between, in one line per scenario |
| `stalls.py` | The scenarios with a sleeping main thread, dead keys and held keys |
| `pending.py` | Many keys pending at once, also typed into UIKit's own field (`App/NativeField.swift`) |
| `recordings/` | The runs that `docs/uikit-facts.md` cites |
| `run.py` | Builds, boots a new Simulator, runs the scenarios, collects the evidence |
| `report.py` | Turns a JSONL file into a readable list per scenario |

## Run it

On GitHub: push a change of this directory to the branch named in `.github/workflows/uikit-probe.yml`, or
dispatch that workflow. The artifact `uikit-probe` holds everything below.

On a Mac with Xcode 27.2 and xcodegen:

```sh
export DEVELOPER_DIR=/Applications/Xcode_27.2.app/Contents/Developer
python3 scripts/guarded.py python3 scripts/ios/uikit-probe/run.py --phases "keyboards hid:stalls,changes-ja"
python3 scripts/ios/uikit-probe/report.py target/uikit-probe/evidence/hid-*.jsonl --scenario E4.ja --markers
```

It creates its own Simulator and deletes it. `--minutes` stops it from starting another scenario after that time.
`--phases` names what to record: `scenarios.GROUPS` holds the groups, and one job does not have time for all of them.

## Read the evidence

`report.txt` has one block per scenario. Its head line names the input source UIKit really used and says
`composed=NO` when no input method took part: such a run says nothing about compositions.

Each line of the JSONL has `seq`, `t` (ms), `turn` (run loop iterations of the main thread), `in` (UIKit entry
points on the stack, for example `["sendEvent", "pressesBegan"]`), `origin` (what the run loop was calling out
to), the view's document, marked range and selection after the callback, `app_language`
(`UIApplication.shared.textInputMode`) and `view_language` (the view's own `textInputMode`, also while it is not
first responder). `calls` numbers a call stack that is written out once. `marker` lines show when a
`DispatchQueue.main.async` block and a `perform(afterDelay: 0)` that were queued at each press came round.

## Limits

- The Simulator's input methods run; a Magic Keyboard, dictation and the iPad's own timing do not.
- The document holds only the synthetic words of `scenarios.py`, so recording text is safe here. Do not copy this
  recorder into the app.
- `skipQuiescence` in the UI test and `simkeys` use private names of Xcode 27.2. Both check them and say what is
  missing.
