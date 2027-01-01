//! The terminal the card's change tests run on (`changes.rs`): a real view on
//! real peers with a card waiting for a tap on Open, every change of the
//! screen as the owner or a host makes it, and what is then read back. A test
//! collects what fails by item, so one run names every wrong one.
use super::{
    changes_peer::{Options, Peer},
    tap::{finger, received, target},
    touch::{activate, card, centre, hold, lift},
};
use crate::{
    app::Smoke,
    board::{Target, snapshot},
    core::Command as CoreCommand,
    core_mock,
    terminal_links::{
        qa,
        touch::{Blocker, CHANGED, Card, Phase},
    },
};
use gpui::{Entity, Pixels, Point, Size, TestAppContext, VisualTestContext, px, size};
use sheprd_commands::Command;
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

/// What changes the screen under a waiting card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Change {
    /// The sidebar's row of another host's space.
    Host,
    /// The other tab of the tab row, on Herdr 1 and on Herdr 2.
    Tab,
    Tab2,
    /// Pane 2 of the … menu, which only Herdr 2 lists.
    Pane,
    /// One more line on another row: a Herdr 1 frame, one that lists its
    /// pane, and a Herdr 2 terminal's own output.
    Output,
    PaneOutput,
    Output2,
    Find,
    Settings,
    Popup,
    /// The host ends the link; the next one is dialed after it.
    Lost,
}

/// Each change with the items it settles: the card closes, the status line
/// says so, and the old Open does nothing.
pub(super) const TABLE: [(Change, [&str; 3]); 11] = {
    const TAB: [&str; 3] = ["D4.4", "D4.5", "D4.6"];
    const OUTPUT: [&str; 3] = ["D4.10", "D4.11", "D4.12"];
    [
        (Change::Host, ["D4.1", "D4.2", "D4.3"]),
        (Change::Tab, TAB),
        (Change::Tab2, TAB),
        (Change::Pane, ["D4.7", "D4.8", "D4.9"]),
        (Change::Output, OUTPUT),
        (Change::PaneOutput, OUTPUT),
        (Change::Output2, OUTPUT),
        (Change::Find, ["D4.13", "D4.14", "D4.15"]),
        (Change::Settings, ["D4.16", "D4.17", "D4.18"]),
        (Change::Popup, ["D4.19", "D4.20", "D4.21"]),
        (Change::Lost, ["D4.25", "D4.26", "D4.27"]),
    ]
};

pub(super) const LANDSCAPE: Size<Pixels> = size(px(1376.), px(1032.));
pub(super) const PORTRAIT: Size<Pixels> = size(px(1032.), px(1376.));

/// What went wrong, by item, over a whole table.
#[derive(Default)]
pub(super) struct Report(Vec<String>);

impl Report {
    pub(super) fn check(&mut self, item: &str, row: &str, holds: bool, wrong: &str) {
        if !holds {
            self.0.push(format!("dc-linkhold/{item} [{row}]: {wrong}"));
        }
    }

    #[track_caller]
    pub(super) fn done(self) {
        assert!(self.0.is_empty(), "\n{}", self.0.join("\n"));
    }
}

/// A Herdr 2 peer and what its connections received, by channel.
pub(super) type Core = (core_mock::Host, mpsc::Receiver<(u32, Vec<u8>)>);

/// A terminal with a card waiting for a tap on Open.
pub(super) struct Scene<'a> {
    pub(super) view: Entity<Smoke>,
    pub(super) cx: &'a mut VisualTestContext,
    /// The Herdr 1 peers, the shown host's first.
    pub(super) peers: Vec<Peer>,
    pub(super) core: Option<Core>,
    pub(super) card: Card,
    pub(super) open: Point<Pixels>,
}

