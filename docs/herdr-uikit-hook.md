# Two additions to herdr-uikit that the input core needs

Both are in https://github.com/shin1ohno/herdr-uikit/pull/52, which the owner
allowed on 2026-12-25 and has not merged yet. yebisu pins its commit `8975609`.
The table says what went wrong with `70a6c3a`, the revision before it.

The input core (`docs/input-core.md`) gets every order of keys right as long as
its block on the main queue runs before the next key. Two things remain that
the app cannot mend, because it is only called inside a borrow of GPUI, where
UIKit must not call back.

An earlier version asked for a third one, to be told of the presses that UIKit
gets while text is marked. It is not needed any more: the app answers that
nothing is marked while herdr-uikit routes a press, so it hears of every key.

| | What goes wrong today | What the person sees | Evidence |
|---|---|---|---|
| 1 | After a stall of the main thread UIKit delivers the waiting keys and touches back to back; the app's block runs after all of them | a letter typed right behind a shortcut or a tap that changes the place is not converted (Japanese, Chinese, Korean): `k` instead of か. Without the core's guard it would join the old word in the new place | 122 of 131 pairs of keys, 12 of 12 with a touch; 9 of 9 wrong if UIKit is told from a block, 9 of 9 right if it is told in the press (docs/uikit-facts.md F55 to F66) |
| 2 | `delete_in_handler` finds nothing before the caret and returns | a held Delete stops where the composed text ends; the rest of the line in the terminal stays | `text_input/editing.rs` |

## 1. Run the app's block before the next key or touch

```rust
/// Runs `task` on the main thread, outside every borrow: from the main queue,
/// or at the start of the next press or touch that UIKit delivers, whichever
/// comes first.
pub fn run_before_next_input(task: impl FnOnce() + 'static);
```

A thread-local queue of tasks (`src/before_input.rs`). The function appends and
posts one block to the main queue that empties it. `sendEvent:` of the
application class empties it as well, before it hands an event on, so it covers
keys, touches and key commands in one place. An event inside another one does
not, because GPUI can be borrowed then. A task that adds another one has it run
in the same go, at most eight times, so that a mistake cannot hang the app.

The app answers `Effect::AskQuiet` with this function instead of the main queue
(`input_port/effects.rs`), and assumption A4 is true by construction.

## 2. A Delete that finds nothing is a key

In `delete_in_handler`, where `previous_char` returns `None` and nothing is
marked or selected, a hardware Delete is sent on with
`self.tap_key(keymap::backspace())`, where it used to be dropped.
The terminal gets the Delete; an empty field ignores it.

## What it costs and what it proves

No change of behaviour for an app that does not call the function of 1; 2
changes an ignored key into a delivered one. With 1 the search with stalls of
the main thread (`sweep ... stall`) has to become as clean as `ipad`, and E10
leaves the table in `docs/input-core.md`; with 2, E9 does.
