# The `herdr-app` document

The official Herdr app keeps its spaces, tabs, names and pane trees in one
document, `herdr-app`, in the herdr-core of the Mac's `default` session. yebisu
reads and writes the same document so the iPad and the Mac show the same spaces
and tabs (issue #144). The model is `crates/yebisu/src/core/herdr_doc.rs`; its
tests are `core/herdr_doc_tests.rs`; the fixtures are
`crates/yebisu/fixtures/herdr-app/`.

The document's shape comes from reading the official app 0.1.15 and herdr-core
0.1.20. yebisu's developers cannot run either, so the promise below is held by
fixtures and tests, and checked against a real document whenever one is added.

## When it is read

A read is the whole document, up to 1 MiB, so it follows the core's events
(`core/herdr_doc_pace.rs`): once per connection, then on a `doc` event with a
newer version and on `missed`. While the event stream is open and nothing is
unsettled, an unchanged document is fetched again only every 60 s, in case an
event was lost without a `missed`. Without a stream, after a failed read or
list, and while an ended pane waits for its second read, it is read every 5 s.
A terminal's own event (`finished`, `foreground`, ...) lists the terminals
again, at most every 5 s, without the document.

## Compatibility promise

yebisu keeps these, and its fixtures and checks test them:

1. **H-1.** The document is `herdr-app`, in the `default` session's core.
2. **H-2.** The shape is `{spaces: [{id, name, folder, tabs: [{id, name,
   root}]}]}`. Every field may be omitted, and an omitted field reads as empty.
   A `null` document is empty.
3. **H-3.** An empty name is the automatic name. Names are trimmed. A tab
   that a client stored as `tab 5` is drawn as an automatic one too: its
   program's title is shown instead, and nothing is written.
4. **H-4.** A tree node's `type` is `block`, `row`, `column` or `stack`. A
   block's `content` is `{terminal}`, `{mod, props}`, `{tab}` or `{agent}`. A
   `size` is `{px}` or `{weight}`. An unknown `type` or `content` is kept and not
   drawn.
5. **H-5.** Ids belong to one machine. A tab's root has the tab's id.
6. **H-6.** Writes name the version they read (`doc.set` refuses a stale one with
   `kind: "conflict"`). A value is at most 1 MiB. The event is `{"type": "doc",
   "data": {"name", "version"}, "seq"}`.
7. **H-7.** The last document herdr-core accepted wins.
8. **H-8.** A live terminal labelled `herdr.space` (and `herdr.tab`) is taken in by
   the official app. yebisu does the same for this machine's terminals (issue
   1814, `core/adopt.rs`), at the second read that finds one in no tab, so an app
   that writes the tab itself is first. A tab that is not there is made; a
   terminal for a tab that is there goes beside its last pane. yebisu needs both
   labels. It never takes a terminal in again that had a tab on this
   connection, so a tab closed elsewhere stays closed.

yebisu never builds the document again from what it draws. Each change is an
intent applied to the latest value, which leaves every other key (including
fields a newer app adds) byte for byte as read. Before each write, four gates
must pass: the size, the shape, the changed path, and the ids. If the
document's outer shape changes in a way this build cannot read, yebisu writes
nothing (Design D-5).

## N panes

A tab of terminal blocks in rows and columns, at any depth and with any number
of children, is drawn as its own tree and changed in place: `Split` beside the
focused terminal wherever it is, `SetWeights` (Resize) and `SetAxis` (Toggle
split direction) on one container, each passing the same write gates
(`core/herdr_doc_tree.rs`, `docs/panes.md`). A tab holding anything else is
protected: every terminal is listed, none of its tree is written. Fixtures
`tree-nested-panes.json` (four panes, both axes, `px` and weights, unknown
fields) and `tree-many-panes.json` (seventeen panes) cover it.

## Fixtures

All are synthetic until a real document is attached to issue #144 (owner
decision 12):

| Fixture | What it holds |
|---|---|
| `unknown-fields.json` | Unknown keys at the top level, in a space, a tab, a node and a floating block |
| `omitted.json`, `empty-object.json`, `empty-spaces.json` | Omitted fields, `{}` and `{"spaces": []}` |
| `core-roundtrip-v0.json`, `core-roundtrip-written.json` | Stand-ins for the private core's captures: a document never written (`null`, version 0), and one written and read back |
| `tree-three-panes.json`, `tree-stack.json`, `tree-mod.json`, `tree-float.json`, `tree-tab-agent.json`, `tree-px.json` | One tree shape each |
| `new-node-fields.json` | A node field from a newer official app |
| `two-spaces.json` | Two spaces, one named and one automatic, for the Simulator QA (`YEBISU_CORE_DOC_QA=two-spaces`) |
| `unreadable-*.json` | Shapes the official app cannot read: `spaces` not an array, a root without `type`, a child that is not an object, a top level that is not an object |

