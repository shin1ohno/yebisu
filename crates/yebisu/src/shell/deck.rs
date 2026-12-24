//! The answer deck on the screen (docs/answer-deck.md,
//! docs/answer-deck-screen.md): one full-screen card after another for every
//! question that waits on a connected Herdr 2 host.
//!
//! `ask/deck.rs` holds the rules; this holds the hosts it reads, the visit
//! (the open deck) and the ways in and out. While it is open the keys and
//! typed text are its own (`KeyOwner::AnswerDeck`), and no key it takes ever
//! reaches a terminal.
//!
//! Which hosts are read: the questions are documents of a host's `default`
//! core. Where the app is already connected to that core, its connection is
//! borrowed, so the count beside the entry point costs no dial. Where the
//! app shows another space of a connected host, a connection to `default` is
//! made when the deck opens and ended after it closes, once no answer is on
//! its way. A host the app is not connected to is named, never dialed.
mod decision;
mod end;
pub(crate) mod entry;
mod evidence;
mod field;
mod keys;
mod links;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) mod qa;
mod tap;
mod view;
mod words;

use crate::{
    app::Smoke,
    ask::{
        deck::{
            Content, Deck, Key, Standing,
            press::{Answer, Down, Ignored, Press, Pressed},
        },
        journal::{self, Journal},
        model::RELEASE,
        notice, now_ms,
    },
    shell::herdr2_frame::HERDR2_SESSION,
};
use field::{AnswerField, FieldEvent};
use gpui::{
    AppContext as _, Context, Entity, FocusHandle, ListAlignment, ListState, Subscription, Window,
    px,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};
use tap::Tap;

/// How often the terminals' own `blocked` is looked at.
const BLOCKED_POLL: Duration = Duration::from_secs(1);
/// How often the deck is built again although nothing new was read: a
/// waiting terminal becomes a notice, and a held answer's time is over.
const SYNC: Duration = Duration::from_millis(500);
/// How often an open deck draws its ages again.
const AGES: Duration = Duration::from_secs(20);
/// Content drawn beyond the card's edges, so a scroll finds it ready.
const OVERDRAW: f32 = 400.;
/// Unsent words kept for cards that are not on the screen.
const MAX_DRAFTS: usize = 64;

/// The open deck.
pub(crate) struct Visit {
    pub(crate) focus: FocusHandle,
    pub(crate) field: Entity<AnswerField>,
    _events: Subscription,
    opened: Instant,
    /// When the last answer was given.
    last_answer: Option<Instant>,
    /// The card's rows and which card they belong to.
    rows: ListState,
    rows_of: Option<Key>,
    /// The card whose words are in the field.
    field_of: Option<Key>,
    /// The finger or the button that is down, and what it went down on.
    down: Option<(Tap, Option<Down>, Option<Key>)>,
    /// Keys that are down now: they belong to the deck until released.
    keys: BTreeSet<String>,
    /// What the last press did instead of answering.
    hint: Option<String>,
    ignored: Option<Ignored>,
    /// The recommendation's whole reason covers the evidence.
    reading_reason: bool,
    /// Which page of the choices is shown when they do not fit.
    page: usize,
    /// When the ages were last drawn.
    aged: Instant,
}

/// Showing another space of a host ends the connection its answers go over,
/// so the terminal waits for them, though not for long.
struct Opening {
    host: String,
    session: String,
    terminal: String,
    until: Instant,
}

const OPENING: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(crate) struct AnswerDeckState {
    pub(crate) deck: Deck,
    links: links::Links,
    pub(crate) visit: Option<Visit>,
    /// Words typed for a card and not sent, or sent and not taken.
    drafts: BTreeMap<Key, String>,
    journal: Option<Journal>,
    /// Held answers were given by a key.
    by_key: BTreeSet<String>,
    /// The terminal to show once the answers for its host are written.
    opening: Option<Opening>,
    blocked_at: Option<Instant>,
    synced_at: Option<Instant>,
    #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
    pub(crate) qa: qa::Watch,
}

impl std::fmt::Debug for AnswerDeckState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnswerDeckState")
            .field("waiting", &self.deck.waiting())
            .field("open", &self.visit.is_some())
            .finish_non_exhaustive()
    }
}

