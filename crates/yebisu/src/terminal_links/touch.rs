//! Touch and hold a link to open it (owner decision 2026-12-01, option B).
//!
//! A finger carries no Command, so its tap cannot open a link the way a
//! Command click does (`open.rs`). Instead a long press on a link, outside an
//! active selection, shows a small card (`menu.rs`) that names the exact
//! destination and offers Open in Browser, Copy/Paste… and Cancel. Holding,
//! releasing, an answer from Herdr or a return to the app never opens: only a
//! fresh tap on Open, after the press ended and the destination is proven,
//! opens it, once.
//!
//! The card's ticket records the context it was shown in, read without
//! changing anything from the same coherent frame the press read. Every
//! callback (Open, Copy/Paste…, Herdr's answer) and every draw compares the
//! context of now with it, field by field, and any difference but one revokes
//! the card: a stale button or answer can never open a target the screen no
//! longer shows. The one is the pane's other content, which may change and
//! move the link while the card is read (`stay.rs`). A link in a mod's text
//! gets the same card, tied to the mod's publication instead
//! (`shell/mod_links.rs`).
use super::{
    Link, Refusal, Target, pane_hyperlink_at,
    resolve::{Purpose, Resolved},
};
use crate::{
    app::Smoke,
    mod_view::LinkAt,
    shell::mod_links::{ModLink, ModSurface},
    terminal::in_rect,
    terminal_input::Destination,
};
use gpui::{Context, Pixels, Point, Window};
use sheprd_client::protocol::{PaneSurfaceFrame, SurfaceRect};

/// What a card says once the screen changed under it.
pub(crate) const CHANGED: &str = "The screen changed; touch and hold the link again";

/// The touch-and-hold state of the terminal: at most one card.
#[derive(Debug, Default)]
pub(crate) struct UrlActions {
    /// The last token given out; tokens only grow, so none is reused.
    last_token: u64,
    pub(crate) card: Option<Card>,
    /// A tap outside the card dismissed it: its matching release is
    /// consumed too, so neither half reaches selection or the terminal.
    pub(crate) swallow_up: bool,
    /// A press still to be asked about (`resolve.rs`).
    pub(super) ask: Option<super::resolve::Ask>,
    /// Addresses the card opened, and actions refused as stale: receipts
    /// for QA and tests (`qa.state` carries them as `url_card`).
    pub(crate) opened: u64,
    pub(crate) stale: u64,
}

/// One shown card and the ticket that guards its actions.
#[derive(Debug, Clone)]
pub(crate) struct Card {
    pub(crate) token: u64,
    /// The finger that pressed is still down: nothing is confirmable yet.
    pub(crate) held: bool,
    pub(crate) proof: Proof,
    /// What an explicit hyperlink is drawn as, when its destination differs
    /// from what the pane shows; the card names both.
    pub(crate) label: Option<String>,
    /// An explicit hyperlink's destination, literal, even when refused, or
    /// the whole text of a refused link the pane shows: a path is named even
    /// where its end is only a guess, which `path` never holds.
    pub(crate) destination: Option<String>,
    /// The path a refused file link names on the pane's host (`copy.rs`).
    pub(crate) path: Option<String>,
    /// Another machine than the pane's host that a file link names.
    pub(crate) machine: Option<String>,
    pub(crate) context: ReadFrom,
}

/// What the card's link was read from.
#[derive(Debug, Clone)]
pub(crate) enum ReadFrom {
    Pane(Box<CardContext>),
    Mod(ModLink),
}

/// Whether the card's destination is proven.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Proof {
    /// The exact `http` or `https` address, as the existing validator
    /// accepted it.
    Proven(String),
    /// Herdr 1 is asked where an address at a row edge ends (`resolve.rs`,
    /// `Purpose::CardPreview`).
    Resolving,
    /// A live terminal of this host (`terminal.rs`).
    Terminal(String),
    Refused(Refusal),
}

/// The card's phase, from the ticket (plan 3: Holding, Released, Resolving,
/// Ready, Refused). Released is the moment between Holding and the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Holding,
    Resolving,
    Ready,
    Refused,
}

impl Card {
    pub(crate) fn phase(&self) -> Phase {
        match (&self.proof, self.held) {
            (_, true) => Phase::Holding,
            (Proof::Proven(_) | Proof::Terminal(_), false) => Phase::Ready,
            (Proof::Resolving, false) => Phase::Resolving,
            (Proof::Refused(_), false) => Phase::Refused,
        }
    }

