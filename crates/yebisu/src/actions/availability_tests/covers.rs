//! Everything that takes the keys from the terminal, opened and closed again.
//! One table for both hosts and for two promises: the app's own commands work
//! at once after the close, also while no pane takes input (they act on the
//! focused terminal, not on the host), and a key pressed under the cover does
//! not go on repeating in the pane behind it.
use super::{
    open_the_palette_from,
    rig::{Rig, Sidebar},
    toggle_the_sidebar_by,
};
use crate::{
    find::{self, closing_press::TEST_OLDEST_HOLD},
    mock_peer,
    observation::Observation,
    shell::{
        add_host::{ScanOutcome, SheetMode},
        rename::{self, RenameAnchor, RenameObject},
        search,
    },
    terminal_links::qa as links,
};
use gpui::{TestAppContext, point, px};
use std::{sync::mpsc::sync_channel, time::Duration};

/// A Herdr 2 host whose space can be renamed: its document and terminals.
const DOCUMENT: (&str, &[&str]) = (
    include_str!("../../../fixtures/herdr-app/two-spaces.json"),
    &["t1", "t2", "t30"],
);
const DOCUMENT_SPACE: &str = "default\0sp00000000000000000000000000000015";
const NEW_HOST: &str = "me@new.example";

#[derive(Clone, Copy, PartialEq)]
enum Hosts {
    Both,
    Herdr1,
}

enum Close {
    /// By a tap, or as UIKit closes its own field.
    By(fn(&mut Rig)),
    /// By this key, which the hand may still hold.
    Key(&'static str),
}

struct Cover {
    name: &'static str,
    hosts: Hosts,
    /// It opens without the host too.
    offline: bool,
    /// UIKit's own field, which keeps the keys from the app.
    native: bool,
    open: fn(&mut Rig),
    close: Close,
}

/// A cover that opens with and without the host, on both hosts.
const fn cover(name: &'static str, open: fn(&mut Rig), close: Close) -> Cover {
    Cover {
        name,
        hosts: Hosts::Both,
        offline: true,
        native: false,
        open,
        close,
    }
}

const COVERS: [Cover; 14] = [
    cover("Settings, by Escape", settings, Close::Key("escape")),
    cover(
        "Settings, by its button",
        settings,
        Close::By(|rig| rig.click_on("settings-close")),
    ),
    cover(
        "Settings, by a tap beside it",
        settings,
        Close::By(|rig| {
            let sheet = rig.painted("settings-panel").unwrap_or_default();
            assert!(sheet.left() > px(4.), "nothing beside the sheet: {sheet:?}");
            rig.click(point(px(2.), sheet.center().y));
        }),
    ),
    cover(
        "the Hosts sheet",
        |rig| rig.click_on("shell-footer-hosts"),
        Close::By(|rig| rig.click_on("hosts-close")),
    ),
    cover("Add host", add_host, Close::By(cancel_add_host)),
    cover("the trust step", trust_step, Close::By(cancel_add_host)),
    cover("New space, by Escape", new_space, Close::Key("escape")),
    cover(
        "New space, by its button",
        new_space,
        Close::By(|rig| rig.click_on("new-space-cancel-0")),
    ),
    cover("Forward a port", forward, Close::Key("escape")),
    Cover {
        native: true,
        ..cover("the search panel", search_panel, Close::By(close_native))
    },
    cover(
        "the palette",
        |rig| rig.open_palette("cover"),
        Close::By(|rig| rig.click_on("palette-close")),
    ),
    Cover {
        offline: false,
        native: true,
        ..cover("the rename field", rename_field, Close::By(close_native))
    },
    Cover {
        offline: false,
        ..cover("the link card", link_card, Close::Key("escape"))
    },
    Cover {
        offline: false,
        hosts: Hosts::Herdr1,
        ..cover("Find", open_find, Close::Key("escape"))
    },
];

fn settings(rig: &mut Rig) {
    rig.press_keys("cmd-,");
    rig.draw();
}

fn add_host(rig: &mut Rig) {
    rig.click_on("shell-footer-hosts");
    rig.click_on("hosts-add");
}

fn trust_step(rig: &mut Rig) {
    add_host(rig);
    rig.view.update(rig.cx, |this, cx| {
        this.hosts_open_add(SheetMode::Add, NEW_HOST, cx);
        let sheet = this.shell.hosts_sheet.add.as_mut();
        let sheet = sheet.unwrap_or_else(|| panic!("the sheet is closed"));
        assert!(sheet.begin_scan().is_some(), "no scan");
        sheet.finish_scan(
            NEW_HOST,
            ScanOutcome::New {
                fingerprint: "SHA256:fixture".into(),
            },
        );
        assert!(sheet.flow.can_trust(), "no key to trust");
        cx.notify();
    });
    rig.draw();
}

fn cancel_add_host(rig: &mut Rig) {
    rig.click_on("hosts-add-cancel");
}

fn new_space(rig: &mut Rig) {
    rig.click_on("shell-footer-new-space");
    rig.draw();
}

fn forward(rig: &mut Rig) {
    rig.cx.update(|window, cx| {
        rig.view.update(cx, |this, cx| {
            this.setup.hosts = vec!["rig".into()];
            this.open_forward_sheet("rig".into(), window, cx);
            assert!(this.forward_sheet_open(), "no forward sheet");
        })
    });
    rig.draw();
}

/// UIKit's own search panel, which the test stands in for.
fn search_panel(rig: &mut Rig) {
    let panel = search::tests::install_fake(&rig.view, rig.cx);
    search::tests::opened(&rig.view, &panel, rig.cx);
    rig.native = Some(Box::new(move |cx| {
        let reason = search::DismissReason::Cancel;
        search::tests::close(&panel, cx, reason, search::Restored::Text);
    }));
}

/// The same for the field over a row that is renamed.
fn rename_field(rig: &mut Rig) {
    let field = rename::tests::install_fake(&rig.view, rig.cx);
    let core = rig
        .view
        .read_with(rig.cx, |this, _| this.terminal.core_mode);
    let space = RenameObject::Space(if core { DOCUMENT_SPACE } else { "w1" }.into());
    rename::tests::opened(&rig.view, &field, rig.cx, space, RenameAnchor::SpaceRow);
    rig.native = Some(Box::new(move |cx| {
        let reason = rename::FieldDismiss::OutsideTap;
        rename::tests::close(&field, cx, reason, rename::FieldRestored::Text);
    }));
}

fn close_native(rig: &mut Rig) {
    rig.close_native();
}

/// A finger held on an address the host printed.
fn link_card(rig: &mut Rig) {
    rig.cx.update(|window, cx| {
        rig.view.update(cx, |this, cx| {
            let shown = this.terminal.live.surface.as_ref();
            let mut surface = (**shown.unwrap_or_else(|| panic!("no surface"))).clone();
            links::herdr1_fixture(&mut surface.frame);
            let (column, row) = links::targets(&surface)
                .into_iter()
                .find(|(name, _)| *name == "plain")
                .unwrap_or_else(|| panic!("no address"))
                .1;
            this.terminal.live.surface = Some(surface.into());
            let grid = this.terminal.geometry;
            let cell = |index: u16, size: f32| px((f32::from(index) + 0.5) * size);
            let at = grid.grid.origin
                + point(cell(column, grid.cell_width), cell(row, grid.cell_height));
            assert!(this.url_card_long_press(at, window, cx), "no card");
            this.url_card_release(window, cx);
        })
    });
}

fn open_find(rig: &mut Rig) {
    rig.cx.update(|window, cx| {
        rig.view.update(cx, |this, cx| {
            this.open_find(window, cx);
            assert!(this.find.is_some(), "Find is closed");
        })
    });
    rig.draw();
}

impl Cover {
    fn on(&self, herdr2: bool) -> bool {
        self.hosts == Hosts::Both || !herdr2
    }