A Simulator QA run names its starting document with `YEBISU_CORE_DOC_QA=<fixture>`.
`YEBISU_CORE_DOC_QA_CONFLICTS=<n>` makes the mock core refuse the first `n` writes as stale,
as if another app wrote first.

The tests list the directory, so a new fixture is checked without a code
change. Each fixture must read and write back byte for byte. Each readable
fixture must accept every intent, and the result must pass the pre-write
gates. Each fixture name starting with `unreadable-` must be refused.

## Adding the document of an official-app release

For each official-app release:

1. The owner confirms which Mac runs the release. On that Mac, the owner reads
   `doc.get {"name": "herdr-app"}` once from the `default` session's core.
2. The owner masks paths and other personal values, and keeps every key and its
   order. The owner does not pass the value through a tool that rewrites
   numbers, such as `1.0` to `1`.
3. Add the result as `crates/yebisu/fixtures/herdr-app/real-<version>.json`.
4. Run `just test`. The golden tests pick up the file and check the round trip
   and every intent against it. If one fails, the release changed the
   document's shape: change `parse_view` and the gates in `herdr_doc.rs` before
   yebisu writes to that release.

## Moving the iPad's saved tabs (D5)

An earlier yebisu kept the `default` session's tabs only in the iPad file
`herdr2/core-<host hex>-default.json`. The first readable document of a
`default` connection takes them once, in one version-checked write, as a new
space named `iPad` (owner decision 4). Two panes become a `row`, or a `column`
when they were stacked.

- Before the file is rewritten, it is copied once to
  `core-<host hex>-default.v2.json`. An existing copy is never overwritten, and
  the session list ignores the copy. To undo the move, put the copy back as the
  `default` file and remove its `migrated` key.
- The file records `"migrated": <document version>` and keeps only the iPad's
  own view (`doc_view`), never document tabs. No connection migrates again.
- A write that landed without the record is recognised by its terminals already
  being in the document: the record is written and no second space is made. A
  migration that fails is tried again at the next connection.
- The moved terminals keep no `herdr.space` or `herdr.tab` labels: the pinned
  client has no `terminal.label`. Reading the official app's source says it
  shows a terminal its tree names without the labels, but nobody has seen it.
  This is owner check O5 in the D5 pull request; if the tabs do not appear, the
  fix is a herdr-gpui issue to add `terminal.label`.

The opt-in test `core::herdr_doc_sync::live_tests` checks the document
semantics against a real herdr-core: version 0 for a document never written, a
stale version refused as `conflict` with nothing changed, the `doc` event,
values over 1 MiB refused, and value, version and unknown fields kept across a
restart. It starts its own core with the private fleet of `core/space_fleet.rs`,
in the session `test-doc` (checked to start with `test-`), reaches it through
`hc connect` as the iPad does, and stops only that core. Like the other fleet
tests it runs one at a time:

    YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core cargo test -p yebisu herdr_doc_live -- --ignored --test-threads=1

## Which row an agent marks