    /// The address Open would open now: only once released and proven, or one
    /// that signs in, which the heading names by its site.
    pub(crate) fn ready_target(&self) -> Option<&str> {
        match (&self.proof, self.held) {
            (Proof::Proven(url), false) => Some(url),
            (_, false) => self.signs_in().and(self.destination.as_deref()),
            _ => None,
        }
    }

    /// Who the card's address signs in, and where: one that a pane shows
    /// whole. A mod's stays refused.
    pub(super) fn signs_in(&self) -> Option<super::plain::SignIn> {
        let of_pane = matches!(self.context, ReadFrom::Pane(_));
        let address = self
            .destination
            .as_deref()
            .filter(|_| of_pane && self.proof == Proof::Refused(Refusal::Credentials))?;
        super::plain::web(address)?;
        super::plain::sign_in(address)
    }

    /// The destination the card shows: the proven address, the path Copy
    /// Path copies, or the literal destination.
    pub(crate) fn shown_target(&self) -> Option<&str> {
        match &self.proof {
            Proof::Proven(url) => Some(url),
            _ => self.path.as_deref().or(self.destination.as_deref()),
        }
    }
}

/// Why no card may be shown, or an existing one kept: one gate per case,
/// each checked at the press, at every draw and in every callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Blocker {
    Closed,
    Disconnected,
    Inactive,
    Selecting,
    Find,
    PaneControls,
    Sheet,
    Palette,
    Field,
    Navigating,
    Suspended,
    /// The card would show an address the terminal hides.
    TextHidden,
}

/// The context a card was shown in, compared whole (`PartialEq`) before any
/// action: the board, connection, input destination, frame and pane, the
/// cell and point pressed, the geometry they were read with, and the link.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CardContext {
    pub(crate) board: u64,
    pub(crate) host: String,
    pub(crate) core_mode: bool,
    pub(crate) generation: u64,
    pub(crate) destination: Option<Destination>,
    pub(crate) boot: String,
    pub(crate) projection: u64,
    pub(crate) surface: u64,
    pub(crate) popup: bool,
    /// The pane pressed: its ID, inner rectangle and content revision.
    pub(crate) pane: Option<(String, SurfaceRect, u64)>,
    pub(crate) cell: (u16, u16),
    pub(crate) point: (f32, f32),
    /// Grid origin and size, cell size, and the wheel slide drawn.
    pub(crate) geometry: ([f32; 4], f32, f32, Option<(SurfaceRect, f32)>),
    pub(crate) link: Option<Link>,
    /// What the link is drawn as.
    pub(crate) drawn: String,
    /// What the host gave as the address of an explicit link. `link` does not
    /// name one that is refused: two files can both be drawn as `README.md`.
    pub(crate) literal: Option<String>,
    pub(crate) hyperlink: bool,
}

impl UrlActions {
    fn next_token(&mut self) -> u64 {
        self.last_token = self.last_token.wrapping_add(1).max(1);
        self.last_token
    }
}

impl Smoke {
    /// The first reason no card may be shown now, if any. `window` is the
    /// scene's activity; `None` where a caller has no window (a poll), whose
    /// inactive scene the activation observer already revoked.
    pub(crate) fn url_card_blocker(&self, window: Option<&Window>) -> Option<Blocker> {
        let blocker = if !self.terminal.open {
            Blocker::Closed
        } else if !self.terminal.live.connected {
            Blocker::Disconnected
        } else if window.is_some_and(|window| !window.is_window_active()) {
            Blocker::Inactive
        } else if self.handoff.blocks_input() {
            Blocker::Selecting
        } else if self.find.is_some() || self.find_handoff.paused {
            Blocker::Find
        } else if self.shell.panes.close.is_some() || self.shell.panes.resize.is_some() {
            Blocker::PaneControls
        } else if self.input_modal() {
            Blocker::Sheet
        } else if self.actions.palette.is_open() {
            Blocker::Palette
        } else if self.native_field_open() {
            Blocker::Field
        } else if self.terminal.navigating.is_some() {
            Blocker::Navigating
        } else if self.terminal.reconnect.suspended {
            Blocker::Suspended
        } else if self.terminal_look.text_hidden {
            Blocker::TextHidden
        } else {
            return None;
        };
        Some(blocker)
    }