    /// A connected view on which this cover opens.
    fn rig<'a>(&self, cx: &'a mut TestAppContext, herdr2: bool) -> Rig<'a> {
        if self.hosts == Hosts::Herdr1 {
            let peer = find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
            return Rig::herdr1(cx, peer);
        }
        if herdr2 {
            return Rig::herdr2(cx, Some(DOCUMENT), 1200.);
        }
        Rig::on(cx, false)
    }

    fn open(&self, rig: &mut Rig) {
        (self.open)(rig);
        let takes_keys = rig.view.update(rig.cx, |this, _| {
            this.input_modal()
                || this.native_field_open()
                || this.find.is_some()
                || this.actions.palette.is_open()
                || this.terminal.url_actions.card.is_some()
        });
        assert!(takes_keys, "{}: it is not open", self.name);
    }

    fn close(&self, rig: &mut Rig) {
        match self.close {
            Close::By(close) => close(rig),
            Close::Key(key) => rig.press_keys(key),
        }
    }
}

const OWN_KEYS: [&str; 4] = ["its key", "the menu", "the … menu", "Command-Shift-P"];

/// One of the app's own commands, given right after a close.
#[track_caller]
fn assert_own_command(rig: &mut Rig, way: &str, case: &str) {
    match way {
        "its key" | "the menu" => toggle_the_sidebar_by(rig, way, case),
        _ => open_the_palette_from(rig, way, case),
    }
    // The footer that opens the next cover is in the full sidebar.
    if rig.sidebar() == Sidebar::Rail {
        rig.view
            .update(rig.cx, |this, _| this.actions.board_hidden = false);
        rig.draw();
    }
}

