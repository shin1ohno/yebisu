# Herdr 2 panes: any number, as a tree

A Herdr 2 tab holds any number of panes, arranged as rows and columns of any
depth: the `herdr-app` layout model limited to terminals. Herdr 1 is
unchanged: its daemon owns the layout, and yebisu only sends its pane commands.

"Any number" means no product limit on the count and no refusal because the
column is full. The limits that remain are the existing ones:

- the iPad's layout file stays within 64 KiB; a split that would pass it is
  refused before it starts a terminal ("The iPad's layout file is full");
- a shared document stays within 1 MiB, and a split that would wrap a pane
  more than 40 containers deep is refused (readers refuse JSON nested past
  128 levels). A split along the pane's own row or column never nests, so it
  is never refused for depth;
- each terminal is a process on the host, with its own scrollback.

## What the user does

| Action | Where | What happens |
|---|---|---|
| Split right / Split down | ⌘D / ⇧⌘D, `…` menu, palette | A new terminal beside the focused pane, focused. Beside it in the same row (column) when the pane's parent runs that way, taking half its share; otherwise the pane is wrapped in a new column (row). |
| Pane 1 … Pane N | `…` menu (one row per pane), compact pager | Focuses that pane. The pager keeps its three-dot window and "Pane i of N". |
| Next / Previous pane | ⌥⌘] / ⌥⌘[, `…` menu (Next) | Every pane in tree order, wrapping. |
| Focus left/right/up/down | ⌥⌘ arrows | The nearest pane on that side: beside the pane first, then the closest, then tree order. Nothing at the edge. Given right after a split or another move, it counts from the panes that one leaves. |
| Zoom pane | ⇧⌘↩, `…` menu | The focused pane alone; the tree, the other panes and their sizes stay. Again to return. A split ends Zoom. |
| Close pane… | ⌘W, `…` menu | Always asks. Close ends that terminal only; its neighbours take its room (a row or column left with one pane is replaced by it). The pane before it takes the focus. The last pane is Close Tab. A changed pane or connection refuses the old question. |
| Toggle split direction | `…` menu | Turns the split nearest the focused pane, nothing else. |
| Resize left/right/up/down | palette | Moves the focused pane's line on that side (its other line at the window's edge) by two cells. When no line can move, the status says why; while the column draws one pane alone the commands are off. |
| Resize panes | `…` menu, palette | Resize mode: a handle on every line. A pointer or a finger drags one line (one move when it is let go); the bar's arrows step the focused pane's line; Done ends it. A tab, host or connection change ends it. Outside Resize mode presses are the terminal's, as before. |
| Move a pane | drag the top edge of its frame | The pane is dimmed and the half it would take is marked. Dropped on another pane it goes to that side of it; dropped elsewhere, or with Esc, nothing changes. |
| Move beside this pane | a tab's long-press menu | The whole tab goes, with its rows and columns, to the right of the pane in use. Nothing in it ends. |

A command acts on the pane it was pressed on: when that pane closed or moved
meanwhile it does nothing and says so (`core/worker/aim.rs`). The frame of a
pane without the focus takes the sidebar's color while its agent needs the
user, failed or finished.

## Small columns (Option C)

The panes are tiled while every pane keeps the 280 × 206 pt minimum along each
axis its tree divides, and the column is at least 568 pt wide; Compact and the
software keyboard (`focus_only`) also draw one pane. Otherwise the focused pane
takes the whole column and the others keep the size they last had (they do
not reflow at each threshold). A split is never refused for that: the new pane
is created and focused, and the tree comes back when the column is wide
enough. The flat one- and two-pane cases keep their old arithmetic exactly
(`core/screen_tests/tree.rs` `a_flat_row_keeps_the_equal_pane_rule`).

## Terminals that are not on screen

A program draws again for every size its terminal takes, on each screen that
shows it (`core/worker/view.rs`). A space connected in the background attaches
nothing until it is drawn. The other tabs of a space, and the spaces of hosts
off screen, follow a new width once it rested for 300 ms, but only terminals
that still have the size this connection gave them; any other size is another
screen's. A new height alone (the software keyboard) reaches them when they are
drawn. While the window itself changes its size, the terminal on screen keeps
its own and takes the last one (`terminal_view/settle.rs`).

## Layout file (version 3)

`core/store.rs` writes version 3: each tab keeps `ids` in tree order, `active`,
`vertical`, `zoomed`, and `tree` when the layout is not a flat equal row. The
tree is a flat list of nodes in depth-first order, each naming its parent's
position, so the file's nesting does not grow with the tree's depth. Versions
1 and 2 still load (as flat tabs, with no pane-count limit). Before the first
version 3 write over an older file, the file is copied once to
`core-<host>-<session>.pre-v3.json`; an older build reads that copy if it is
renamed back over the layout file. An older build cannot read version 3.

## The shared `herdr-app` document

A live terminal of the host that is in no space (parked on the desktop, or
begun by `hc run`) and in no tab of the iPad's own is listed in the row "Not in
a space", the last of the host's Herdr 2 rows, while there is one
(`core/doc_tabs/unplaced.rs`). The row draws each as a tab. It exists on the
iPad only: nothing of it is written to the document, to a label or to the iPad
file. Its tabs cannot be split; a new tab from there is one of the iPad's own.

`core/herdr_doc_tree.rs`: a tab whose tree holds only terminal blocks in rows
and columns (any number of children, any depth, `weight` or `px` sizes) is
drawn as that tree, with the document's own node ids. Its splits, Resize and
Toggle split direction are intents on the latest document (`Split` anywhere in
the tree, `SetWeights`, `SetAxis`): only the container they name changes, and
every unknown field stays. Close Pane ends the terminal; the ended-pane pruning
(`ended_spaces.rs`) removes its block as before.

A tab holding a stack, a mod or agent block, a floating block, an unknown type,
or a root that is itself a block, is protected: every terminal is listed and
reachable (menu rows, pager, Next pane), drawn one at a time, and the iPad
never splits, closes, resizes, turns or moves it. Its panes without a terminal
are listed by name in the `…` menu; a tab that has no other is a tab that says
where it is shown. The terminal each tab shows, and Zoom, are kept for every
space in the iPad's own file (`core/doc_panes.rs`).

## Evidence

- Linux: `core/pane_tree*`, `core/pane_store_tests.rs`,
  `core/pane_worker_tests.rs`, `core/herdr_doc_tree_tests.rs`,
  `core/doc_tabs_tests.rs`, `core/screen_tests/tree.rs`,
  `actions/panes_tests` (`action_panes_tests.rs`),
  `shell/pane_controls_tests.rs` (real pointer drag, confirmation).
- Simulator: `just ios-panes` (`scripts/ios/panes-check.py`, SmokeQA
  `testPanesCore`).
- Physical iPad, physical trackpad and Mac (Designed for iPad) are owner checks:
  `docs/device-check.md` "N panes".