    /// The context a press at `point` reads now, without changing anything:
    /// `None` when no coherent frame or no cell is under it.
    pub(crate) fn url_card_context(&self, point: Point<Pixels>) -> Option<CardContext> {
        let terminal = &self.terminal;
        let (_, surface) = terminal.coherent_frame()?;
        let (column, row) = terminal.geometry.cell_at(&surface, point, None)?;
        let link = terminal.read_link(&surface, column, row);
        let geometry = terminal.geometry;
        let grid = geometry.grid;
        Some(CardContext {
            board: self.board.selection,
            host: terminal.reconnect.target.clone(),
            core_mode: terminal.core_mode,
            generation: terminal.link.generation,
            destination: crate::terminal_input::destination(
                &terminal.live,
                terminal.link.generation,
            ),
            boot: surface.boot_id.clone(),
            projection: surface.projection_revision,
            surface: surface.surface_revision,
            popup: surface.popup.is_some(),
            pane: pane_identity(&surface, (column, row)),
            cell: (column, row),
            point: (f32::from(point.x), f32::from(point.y)),
            geometry: (
                [
                    f32::from(grid.origin.x),
                    f32::from(grid.origin.y),
                    f32::from(grid.size.width),
                    f32::from(grid.size.height),
                ],
                geometry.cell_width,
                geometry.cell_height,
                geometry.slide,
            ),
            hyperlink: pane_hyperlink_at(&surface, column, row),
            drawn: link
                .as_ref()
                .map(|link| drawn_text(&surface, link))
                .unwrap_or_default(),
            literal: explicit_destination(&surface, (column, row)),
            link,
        })
    }

    /// Whether `card` may still act: nothing blocks a card, and its link is
    /// still on the screen in the context it was shown in (`stay.rs`).
    pub(super) fn url_card_current(&self, card: &Card, window: Option<&Window>) -> bool {
        self.url_card_blocker(window).is_none()
            && match &card.context {
                ReadFrom::Pane(context) => self.link_context_now(context).is_some(),
                ReadFrom::Mod(link) => self.mod_link_current(link),
            }
    }

    /// A long press began at `at`: shows a card when a link is there and
    /// nothing blocks one. Returns whether it took the press; when not, the
    /// press goes on to the native edit menu as before.
    pub(crate) fn url_card_long_press(
        &mut self,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.url_card_show(at, true, window, cx)
    }

    /// Shows the card for the link at `at`: `held` while a finger still
    /// presses it, or ready at once for a pointer's secondary click and a
    /// Command press (`open.rs`), which end where they begin.
    pub(crate) fn url_card_show(
        &mut self,
        at: Point<Pixels>,
        held: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A new press replaces any card, whatever it becomes.
        self.revoke_url_card(None);
        if self.url_card_blocker(Some(window)).is_some() {
            return false;
        }
        let Some(context) = self.url_card_context(at) else {
            return false;
        };
        let Some(surface) = self.terminal.coherent_frame().map(|(_, surface)| surface) else {
            return false;
        };
        let refused = context
            .link
            .as_ref()
            .filter(|link| !context.hyperlink && matches!(link.target, Target::Refused(_)));
        let named = |link: &Link| drawn_text(&surface, link).replace(' ', "");
        let whole = explicit_destination(&surface, context.cell).or_else(|| {
            refused
                .filter(|link| !link.unproven && !link.guessed)
                .map(named)
        });
        let names_path = context
            .link
            .as_ref()
            .is_some_and(|link| link.target == Target::Refused(Refusal::Path));
        // Copy Path takes a path whose end is proven, never a guess.
        let path = whole
            .as_deref()
            .filter(|_| names_path)
            .and_then(|text| super::copy::path(text, self.link_folder(&context).as_deref()));
        let destination = whole.or_else(|| refused.filter(|_| names_path).map(named));
        let (proof, label) = match &context.link {
            Some(
                link @ Link {
                    target: Target::Web(url),
                    unproven: false,
                    ..
                },
            ) => (
                Proof::Proven(url.clone()),
                label(&surface, link, context.hyperlink),
            ),
            Some(Link {
                target: Target::Web(_),
                unproven: true,
                ..
            }) => (Proof::Resolving, None),
            // A path is shown as the card's target; its own text when it differs.
            Some(
                link @ Link {
                    target: Target::Refused(refusal),
                    ..
                },
            ) => {
                let file = *refusal == Refusal::Path;
                let shown = file.then(|| label(&surface, link, context.hyperlink));
                let shown = shown
                    .flatten()
                    .filter(|text| destination.as_ref() != Some(text));
                (Proof::Refused(refusal.clone()), shown)
            }
            Some(Link {
                target: Target::Terminal(address),
                ..
            }) => (Proof::Terminal(address.clone()), None),
            // An explicit hyperlink whose target is not in the frame's table.
            None if context.hyperlink => (Proof::Refused(Refusal::Malformed), None),
            None => return false,
        };
        let token = self.terminal.url_actions.next_token();
        let cell = context.cell;
        let mut card = Card {
            token,
            held,
            proof,
            label,
            machine: destination
                .as_deref()
                .and_then(|text| super::file::other_machine_named(text, &context.host)),
            destination,
            path,
            context: ReadFrom::Pane(Box::new(context)),
        };
        if card.proof == Proof::Resolving
            && !self.resolve_link(&surface, cell, Purpose::CardPreview(card.token))
        {
            card.proof = Proof::Refused(Refusal::Unproven);
        }
        self.show_url_card(card, cx);
        true
    }