#[gpui::test]
fn the_apps_own_keys_work_after_every_cover_while_the_host_is_away(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let mut away = Rig::on(cx, herdr2);
        away.lose_host();
        for cover in COVERS.iter().filter(|cover| cover.offline) {
            for way in OWN_KEYS {
                let case = format!("{} closed, then {way}, Herdr 2: {herdr2}", cover.name);
                cover.open(&mut away);
                cover.close(&mut away);
                assert_own_command(&mut away, way, &case);
            }
        }
        for cover in COVERS.iter().filter(|cover| !cover.offline) {
            for way in OWN_KEYS {
                if !cover.on(herdr2) {
                    continue;
                }
                let case = format!("{} over a lost host, then {way}", cover.name);
                let mut rig = cover.rig(cx, herdr2);
                cover.open(&mut rig);
                rig.lose_host();
                cover.close(&mut rig);
                assert_own_command(&mut rig, way, &format!("{case}, Herdr 2: {herdr2}"));
            }
        }
    }
}

/// Detach leaves the app without a host as a lost link does: its own keys and
/// menus act at once (docs/p7-actions.md), no keyboard is asked for, what is
/// typed goes nowhere, and Reconnect gives the keys back to the terminal.
#[gpui::test]
fn the_apps_own_keys_work_after_detach(cx: &mut TestAppContext) {
    for way in OWN_KEYS {
        let case = format!("Detach, then {way}");
        let mut rig = Rig::on(cx, true);
        rig.click_on("shell-more");
        let requests = keyboard_requests(&mut rig);
        rig.click_on("shell-overflow-item-Detach (keeps terminals running)");
        assert_eq!(requests(), 0, "{case}: a keyboard for no pane");
        rig.view.read_with(rig.cx, |this, _| {
            assert!(!this.terminal.live.connected, "{case}: still connected");
            assert!(this.terminal.core.is_none(), "{case}: a session is left");
        });
        assert_own_command(&mut rig, way, &case);
        rig.cx.simulate_input("lost");
        let _left = rig.host_returns();
        rig.click_on("shell-more");
        rig.click_on("shell-overflow-item-Reconnect");
        let typed = rig.received_until_now().typed;
        assert_eq!(typed, "", "{case}: kept for the next connection");
    }
}

/// Records the app's requests for the terminal's keyboard from now on.
fn keyboard_requests(rig: &mut Rig) -> impl Fn() -> usize + use<> {
    let (send, records) = sync_channel(1 << 16);
    rig.view.update(rig.cx, |this, _| {
        this.observation = Observation::injected(send);
    });
    move || {
        let records = records.try_iter();
        let asked = records.filter(|record| record["kind"] == "keyboard-request");
        asked.count()
    }
}

/// A cover that closes while the host is away has no pane to give the keyboard
/// to. It follows when the host is back, without a tap. After a field of its
/// own UIKit gives the keyboard back itself.
#[gpui::test]
fn typing_follows_a_cover_that_closed_while_the_host_was_away(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let own = |cover: &&Cover| cover.offline && !cover.native;
        for cover in COVERS.iter().filter(own) {
            let case = format!("{}, Herdr 2: {herdr2}", cover.name);
            let mut rig = Rig::on(cx, herdr2);
            rig.lose_host();
            let requests = keyboard_requests(&mut rig);
            cover.open(&mut rig);
            cover.close(&mut rig);
            assert_eq!(requests(), 0, "{case}: a keyboard for no pane");
            rig.reconnect();
            assert_eq!(requests(), 1, "{case}: requests for the keyboard");
            rig.received_until_now();
        }
    }
}

/// The same while a command waits for its answer.
#[gpui::test]
fn typing_follows_a_cover_that_closed_while_a_command_was_out(cx: &mut TestAppContext) {
    for cover in COVERS.iter().filter(|cover| cover.offline) {
        let (client, received, answer) =
            mock_peer::connect_controlled().unwrap_or_else(|e| panic!("peer: {e}"));
        let mut rig = Rig::herdr1(cx, (client, received));
        let requests = keyboard_requests(&mut rig);
        rig.press_shortcut("split_right");
        cover.open(&mut rig);
        cover.close(&mut rig);
        let pending = rig
            .view
            .read_with(rig.cx, |this, _| this.terminal.navigating.is_some());
        assert!(pending, "{}: the command was answered", cover.name);
        rig.uikit_retires();
        assert_eq!(requests(), 0, "{}: a keyboard for no pane", cover.name);
        answer
            .send(())
            .unwrap_or_else(|e| panic!("{}: {e}", cover.name));
        rig.ready();
        assert_eq!(requests(), 1, "{}: requests for the keyboard", cover.name);
        rig.received_until_now();
    }
}