herdr-core lists every terminal it knows: those in document tabs, those in
iPad-only tabs, those in no tab (another client's `hc run`), and those of the
machines it added (`box/t7`). A space row's dot and tags come only from the
terminals in its tabs, and `default` is the row of the iPad-only tabs. The
collapsed rail counts the same way (`place` in `shell/herdr2_frame/session.rs`).

AGENTS keeps an agent in no tab, named by its host alone, or by its machine
and the host that listed it (`box · pro-dev`). When that machine is a connected
host here too, only its own row stays: the two lists give one terminal the same
address on its machine and the same process id. Only the session each host
shows is compared. Another machine's terminal gets an iPad-only tab when its
row is tapped, never on its own.

A terminal that runs `hc attach X` (or `herdr-core attach X`) only shows
the terminal X, and herdr-core copies X's status and title into it, so the
one agent is listed twice by the same host. The status poll reads each
terminal's foreground command line from the same `core.list` that gives
the statuses and process ids (`core/attach.rs`), and AGENTS keeps one row
for the pair (`drop_viewers` in `shell/herdr2_frame/sidebar.rs`): the row
in a tab stays, else X's own. X is read as `hc attach` takes it: an
address, else a name, alone or on its machine (`box/review`), that names
one terminal of the same list; a viewer on a machine the host added ran
`hc attach` there, so X is a terminal of that machine. Nothing else
counts: two agents with the same app, status or title keep their rows, and
a command line with no target, `--help` or an option yebisu does not know,
a name two terminals share, a target that left the list or one that is not
an agent drops nothing. Each viewer is compared with X alone: when several
viewers of one agent all sit in tabs and the agent sits in none, every
viewer's row stays and the agent's goes, so the agent keeps one row per
viewer. Only the session each host shows is compared, as above, and a row
that another connected host relists goes with its twin on its own host
even when the viewer rule dropped that twin (`drop_relisted`). A viewer
that yebisu cannot see stays a second row: one that runs `hc attach`
behind `ssh` (its foreground is `ssh`), a Herdr 1 pane, a viewer in a
session the host does not show (TODO.md), and a viewer that detached and
kept the copied status (SH1-618).

## Ended terminals leave the document

The official app keeps its model true to herdr-core on every listing
(herdr-app 0.1.18 `src/window.rs` `reconcile`, `check_closed`,
`checked_closed`): a pane whose terminal finished as `exited` or `killed`,
or that herdr-core no longer knows, is removed, then a tab left without
panes, then a space left without tabs (`src/model.rs` `remove_pane`,
`remove_tab`, `remove_space`), and the document is written again. Before
2026-11-26 yebisu drew only the tabs with a live terminal but never wrote
such a removal, so a space whose terminals had all ended was listed with its
tab count and drew no tab, and a space with a live terminal still counted
its ended tabs.

The document reader now does the same (`core/ended_spaces.rs`,
`core/herdr_doc_prune.rs`), through `Intent::PruneSpace` and `check_write`
like every other write:

| What happens | What the document loses |
|---|---|
| A program exits (`exited`) or is killed (`killed`) | Its pane |
| `hc server stop` or a restart, terminal not kept (`finished`/`server_stop`, `keep: false`) | Its pane |
| herdr-core no longer lists the terminal (a restart that dropped it, `hc rm`, the iPad migration's old terminals), and its address is this machine's | Its pane |
| A tab is left without panes | The tab |
| A space is left without tabs (or had none) | The space |

A pane leaves as in the official app's `Node::remove`: its share (`weight`,
1 when it has no size) goes to the neighbour before it, else the next,
unless either is sized in `px`; a row or column left empty vanishes, and one
left with one child gives way to it, which takes its size. The tab's root
keeps the tab's id.

What is never removed:

- the pane of a live terminal, or of a kept terminal stopped with its server
  (herdr-core 0.1.13 gives it a shell at the next start: it reads `live`,
  `stopped_by_restart`); a terminal `holder_lost` or with any other reason;
- a terminal of another machine (`box/t7`) that this core does not list;
- anything in a tab that holds a stack, a floating block, a mod or an agent;
- anything, on the first read of a connection, after a failed terminal list,
  or while the document is unreadable.

A change is written only when two complete reads of one connection (one
herdr-core boot: a restart ends the connection), at least one poll period
(5 s) apart, find the same space byte for byte with the same ended
terminals. The document is read before the list, so every terminal it names
existed when the list was taken. The write is applied to the latest
document, and a space changed since it was judged stays as it is.

The rule differs from the official app's in one case: the official app
keeps the pane of a terminal stopped with its server even when it is not
kept, while yebisu removes it (its program never comes back).

The opt-in real-core test checks the end reasons and the removals:

    YEBISU_HERDR_CORE_TEST_BINARY=/path/to/herdr-core TMPDIR=<short dir> \
      cargo test -p yebisu herdr_doc_live_ended -- --ignored --test-threads=1

## Still to check against a real document

- The split rule: halving a `weight`, a block without `size`, and wrapping a
  block in a new container when the direction differs.
- The placement of a new space ("the end of this machine's spaces"). yebisu
  appends it to `spaces`.
- Whether the official app shows a terminal without labels that the tree names.
  This matters for the migration of the iPad's saved tabs.

## Disconnected document spaces

A disconnected Herdr 2 host keeps the last fully received document spaces in
its sidebar, in document order with their last known names and tab counts. The
rows say `Not connected`; they do not report cached agents as active. A local
`default` row is shown only while the cached document has local-only tabs.

Tapping a retained document row reconnects to that host and reads its document
again before attaching a terminal. If the document is unavailable, unreadable,
or no longer contains that space (or the local tabs no longer exist), the tap
fails without opening a different space. Use Reconnect to refresh the catalog;
a later successful read replaces the last-known rows, including removed spaces.
