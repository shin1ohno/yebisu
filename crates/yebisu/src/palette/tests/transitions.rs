//! What is left of an open palette once something else took its place: a host,
//! a new connection, Settings, Find, a rename, the sidebar search, Herdr 2.
//!
//! "Gone": from then on no frame draws it and its field takes no typing.
//! "Nothing later": UIKit can still hand a text or a key to the field it knew.
//! That is tried in the turn of the change, in the turn in which the native
//! text view is retired (the only one in which an old field may pass text on),
//! and after every step; no command may come of it and no host may hear of it.
use super::watch::{Ledger, Wrong, ensure};
use crate::{
    actions::availability_tests::rig::{PATIENCE, Peer, Rig, uikit_answers},
    app::Smoke,
    core_mock::{Host, paste::Probe},
    find, mock_peer,
    palette::field::Field,
    shell::{
        HerdrKind, rename,
        search::{self, SearchEvent},
    },
};
use gpui::{
    App, Context, Entity, EntityInputHandler, KeyDownEvent, Keystroke, TestAppContext, Window,
};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

const LATE: &str = "late";
const OTHER: &str = "other";

/// What UIKit may still give the field of the closed palette.
fn late(old: &Entity<Field>, window: &mut Window, cx: &mut App) {
    let keystroke = Keystroke::parse("enter").unwrap_or_else(|e| panic!("{e}"));
    let enter = KeyDownEvent {
        keystroke,
        is_held: false,
        prefer_character_input: false,
    };
    old.update(cx, |field, cx| field.key(&enter, window, cx));
    old.update(cx, |field, cx| {
        field.replace_text_in_range(None, LATE, window, cx);
    });
    old.update(cx, |field, cx| field.key(&enter, window, cx));
    old.update(cx, |field, cx| {
        field.replace_and_mark_text_in_range(None, LATE, None, window, cx);
    });
}

struct Scene<'a> {
    rig: Rig<'a>,
    /// What the host shown now got.
    host: Ledger,
    /// A connected host behind it and what it got, until it is shown.
    behind: Option<(Peer, Ledger)>,
    /// Hosts and connections that were left, and what they got.
    left: Vec<(Peer, Ledger)>,
    old: Entity<Field>,
    gone: Result<(), String>,
    search: search::tests::RecordedSearch,
    rename: rename::tests::RecordedField,
}