    /// Shows the card for `link` in the text of the mod at `surface`, when
    /// nothing blocks one; `held` as for a pane's (`url_card_show`). Returns
    /// whether it took the press.
    pub(crate) fn url_card_show_mod(
        &mut self,
        surface: &ModSurface,
        link: &LinkAt,
        held: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.url_card_blocker(Some(window)).is_some() {
            return false;
        }
        let Some(read) = self.mod_link(surface, link) else {
            return false;
        };
        let card = Card {
            token: self.terminal.url_actions.next_token(),
            held,
            proof: match super::named_target(&link.url) {
                Target::Web(url) => Proof::Proven(url),
                Target::Refused(refusal) => Proof::Refused(refusal),
                // A name alone never gives one.
                Target::Terminal(_) => Proof::Refused(Refusal::Malformed),
            },
            label: link.label().map(str::to_owned),
            destination: Some(link.url.clone()),
            path: None,
            machine: None,
            context: ReadFrom::Mod(read),
        };
        self.show_url_card(card, cx);
        true
    }

    fn show_url_card(&mut self, card: Card, cx: &mut Context<Self>) {
        // The native menu's gesture is not this one: its Cancelled must not
        // dismiss a menu this press never showed.
        self.edit_menu.gesture = None;
        self.terminal.url_actions.card = Some(card);
        self.url_card_receipt("shown");
        crate::qa_ax::count("url_card_shown");
        cx.notify();
    }

    /// The pressing finger lifted: the card may become confirmable.
    pub(crate) fn url_card_release(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(card) = self.terminal.url_actions.card.as_ref() else {
            return;
        };
        if !card.held {
            return;
        }
        if !self.card_awaits_frame(card, window) && !self.url_card_current(card, Some(window)) {
            self.revoke_url_card(Some(CHANGED));
        } else if let Some(card) = self.terminal.url_actions.card.as_mut() {
            card.held = false;
            self.url_card_receipt("released");
        }
        cx.notify();
    }

    /// The long press was cancelled while held: its card goes.
    pub(crate) fn url_card_cancelled(&mut self, cx: &mut Context<Self>) -> bool {
        if !self
            .terminal
            .url_actions
            .card
            .as_ref()
            .is_some_and(|card| card.held)
        {
            return false;
        }
        self.revoke_url_card(None);
        cx.notify();
        true
    }

    /// Open in Browser, for the card `token` named when it was drawn. The
    /// ticket is consumed before the platform open, so a second tap or a
    /// duplicate callback opens nothing.
    pub(crate) fn url_card_open(&mut self, token: u64, window: &Window, cx: &mut Context<Self>) {
        if self.url_card_waits(window) {
            return;
        }
        let actions = &mut self.terminal.url_actions;
        let ready = actions
            .card
            .as_ref()
            .filter(|card| card.token == token)
            .and_then(Card::ready_target)
            .map(str::to_owned);
        let Some(url) = ready else {
            actions.stale += 1;
            crate::qa_ax::count("url_card_stale");
            return;
        };
        let Some(card) = actions.card.take() else {
            return;
        };
        if !self.url_card_current(&card, Some(window)) {
            crate::qa_ax::count("url_card_revoked");
            self.link_status(CHANGED.into());
            self.url_card_receipt("revoked");
            cx.notify();
            return;
        }
        let (link, pane) = match &card.context {
            ReadFrom::Pane(context) => (context.link.as_ref(), context.pane.as_ref()),
            ReadFrom::Mod(_) => (None, None),
        };
        let machine = super::localhost::elsewhere(&url, pane.map(|(pane, ..)| pane.as_str()));
        let joined = link
            .is_some_and(|link| !link.continued.is_empty())
            .then_some(url.as_str())
            // The status line would show who signs in.
            .filter(|_| matches!(card.proof, Proof::Proven(_)));
        crate::qa_ax::count("url_card_open");
        self.terminal.url_actions.opened += 1;
        self.open_web_link(&url, joined, machine.as_deref(), cx);
        self.url_card_receipt("opened");
        cx.notify();
    }