/// d01: what was pressed under a cover belongs to no pane, also when the hand
/// still holds it after the close.
#[gpui::test]
fn a_key_pressed_under_a_cover_never_repeats_behind_it(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let heard = |cover: &&Cover| cover.on(herdr2) && !cover.native;
        for cover in COVERS.iter().filter(heard) {
            let case = format!("d01 {}, Herdr 2: {herdr2}", cover.name);
            let mut rig = cover.rig(cx, herdr2);
            rig.press_keys("ctrl-c");
            let fresh = rig.received_until_now().typed;
            assert!(!fresh.is_empty(), "{case}: fixture");
            cover.open(&mut rig);
            let key = match cover.close {
                // The press itself closes the cover.
                Close::Key(key) => {
                    rig.key_down(key, false);
                    key
                }
                Close::By(close) => {
                    rig.key_down("ctrl-c", false);
                    close(&mut rig);
                    "ctrl-c"
                }
            };
            rig.uikit_retires();
            rig.ready();
            rig.uikit_retires();
            for _ in 0..2 {
                rig.key_down(key, true);
            }
            rig.key_up(key);
            assert_eq!(
                rig.received_until_now().typed,
                "",
                "{case}: {key} went on behind it"
            );
            rig.press_keys("ctrl-c");
            assert_eq!(rig.received_until_now().typed, fresh, "{case}: a new press");
        }
    }
}

/// d20: the close replaces UIKit's text view, and the new one can deliver the
/// key that the hand still holds as a new press (find/closing_press.rs). A
/// link card leaves the text view alone.
#[gpui::test]
fn a_closing_key_delivered_anew_stays_with_the_app(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let replaces = |cover: &&Cover| cover.on(herdr2) && cover.name != "the link card";
        for cover in COVERS.iter().filter(replaces) {
            let Close::Key(key) = cover.close else {
                continue;
            };
            let case = format!("d20 {}, Herdr 2: {herdr2}", cover.name);
            let mut rig = cover.rig(cx, herdr2);
            cover.open(&mut rig);
            rig.key_down(key, false);
            rig.uikit_retires();
            rig.ready();
            rig.uikit_retires();
            TEST_OLDEST_HOLD.with(|hold| hold.set(Some(Duration::from_secs(3600))));
            for held in [true, false, true] {
                rig.key_down(key, held);
            }
            rig.key_up(key);
            TEST_OLDEST_HOLD.with(|hold| hold.set(None));
            assert_eq!(
                rig.received_until_now().typed,
                "",
                "{case}: {key} went on behind it"
            );
            rig.press_keys(key);
            assert_ne!(rig.received_until_now().typed, "", "{case}: a new press");
        }
    }
}

/// UIKit replaces no text view while a key is held, so the release of the key
/// that closed a sheet asks once more. Without that the terminal stays paused
/// until the next key, which is lost. Search retires its own field.
#[gpui::test]
fn the_release_of_a_closing_key_asks_for_the_text_view_again(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let asks = |cover: &&Cover| !matches!(cover.name, "the link card" | "Find");
        for cover in COVERS.iter().filter(asks) {
            let Close::Key(key) = cover.close else {
                continue;
            };
            let case = format!("{}, Herdr 2: {herdr2}", cover.name);
            let mut rig = cover.rig(cx, herdr2);
            cover.open(&mut rig);
            assert!(rig.release_asks_again(key), "{case}: nobody asks");
        }
    }
}

/// A cover that closed while the host was away leaves the keyboard for the
/// terminal to take later. The sidebar's search, opened meanwhile, keeps it
/// when the host is back, and the terminal follows after the search.
#[gpui::test]
fn a_search_keeps_the_keyboard_when_the_host_is_back(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        for name in ["Settings, by Escape", "the Hosts sheet", "the palette"] {
            let case = format!("{name}, Herdr 2: {herdr2}");
            let Some(cover) = COVERS.iter().find(|cover| cover.name == name) else {
                panic!("no cover {name}")
            };
            let mut rig = Rig::on(cx, herdr2);
            rig.lose_host();
            cover.open(&mut rig);
            cover.close(&mut rig);
            let requests = keyboard_requests(&mut rig);
            search_panel(&mut rig);
            rig.reconnect();
            let open = rig.view.read_with(rig.cx, |this, _| this.search_open());
            assert!(open, "{case}: the search closed by itself");
            assert_eq!(requests(), 0, "{case}: taken from the search field");
            rig.close_native();
            assert_eq!(requests(), 1, "{case}: requests after the search");
            rig.received_until_now();
        }
    }
}