impl Scene<'_> {
    /// Changes the app in one turn, in which the old field is still spoken to.
    fn turn(&mut self, step: &str, act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>)) {
        if self.gone.is_err() {
            return;
        }
        let old = self.old.clone();
        self.rig.cx.update(|window, cx| {
            self.rig.view.update(cx, |this, cx| act(this, window, cx));
            late(&old, window, cx);
        });
        self.rig.cx.run_until_parked();
        self.after(step);
    }

    /// The same by the hand: each event draws a frame of its own.
    fn hand(&mut self, step: &str, act: impl FnOnce(&mut Rig)) {
        if self.gone.is_err() {
            return;
        }
        act(&mut self.rig);
        self.after(step);
    }

    /// The transition is where the row says, unless the old palette is in its
    /// way, which ends the row.
    fn expect(&mut self, holds: impl FnOnce(&mut Self) -> bool, what: &str) {
        if self.gone.is_ok() {
            assert!(holds(self), "{what}");
        }
    }

    /// The frame that is drawn now, the retirement of the old text view, and
    /// the next frame.
    fn after(&mut self, step: &str) {
        self.look(step);
        if self.gone.is_err() {
            return;
        }
        let old = self.old.clone();
        self.rig.cx.update(|window, cx| {
            late(&old, window, cx);
            self.rig.view.update(cx, |this, cx| {
                uikit_answers(this, window);
                cx.notify();
            });
            late(&old, window, cx);
        });
        self.rig.cx.run_until_parked();
        self.look(&format!("{step}, retired"));
        self.rig.draw();
        self.rig.cx.update(|window, cx| late(&old, window, cx));
        self.look(&format!("{step}, one frame later"));
    }

    fn look(&mut self, step: &str) {
        let painted = self.rig.painted("action-palette").is_some();
        let (open, takes, text) = self.rig.cx.update(|window, cx| {
            let open = self.rig.view.read(cx).actions.palette.is_open();
            let (takes, text) = self.old.update(cx, |field, cx| {
                let takes = field.accepts_text_input(window, cx);
                (takes, field.input.text.clone())
            });
            (open, takes, text)
        });
        let gone = ensure(!painted && !open && !takes && text.is_empty(), || {
            format!(
                "{step}: painted {painted}, open {open}, its field takes text {takes} and holds {text:?}"
            )
        });
        if self.gone.is_ok() {
            self.gone = gone;
        }
    }

    /// The host behind is shown now.
    fn arrive(&mut self) {
        let Some((peer, host)) = self.behind.take() else {
            panic!("no host behind")
        };
        let peer = std::mem::replace(&mut self.rig.peer, peer);
        self.left
            .push((peer, std::mem::replace(&mut self.host, host)));
    }

    /// The host goes away, and the old field is spoken to in the turn in which
    /// the app hears of it.
    fn lose(&mut self) {
        mock_peer::test_end::hang_up();
        let deadline = Instant::now() + PATIENCE;
        loop {
            self.rig.cx.run_until_parked();
            let old = self.old.clone();
            let lost = self.rig.cx.update(|window, cx| {
                let lost = self.rig.view.update(cx, |this, cx| {
                    this.poll_terminal(cx);
                    !this.terminal.live.connected
                });
                if lost {
                    late(&old, window, cx);
                }
                lost
            });
            if lost {
                break;
            }
            assert!(Instant::now() < deadline, "the link does not end");
            std::thread::sleep(Duration::from_millis(5));
        }
        self.rig.cx.run_until_parked();
        self.after("the link ended");
        // The reader has ended too, so the app may dial.
        self.rig.lose_host();
    }

    /// The command `name` from the palette that is still open.
    fn choose(&mut self, name: &str) {
        for _ in "new tab".chars() {
            self.rig.press_keys("backspace");
        }
        self.rig.find_row(name);
        self.rig.press_keys("enter");
    }

    fn reconnect(&mut self) {
        self.lose();
        let host = std::mem::take(&mut self.host);
        let left = self.rig.host_returns();
        self.left.push((left, host));
        self.hand("Reconnect", |rig| rig.click_on("shell-status-reconnect"));
    }
}

struct Row {
    items: (&'static str, &'static str),
    name: &'static str,
    herdr2: bool,
    /// Another host, of this kind, is connected behind the one shown.
    behind: Option<HerdrKind>,
    /// The host that is left stays connected.
    lives: bool,
    play: fn(&mut Scene),
    /// The commands the palette itself ran.
    commands: u64,
    /// The requests of the transition itself, at any host.
    requests: &'static [&'static str],
}

const fn row(
    items: (&'static str, &'static str),
    name: &'static str,
    herdr2: bool,
    play: fn(&mut Scene),
) -> Row {
    Row {
        items,
        name,
        herdr2,
        behind: None,
        lives: false,
        play,
        commands: 0,
        requests: &[],
    }
}

const HOST: (&str, &str) = ("pal/7.49", "pal/7.50");
const LINK: (&str, &str) = ("pal/7.51", "pal/7.52");
const SHEET: (&str, &str) = ("pal/7.53", "pal/7.54");
const FIND: (&str, &str) = ("pal/7.55", "pal/7.56");
const RENAME: (&str, &str) = ("pal/7.57", "pal/7.58");
const SEARCH: (&str, &str) = ("pal/7.59", "pal/7.60");
const HERDR2: (&str, &str) = ("dc-p9p10/p9r-1.4", "dc-p9p10/p9r-1.4");

/// What a new Herdr 2 connection asks for by itself, also without a palette.
/// New Tab would be a second one.
const FIRST_TERMINAL: &[&str] = &["terminal.run"];