    /// Paste: the card goes, then the clipboard goes where the edit menu's
    /// Paste would have put it.
    pub(crate) fn url_card_paste(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = self.url_card_leave(token, window, cx) {
            self.url_card_receipt("paste");
            crate::qa_ax::count("url_card_paste");
            self.paste_at(at, window, cx);
        }
        cx.notify();
    }

    /// Copy/Paste…: the card goes, then the existing edit menu opens where
    /// the press was, with its own availability and token checks.
    pub(crate) fn url_card_copy_paste(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = self.url_card_leave(token, window, cx) {
            self.url_card_receipt("copy-paste");
            crate::qa_ax::count("url_card_copy_paste");
            if self.present_edit_menu(at, window, cx).is_some() {
                crate::qa_ax::count("menu_presented");
            }
        }
        cx.notify();
    }

    /// Ends the card `token` named for a button that edits the terminal, and
    /// says where in it the press was; `None` when the card is stale.
    fn url_card_leave(
        &mut self,
        token: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Point<Pixels>> {
        if self.url_card_waits(window) {
            return None;
        }
        let actions = &mut self.terminal.url_actions;
        let Some(card) = actions.card.take_if(|card| card.token == token) else {
            actions.stale += 1;
            crate::qa_ax::count("url_card_stale");
            return None;
        };
        if !self.url_card_current(&card, Some(window)) {
            self.link_status(CHANGED.into());
            self.url_card_receipt("revoked");
            cx.notify();
            return None;
        }
        // The card of a mod's link has no such button.
        match &card.context {
            ReadFrom::Pane(context) => Some(context.point()),
            ReadFrom::Mod(_) => None,
        }
    }

    /// Cancel: the card goes and nothing else changes.
    pub(crate) fn url_card_cancel(&mut self, token: u64, cx: &mut Context<Self>) {
        if self
            .terminal
            .url_actions
            .card
            .as_ref()
            .is_some_and(|card| card.token == token)
        {
            self.terminal.url_actions.card = None;
            crate::qa_ax::count("url_card_cancel");
            self.url_card_receipt("cancelled");
            cx.notify();
        }
    }

    /// Ends the card, if any; `reason` goes to the status line.
    pub(crate) fn revoke_url_card(&mut self, reason: Option<&str>) {
        if self.terminal.url_actions.card.take().is_none() {
            return;
        }
        crate::qa_ax::count("url_card_revoked");
        if let Some(reason) = reason {
            self.link_status(reason.into());
        }
        self.url_card_receipt("revoked");
    }

    /// Every draw: a card whose context changed, or that something now
    /// blocks, goes and says why.
    pub(crate) fn revalidate_url_card(&mut self, window: &Window) {
        let Some(card) = self.terminal.url_actions.card.as_ref() else {
            return;
        };
        if !self.url_card_current(card, Some(window)) {
            if !self.card_awaits_frame(card, window) {
                self.revoke_url_card(Some(CHANGED));
            }
            return;
        }
        // What moved is looked for once a frame, not at every draw.
        let now = match &card.context {
            ReadFrom::Pane(context) => self.link_context_now(context),
            ReadFrom::Mod(_) => None,
        };
        if let Some(now) = now
            && let Some(card) = self.terminal.url_actions.card.as_mut()
        {
            card.context = ReadFrom::Pane(Box::new(now));
        }
    }

    /// Herdr's answer for the card `token` asked about, validated by
    /// `resolve.rs` but never opened: it fills the card when that card is
    /// still the one shown, unchanged and waiting; otherwise it is dropped.
    pub(crate) fn url_card_resolved(&mut self, token: u64, resolved: Result<Resolved, Refusal>) {
        let waiting = self
            .terminal
            .url_actions
            .card
            .as_ref()
            .is_some_and(|card| card.token == token && card.proof == Proof::Resolving);
        if !waiting {
            self.terminal.url_actions.stale += 1;
            crate::qa_ax::count("url_card_stale_answer");
            return;
        }
        let current = self
            .terminal
            .url_actions
            .card
            .as_ref()
            .is_some_and(|card| self.url_card_current(card, None));
        if !current {
            self.revoke_url_card(Some(CHANGED));
            return;
        }
        if let Some(card) = self.terminal.url_actions.card.as_mut() {
            card.proof = match resolved {
                Ok(resolved) => Proof::Proven(resolved.url),
                Err(refusal) => Proof::Refused(refusal),
            };
        }
        self.url_card_receipt("resolved");
    }

    /// Every poll: a card still waiting whose request is no longer the one
    /// in flight (another press replaced it) is told no answer will come.
    pub(crate) fn poll_url_card(&mut self, cx: &mut Context<Self>) {
        let Some(token) = self
            .terminal
            .url_actions
            .card
            .as_ref()
            .filter(|card| card.proof == Proof::Resolving)
            .map(|card| card.token)
        else {
            return;
        };
        let asking = self.terminal.url_actions.ask.as_ref();
        if asking.is_some_and(|ask| ask.purpose == Purpose::CardPreview(token)) {
            return;
        }
        let waiting = self
            .terminal
            .link
            .inbox
            .try_lock()
            .map(|live| live.link_resolve.purpose() == Some(Purpose::CardPreview(token)))
            .ok();
        if waiting == Some(false) {
            if let Some(card) = self.terminal.url_actions.card.as_mut() {
                card.proof = Proof::Refused(Refusal::Unanswered);
            }
            self.url_card_receipt("unanswered");
            cx.notify();
        }
    }

    /// A press outside an open card, on the terminal or a mod: it only dismisses the
    /// card. Returns whether it took the press.
    pub(crate) fn url_card_outside_down(&mut self, cx: &mut Context<Self>) -> bool {
        if self.terminal.url_actions.card.is_none() {
            return false;
        }
        self.revoke_url_card(None);
        crate::qa_ax::count("url_card_outside");
        self.terminal.url_actions.swallow_up = true;
        cx.notify();
        true
    }

    /// The release of a press `url_card_outside_down` took.
    pub(crate) fn url_card_outside_up(&mut self) -> bool {
        std::mem::take(&mut self.terminal.url_actions.swallow_up)
    }

    /// A scroll outside an open card dismisses it; the caller then scrolls
    /// with the same event, once.
    pub(crate) fn url_card_outside_scroll(&mut self, cx: &mut Context<Self>) {
        if self.terminal.url_actions.card.is_some() {
            self.revoke_url_card(None);
            crate::qa_ax::count("url_card_scroll_dismiss");
            cx.notify();
        }
    }

    /// A key while a card is open: Escape only closes it; any other key
    /// closes it and goes on as before. Returns whether the key was taken.
    pub(crate) fn url_card_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.terminal.url_actions.card.is_none() {
            return false;
        }
        self.revoke_url_card(None);
        cx.notify();
        key == "escape"
    }

