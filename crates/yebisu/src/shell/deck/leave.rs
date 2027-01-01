//! From the deck to the terminal of a card.
//!
//! Showing another space of a host ends the connection its answers go over,
//! and a question with a hidden dialog has to be given back first. So the
//! deck stays on the screen, and keeps every key, until the answers for that
//! host are written. Only then does it go, and the keys go to the terminal
//! that was asked for: never to the one that was shown before it.
use super::words;
use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content,
            press::{Press, Pressed},
        },
        model::RELEASE,
        notice::Place,
    },
    shell::style::color,
};
use gpui::{AnyElement, Context, Window, div, prelude::*, rgb};
use std::time::{Duration, Instant};

/// How long it waits for them at most.
const LEAVING: Duration = Duration::from_secs(3);

pub(super) struct Leaving {
    host: String,
    place: Place,
    until: Instant,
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
        let hidden = matches!(&item.content, Content::Question { card, .. }
            if card.dialog_hidden && card.agent != "codex" && card.choice(RELEASE).is_some());
        if hidden {
            let now = Instant::now();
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
                until: Instant::now() + LEAVING,
            });
        }
        if self.deck_may_leave() {
            self.leave_deck(window, cx);
        }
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
    pub(super) fn deck_is_leaving(&self) -> bool {
        let visit = self.shell.deck.visit.as_ref();
        visit.is_some_and(|visit| visit.leaving.is_some())
    }

    /// The answers for the terminal's host are written, or took too long.
    pub(super) fn deck_may_leave(&self) -> bool {
        let state = &self.shell.deck;
        let leaving = state
            .visit
            .as_ref()
            .and_then(|visit| visit.leaving.as_ref());
        leaving.is_some_and(|leaving| {
            !state.links.writes(&leaving.host) || Instant::now() >= leaving.until
        })
    }

    /// Ends the visit and shows the terminal; its keys come last.
    pub(super) fn leave_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let visit = self.shell.deck.visit.as_mut();
        let Some(leaving) = visit.and_then(|visit| visit.leaving.take()) else {
            return;
        };
        let keys = self.end_deck_visit(cx).unwrap_or_default();
        let shown = match &leaving.place {
            Place::Terminal { session, terminal } => {
                self.show_terminal(&leaving.host, session, terminal, cx)
            }
            Place::Pane { boot, pane } => self.show_pane(&leaving.host, boot, pane),
            Place::Session(_) => Ok(()),
        };
        if let Err(error) = shown {
            self.terminal.live.status = error.to_string();
        }
        self.return_keys_to_terminal(window, cx);
        self.actions.consumed.extend(keys);
        cx.notify();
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
        self.select_host_kind(host, HerdrKind::Herdr2);
        self.shell.sidebar.reveal_host(host);
        self.try_core_command(crate::core::Command::FocusAddress(terminal.to_owned()))
    }
}