const ROWS: [Row; 19] = [
    Row {
        behind: Some(HerdrKind::Herdr1),
        lives: true,
        ..row(
            HOST,
            "another host, as a notification shows it",
            false,
            |scene| {
                scene.turn("another host", |this, _, _| {
                    this.select_host_kind(OTHER, HerdrKind::Herdr1);
                });
                scene.arrive();
            },
        )
    },
    Row {
        behind: Some(HerdrKind::Herdr1),
        lives: true,
        ..row(
            HOST,
            "another host before the closed palette's next frame",
            false,
            |scene| {
                scene.turn("another host", |this, window, cx| {
                    this.close_palette(window, cx);
                    this.select_host_kind(OTHER, HerdrKind::Herdr1);
                    uikit_answers(this, window);
                });
                scene.arrive();
            },
        )
    },
    Row {
        behind: Some(HerdrKind::Herdr2),
        lives: true,
        ..row(
            HOST,
            "another Herdr 2 host, as a notification shows it",
            true,
            |scene| {
                scene.turn("another host", |this, _, _| {
                    this.select_host_kind(OTHER, HerdrKind::Herdr2);
                });
                scene.arrive();
            },
        )
    },
    Row {
        behind: Some(HerdrKind::Herdr1),
        lives: true,
        // The tapped row is a space of that host.
        requests: &["workspace.focus"],
        ..row(HOST, "a tap on another host's row", false, |scene| {
            // The first tap closes the palette that lies over the sidebar.
            scene.hand("the first tap", |rig| {
                rig.click_on("sidebar-space-other-w1")
            });
            scene.hand("the second tap", |rig| {
                rig.click_on("sidebar-space-other-w1")
            });
            scene.arrive();
        })
    },
    row(LINK, "the link ends, and Reconnect", false, |scene| {
        scene.reconnect()
    }),
    Row {
        requests: FIRST_TERMINAL,
        ..row(LINK, "the link ends, and Reconnect", true, |scene| {
            scene.reconnect()
        })
    },
    row(
        SHEET,
        "Settings by the footer link, closed by its control",
        false,
        |scene| {
            scene.hand("Settings", |rig| rig.click_on("palette-settings"));
            scene.hand("closed", |rig| rig.click_on("settings-close"));
        },
    ),
    row(
        SHEET,
        "Settings by the footer link, closed by Escape",
        true,
        |scene| {
            scene.hand("Settings", |rig| rig.click_on("palette-settings"));
            scene.hand("closed", |rig| rig.press_keys("escape"));
        },
    ),
    row(
        SHEET,
        "Settings by Command-comma, closed by Escape",
        false,
        |scene| {
            scene.hand("Settings", settings_by_key);
            scene.hand("closed", |rig| rig.press_keys("escape"));
        },
    ),
    row(
        SHEET,
        "Settings by Command-comma, closed by its control",
        true,
        |scene| {
            scene.hand("Settings", settings_by_key);
            scene.hand("closed", |rig| rig.click_on("settings-close"));
        },
    ),
    Row {
        commands: 1,
        ..row(
            FIND,
            "Find from the palette, closed by Escape",
            false,
            |scene| {
                scene.choose("find");
                scene.after("Find");
                let open = |scene: &mut Scene| {
                    let view = &scene.rig.view;
                    view.read_with(scene.rig.cx, |this, _| this.find.is_some())
                };
                scene.expect(open, "Find did not open");
                scene.hand("closed", |rig| rig.press_keys("escape"));
            },
        )
    },
    Row {
        commands: 1,
        ..row(
            RENAME,
            "Rename Tab from the palette, ended by Escape",
            false,
            |scene| {
                rename_tab(scene);
                let field = scene.rename.clone();
                scene.hand("ended", |rig| {
                    let (reason, back) =
                        (rename::FieldDismiss::Escape, rename::FieldRestored::Text);
                    rename::tests::close(&field, rig.cx, reason, back);
                });
            },
        )
    },
    Row {
        commands: 1,
        requests: &["tab.rename"],
        ..row(
            RENAME,
            "Rename Tab from the palette, ended by a new name",
            false,
            |scene| {
                rename_tab(scene);
                let field = scene.rename.clone();
                scene.hand("ended", |rig| {
                    rename::tests::commit(&field, rig.cx, "renamed")
                });
            },
        )
    },
    row(SEARCH, "the magnifier, closed by Cancel", false, |scene| {
        // The first tap closes the palette that lies over the sidebar.
        scene.hand("the first tap", |rig| rig.click_on("sidebar-search"));
        scene.hand("the second tap", |rig| rig.click_on("sidebar-search"));
        search_and_close(scene);
    }),
    row(SEARCH, "the magnifier, closed by Cancel", true, |scene| {
        scene.hand("the first tap", |rig| rig.click_on("sidebar-search"));
        scene.hand("the second tap", |rig| rig.click_on("sidebar-search"));
        search_and_close(scene);
    }),
    row(
        SEARCH,
        "the search opened over the palette",
        false,
        |scene| {
            scene.turn("the search", |this, window, cx| {
                let anchor = this.search_anchor(gpui::Point::default());
                this.open_sidebar_search(anchor, window, cx);
            });
            search_and_close(scene);
        },
    ),
    row(
        SEARCH,
        "the search opened over the palette",
        true,
        |scene| {
            scene.turn("the search", |this, window, cx| {
                let anchor = this.search_anchor(gpui::Point::default());
                this.open_sidebar_search(anchor, window, cx);
            });
            search_and_close(scene);
        },
    ),
    Row {
        lives: true,
        requests: FIRST_TERMINAL,
        ..row(HERDR2, "Herdr 2 of the same host", false, |scene| {
            open_herdr2(scene, "rig")
        })
    },
    Row {
        lives: true,
        requests: FIRST_TERMINAL,
        ..row(HERDR2, "Herdr 2 of another host", false, |scene| {
            open_herdr2(scene, OTHER)
        })
    },
];

