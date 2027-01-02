//! From the deck to the terminal of a card.
//!
//! Showing another space of a host ends the connection its answers go over,
//! and a question with a hidden dialog has to be given back first. So the
//! deck stays on the screen, and keeps every key, until the answers for that
//! host are written and until that very terminal is shown and has the focus.
//! Only then does the deck go and the terminal get the keys. When it cannot
//! be shown the deck stays and says so: the keys never go to the terminal
//! that was shown before.
use super::words;
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Standing,
            press::{Press, Pressed},
        },
        model::RELEASE,
        notice::Place,
    },
    shell::style::color,
};
use gpui::{AnyElement, Context, Window, div, prelude::*, rgb};
use std::time::{Duration, Instant};

/// How long it waits for the answers, and then for the terminal: that can
/// take another connection.
const WRITING: Duration = Duration::from_secs(3);
const SHOWING: Duration = Duration::from_secs(15);

pub(super) struct Leaving {
    host: String,
    place: Place,
    until: Instant,
    /// The app was told to show the terminal.
    asked: bool,
}

impl Smoke {
    /// Shows the terminal the current card is about. The card stays: the
    /// deck opens again where it was. Where the agent hides its dialog, the
    /// question is given back to the terminal first.
    pub(crate) fn open_deck_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.shell.deck.deck.current() else {
            return;
        };
        let host = item.host().to_owned();
        let place = match (&item.content, item.terminal()) {
            (Content::Notice(blocked), _) => blocked.place.clone(),
            (_, Some((session, terminal))) => Place::terminal(session, terminal),
            (_, None) => return,
        };
        if matches!(place, Place::Session(_)) || self.deck_is_leaving() {
            return;
        }
        let live = self.shell.deck.deck.front();
        let live = live.is_some_and(|front| front.standing == Standing::Live);
        let hidden = live
            && matches!(&item.content, Content::Question { card, .. }
            if card.dialog_hidden && card.agent != "codex" && card.choice(RELEASE).is_some());
        if hidden {
            let now = super::clock::now();
            let deck = &mut self.shell.deck.deck;
            let released = deck
                .down(Press::Choice(RELEASE.into()), now)
                .map(|down| deck.up(&down, now));
            match released {
                Ok(Pressed::Answered) => {}
                Ok(Pressed::Ignored(ignored)) | Err(ignored) => {
                    return self.ignore_deck_press(ignored, cx);
                }
                Ok(_) => return,
            }
        }
        self.take_deck_words(cx);
        let held = self.shell.deck.deck.release_held();
        let opened = self.shell.deck.visit.as_ref().map(|visit| visit.opened);
        self.send_deck_answers(held, opened);
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.down = None;
            visit.leaving = Some(Leaving {
                host,
                place,
                until: super::clock::now() + WRITING,
                asked: false,
            });
        }
        self.go_on_leaving(window, cx);
        cx.notify();
    }

    /// What stands in the place of the card until then.
    pub(super) fn deck_opening(&self) -> AnyElement {
        div()
            .id("answer-deck-opening")
            .debug_selector(|| "answer-deck-opening".into())
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(color::MUTED))
            .child(words::text("answer-deck-opening"))
            .into_any_element()
    }

    /// The deck only waits to go: it takes no press and no key any more.
    pub(crate) fn deck_is_leaving(&self) -> bool {
        let visit = self.shell.deck.visit.as_ref();
        visit.is_some_and(|visit| visit.leaving.is_some())
    }

    /// Back to the card; `why` says what went wrong.
    pub(super) fn stay_in_deck(&mut self, why: Option<String>, cx: &mut Context<Self>) {
        if why.is_some() {
            // The owner may be writing to the terminal already.
            self.deafen_deck();
        }
        self.shell.deck.deck.covered(super::clock::now());
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.leaving = None;
            visit.hint_until = None;
            visit.hint = why;
        }
        cx.notify();
    }

    /// There is something to do on the way out (`go_on_leaving`).
    pub(super) fn deck_may_leave(&self) -> bool {
        let state = &self.shell.deck;
        let visit = state.visit.as_ref();
        let Some(leaving) = visit.and_then(|visit| visit.leaving.as_ref()) else {
            return false;
        };
        let late = super::clock::now() >= leaving.until;
        late || if leaving.asked {
            self.shows_place(&leaving.host, &leaving.place)
        } else {
            !state.links.writes(&leaving.host)
        }
    }

    /// The next step on the way to the terminal, if it is time for it.
    pub(super) fn go_on_leaving(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.deck_may_leave() {
            return;
        }
        let visit = self.shell.deck.visit.as_mut();
        let Some(leaving) = visit.and_then(|visit| visit.leaving.as_mut()) else {
            return;
        };
        let (host, place) = (leaving.host.clone(), leaving.place.clone());
        if leaving.asked {
            if !self.shows_place(&host, &place) {
                let why = words::text("answer-deck-not-opened");
                return self.stay_in_deck(Some(why), cx);
            }
            let keys = self.end_deck_visit(cx).unwrap_or_default();
            self.return_keys_to_terminal(window, cx);
            self.actions.consumed.extend(keys);
            // An Escape that should have called this off comes too late.
            self.shell.deck.escaped = Some(super::clock::now());
            cx.notify();
            return;
        }
        leaving.asked = true;
        leaving.until = super::clock::now() + SHOWING;
        let shown = match &place {
            Place::Terminal { session, terminal } => {
                self.show_terminal(&host, session, terminal, cx)
            }
            Place::Pane { boot, pane } => self.show_pane(&host, boot, pane),
            Place::Session(_) => Ok(()),
        };
        if let Err(error) = shown {
            let error = error.to_string();
            let why = words::with("answer-deck-not-opened-why", "why", &error);
            return self.stay_in_deck(Some(why), cx);
        }
        // It may be there already.
        self.go_on_leaving(window, cx);
        cx.notify();
    }

    /// `place` of `host` is on the screen and has the focus there.
    fn shows_place(&self, host: &str, place: &Place) -> bool {
        let view = &self.terminal;
        let (address, right) = match place {
            Place::Terminal { session, terminal } => {
                let core = view.core.as_ref();
                let named = core.is_some_and(|core| core.name() == session);
                (terminal, view.core_mode && named)
            }
            Place::Pane { boot, pane } => {
                let boots = crate::board::snapshot(&view.live);
                let same = boots.is_some_and(|snapshot| snapshot.boot_id == *boot);
                (pane, !view.core_mode && same)
            }
            Place::Session(_) => return false,
        };
        let focused = view.live.snapshot.as_ref();
        let focused = focused.and_then(|snapshot| snapshot.focused_pane_id.as_ref());
        right
            && view.live.connected
            && view.navigating.is_none()
            && view.reconnect.target == host
            && focused == Some(address)
    }

    /// A Herdr 1 pane, as a tap on its row in the sidebar does.
    fn show_pane(&mut self, host: &str, boot: &str, pane: &str) -> crate::Result<()> {
        let generation = self
            .terminal_for(host, crate::shell::HerdrKind::Herdr1)
            .map(|view| view.link.generation)
            .ok_or_else(|| crate::Error::Ssh("The host is not connected".into()))?;
        let target = crate::board::Target::Agent(pane.to_owned());
        self.navigate_board(host, target, boot, generation)
    }

    fn show_terminal(
        &mut self,
        host: &str,
        session: &str,
        terminal: &str,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        use crate::shell::HerdrKind;
        let shown = self
            .terminal_for(host, HerdrKind::Herdr2)
            .filter(|view| view.live.connected)
            .and_then(|view| view.core.as_ref())
            .is_some_and(|core| core.name() == session);
        if !shown {
            let focus = Some(terminal.to_owned());
            return self.connect_named_core(host.to_owned(), session.to_owned(), focus, cx);
        }
        // A terminal that ended since is not created again, nor waited for.
        let listed = self.terminal_for(host, HerdrKind::Herdr2);
        let listed = listed.and_then(|view| view.core.as_ref()?.statuses());
        if listed.is_some_and(|all| all.iter().all(|status| status.address != terminal)) {
            return Err(crate::Error::Ssh("the terminal is gone".into()));
        }
        self.select_host_kind(host, HerdrKind::Herdr2);
        self.shell.sidebar.reveal_host(host);
        self.try_core_command(crate::core::Command::FocusAddress(terminal.to_owned()))
    }
}