    /// The card's state for QA and the observation log: the token, phase
    /// and the target's host, length and digest, never the address itself
    /// outside QA.
    pub(super) fn url_card_receipt(&mut self, event: &'static str) {
        let card = self.terminal.url_actions.card.as_ref();
        let target = card
            .and_then(Card::shown_target)
            .map(|target| super::plain::loggable(target).into_owned());
        let summary = serde_json::json!({
            "event": event,
            "token": card.map(|card| card.token),
            "phase": card.map(|card| format!("{:?}", card.phase())),
            "held": card.map(|card| card.held),
            "refused": card.and_then(|card| match &card.proof {
                Proof::Refused(refusal) => Some(refusal.reason()),
                _ => None,
            }),
            "host": target.as_deref().and_then(super::plain::host),
            "bytes": target.as_ref().map(String::len),
            "sha256": target.as_deref().map(super::open::digest),
            "label": card.is_some_and(|card| card.label.is_some()),
            "opened": self.terminal.url_actions.opened,
            "stale": self.terminal.url_actions.stale,
        });
        let qa = summary.clone();
        crate::qa_ax::report("url_card", move || qa);
        let mut record = summary;
        record["kind"] = serde_json::json!("url-card");
        self.observation.record(record);
    }
}

impl CardContext {
    pub(crate) fn point(&self) -> Point<Pixels> {
        gpui::point(gpui::px(self.point.0), gpui::px(self.point.1))
    }
}

