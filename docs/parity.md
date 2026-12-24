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
  send or Discard.
- **Key bar**: a missing file means today's keys, on all three surfaces, byte for byte.
- **Demo herd** speaks Herdr 2's protocol from inside the app, on a host name that never resolves, and is never saved.
- **Watching never resizes** the computer's terminal: maps, previews and peeks attach as observers only.
- Machines found in an SSH config or a tailnet are suggestions; nothing is read from a host without a tap, and trust
  stays an explicit tap.

## Where the code is

`crates/yebisu-parity` holds the rules with no GPUI, UIKit, clock, thread, file or network, so the iPad app and the
browser demo run the same code. The app side is under `crates/yebisu/src/shell/`.

Compose is `shell/compose_sheet.rs` and its folder. Apple's photo picker and recognizer are in `crates/yebisu-native`,
the one new place with `unsafe` code; its crate has no GPUI and is empty on other systems. The app reads both through
the traits of `compose_sheet/services.rs`, which the host tests replace. Dictation uses Apple's recognizer, on the iPad
where it can; a speech model to download is not part of yebisu. `docs/device-check.md` has the owner's steps.