/// Command-comma opens Settings over a palette with the Herdr prefix style.
fn settings_by_key(rig: &mut Rig) {
    rig.view
        .update(rig.cx, |this, _| this.actions.herdr_prefix = true);
    rig.press_keys("cmd-,");
    let open = rig.view.read_with(rig.cx, |this, _| this.settings_modal);
    assert!(open, "Command-comma did not open Settings");
}

fn rename_tab(scene: &mut Scene) {
    scene.choose("rename_tab");
    scene.after("the rename");
    scene.expect(|scene| scene.rename.presents() == 1, "no rename field");
    let field = scene.rename.clone();
    scene.hand("its field is open", |rig| {
        rename::tests::push(&field, rig.cx, rename::FieldEvent::Opened);
    });
}

fn search_and_close(scene: &mut Scene) {
    scene.expect(|scene| scene.search.presents() == 1, "no search panel");
    let panel = scene.search.clone();
    scene.hand("its panel is open", |rig| {
        search::tests::push(&panel, rig.cx, SearchEvent::Opened);
    });
    scene.hand("closed", |rig| {
        let (reason, back) = (search::DismissReason::Cancel, search::Restored::Text);
        search::tests::close(&panel, rig.cx, reason, back);
    });
}

fn open_herdr2(scene: &mut Scene, host: &'static str) {
    let (other, probe) = (Host::default(), Probe::default());
    let (backend, _) = other
        .with_paste(false, probe.clone())
        .unwrap_or_else(|e| panic!("peer: {e}"));
    scene.behind = Some((Peer::Herdr2(other, probe), Ledger::default()));
    scene.turn("Herdr 2 opens", |this, _, cx| {
        this.terminal.core_test_backend = Some(backend);
        this.connect_named_core(host.into(), "default".into(), None, cx)
            .unwrap_or_else(|e| panic!("Herdr 2 does not open: {e}"));
    });
    scene.arrive();
    if scene.gone.is_err() {
        return;
    }
    scene.rig.pump("Herdr 2 is shown", |this| {
        this.terminal.core_mode && this.terminal.live.surface.is_some()
    });
    scene.after("its first terminal");
}

/// A second connected host, and the first one shown again.
fn connect_behind(rig: &mut Rig, kind: HerdrKind) -> (Peer, Ledger) {
    let fail = |error: crate::Error| -> ! { panic!("peer: {error}") };
    let peer = rig.view.update(rig.cx, |this, cx| match kind {
        HerdrKind::Herdr1 => {
            let (client, received) = mock_peer::connect_recorded(1).unwrap_or_else(|e| fail(e));
            this.select_host_kind(OTHER, kind);
            let generation = this.terminal.link.reset();
            this.terminal.link.install(generation, Ok(client));
            this.terminal.open = true;
            Peer::Herdr1(received)
        }
        HerdrKind::Herdr2 => {
            let (host, probe) = (Host::default(), Probe::default());
            let dialed = host.with_paste(false, probe.clone());
            let (backend, _) = dialed.unwrap_or_else(|e| fail(e));
            this.terminal.core_test_backend = Some(backend);
            this.connect_named_core(OTHER.into(), "default".into(), None, cx)
                .unwrap_or_else(|e| fail(e));
            Peer::Herdr2(host, probe)
        }
    });
    rig.ready();
    let first = std::mem::replace(&mut rig.peer, peer);
    let mut host = Ledger::default();
    host.until(rig, "behind-marker");
    rig.view
        .update(rig.cx, |this, _| this.select_host_kind("rig", kind));
    rig.uikit_retires();
    rig.ready();
    (std::mem::replace(&mut rig.peer, first), host)
}

