# Parity with the official Herdr iPad app

The owner asked for every screen and function of the official app in yebisu, without losing anything yebisu has
(2026-12-24). This file is the contract; the issue decisions are in `docs/parity/`.

## Decisions

- **AGENTS stays as it is.** Its order (Needs you, Error, Pinned, Working, Done, Idle, Unknown) is an owner decision
  (docs/layout-contracts.md). The Inbox is a second view of the sidebar, chosen with a Hosts / Inbox switch that
  remembers the last choice. Its groups follow the official app: Needs you, Done, Working, Idle. Unread dots and row
  swipes work in both views.
- **Unread** follows herdr-app's `docs/labels.md`. Needs you, Working and Idle rows never show the dot; an agent is Done
  (unread) until it was drawn in front of someone, or marked read. A first batch from Herdr 2 is not unread by itself;
  Herdr 1's own Done state is.
- **Row swipe right** marks an unread row read, otherwise pins or unpins it. **Row swipe left** sends Esc. Destructive
  actions are never on a full swipe. Every swipe has the same action in the row's long-press menu.
- **Header swipe** goes to the next (left) or previous (right) pane of the tab.
- **Compose** sends everything as one paste, then Return when the switch is on. A draft is only dropped by a confirmed
  send or Discard. When all 32 places are taken, Compose asks once and deletes the drafts whose terminals are known to
  be gone, and no other.
- **Key bar**: a missing file means today's keys, on all three surfaces, byte for byte.
- **A swipe on the terminal scrolls.** Swipe for arrow keys in the … menu makes it an arrow key instead, until a tap on
  its chip in the status bar; it is off at every launch.
- **Demo herd** speaks Herdr 2's protocol from inside the app, on a host name that never resolves, and is never saved.
- **Closing asks first**: a tab (its ×, menus, ⌘W, the palette), a space and one terminal, unless every terminal in it
  has already ended. Settings › Sidebar can skip the question for a plain idle shell; what the host does not tell asks.
- **Watching never resizes** the computer's terminal: maps, previews and peeks attach as observers only. So does an
  opened tab of the `herdr-app` document (Herdr 2): it is drawn whole at the computer's size, takes the iPad's with the
  first key, a new pane or Fit to iPad, and is given back when another screen sizes it. A mouse event for a program that
  reads the mouse, and a wheel turn for a pager, goes through a viewer of the size the pane has. Maps and peeks watch
  nothing while the app is not on the screen or Settings covers them. "Always fit to iPad" in the header menu is per host;
  what another screen sized there takes the iPad's size again when the app or the host is in front again, or with the next
  key.
  Tabs the computer does not show are sized at once. On Herdr 1 an opened tab still takes the iPad's size: its protocol
  sends a client only what fits the size it asked for.
- **Helpers** (Herdr 2's `parent`) are drawn under the agent that started them and fold away; a tap on one that is in no
  tab is a peek, with Open as tab. Herdr 1 does not say who started what, so its agents stay a flat list.
- **The pane map** opens from the current tab's map, the header menu or Shift-Command-M. A Herdr 1 tab has a layout only
  after it was on the screen once, and live text only while it is; until then the map says how many panes it has.
- **Search** lists the terminals that have no AGENTS row under TERMINALS, the last used first. Command-P, the magnifier
  and pulling the sidebar's list down open it.
- **Copy list / Paste list** (Hosts) carry addresses, names and SSH options to another iPad over the clipboard, never a
  key or a fingerprint. A pasted host is not trusted. One that would share its key with a host at another
  address, saved here or in the list, is left out; two hosts of the list with one alias that is no address come together
  (`crates/yebisu/src/hosts/transfer.rs`). The Trust step names every other host a key will be trusted for.
- A machine that only a host's core reaches (`hc machine add --via`) is never an SSH host. Its plain terminals are rows
  under that host, six in the sidebar and all of them in Search, and open in that host's session; its agents stay in AGENTS.
- Machines found in an SSH config or a tailnet are suggestions; nothing is read from a host without a tap, and trust
  stays an explicit tap.

## Where the code is

`crates/yebisu-parity` holds the rules with no GPUI, UIKit, clock, thread, file or network, so the iPad app and the
browser demo run the same code. The app side is under `crates/yebisu/src/shell/`.

Compose is `shell/compose_sheet.rs` and its folder. Apple's photo picker and recognizer are in `crates/yebisu-native`,
the one new place with `unsafe` code; its crate has no GPUI and is empty on other systems. The app reads both through
the traits of `compose_sheet/services.rs`, which the host tests replace. Dictation uses Apple's recognizer, on the iPad
where it can; a speech model to download is not part of yebisu. It hears the language of the keyboard in use, then the
iPad's own order; the language is beside Stop, and a tap there changes it for that keyboard. `docs/device-check.md` has the owner's steps.