/// Polls as the app's timer does until `done`.
#[track_caller]
pub(super) fn wait(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            break;
        }
        if Instant::now() >= deadline {
            let state = view.read_with(cx, |this, _| {
                (
                    this.terminal_status(),
                    this.terminal.live.status.clone(),
                    this.terminal.input.ready,
                    this.terminal.navigating.is_some(),
                    snapshot(&this.terminal.live).map(|s| (s.revision, s.focused_tab_id.clone())),
                    shown_revision(this),
                )
            });
            panic!("{what}: {state:?}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

/// Polls until the frame has stayed the same for a moment, so a frame still
/// on its way does not close the next card.
pub(super) fn settle(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let shown = |this: &Smoke| {
        let frame = this.terminal.live.surface.as_ref()?;
        Some((frame.projection_revision, frame.surface_revision))
    };
    let (mut last, mut since) = (None, Instant::now());
    while since.elapsed() < Duration::from_millis(120) {
        let now = view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            shown(this)
        });
        cx.run_until_parked();
        if now != last {
            (last, since) = (now, Instant::now());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Connected, showing a frame of its own snapshot, no move pending. A peer
/// that answers no resize never becomes ready for input, so that is not asked.
pub(super) fn ready(this: &Smoke) -> bool {
    this.terminal.live.connected
        && this.terminal.coherent_frame().is_some()
        && this.terminal.navigating.is_none()
}

/// Connects `host` on its own links peer and shows it.
pub(super) fn install(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &str,
    options: Options,
) -> Peer {
    let resizes = options.resizes;
    let (client, peer) = Peer::connect(options);
    view.update(cx, |this, _| {
        this.select_host(host);
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    wait(view, cx, "the links peer did not become ready", ready);
    if resizes {
        fitted(view, cx);
    }
    settle(view, cx);
    peer
}

/// Waits for the frame of the size the terminal asked for.
pub(super) fn fitted(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait(view, cx, "no frame of the terminal's size", |this| {
        let asked = this.terminal.size.map(|size| size.surface_size);
        let frame = this.terminal.live.surface.as_ref().map(|s| &s.frame);
        asked
            .zip(frame)
            .is_some_and(|(asked, frame)| (asked.cols, asked.rows) == (frame.width, frame.height))
    });
    settle(view, cx);
}

fn core_tab(this: &Smoke) -> Option<crate::core::TabInfo> {
    this.core_tabs().into_iter().find(|tab| tab.active)
}

/// The focused Herdr 2 terminal prints `text`.
fn print_core(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    host: &core_mock::Host,
    text: &str,
) {
    let terminal = view.update(cx, |this, _| {
        let tab = core_tab(this).unwrap_or_else(|| panic!("no Herdr 2 tab"));
        tab.panes[tab.focused_pane].clone()
    });
    let before = revision(view, cx);
    let sent = host
        .history()
        .connections()
        .into_iter()
        .filter(|&id| host.history().deliver_to(id, &terminal, text))
        .count();
    assert_eq!(sent, 1, "one Herdr 2 connection");
    wait(view, cx, "the Herdr 2 output did not arrive", |this| {
        shown_revision(this) != before
    });
}

pub(super) fn shown_revision(this: &Smoke) -> Option<u64> {
    let surface = this.terminal.live.surface.as_ref()?;
    Some(surface.surface_revision)
}

pub(super) fn revision(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<u64> {
    view.read_with(cx, |this, _| shown_revision(this))
}

/// Touches and holds `at`, lifts, and returns the waiting card.
pub(super) fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    at: Point<Pixels>,
) -> Card {
    hold(cx, at);
    lift(cx, at);
    let shown = card(view, cx).unwrap_or_else(|| panic!("{what}: no card"));
    assert!(cx.debug_bounds("url-card").is_some(), "{what}: not drawn");
    shown
}

impl<'a> Scene<'a> {
    pub(super) fn new(cx: &'a mut TestAppContext, change: Change) -> Self {
        Self::at(cx, size(px(1200.), px(1000.)), change, Options::default())
    }

    pub(super) fn at(
        cx: &'a mut TestAppContext,
        window: Size<Pixels>,
        change: Change,
        mut options: Options,
    ) -> Self {
        let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
        cx.simulate_resize(window);
        activate(&view, cx);
        let (mut peers, mut core) = (Vec::new(), None);
        if matches!(change, Change::Tab2 | Change::Pane | Change::Output2) {
            core = Some(Self::core(&view, cx, change));
        } else {
            // Find needs a listed pane; so does a pane's own output.
            options.panes |= matches!(change, Change::Find | Change::PaneOutput);
            if change == Change::Host {
                peers.push(install(&view, cx, "b", options.clone()));
            }
            peers.insert(0, install(&view, cx, "a", options));
        }
        let name = if core.is_some() {
            "core_plain"
        } else {
            "plain"
        };
        let at = if core.is_some() {
            let cell = view.update(cx, |this, _| {
                let (_, surface) = this
                    .terminal
                    .coherent_frame()
                    .unwrap_or_else(|| panic!("no frame"));
                qa::targets(&surface)
                    .into_iter()
                    .find(|(found, _)| *found == name)
                    .unwrap_or_else(|| panic!("no {name}"))
                    .1
            });
            super::core_open::at(&view, cx, cell)
        } else {
            target(&view, cx, name)
        };
        let shown = press(&view, cx, &format!("{change:?}"), at);
        assert_eq!(shown.phase(), Phase::Ready, "{change:?}");
        let open = centre(cx, "url-card-open");
        Self {
            view,
            cx,
            peers,
            core,
            card: shown,
            open,
        }
    }

    /// A Herdr 2 terminal with the second tab or pane the change goes to, and
    /// a plain address in the focused terminal.
    pub(super) fn core(view: &Entity<Smoke>, cx: &mut VisualTestContext, change: Change) -> Core {
        let host = core_mock::Host::default();
        let (backend, wire) = host
            .recorded(false)
            .unwrap_or_else(|e| panic!("core peer: {e}"));
        view.update(cx, |this, cx| {
            this.shell
                .single_pane
                .set_mailbox(crate::shell::single_pane::Mailbox::detached());
            this.select_host("core");
            this.connect_core_using(cx, move |_| Ok(backend));
        });
        wait(view, cx, "Herdr 2 did not connect", ready);
        settle(view, cx);
        let address = format!("\r\n{}\r\n", qa::CORE_PLAIN);
        if change == Change::Tab2 {
            // The other tab shows the same address in the same cells.
            print_core(view, cx, &host, &address);
        }
        let action = match change {
            Change::Tab2 => Some(Command::Tab),
            Change::Pane => Some(Command::SplitRight),
            _ => None,
        };
        if let Some(action) = action {
            wait(view, cx, "the Herdr 2 command is not offered", |this| {
                crate::actions::catalog(&this.terminal)
                    .iter()
                    .any(|row| row.info.command == action && row.available)
            });
            view.update(cx, |this, _| {
                this.run_action(action)
                    .unwrap_or_else(|e| panic!("{action:?}: {e}"));
            });
            wait(view, cx, "no second tab or pane", |this| {
                let tab = core_tab(this);
                tab.is_some_and(|tab| match change {
                    Change::Tab2 => this.core_tabs().len() == 2 && tab.id != this.core_tabs()[0].id,
                    _ => tab.panes.len() == 2,
                }) && ready(this)
            });
        }
        if change == Change::Pane {
            view.update(cx, |this, _| this.core_command(CoreCommand::Focus(0)));
            wait(view, cx, "Pane 1 has no focus", |this| {
                core_tab(this).is_some_and(|tab| tab.focused_pane == 0) && ready(this)
            });
        }
        settle(view, cx);
        print_core(view, cx, &host, &address);
        settle(view, cx);
        (host, wire)
    }

    pub(super) fn tap(&mut self, selector: &'static str) {
        let at = centre(self.cx, selector);
        finger(self.cx, at);
    }

    pub(super) fn drawn(&mut self, selector: &'static str) -> bool {
        self.cx.debug_bounds(selector).is_some()
    }

    /// Whether any card is there, in the view's state or in what is drawn.
    pub(super) fn shows_card(&mut self) -> bool {
        card(&self.view, self.cx).is_some() || self.drawn("url-card")
    }

    pub(super) fn status(&mut self) -> String {
        self.view
            .read_with(self.cx, |this, _| this.terminal_status())
    }

    /// Whether the new screen of `change` is the one shown.
    pub(super) fn changed(change: Change, before: Option<u64>) -> impl Fn(&Smoke) -> bool + Copy {
        move |this| match change {
            Change::Host => this.terminal.reconnect.target == "b" && ready(this),
            Change::Tab => {
                snapshot(&this.terminal.live)
                    .is_some_and(|s| s.focused_tab_id.as_deref() == Some("w1:t2"))
                    && ready(this)
            }
            Change::Tab2 => this.core_tabs().first().is_some_and(|tab| tab.active),
            Change::Pane => core_tab(this).is_some_and(|tab| tab.focused_pane == 1),
            Change::Output | Change::PaneOutput | Change::Output2 => shown_revision(this) != before,
            Change::Find => this.find.is_some(),
            Change::Settings => this.settings_modal,
            Change::Popup => {
                let surface = this.terminal.live.surface.as_ref();
                surface.is_some_and(|surface| surface.popup.is_some())
            }
            Change::Lost => !this.terminal.live.connected,
        }
    }

    /// The host's side of a change nobody taps.
    pub(super) fn publish(&mut self, change: Change) {
        match (change, self.peers.first(), &self.core) {
            (Change::Output | Change::PaneOutput, Some(peer), _) => peer.print(),
            (Change::Popup, Some(peer), _) => peer.popup(true),
            (Change::Lost, Some(peer), _) => peer.hang_up(),
            (Change::Output2, _, Some((host, _))) => {
                print_core(&self.view, self.cx, &host.clone(), "one more line\r\n");
            }
            _ => {}
        }
    }

    /// The owner's action or the peer's event, up to the new screen.
    pub(super) fn apply(&mut self, change: Change, item: &str, report: &mut Report) {
        let before = revision(&self.view, self.cx);
        match change {
            Change::Host => self.tap("sidebar-space-b-w1"),
            Change::Tab => {
                self.tap("shell-tab-body-1");
                // The tap alone closes it: the host has not answered yet.
                let waiting = self.view.read_with(self.cx, |this, _| {
                    this.url_card_blocker(None) == Some(Blocker::Navigating)
                });
                assert!(waiting, "the tab switch did not wait for the host");
                let shows = self.shows_card();
                report.check(item, "Tab, before the answer", !shows, "the card stayed");
            }
            Change::Tab2 => self.tap("shell-tab-body-0"),
            Change::Pane => {
                self.tap("shell-more");
                assert!(self.drawn("url-card"), "the menu alone closed the card");
                self.tap("shell-overflow-item-Pane 2");
            }
            Change::Find => {
                self.tap("shell-more");
                self.tap("shell-overflow-item-Find");
            }
            Change::Settings => self.tap("shell-footer-settings"),
            Change::Output
            | Change::PaneOutput
            | Change::Output2
            | Change::Popup
            | Change::Lost => self.publish(change),
        }
        let changed = Self::changed(change, before);
        wait(
            &self.view,
            self.cx,
            &format!("{change:?}: no change"),
            changed,
        );
    }

    /// The way back to the screen the card was shown on, where there is one.
    pub(super) fn back(&mut self, change: Change) {
        match change {
            Change::Host => {
                self.tap("sidebar-space-a-w1");
                wait(&self.view, self.cx, "host a did not come back", |this| {
                    this.terminal.reconnect.target == "a" && ready(this)
                });
            }
            Change::Tab => {
                self.tap("shell-tab-body-0");
                wait(&self.view, self.cx, "tab 1 did not come back", |this| {
                    snapshot(&this.terminal.live)
                        .is_some_and(|s| s.focused_tab_id.as_deref() == Some("w1:t1"))
                        && ready(this)
                });
            }
            Change::Tab2 => {
                self.tap("shell-tab-body-1");
                wait(&self.view, self.cx, "tab 2 did not come back", |this| {
                    this.core_tabs().get(1).is_some_and(|tab| tab.active) && ready(this)
                });
            }
            Change::Pane => {
                self.tap("shell-more");
                self.tap("shell-overflow-item-Pane 1");
                wait(&self.view, self.cx, "Pane 1 did not come back", |this| {
                    core_tab(this).is_some_and(|tab| tab.focused_pane == 0) && ready(this)
                });
            }
            // Output has no way back; one more line is what follows it.
            Change::Output | Change::PaneOutput | Change::Output2 => {
                let before = revision(&self.view, self.cx);
                self.publish(change);
                let changed = Self::changed(change, before);
                wait(&self.view, self.cx, "no second line", changed);
            }
            Change::Find => {
                self.cx.update(|window, cx| {
                    self.view.update(cx, |this, cx| this.close_find(window, cx));
                });
                wait(&self.view, self.cx, "Find stayed open", |this| {
                    this.find.is_none()
                });
            }
            Change::Settings => {
                self.tap("settings-close");
                wait(&self.view, self.cx, "Settings stayed open", |this| {
                    !this.settings_modal
                });
            }
            Change::Popup => {
                self.peers[0].popup(false);
                wait(&self.view, self.cx, "the popup stayed", |this| {
                    let surface = this.terminal.live.surface.as_ref();
                    surface.is_some_and(|surface| surface.popup.is_none())
                });
            }
            Change::Lost => self.redial(),
        }
        settle(&self.view, self.cx);
    }

    /// The app's own redial, one second after the link ended, to a peer that
    /// shows the same address in the same cells.
    pub(super) fn redial(&mut self) {
        wait(&self.view, self.cx, "the old reader runs on", |this| {
            let link = &this.terminal.link;
            link.drained.load(std::sync::atomic::Ordering::Acquire)
                && link
                    .reader
                    .as_ref()
                    .is_none_or(|reader| reader.is_finished())
        });
        let (client, peer) = Peer::connect(Options::default());
        self.peers.insert(0, peer);
        let ended = Instant::now();
        self.view.update(self.cx, |this, cx| {
            this.redial.enabled = true;
            this.terminal.test_client = Some(client);
            this.poll_core_redial_at(ended, cx);
            this.poll_core_redial_at(ended + Duration::from_secs(1), cx);
            assert!(this.terminal.test_client.is_none(), "not dialed again");
        });
        wait(&self.view, self.cx, "the link did not come back", ready);
    }

    /// Whether the status line names the change: its mark is drawn, and a tap
    /// on the line shows exactly the text. Whether the line opens some texts
    /// by itself is the owner's open question q4 (device-check/questions.json),
    /// so a text already open counts as read.
    pub(super) fn said(&mut self) -> Result<(), String> {
        self.cx.run_until_parked();
        let status = self.status();
        if status != CHANGED {
            return Err(format!("the status is {status:?}"));
        }
        if !self.drawn("shell-status-detail-mark") {
            return Err("the line has no mark".into());
        }
        let tapped = !self.drawn("shell-status-detail");
        if tapped {
            self.tap("shell-status-line");
        }
        let Some(panel) = self.cx.debug_bounds("shell-status-detail") else {
            return Err("the tap showed no text".into());
        };
        let text = self.cx.update(|window, _| {
            let run = window.text_style().to_run(CHANGED.len());
            let size = px(crate::shell::style::text::BASE);
            window
                .text_system()
                .shape_line(CHANGED.into(), size, &[run], None)
                .width
        });
        let padding = px(crate::shell::style::metric::INSET * 2.);
        if (panel.size.width - padding - text).abs() > px(1.5) {
            return Err(format!(
                "the text drawn is not {CHANGED:?}: {panel:?} for {text:?}"
            ));
        }
        if tapped {
            self.tap("shell-status-line");
        }
        Ok(())
    }

    /// Runs Open with the card's own token, as a callback captured before the
    /// change would, in the update that `change` runs in and before any draw.
    /// Returns whether the card was still there to be opened.
    pub(super) fn open_in_the_same_update(
        &mut self,
        change: impl FnOnce(&mut Smoke, &mut gpui::Window, &mut gpui::Context<Smoke>),
    ) -> bool {
        let token = self.card.token;
        self.cx.update(|window, cx| {
            self.view.update(cx, |this, cx| {
                change(this, window, cx);
                let card = this.terminal.url_actions.card.as_ref();
                let there = card.is_some_and(|card| card.token == token);
                this.url_card_open(token, window, cx);
                there
            })
        })
    }

    /// The same change through the handler its control runs, or the poll that
    /// brings it, with Open run right behind it.
    pub(super) fn apply_and_open(&mut self, change: Change) -> bool {
        let before = revision(&self.view, self.cx);
        match change {
            Change::Host => {
                let go = |this: &mut Smoke, host: &str| {
                    let generation = if this.terminal.reconnect.target == host {
                        this.terminal.link.generation
                    } else {
                        this.board.hidden[host].link.generation
                    };
                    this.navigate_board(host, Target::Space("w1".into()), "boot-v1", generation)
                        .unwrap_or_else(|e| panic!("{host}: {e}"));
                };
                // There and back within one update, the card's own view is the
                // shown one again and still holds it.
                let back = self.open_in_the_same_update(|this, _, _| {
                    go(this, "b");
                    go(this, "a");
                });
                wait(&self.view, self.cx, "host a did not answer", ready);
                self.open_in_the_same_update(|this, _, _| go(this, "b"));
                back
            }
            Change::Tab => self.open_in_the_same_update(|this, _, _| {
                let generation = this.terminal.link.generation;
                this.focus_tab("a", "w1:t2", "boot-v1", generation)
                    .unwrap_or_else(|e| panic!("tab: {e}"));
            }),
            Change::Find => self.open_in_the_same_update(|this, window, cx| {
                this.open_find(window, cx);
                assert!(this.find.is_some(), "Find did not open");
            }),
            Change::Settings => self.open_in_the_same_update(Smoke::begin_settings_modal),
            Change::Tab2 => {
                self.view.update(self.cx, |this, _| {
                    let (host, generation) = (
                        this.terminal.reconnect.target.clone(),
                        this.terminal.link.generation,
                    );
                    let id = this.core_tabs()[0].id.clone();
                    this.core_tab_action(&host, generation, &id, false)
                        .unwrap_or_else(|e| panic!("tab: {e}"));
                });
                self.open_with_the_poll(change, before)
            }
            Change::Pane => {
                self.view
                    .update(self.cx, |this, _| this.core_command(CoreCommand::Focus(1)));
                self.open_with_the_poll(change, before)
            }
            Change::Output2 => {
                let (host, _) = self.core.as_ref().unwrap_or_else(|| panic!("no core"));
                let host = host.clone();
                let terminal = self.view.update(self.cx, |this, _| {
                    let tab = core_tab(this).unwrap_or_else(|| panic!("no tab"));
                    tab.panes[tab.focused_pane].clone()
                });
                for id in host.history().connections() {
                    host.history()
                        .deliver_to(id, &terminal, "one more line\r\n");
                }
                self.open_with_the_poll(change, before)
            }
            Change::Output | Change::PaneOutput | Change::Popup | Change::Lost => {
                self.publish(change);
                self.open_with_the_poll(change, before)
            }
        }
    }

    /// Polls until the change is in the view and runs Open in that update.
    pub(super) fn open_with_the_poll(&mut self, change: Change, before: Option<u64>) -> bool {
        let changed = Self::changed(change, before);
        let token = self.card.token;
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let there = self.cx.update(|window, cx| {
                self.view.update(cx, |this, cx| {
                    this.poll_terminal(cx);
                    changed(this).then(|| {
                        let card = this.terminal.url_actions.card.as_ref();
                        let there = card.is_some_and(|card| card.token == token);
                        this.url_card_open(token, window, cx);
                        there
                    })
                })
            });
            if let Some(there) = there {
                return there;
            }
            assert!(Instant::now() < deadline, "{change:?}: no change");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Turns the window, draws it exactly once and runs Open before the next
    /// draw: that paint writes the geometry the card is checked against.
    pub(super) fn turn_and_open(&mut self, to: Size<Pixels>) -> bool {
        let token = self.card.token;
        self.cx.update(|window, cx| {
            window.resize(to);
            window.bounds_changed(cx);
            window.draw(cx).clear(cx);
            self.view.update(cx, |this, cx| {
                let card = this.terminal.url_actions.card.as_ref();
                let there = card.is_some_and(|card| card.token == token);
                this.url_card_open(token, window, cx);
                there
            })
        })
    }

    /// Opened addresses, over the shown view and the hidden ones.
    pub(super) fn opened(&mut self) -> (u64, Option<String>) {
        let opened = self.view.read_with(self.cx, |this, _| {
            let hidden = this.board.hidden.values();
            let views = hidden.chain(this.board.hidden_core.values());
            views
                .chain([&this.terminal])
                .map(|view| view.url_actions.opened)
                .sum()
        });
        (opened, self.cx.opened_url())
    }

    /// The old Open once more: its callback, then a finger where it was.
    pub(super) fn open_again(&mut self) {
        self.open_in_the_same_update(|_, _, _| {});
        self.cx.run_until_parked();
        finger(self.cx, self.open);
    }

    /// Input the host received since the card was shown.
    pub(super) fn input(&mut self) -> String {
        if let Some((_, wire)) = &self.core {
            std::thread::sleep(Duration::from_millis(100));
            let sent: Vec<_> = wire
                .try_iter()
                .filter(|(channel, _)| *channel != 0)
                .collect();
            return format!("{sent:?}");
        }
        format!("{:?}", received(&self.view, self.cx, &self.peers[0].wire))
    }
}
