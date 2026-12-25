# Herdr 2: when a pane's program ends

A Herdr 2 session is one `hc connect` link to a herdr-core. A program
ending in one of its panes (Control-D in a shell, `exit`, a command
finishing) ends that pane, never the session. The core worker
(`crates/yebisu/src/core/worker.rs`, rules in `core/ended.rs`) follows the
desktop client, the herdr-gpui fork:

| Event | What yebisu does | Reference |
|---|---|---|
| A pane in a split ends | The pane closes; its neighbour (left or above, else the first) takes the whole tab and the keyboard | fork `core_terminals/tabs.rs` `poll_core_panes` closes an ended pane in a split; herdr-app `src/window.rs` `terminal_ended` removes it |
| The last pane of a tab ends | The pane keeps its final screen and refuses input; the status shows `ended: 1`; the session stays connected, so other tabs, New Tab and Close Tab still work | fork `sheprd-session/src/panes.rs` "The last pane stays: a tab always shows one" |
| A stream ends without the program's own exit (`signaled`, a stream closed for any other reason) | A split pane waits for the next terminal list (at most 5 s). If the terminal still runs, as a kept one does after herdr-core replaced its shell, the pane attaches again; if not, it closes. A pane of another machine stays until a list shows it or the user closes it: a machine that is away lists nothing. A lone pane keeps its last screen and attaches again whenever a list shows its terminal live, with 2 to 60 s between repeated tries (`core/worker/viewer.rs`) | herdrdev/herdr-app#920 |
| A terminal cannot be attached (its added machine is away) | Its pane says `box is not reachable` and tries again by itself; the session and the other tabs go on. A named space whose only tab this is stays too | herdrdev/herdr-app#1883 |
| Close Tab or Close Pane while the added machine does not answer | The tab or pane closes on the iPad, and the status says that the program may still run there. A terminal of this core that was not ended keeps its pane (`core/worker/failure.rs`) | herdrdev/herdr-app#1883 |
| The core refuses to start a terminal | The reason stays in the status until the next action; the session and its panes go on, on connect with no tab | herdrdev/herdr-app#967 |
| A tab is opened again (tab switch, reconnect) and one of its terminals finished meanwhile | herdr-core refuses the attach with `finished`; the pane goes, and a tab left without panes closes. A session left without tabs gets a new shell tab on connect | herdr-app `src/terminal.rs` "It ended between being listed and being attached: its pane goes" |
| The last tab is closed (Close Tab) | `Herdr 2 · No tabs`; the session stays connected and New Tab works. Only in the `default` space, or while another terminal still runs there: any other space whose last tab closes is removed with its server ([herdr2-empty-space.md](herdr2-empty-space.md)) | unchanged |
| The core stops or the link drops | The session is reported disconnected with the link's error, also when every pane has already ended | `Core::is_lost` checked each worker turn |

Before 2026-11-24 an ended pane stayed in its split, a tab whose only pane
ended marked the whole session disconnected (`live.connected` counted only
panes still running), and re-attaching a finished terminal ended the worker
(`herdr-core refused terminal.attach: t2 has finished`).

What the screen shows changes in two places only: a pane that ended in a
split disappears and its neighbour fills the tab, and the last pane of a tab
keeps its final screen with `ended: 1` in the status line instead of the
host turning disconnected. Colours, wording and other layout are unchanged.

## After the host restarted

A kept terminal comes back with a new shell, so an agent that ran in it is
gone although the tab is still there. While connected, yebisu notes which
terminals run `claude`, `codex`, `copilot` or `opencode` in the foreground,
with the terminal's process (`core/resume.rs`; one file per space beside its
layout, deleted with the host). When such a terminal returns under another
process with only a shell in it, the … menu of that pane starts with **Resume
claude**, and the status bar says so once. A tap types a fixed command
(`claude --continue`, `codex resume --last`, `copilot --continue`,
`opencode --continue`) and Return; nothing is typed without the tap, and no
text from the host is. The offer goes away when it is used, when an agent runs
there again, or when another program does. It needs an agent that yebisu saw
running, so Herdr 1 and agents started while yebisu was away have none.

While it has an offer the agent keeps a row in AGENTS, under Unknown:
`claude ended, open to resume` (#99). A tap opens its pane, where the offer
is. The Inbox and the notifications do not count it. A shell that reports a
status of its own has no offer. These commands continue the last conversation
of the folder they run in, so the folder of the agent is remembered with it:
when the shell is in another one, Resume types nothing and the status line
says `Not resumed: go to its folder first` with that folder.

## Real-core tests

`crates/yebisu/src/core/live_core_tests.rs` runs each case against a real
herdr-core started in a private `HOME`, `XDG_*` and `HC_SOCKET`, reached
through `hc connect` as the iPad reaches it over SSH. Each test stops only its
own core (`server stop` on its private socket) and the children it started.
The hidden-tab case (`live_core_pane_ended_in_a_hidden_tab_goes_on_return`)
ends a shell with `hc send <terminal> exit` while its tab is not shown, so
returning to the tab meets herdr-core's `finished` refusal. The always-run
fake-peer tests `pane_exit_in_a_split_closes_it_and_keeps_other_pane_live` and
`last_pane_exit_keeps_the_session_connected` guard the split and last-pane
cases in CI. The real-core tests are opt-in:

```sh
YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core \
  cargo test --locked -p yebisu live_core -- --ignored --test-threads=1
```

Use the herdr-core version the fork pins (`scripts/release/herdr-core.json`
at the fork revision in `Cargo.toml`; 0.1.13 at herdr-gpui 9327f44).
