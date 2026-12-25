# Three additions to herdr-uikit that the input core needs

A proposal for the owner. Nothing in the fork was changed. It is written against
herdr-uikit `70a6c3a`, the revision yebisu pins.

The input core (`docs/input-core.md`) gets every order of keys right as long as
its block on the main queue runs before the next key. Three things break that,
and none of them can be mended from the app, because the app is only called
inside a borrow of GPUI, where UIKit must not call back.

| | What goes wrong today | What the person sees | Evidence |
|---|---|---|---|
| 1 | After a stall of the main thread UIKit delivers the waiting keys and touches back to back; the app's block runs after all of them | a letter typed right behind a shortcut or a tap that changes the place is not converted (Japanese, Chinese, Korean): `k` instead of か. Without the core's guard it would join the old word in the new place | 122 of 131 pairs of keys, 12 of 12 with a touch; 9 of 9 wrong if UIKit is told from a block, 9 of 9 right if it is told in the press (docs/uikit-facts.md F55 to F66) |
| 2 | While text is marked, a key goes to UIKit and nobody tells the app | Escape, Tab or an arrow pressed within about a tenth of a second of the Delete that emptied the composition does nothing; on a Mac, keys after a stall can be taken apart in the wrong order | `key_routing.rs` `uikit_first`; `docs/input-core.md` E1, E2, A7 |
| 3 | `delete_in_handler` finds nothing before the caret and returns | a held Delete stops where the composed text ends; the rest of the line in the terminal stays | `text_input/editing.rs` |

## 1. Run the app's block before the next key or touch

```rust
/// Runs `task` on the main thread, outside every borrow: from the main queue,
/// or at the start of the next press or touch that UIKit delivers, whichever
/// comes first.
pub fn run_before_next_input(task: impl FnOnce() + 'static);
```

A thread-local queue of tasks. The function appends and posts one block to the
main queue that empties it. `__presses_began`, `__presses_ended` and the touch
entries of `window/view.rs` empty it as their first act, before `modal_fences`,
`record_presses` or a dispatch to GPUI. A task that adds another one runs it in
the same go, at most eight times, so that a mistake cannot hang the app.

The app then answers `Effect::AskQuiet` with this function instead of the main
queue. Nothing else changes, and assumption A4 is true by construction.

## 2. Tell the app of a press that UIKit gets

```rust
pub struct UikitPress {
    /// As in `KeyDownEvent`, with the text left out.
    pub key: SharedString,
    pub modifiers: Modifiers,
    /// UIKit repeats it.
    pub repeat: bool,
}

/// Called before UIKit gets a press that GPUI was not asked about.
pub fn on_uikit_press(window: AnyWindowHandle, f: impl Fn(&UikitPress) + 'static) -> Subscription;
```

Called in `route_press` where `uikit_first` is true, and for a repeat that
UIKit performs. The core has the call for it already
(`Core::forwarded_press`).

## 3. A Delete that finds nothing is a key

In `delete_in_handler`, where `previous_char` returns `None` and nothing is
marked or selected: `self.tap_key(keymap::backspace())` instead of `return`.
The terminal gets the Delete; an empty field ignores it.

## What it costs and what it proves

About 80 lines and their tests, no change of behaviour for an app that does not
call the two functions; the third changes an ignored key into a delivered one.
With 1 the search `sweep ... stall` has to become as clean as `ipad`, with 2
`burst` as well, and the known losses E1 and E2 leave `docs/input-core.md`.