/// What the app asks a host for by itself, whatever the hand does.
fn of_the_hand(requests: Vec<String>) -> Vec<String> {
    const OWN: [&str; 8] = [
        // keep-sorted start
        "events.subscribe",
        "resize",
        "terminal.attach",
        "terminal.detach",
        "terminal.focus",
        "terminal.get",
        "terminal.list",
        "terminal.resize",
        // keep-sorted end
    ];
    let mut requests = requests;
    requests.retain(|request| !OWN.contains(&request.as_str()));
    requests
}

#[gpui::test]
fn nothing_is_left_of_the_old_palette_after_a_transition(cx: &mut TestAppContext) {
    let mut wrong = Wrong::default();
    for row in &ROWS {
        let case = format!("{}, Herdr 2: {}", row.name, row.herdr2);
        let rig = if row.items == FIND {
            let peer = find::peer::connect().unwrap_or_else(|e| panic!("peer: {e}"));
            Rig::herdr1(cx, peer)
        } else {
            Rig::on(cx, row.herdr2)
        };
        let (gone, later) = play(rig, row, &case);
        wrong.note(&[row.items.0], &case, gone);
        wrong.note(&[row.items.1], &case, later);
    }
    wrong.end();
}

fn play(mut rig: Rig, row: &Row, case: &str) -> (Result<(), String>, Result<(), String>) {
    let search = search::tests::install_fake(&rig.view, rig.cx);
    let rename = rename::tests::install_fake(&rig.view, rig.cx);
    let behind = row.behind.map(|kind| connect_behind(&mut rig, kind));
    let mut host = Ledger::default();
    host.until(&mut rig, "begin-marker");
    rig.press_keys("enter");
    let (enter, _) = host.until(&mut rig, "enter-marker");
    assert!(!enter.is_empty(), "{case}: Return reaches nothing");
    rig.open_palette(case);
    rig.cx.simulate_input("new tab");
    rig.draw();
    let old = rig.cx.update(|window, cx| {
        let this = rig.view.read(cx);
        let state = this.palette_qa(window);
        assert_eq!(state["selected_id"], "new_tab", "{case}: {state}");
        let session = this.actions.palette.session.as_ref();
        session.map(|session| session.field.clone())
    });
    let mut scene = Scene {
        rig,
        host,
        behind,
        left: Vec::new(),
        old: old.unwrap_or_else(|| panic!("{case}: closed")),
        gone: Ok(()),
        search,
        rename,
    };
    (row.play)(&mut scene);
    let Scene {
        mut rig,
        mut host,
        left,
        old,
        gone,
        ..
    } = scene;
    if gone.is_err() {
        // What comes later cannot be told while the old palette is there.
        return (gone, Ok(()));
    }
    rig.ready();
    rig.uikit_retires();
    rig.cx.update(|window, cx| late(&old, window, cx));
    rig.draw();
    rig.ready();
    let focused = rig
        .cx
        .update(|window, cx| rig.view.read(cx).terminal_focus.is_focused(window));
    let gone = gone.and(ensure(focused, || {
        "afterwards the terminal has no focus".into()
    }));
    // Typing goes where the terminal is, and only there.
    rig.cx.simulate_input("after");
    rig.press_keys("enter");
    let (typed, mut requests) = host.until(&mut rig, "end-marker");
    let commands = rig
        .view
        .read_with(rig.cx, |this, _| this.actions.palette.activations);
    // The host that was left and still runs: what was on its way to it has
    // arrived once a text typed there now does.
    let core = rig
        .view
        .read_with(rig.cx, |this, _| this.terminal.core_mode);
    let mut elsewhere = String::new();
    for (peer, mut ledger) in left {
        if row.lives {
            let kind = match &peer {
                Peer::Herdr1(_) => HerdrKind::Herdr1,
                Peer::Herdr2(..) => HerdrKind::Herdr2,
            };
            rig.peer = peer;
            rig.view
                .update(rig.cx, |this, _| this.select_host_kind("rig", kind));
            rig.uikit_retires();
            rig.ready();
            let (got, asked) = ledger.until(&mut rig, "back-marker");
            elsewhere.push_str(&got);
            requests.extend(asked);
        } else {
            ledger.read(&peer);
            elsewhere.push_str(&ledger.input);
            requests.append(&mut ledger.requests);
        }
    }
    let enter = if core { "\r".to_owned() } else { enter };
    let requests = of_the_hand(requests);
    let arrived = typed.matches("after").count() == 1;
    let gone = gone.and(ensure(arrived, || format!("`after` arrived as {typed:?}")));
    let later = ensure(
        typed == format!("after{enter}")
            && elsewhere.is_empty()
            && commands == row.commands
            && requests == row.requests,
        || {
            format!(
                "the host shown got {typed:?}, a host left {elsewhere:?}, {commands} commands ran, requests {requests:?}"
            )
        },
    );
    (gone, later)
}