/// Where the record of answers is kept; none in host tests.
fn journal_root() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "ios")]
    {
        crate::p15_settings_view::settings_root()
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

impl Smoke {
    pub(crate) fn answer_deck_open(&self) -> bool {
        self.shell.deck.visit.is_some()
    }

    /// What waits for the owner on every host that is read.
    pub(crate) fn answer_deck_waiting(&self) -> usize {
        self.shell.deck.deck.waiting()
    }

    /// Opens the deck over the app. Another sheet open, or the app off the
    /// screen, opens nothing.
    pub(crate) fn open_answer_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input_modal() || self.new_space_open() || self.terminal.reconnect.suspended {
            return;
        }
        self.retire_palette_in_window(cx);
        self.shell.sidebar.long_press = None;
        self.shell.frame.overflow_open = false;
        let field = cx.new(AnswerField::new);
        let events = cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            FieldEvent::Submit => this.deck_key_press(Press::Text, window, cx),
            FieldEvent::Leave => this.close_deck_field(window, cx),
        });
        let now = Instant::now();
        self.shell.deck.visit = Some(Visit {
            focus: cx.focus_handle(),
            field,
            _events: events,
            opened: now,
            last_answer: None,
            rows: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            rows_of: None,
            field_of: None,
            down: None,
            keys: BTreeSet::new(),
            hint: None,
            ignored: None,
            reading_reason: false,
            page: 0,
            aged: now,
        });
        self.shell.deck.deck.open();
        let waiting = self.shell.deck.deck.waiting();
        self.deck_journal()
            .record(journal::opened(waiting, now_ms()));
        self.take_terminal_input();
        self.focus_deck(window, cx);
        window.notify_text_input_changed(&self.terminal_focus);
        self.poll_answer_deck(cx);
        cx.notify();
    }

    /// Closes the deck; the terminal gets its keys back. What was held is
    /// sent now, and answers on their way go on being followed.
    pub(crate) fn close_answer_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.keep_deck_draft(cx);
        let Some(visit) = self.shell.deck.visit.take() else {
            return;
        };
        let state = &mut self.shell.deck;
        state.links.take_readings(&mut state.deck);
        self.sync_deck(Instant::now(), cx);
        let deck = &mut self.shell.deck.deck;
        let held = deck.close(Instant::now());
        self.send_deck_answers(held);
        let deck = &self.shell.deck.deck;
        let line = journal::closed(
            visit.last_answer.unwrap_or(visit.opened) - visit.opened,
            deck.record().tally,
            deck.waiting(),
            now_ms(),
        );
        self.deck_journal().record(line);
        self.return_keys_to_terminal(window, cx);
        // A key that is still down was the deck's: its repeats are too.
        self.actions.consumed.extend(visit.keys);
        cx.notify();
    }

    /// The app leaves the screen: a press is over. When its links do not
    /// outlive that (`links_held`), nothing can be sent any more, and what is
    /// held comes back unanswered.
    pub(crate) fn deck_lifecycle(&mut self, phase: gpui::AppLifecyclePhase, links_held: bool) {
        use gpui::AppLifecyclePhase as Phase;
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.down = None;
        }
        if !matches!(phase, Phase::Background | Phase::Disconnected) {
            return;
        }
        if links_held {
            let held = self.shell.deck.deck.release_held();
            self.send_deck_answers(held);
        } else {
            self.shell.deck.deck.drop_held();
        }
    }

    /// The keys go to the card, not to the text field.
    fn focus_deck(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(visit) = &self.shell.deck.visit {
            visit.focus.focus(window, cx);
            window.dismiss_virtual_keyboard();
            cx.notify();
        }
    }

    /// Opens the text field for what the card takes words for.
    fn open_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let deck = &mut self.shell.deck.deck;
        let live = deck
            .front()
            .is_some_and(|front| front.standing == Standing::Live);
        let Some(target) = deck.reply_target().filter(|_| live) else {
            return;
        };
        deck.write_for(Some(target));
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        visit.reading_reason = false;
        visit.field.read(cx).focus_handle().focus(window, cx);
        window.request_virtual_keyboard();
        cx.notify();
    }

    /// Back to the choices; the words stay with the card.
    fn close_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.deck.deck.write_for(None);
        self.focus_deck(window, cx);
    }

    /// Keeps the words of the card that leaves the screen, and brings those
    /// of the one that is there now.
    fn sync_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = self.shell.deck.deck.current().map(|item| item.key.clone());
        let same = |visit: &Visit| visit.field_of == now;
        if self.shell.deck.visit.as_ref().is_none_or(same) {
            return;
        }
        self.keep_deck_draft(cx);
        let words = now
            .as_ref()
            .and_then(|key| self.shell.deck.drafts.get(key))
            .cloned()
            .unwrap_or_default();
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        visit.field_of = now;
        visit.reading_reason = false;
        visit.page = 0;
        visit.field.update(cx, |field, cx| field.set(words, cx));
        if !visit.focus.is_focused(window) {
            self.focus_deck(window, cx);
        }
    }

    fn keep_deck_draft(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.deck;
        let Some(visit) = &state.visit else {
            return;
        };
        let words = visit.field.read(cx).text().to_owned();
        let Some(key) = visit.field_of.clone() else {
            return;
        };
        if words.trim().is_empty() {
            state.drafts.remove(&key);
        } else {
            if state.drafts.len() >= MAX_DRAFTS {
                state.drafts.pop_first();
            }
            state.drafts.insert(key, words);
        }
    }

    fn deck_journal(&mut self) -> &Journal {
        self.shell
            .deck
            .journal
            .get_or_insert_with(|| Journal::start(journal_root()))
    }

    /// Every 33 ms, after the terminal's own polls: memory reads only.
    pub(crate) fn poll_answer_deck(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(loaded) = self.deck_journal().take_loaded() {
            let journal = self.deck_journal().clone();
            let state = &mut self.shell.deck;
            let record = state.deck.record_mut();
            record.earlier(loaded.own, loaded.repeats);
            state.links.begin(journal, loaded.unfinished);
        }
        let aged = self.shell.deck.visit.as_mut().is_some_and(|visit| {
            let old = now.saturating_duration_since(visit.aged) >= AGES;
            if old {
                visit.aged = now;
            }
            old
        });
        if self.shell.deck.deck.expire(now) || aged {
            cx.notify();
        }
        self.open_waiting_terminal(cx);
        self.sync_deck_links(now);
        let mut news = self
            .shell
            .deck
            .links
            .take_readings(&mut self.shell.deck.deck);
        if self
            .shell
            .deck
            .blocked_at
            .is_none_or(|at| now.saturating_duration_since(at) >= BLOCKED_POLL)
        {
            self.shell.deck.blocked_at = Some(now);
            self.read_blocked_terminals();
            news = true;
        }
        let state = &mut self.shell.deck;
        news |= state
            .synced_at
            .is_none_or(|at| now.saturating_duration_since(at) >= SYNC);
        if !news {
            return;
        }
        state.synced_at = Some(now);
        self.sync_deck(now, cx);
        // Only now: the last reading may have changed a held question.
        let due = self.shell.deck.deck.due(now);
        if !due.is_empty() {
            self.send_deck_answers(due);
            cx.notify();
        }
    }

    /// Builds the cards again and records the answers that ended.
    fn sync_deck(&mut self, now: Instant, cx: &mut Context<Self>) {
        let state = &mut self.shell.deck;
        let before = state.deck.shown();
        let ended = state.deck.sync(now, now_ms());
        for news in &ended {
            let entry = &news.entry;
            let confirmed = entry.confirmed.as_deref();
            let line = journal::outcome(&entry.answer_id, entry.state, confirmed, now_ms());
            if entry.state.settled() {
                state.links.done(&news.host, entry.ticket);
            }
            if let Some(journal) = &state.journal {
                journal.record(line);
            }
        }
        if before != state.deck.shown() || !ended.is_empty() {
            cx.notify();
        }
    }

    /// The terminals that report `blocked` in the sessions the app shows.
    fn read_blocked_terminals(&mut self) {
        let mut blocked = BTreeMap::<String, Vec<_>>::new();
        if self.shell.deck.links.enabled {
            for view in self.board.terminals(&self.terminal) {
                let Some(core) = view.core.as_ref().filter(|_| view.live.connected) else {
                    continue;
                };
                let statuses = core.statuses().unwrap_or_default();
                let found =
                    notice::from_statuses(core.name(), &statuses, &core.pids(), &core.views());
                blocked
                    .entry(view.reconnect.target.clone())
                    .or_default()
                    .extend(found);
            }
        }
        for host in self.shell.deck.links.hosts() {
            blocked.entry(host).or_default();
        }
        for (host, blocked) in blocked {
            self.shell.deck.deck.blocked(&host, blocked);
        }
    }

    /// `press` from a key: down and up are one moment.
    fn deck_key_press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.note_deck_down("key", &qa::press(&press));
        match self.shell.deck.deck.down(press, Instant::now()) {
            Ok(down) => self.release_deck_press(&down, true, window, cx),
            Err(ignored) => self.ignore_deck_press(ignored, cx),
        }
    }

    fn ignore_deck_press(&mut self, ignored: Ignored, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = words::ignored(ignored);
            visit.ignored = Some(ignored);
            cx.notify();
        }
    }

    /// The press `down` is released where it went down.
    fn release_deck_press(
        &mut self,
        down: &Down,
        key: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        let field = visit.field.clone();
        // Text an IME still holds is not text yet, and no press sends it.
        if field.read(cx).composing() {
            return;
        }
        visit.hint = None;
        visit.ignored = None;
        let now = Instant::now();
        let text = field.read(cx).text().to_owned();
        let pressed = self.shell.deck.deck.up(down, &text, now);
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        let watch = &self.shell.deck.qa;
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        watch.result(&down.press, down.question(), &pressed);
        match pressed {
            Pressed::Ignored(ignored) => self.ignore_deck_press(ignored, cx),
            Pressed::Armed(_) => {}
            Pressed::Picked => {
                if !text.is_empty() && self.shell.deck.deck.draft().typing.is_none() {
                    field.update(cx, |field, cx| field.set(String::new(), cx));
                    self.focus_deck(window, cx);
                }
            }
            Pressed::Write(_) => self.open_deck_field(window, cx),
            Pressed::Answered => {
                if let Some(visit) = &mut self.shell.deck.visit {
                    visit.last_answer = Some(now);
                }
                if key {
                    self.shell.deck.by_key.insert(down.question().to_owned());
                }
                // The next card has the keys, not the field.
                self.focus_deck(window, cx);
            }
        }
        cx.notify();
    }

    /// Puts answers into their hosts' ledgers; what becomes of them is read
    /// from the slots.
    fn send_deck_answers(&mut self, answers: Vec<Answer>) {
        for answer in answers {
            let state = &mut self.shell.deck;
            let key = state.by_key.remove(&answer.drawn.id);
            match state.links.send(&answer) {
                Ok(ticket) => state.deck.queued(ticket, &answer),
                Err(reason) => state.deck.not_sent(&answer, reason),
            }
            let into = state
                .visit
                .as_ref()
                .map_or(Duration::ZERO, |visit| visit.opened.elapsed());
            let line = journal::card(&answer, key, into, now_ms());
            self.deck_journal().record(line);
        }
    }

    pub(crate) fn undo_deck_answer(&mut self, cx: &mut Context<Self>) {
        self.keep_deck_draft(cx);
        if self.shell.deck.deck.undo() {
            self.deck_journal().record(journal::undone(now_ms()));
            cx.notify();
        }
    }

    pub(crate) fn step_deck(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.shell.deck.deck.step(forward, Instant::now());
        self.clear_deck_hint(cx);
    }

    /// Goes on from a card that takes no answer any more, or from the end.
    pub(crate) fn next_deck_card(&mut self, cx: &mut Context<Self>) {
        self.shell.deck.deck.next(Instant::now());
        self.clear_deck_hint(cx);
    }

    pub(crate) fn dismiss_deck_card(&mut self, cx: &mut Context<Self>) {
        self.shell.deck.deck.dismiss(Instant::now());
        self.clear_deck_hint(cx);
    }

    fn clear_deck_hint(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = None;
            visit.ignored = None;
        }
        cx.notify();
    }

    /// Asks for the unconfirmed answer on the screen back.
    pub(crate) fn take_back_deck_answer(&mut self, cx: &mut Context<Self>) {
        if let Some(Key::Undelivered { host, ticket }) =
            self.shell.deck.deck.current().map(|item| &item.key)
        {
            self.shell.deck.links.take_back(host, *ticket);
            cx.notify();
        }
    }

    /// Closes the deck and shows the terminal the current card is about. The
    /// card stays: the deck opens again where it was. Where the agent hides
    /// its dialog, the question is given back to the terminal first.
    pub(crate) fn open_deck_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.shell.deck.deck.current() else {
            return;
        };
        let host = item.host().to_owned();
        let Some((session, terminal)) = item.terminal() else {
            return;
        };
        let (session, terminal) = (session.to_owned(), terminal.to_owned());
        let hidden = matches!(&item.content, Content::Question { card, .. }
            if card.dialog_hidden && card.agent != "codex" && card.choice(RELEASE).is_some());
        if hidden {
            let now = Instant::now();
            let deck = &mut self.shell.deck.deck;
            let released = deck
                .down(Press::Choice(RELEASE.into()), now)
                .map(|down| deck.up(&down, "", now));
            if released != Ok(Pressed::Answered) {
                return;
            }
        }
        self.close_answer_deck(window, cx);
        self.shell.deck.opening = Some(Opening {
            host,
            session,
            terminal,
            until: Instant::now() + OPENING,
        });
        self.open_waiting_terminal(cx);
    }

    fn open_waiting_terminal(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.deck;
        let links = &state.links;
        let ready =
            |opening: &mut Opening| !links.writes(&opening.host) || Instant::now() >= opening.until;
        let Some(opening) = state.opening.take_if(ready) else {
            return;
        };
        let Opening {
            host,
            session,
            terminal,
            ..
        } = opening;
        if let Err(error) = self.show_terminal(&host, &session, &terminal, cx) {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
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

    /// The host's `default` session is the one the app shows.
    pub(super) fn shows_default(view: &crate::terminal_view::TerminalView) -> bool {
        view.live.connected
            && view
                .core
                .as_ref()
                .is_some_and(|core| core.name() == HERDR2_SESSION)
    }
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