/// The pane holding frame cell `cell`: its ID, inner rectangle and content
/// revision; `None` for a surface without panes.
pub(super) fn pane_identity(
    surface: &PaneSurfaceFrame,
    (column, row): (u16, u16),
) -> Option<(String, SurfaceRect, u64)> {
    surface
        .panes
        .iter()
        .find(|pane| in_rect(pane.inner_rect, column, row))
        .map(|pane| (pane.pane_id.clone(), pane.inner_rect, pane.content_revision))
}

/// The destination of the explicit hyperlink at `cell`, literal.
pub(super) fn explicit_destination(surface: &PaneSurfaceFrame, cell: (u16, u16)) -> Option<String> {
    hyperlink(surface, cell).cloned()
}

fn hyperlink(surface: &PaneSurfaceFrame, (column, row): (u16, u16)) -> Option<&String> {
    let (columns, _) = super::pane_area(surface, column, row)?;
    let frame = &surface.frame;
    let (cells, selected, source) =
        super::link_cell(frame, column, row, columns.start, columns.end)?;
    // As `frame_link`: a wide glyph's second cell may not carry the link.
    let index = cells[selected].hyperlink.or(cells[source].hyperlink)?;
    frame.hyperlinks.get(index as usize)
}

/// What an explicit hyperlink is drawn as, when it differs from its
/// destination; `None` for a plain address, which shows itself.
fn label(surface: &PaneSurfaceFrame, link: &Link, hyperlink: bool) -> Option<String> {
    if !hyperlink {
        return None;
    }
    match &link.target {
        Target::Web(url) if shows(surface, link, url) => None,
        _ => Some(drawn_text(surface, link).trim().to_owned()),
    }
}

/// Whether the pane shows `url` whole as the words of `link`. A hyperlink is
/// read a row at a time, so a long address goes on in the rows around it.
pub(super) fn shows(surface: &PaneSurfaceFrame, link: &Link, url: &str) -> bool {
    drawn_text(surface, link).trim() == url
        || whole_hyperlink(surface, link)
            .is_some_and(|whole| drawn_text(surface, &whole).trim() == url)
}

/// `link`, a hyperlink, with the rows above and below it in its pane that have
/// the same destination.
fn whole_hyperlink(surface: &PaneSurfaceFrame, link: &Link) -> Option<Link> {
    let at = (link.columns.start, link.row);
    let destination = hyperlink(surface, at)?;
    // A surface without panes is one terminal.
    let frame = SurfaceRect {
        x: 0,
        y: 0,
        width: surface.frame.width,
        height: surface.frame.height,
    };
    let area = pane_identity(surface, at).map_or(frame, |(_, area, _)| area);
    let span = |row: u16| {
        let mut columns = area.x..area.x.saturating_add(area.width);
        let on_link = |column: &u16| hyperlink(surface, (*column, row)) == Some(destination);
        let first = columns.find(on_link)?;
        let last = columns.rfind(on_link).unwrap_or(first);
        Some((row, first..last + 1))
    };
    let above = (area.y..link.row).rev().map_while(span);
    let below = (link.row..area.y.saturating_add(area.height)).map_while(span);
    let mut rows = above.chain(below).collect::<Vec<_>>();
    rows.sort_by_key(|(row, _)| *row);
    let mut rows = rows.into_iter();
    let (row, columns) = rows.next()?;
    Some(Link {
        row,
        columns,
        continued: rows.collect(),
        ..link.clone()
    })
}

/// The text the pane shows in the cells of `link`, its rows joined.
pub(super) fn drawn_text(surface: &PaneSurfaceFrame, link: &Link) -> String {
    let frame = &surface.frame;
    let width = usize::from(frame.width);
    link.rows()
        .flat_map(|(row, columns)| {
            let start = usize::from(row) * width;
            let cells = frame
                .cells
                .get(start + usize::from(columns.start)..start + usize::from(columns.end))
                .unwrap_or_default();
            // A wide glyph's second cell adds no blank to the text.
            cells
                .iter()
                .zip(super::continuations(cells))
                .filter(|(_, continuing)| !continuing)
                .map(|(cell, _)| super::shown(cell))
                .collect::<Vec<_>>()
        })
        .collect()
}