/// pal/8.5 and pal/8.6.
#[gpui::test]
fn the_footer_link_never_gives_the_terminal_the_focus(cx: &mut TestAppContext) {
    for herdr2 in [false, true] {
        let mut rig = Rig::on(cx, herdr2);
        let rig = &mut rig;
        let mut host = Ledger::default();
        host.until(rig, "before");
        let (records, recorded) = std::sync::mpsc::sync_channel(1 << 16);
        let focused = Rc::new(Cell::new(0));
        let heard = focused.clone();
        let _listening = rig.cx.update(|window, cx| {
            rig.view.update(cx, |this, cx| {
                this.observation = crate::observation::Observation::injected(records);
                let terminal = this.terminal_focus.clone();
                cx.on_focus(&terminal, window, move |_, _, _| heard.set(heard.get() + 1))
            })
        });
        let keyboards = || {
            let asked = recorded.try_iter();
            asked
                .filter(|record| record["kind"] == "keyboard-request")
                .map(|record| record["reason"].as_str().unwrap_or("?").to_owned())
                .collect::<Vec<_>>()
        };
        let case = format!("Herdr 2: {herdr2}");
        rig.open_palette(&case);
        rig.cx.simulate_input("new tab");
        rig.draw();
        let field = rig.view.read_with(rig.cx, |this, _| {
            let session = this.actions.palette.session.as_ref();
            let session = session.unwrap_or_else(|| panic!("{case}: closed"));
            session.field.clone()
        });
        keyboards();
        focused.set(0);
        rig.click_on("palette-settings");
        for frame in 0..3 {
            let (settings, terminal, old) = rig.cx.update(|window, cx| {
                let this = rig.view.read(cx);
                let settings = this.settings_focus.is_focused(window);
                let terminal = this.terminal_focus.is_focused(window);
                let view = rig.view.clone();
                let typing = view.update(cx, |this, cx| this.accepts_text_input(window, cx));
                let old = field.update(cx, |field, cx| field.accepts_text_input(window, cx));
                (settings, terminal || typing, old)
            });
            assert!(
                settings,
                "pal/8.5: {case}: frame {frame}: Settings has no focus"
            );
            assert!(
                !terminal && !old,
                "pal/8.5: {case}: frame {frame}: text goes to the terminal {terminal}, to the old field {old}"
            );
            rig.cx.simulate_input("x");
            let query = field.read_with(rig.cx, |field, _| field.input.text.clone());
            assert_eq!(query, "", "pal/8.5: {case}: frame {frame}: the old field");
            rig.draw();
        }
        assert_eq!(
            keyboards(),
            Vec::<String>::new(),
            "pal/8.6: {case}: the terminal's keyboard was asked for on the way"
        );
        assert_eq!(
            focused.get(),
            0,
            "pal/8.6: {case}: the terminal had the focus on the way"
        );
        // Closing Settings gives both back, and nothing typed there is kept.
        rig.click_on("settings-close");
        rig.uikit_retires();
        assert_eq!(keyboards().len(), 1, "{case}: Settings closed");
        assert_eq!(focused.get(), 1, "{case}: Settings closed");
        let got = host.until(rig, "after").0;
        assert_eq!(got, "", "pal/8.5: {case}: the host got what was typed");
        // The close control of the palette does what the link must not.
        rig.ready();
        rig.open_palette(&case);
        keyboards();
        focused.set(0);
        rig.click_on("palette-close");
        rig.draw();
        assert_eq!(keyboards(), ["palette-close"], "{case}: the control");
        assert_eq!(focused.get(), 1, "{case}: the control");
    }
}
