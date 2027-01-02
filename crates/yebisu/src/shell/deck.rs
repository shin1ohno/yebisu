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
pub(crate) mod clock;
mod coverage;
mod decision;
mod end;
pub(crate) mod entry;
mod evidence;
mod field;
mod keys;
mod leave;
mod links;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
pub(crate) mod qa;
mod sequence;
mod sight;
mod suggestion;
mod tap;
mod unread;
mod view;
mod watch;
mod words;

use crate::{
    app::Smoke,
    ask::{
        deck::{
            Deck, Ending, Key, Sight, Standing, Target,
            press::{Answer, Down, Ignored, Press, Pressed},
        },
        journal::{self, Journal},
        model::Why,
        notice, now_ms,
    },
    shell::{footer::keys::KeyOwner, herdr2_frame::HERDR2_SESSION},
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
use tap::{Aside, Tap};

/// How often the terminals' own `blocked` is looked at.
const BLOCKED_POLL: Duration = Duration::from_secs(1);
/// How often the deck is built again although nothing new was read: a
/// waiting terminal becomes a notice, and a held answer's time is over.
const SYNC: Duration = Duration::from_millis(500);
/// How long the deck says that a press came too soon.
const TOO_SOON: Duration = Duration::from_millis(1200);
/// How often an open deck draws its ages again.
const AGES: Duration = Duration::from_secs(20);
/// Content drawn beyond the card's edges, so a scroll finds it ready.
const OVERDRAW: f32 = 400.;

/// The open deck.
pub(crate) struct Visit {
    pub(crate) focus: FocusHandle,
    pub(crate) field: Entity<AnswerField>,
    _events: Subscription,
    opened: Instant,
    /// When the last answer was given.
    last_answer: Option<Instant>,
    /// The rows in the pane, and which card they belong to: its own ones, or
    /// those of a second step that is spelled out.
    rows: ListState,
    rows_of: Option<(Key, bool)>,
    /// The question of a set the rows were last shown for.
    ask_of: Option<usize>,
    /// Where the card's rows were before a second step took their place.
    card_top: Option<gpui::ListOffset>,
    /// What the words in the field are for, while it is open.
    field_of: Option<(Key, Target)>,
    /// The card that was drawn last.
    card: Option<Key>,
    /// What the parts of this frame noted so far.
    sight: Sight,
    /// Keys do nothing until one comes after this (`keys.rs`).
    deaf_until: Option<Instant>,
    /// When a digit came too soon: until there was a pause none counts.
    hasty: Option<Instant>,
    /// When a card was answered with anything but Return, and when one was
    /// with anything, or a press came too soon behind that (`unread.rs`).
    by_hand: Option<Instant>,
    unread: Option<Instant>,
    /// The deck goes once the answers for this terminal's host are written.
    leaving: Option<leave::Leaving>,
    /// The finger or the button that is down, and what it went down on.
    down: Option<(Tap, Option<Down>, Option<u64>)>,
    /// Keys that are down now: they belong to the deck until released.
    keys: BTreeSet<String>,
    /// What the last press did instead of answering, and until when that is
    /// worth saying; without a time until the next press.
    hint: Option<String>,
    hint_until: Option<Instant>,
    ignored: Option<Ignored>,
    /// What stands in the place of the evidence.
    aside: Option<Aside>,
    /// When the ages were last drawn.
    aged: Instant,
}

#[derive(Default)]
pub(crate) struct AnswerDeckState {
    pub(crate) deck: Deck,
    links: links::Links,
    pub(crate) visit: Option<Visit>,
    journal: Option<Journal>,
    /// Held answers were given by a key.
    by_key: BTreeSet<String>,
    /// When the helper's `watch` was last started, by host.
    watch: watch::Starts,
    blocked_at: Option<Instant>,
    /// Spaces the last discovery of a host could not read.
    unread: BTreeMap<String, usize>,
    pub(crate) sequence: sequence::Sequence,
    /// When Escape closed the deck, or was pressed again right after that.
    escaped: Option<Instant>,
    /// The app is not active. Its window can go on being drawn, under a
    /// sheet of the system's.
    away: bool,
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
        #[cfg(target_abi = "sim")]
        if qa::enabled() {
            return qa::journal_root();
        }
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
        let now = clock::now();
        self.shell.deck.visit = Some(Visit {
            focus: cx.focus_handle(),
            field,
            _events: events,
            opened: now,
            last_answer: None,
            rows: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            rows_of: None,
            card_top: None,
            ask_of: None,
            field_of: None,
            card: None,
            sight: Sight::default(),
            deaf_until: None,
            hasty: None,
            by_hand: None,
            unread: None,
            leaving: None,
            down: None,
            keys: BTreeSet::new(),
            hint: None,
            hint_until: None,
            ignored: None,
            aside: None,
            aged: now,
        });
        self.shell.deck.deck.open();
        self.shell.deck.links.hurry();
        self.shell.deck.sequence.opened();
        self.shell.deck.escaped = None;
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
        if let Some(keys) = self.end_deck_visit(cx) {
            self.return_keys_to_terminal(window, cx);
            // A key that is still down was the deck's: its repeats are too.
            self.actions.consumed.extend(keys);
        }
    }

    /// Ends the visit and returns the keys that are still down. The keys
    /// have no owner until the caller gives them to one.
    fn end_deck_visit(&mut self, cx: &mut Context<Self>) -> Option<BTreeSet<String>> {
        self.take_deck_words(cx);
        let visit = self.shell.deck.visit.take()?;
        let state = &mut self.shell.deck;
        state.sequence.muffle(visit.down.is_some(), clock::now());
        state.links.take_readings(&mut state.deck);
        self.sync_deck(clock::now(), cx);
        let deck = &mut self.shell.deck.deck;
        let held = deck.close(clock::now());
        self.send_deck_answers(held, Some(visit.opened));
        let deck = &self.shell.deck.deck;
        let line = journal::closed(
            visit.last_answer.unwrap_or(visit.opened) - visit.opened,
            deck.tally(),
            deck.waiting(),
            now_ms(),
        );
        self.deck_journal().record(line);
        cx.notify();
        Some(visit.keys)
    }

    /// The app leaves the screen: a press is over. When its links do not
    /// outlive that (`links_held`), nothing can be sent any more, and what is
    /// held comes back unanswered.
    pub(crate) fn deck_lifecycle(
        &mut self,
        phase: gpui::AppLifecyclePhase,
        links_held: bool,
        cx: &mut Context<Self>,
    ) {
        use gpui::AppLifecyclePhase as Phase;
        // Before anything that can put another card on the screen.
        self.take_deck_words(cx);
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.down = None;
        }
        self.shell.deck.away = phase != Phase::Active;
        cx.notify();
        if self.shell.deck.away {
            // What is on the screen then is not the deck.
            self.shell.deck.deck.covered(clock::now());
        }
        if !matches!(phase, Phase::Background | Phase::Disconnected) {
            return;
        }
        if links_held {
            let held = self.shell.deck.deck.release_held();
            let opened = self.shell.deck.visit.as_ref().map(|visit| visit.opened);
            self.send_deck_answers(held, opened);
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

    /// Opens the text field for what the card takes words for; false, and
    /// why, when it takes none.
    fn open_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let deck = &mut self.shell.deck.deck;
        let live = deck
            .front()
            .is_some_and(|front| front.standing == Standing::Live);
        let target = deck.reply_target();
        let why = match &target {
            _ if !live => "answer-deck-no-reply-now",
            None => "answer-deck-no-reply",
            Some(_) => {
                deck.write_for(target);
                self.clear_deck_hint(cx);
                self.sync_deck_field(window, cx);
                return true;
            }
        };
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = Some(words::text(why));
            visit.hint_until = None;
        }
        cx.notify();
        false
    }

    /// Back to the choices; the words stay with the question.
    fn close_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(visit) = &self.shell.deck.visit {
            // What an IME still holds is text from here on: no handler is
            // left that could take it from the closed field.
            let field = visit.field.clone();
            field.update(cx, |field, cx| field.end_composing(window, cx));
        }
        self.take_deck_words(cx);
        self.shell.deck.deck.write_for(None);
        self.sync_deck_field(window, cx);
    }

    /// The deck's words are those in the field from now on. Before anything
    /// that looks at them or leaves the card.
    fn take_deck_words(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &self.shell.deck.visit
            && visit.field_of.is_some()
        {
            let words = visit.field.read(cx).text().to_owned();
            self.shell.deck.deck.type_words(&words);
        }
    }

    /// An IME composes in the open field: its keys are not the deck's, and
    /// half a word is no answer.
    fn deck_composes(&self, cx: &Context<Self>) -> bool {
        let typing = self.shell.deck.deck.draft().typing.is_some();
        let visit = self.shell.deck.visit.as_ref().filter(|_| typing);
        visit.is_some_and(|visit| visit.field.read(cx).composing())
    }

    /// The field holds the words of what it is open for, and it has the keys
    /// exactly while it is open: a field that is drawn and does not would
    /// turn what is typed into presses.
    fn sync_deck_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = self.key_owner() == KeyOwner::AnswerDeck;
        let deck = &self.shell.deck.deck;
        let front = deck.current().map(|item| item.key.clone());
        let typing = deck.typing();
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        if visit.card != front {
            visit.card = front;
            visit.aside = None;
        }
        let (at, words) = match typing {
            Some((key, target, words)) => (Some((key, target)), words),
            None => (None, String::new()),
        };
        let open = at.is_some();
        if visit.field_of != at {
            visit.field_of = at;
            visit.aside = None;
            visit.field.update(cx, |field, cx| field.set(words, cx));
        }
        if !owner {
            return;
        }
        let field = visit.field.read(cx).focus_handle();
        if open && !field.is_focused(window) {
            field.focus(window, cx);
            window.request_virtual_keyboard();
            cx.notify();
        } else if !open && !visit.focus.is_focused(window) {
            self.focus_deck(window, cx);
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
        let now = clock::now();
        if let Some(loaded) = self.deck_journal().take_loaded() {
            let journal = self.deck_journal().clone();
            let state = &mut self.shell.deck;
            let record = state.deck.record_mut();
            record.earlier(loaded.own, loaded.repeats);
            for untold in loaded.untold {
                let ending = if untold.unseen {
                    Ending::Unseen
                } else {
                    Ending::Superseded(Why::Unsaid)
                };
                record.untold(&untold.host, untold.answer_id, ending);
            }
            state.links.begin(journal, loaded.unfinished);
        }
        let aged = self.shell.deck.visit.as_mut().is_some_and(|visit| {
            let old = now.saturating_duration_since(visit.aged) >= AGES;
            if old {
                visit.aged = now;
            }
            old
        });
        let over = self.shell.deck.visit.as_mut().is_some_and(|visit| {
            let over = visit.hint_until.is_some_and(|until| now >= until);
            if over {
                visit.hint = None;
                visit.hint_until = None;
            }
            over
        });
        if self.shell.deck.deck.expire(now) || aged || over {
            cx.notify();
        }
        if self.deck_may_leave() {
            // `render_answer_deck` has the window that it takes.
            cx.notify();
        }
        self.sync_deck_links(now);
        self.shell.deck.links.tick();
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
        let kept = self.kept_by_undo();
        let due = self
            .shell
            .deck
            .deck
            .due(now.checked_sub(kept).unwrap_or(now));
        if !due.is_empty() {
            if kept > Duration::ZERO && self.shell.deck.deck.last_held().is_none() {
                self.undo_came_too_late(cx);
            }
            let opened = self.shell.deck.visit.as_ref().map(|visit| visit.opened);
            self.send_deck_answers(due, opened);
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
            let id = &entry.answer_id;
            let line = journal::outcome(id, entry.state, confirmed, news.noted, now_ms());
            if entry.state.settled() {
                state.links.done(&news.host, entry.ticket);
            }
            if let Some(journal) = &state.journal {
                journal.record(line);
            }
        }
        let mark = || {
            crate::ask::random_id()
                .inspect_err(|error| tracing::warn!(%error, "note"))
                .ok()
        };
        for (host, id) in state.deck.record_mut().unrecorded(mark) {
            if let Some(journal) = &state.journal {
                journal.record(journal::unsent(&id, &host, now_ms()));
            }
        }
        if before != state.deck.shown() || !ended.is_empty() {
            cx.notify();
        }
    }

    /// The agents that wait in the sessions the app shows, and what the last
    /// discovery of each host said.
    fn read_blocked_terminals(&mut self) {
        let mut found = BTreeMap::<String, (Vec<_>, BTreeSet<_>, Option<_>)>::new();
        let mut hidden = BTreeMap::new();
        if self.shell.deck.links.enabled {
            for view in self.board.terminals(&self.terminal) {
                if !view.live.connected || view.reconnect.target.is_empty() {
                    continue;
                }
                let host = found.entry(view.reconnect.target.clone()).or_default();
                let Some(core) = &view.core else {
                    host.0.extend(blocked_panes(&view.live));
                    continue;
                };
                host.0.extend(core.blocked());
                host.1.insert(core.name().to_owned());
                host.2 = host.2.take().or_else(|| core.agents());
            }
        }
        // A host whose sessions ended says nothing any more.
        for host in self.shell.deck.deck.hosts() {
            found.entry(host).or_default();
        }
        let mut unread = BTreeMap::new();
        for (host, (blocked, mut sessions, agents)) in found {
            if self.shell.deck.links.lists_default(&host) {
                sessions.insert(HERDR2_SESSION.to_owned());
            }
            if let Some(core) = self
                .terminal_for(&host, crate::shell::HerdrKind::Herdr2)
                .filter(|view| view.live.connected)
                .and_then(|view| view.core.as_ref())
            {
                let places = core.blocked_elsewhere(&sessions).into_iter();
                let places =
                    places.map(|(session, address)| notice::Place::terminal(&session, &address));
                hidden.insert(host.clone(), places.collect::<Vec<_>>());
                unread.insert(host.clone(), core.unread_spaces(&sessions));
            }
            let state = &mut self.shell.deck;
            state.watch.see(&host, agents.as_deref(), clock::now());
            let places = hidden.remove(&host).unwrap_or_default();
            state.deck.elsewhere_blocked(&host, places);
            state.deck.blocked(&host, blocked, sessions);
            state.deck.agents(&host, agents);
            state
                .unread
                .insert(host.clone(), unread.remove(&host).unwrap_or_default());
        }
    }

    /// `press` from a key: down and up are one moment.
    fn deck_key_press(&mut self, press: Press, window: &mut Window, cx: &mut Context<Self>) {
        self.take_deck_words(cx);
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.note_deck_down("key", &qa::press(&press));
        match self.shell.deck.deck.down(press, clock::now()) {
            Ok(down) => self.release_deck_press(&down, true, window, cx),
            Err(ignored) => self.ignore_deck_press(ignored, cx),
        }
    }

    fn ignore_deck_press(&mut self, ignored: Ignored, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = words::ignored(ignored);
            // By then the press counts.
            let brief = matches!(ignored, Ignored::TooSoon | Ignored::Stale);
            visit.hint_until = brief.then(|| clock::now() + TOO_SOON);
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
        visit.hint = None;
        visit.hint_until = None;
        visit.ignored = None;
        // Text an IME still holds is not text yet, and no press sends it.
        if self.deck_composes(cx) {
            if let Some(visit) = &mut self.shell.deck.visit {
                visit.hint = Some(words::text("answer-deck-composing"));
            }
            cx.notify();
            return;
        }
        self.take_deck_words(cx);
        let now = clock::now();
        let pressed = self.shell.deck.deck.up(down, now);
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        let watch = &self.shell.deck.qa;
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        watch.result(&down.press, down.question(), &pressed);
        match pressed {
            Pressed::Ignored(ignored) => self.ignore_deck_press(ignored, cx),
            Pressed::Armed(_) | Pressed::Picked | Pressed::Write(_) => {}
            Pressed::Answered => {
                if let Some(visit) = &mut self.shell.deck.visit {
                    visit.last_answer = Some(now);
                }
                let by_return = key && matches!(down.press, Press::Suggested | Press::Text);
                self.shell.deck.note_answer(by_return, now);
                if key {
                    self.shell.deck.by_key.insert(down.question().to_owned());
                }
            }
        }
        // The next card has the keys, or the field that was just opened.
        self.sync_deck_field(window, cx);
        cx.notify();
    }

    /// Puts answers into their hosts' ledgers; what becomes of them is read
    /// from the slots.
    /// `opened` is when the visit they were given in began.
    fn send_deck_answers(&mut self, answers: Vec<Answer>, opened: Option<Instant>) {
        for answer in answers {
            let state = &mut self.shell.deck;
            let key = state.by_key.remove(&answer.drawn.id);
            match state.links.send(&answer) {
                Ok(ticket) => state.deck.queued(ticket, &answer),
                Err(reason) => state.deck.not_sent(&answer, reason),
            }
            let into = opened.map_or(Duration::ZERO, |opened| {
                answer.pressed.saturating_duration_since(opened)
            });
            let line = journal::card(&answer, key, into, now_ms());
            self.deck_journal().record(line);
        }
    }

    pub(crate) fn undo_deck_answer(&mut self, cx: &mut Context<Self>) {
        self.take_deck_words(cx);
        if self.shell.deck.deck.undo() {
            self.shell.deck.forget_answer();
            self.deck_journal().record(journal::undone(now_ms()));
            cx.notify();
        } else {
            self.undo_came_too_late(cx);
        }
    }

    pub(crate) fn step_deck(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.take_deck_words(cx);
        self.shell.deck.deck.step(forward, clock::now());
        self.clear_deck_hint(cx);
    }

    /// Goes on from a card that takes no answer any more, or from the end.
    pub(crate) fn next_deck_card(&mut self, cx: &mut Context<Self>) {
        self.take_deck_words(cx);
        self.shell.deck.deck.next(clock::now());
        self.clear_deck_hint(cx);
    }

    pub(crate) fn dismiss_deck_card(&mut self, cx: &mut Context<Self>) {
        self.take_deck_words(cx);
        self.shell.deck.deck.dismiss(clock::now());
        self.clear_deck_hint(cx);
    }

    pub(super) fn clear_deck_hint(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = None;
            visit.hint_until = None;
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

    /// The host's `default` session is the one the app shows.
    pub(super) fn shows_default(view: &crate::terminal_view::TerminalView) -> bool {
        view.live.connected
            && view
                .core
                .as_ref()
                .is_some_and(|core| core.name() == HERDR2_SESSION)
    }
}

/// The Herdr 1 agents that wait, from the snapshot the app holds.
fn blocked_panes(live: &crate::live::Live) -> Vec<notice::Blocked> {
    let Some(snapshot) = crate::board::snapshot(live) else {
        return Vec::new();
    };
    let rows = crate::board::rows(live).into_iter();
    rows.filter(|row| row.status == sheprd_client::protocol::AgentStatus::Blocked)
        .filter_map(|row| match &row.target {
            crate::board::Target::Agent(pane) => {
                Some(notice::from_pane(&snapshot.boot_id, pane, &row.label))
            }
            _ => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "deck_tests.rs"]
mod tests;
