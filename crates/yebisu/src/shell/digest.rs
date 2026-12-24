//! What happened since the owner last looked: which agents wait, failed or
//! finished, which hosts cannot be reached, and which of it was really on
//! the screen since. `design::Design` switches every surface drawn from it.
//!
//! `digest_tick` runs before each frame. It reads the `roster` (every agent,
//! live or as a lost host last listed it), brings the `ledger` up to date
//! and opens the summary (`page`) when the owner was away.
use super::{
    HerdrKind,
    design::{self, Digest, Inbox},
    herdr2_frame::{session::split_pane_identity, sidebar::CoreRow},
    sidebar::{AgentIdentity, model::HostLink, view::SidebarTap},
    sidebar_status::SidebarStatus,
};
use crate::{app::Smoke, core::tail::Tails, terminal_view::retained::Frame};
use gpui::{AppLifecyclePhase, Context, FocusHandle, ScrollHandle, Subscription, Window};
use ledger::{Ledger, Link, News, Unix};
use roster::{Member, Roster};
use std::{
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) mod groups;
pub(crate) mod ledger;
pub(crate) mod marks;
pub(crate) mod page;
pub(crate) mod roster;
mod store;

/// An agent counts as seen after its terminal was on the screen this long.
const DWELL: Duration = Duration::from_millis(800);
/// Without a touch or a key for this long nobody is looking.
const PRESENT: Duration = Duration::from_secs(300);
/// A host that still dials after this long counts as not reachable.
const DIALING: Duration = Duration::from_secs(8);
/// Agents remembered as shown before.
const RECENT: usize = 8;

/// The open summary.
pub(super) struct Page {
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The agents in the order they came up, so that no row changes places.
    order: Vec<AgentIdentity>,
    /// The rows of the last frame, by need.
    drawn: Vec<AgentIdentity>,
    /// When the rows last moved: a tap right after may mean another row.
    moved: Option<Instant>,
    /// The row Return opens, once an arrow key chose one.
    selected: Option<AgentIdentity>,
    /// Why the last tap opened nothing.
    notice: Option<String>,
}

/// The owner was away; the summary opens with the first news.
#[derive(Clone, Copy, Debug)]
struct Absence;

#[derive(Default)]
pub(crate) struct DigestState {
    pub(super) ledger: Ledger,
    store: store::Store,
    pub(super) roster: Rc<Roster>,
    /// What each connection listed when it was last live in this launch.
    known: BTreeMap<Link, Vec<Member>>,
    /// Connections that were live in the last frame.
    followed: BTreeSet<Link>,
    /// Since when a connection is not live, and which of them count as not
    /// reachable; the latter stay so until they are live again.
    dialing: BTreeMap<Link, Instant>,
    pub(super) down: BTreeSet<Link>,
    pub(super) tails: Tails,
    page: Option<Page>,
    absence: Option<Absence>,
    /// When the last absence began, for the page's heading.
    since: Option<Unix>,
    /// The owner goes through the summary: the agents opened so far.
    walk: Option<BTreeSet<AgentIdentity>>,
    /// The agents on the screen, and since when.
    shown: (Vec<AgentIdentity>, Option<Instant>),
    acted: Option<Instant>,
    /// The agents that were on the screen, the latest first.
    pub(super) recent: Vec<AgentIdentity>,
    /// The last picture of the shown terminal, for when its link is lost.
    pub(super) picture: Option<(u64, Frame)>,
    sleep: Option<Subscription>,
    /// When the next frame is drawn although nothing happens.
    wakes: Option<Instant>,
}

impl std::fmt::Debug for DigestState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DigestState")
            .field("agents", &self.ledger.entries.len())
            .field("store", &self.store)
            .field("open", &self.page.is_some())
            .finish_non_exhaustive()
    }
}

pub(crate) fn unix_now() -> Unix {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl DigestState {
    /// Brings the ledger up to `roster`, read now.
    fn follow(&mut self, roster: Roster, now: Unix, at: Instant) {
        let mut followed = BTreeSet::new();
        for host in &roster.hosts {
            let link = host.key();
            if host.live {
                let was = self.followed.contains(&link);
                self.ledger.observe(&link, roster.sights(&link), now, was);
                self.dialing.remove(&link);
                self.down.remove(&link);
                self.known.remove(&link);
                followed.insert(link);
                continue;
            }
            if self.followed.contains(&link) {
                let listed = self.roster.members.iter();
                let listed = listed.filter(|m| m.lost.is_none() && roster::belongs(m, &link));
                self.known.insert(link.clone(), listed.cloned().collect());
                self.ledger.lost(&link, now);
            }
            let since = *self.dialing.entry(link.clone()).or_insert(at);
            if matches!(host.link, HostLink::Offline(_))
                || at.saturating_duration_since(since) >= DIALING
            {
                self.down.insert(link);
            }
        }
        self.followed = followed;
        self.roster = Rc::new(roster);
    }

    fn present(&self, now: Instant) -> bool {
        self.acted
            .is_some_and(|acted| now.saturating_duration_since(acted) < PRESENT)
    }

    /// The agents that wait, failed or finished without having been seen.
    pub(super) fn news(&self) -> impl Iterator<Item = (&Member, News)> {
        self.roster.members.iter().filter_map(|member| {
            if member.lost.is_some() {
                return None;
            }
            let entry = self.ledger.get(member.id())?;
            match entry.news? {
                News::Waits => Some((member, News::Waits)),
                news => (!entry.seen).then_some((member, news)),
            }
        })
    }

    pub(super) fn count(&self) -> usize {
        self.news().count()
    }

    /// Keeps the page's rows where they are; new ones go last.
    fn arrange(&mut self, now: Instant) {
        let Some(mut page) = self.page.take() else {
            return;
        };
        let news: Vec<AgentIdentity> = self.news().map(|(m, _)| m.id().clone()).collect();
        page.order.retain(|id| news.contains(id));
        for id in news {
            if !page.order.contains(&id) {
                page.order.push(id);
            }
        }
        let rows = groups::lines(&self.roster, &self.ledger, &page.order);
        let rows: Vec<_> = rows.into_iter().map(|line| line.id).collect();
        if !page.drawn.is_empty() && !rows.starts_with(&page.drawn) {
            page.moved = Some(now);
        }
        page.drawn = rows;
        self.page = Some(page);
    }

    /// A deleted saved host: nothing of it stays.
    pub(crate) fn forget_host(&mut self, host: &str) {
        self.ledger.forget_host(host);
        self.known.retain(|(name, _), _| name != host);
        self.recent.retain(|id| id.host != host);
    }
}

impl Smoke {
    /// Before each frame, for the designs that draw from it.
    pub(super) fn digest_tick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let design = design::current();
        if !design.remembers_agents() || !self.ledger_ready(cx) {
            return;
        }
        if self.shell.digest.sleep.is_none() {
            let weak = cx.weak_entity();
            self.shell.digest.sleep = Some(cx.on_app_lifecycle(move |phase, cx| {
                let _ = weak.update(cx, |this, cx| this.digest_sleeps(phase, cx));
            }));
        }
        let (now, at) = (unix_now(), Instant::now());
        let roster = self.read_roster();
        self.shell.digest.follow(roster, now, at);
        self.note_on_screen(at, window, cx);
        self.shell.digest.arrange(at);
        if design.digest == Digest::OnReturn {
            self.answer_absence(now, design.digest_after_min, window, cx);
        }
        self.hold_digest_focus(window, cx);
        if design.stale_notice {
            self.keep_last_picture();
        }
        self.save_ledger(cx);
        // A host that keeps dialing becomes unreachable without an event.
        let state = &self.shell.digest;
        if state.dialing.keys().any(|link| !state.down.contains(link)) {
            self.draw_after(DIALING, cx);
        }
    }

    /// Draws again after `wait`: some things happen because time passes and
    /// nothing else does. One timer at a time, the earliest one wanted.
    fn draw_after(&mut self, wait: Duration, cx: &mut Context<Self>) {
        let at = Instant::now() + wait;
        let state = &mut self.shell.digest;
        if state.wakes.is_some_and(|wakes| wakes <= at) {
            return;
        }
        state.wakes = Some(at);
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(wait).await;
            let _ = weak.update(cx, |this, cx| {
                let state = &mut this.shell.digest;
                if state.wakes == Some(at) {
                    state.wakes = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// iPadOS puts the app aside: links may end while nothing is drawn.
    pub(crate) fn digest_sleeps(&mut self, phase: AppLifecyclePhase, cx: &mut Context<Self>) {
        let leaves = match phase {
            AppLifecyclePhase::Background | AppLifecyclePhase::Disconnected => true,
            AppLifecyclePhase::Inactive => false,
            _ => return,
        };
        let now = unix_now();
        let state = &mut self.shell.digest;
        if state.present(Instant::now()) {
            state.ledger.look(now);
        }
        for link in &state.followed {
            state.ledger.lost(link, now);
        }
        if leaves {
            for link in std::mem::take(&mut state.followed) {
                let listed = state.roster.members.iter();
                let listed = listed.filter(|m| m.lost.is_none() && roster::belongs(m, &link));
                state.known.insert(link.clone(), listed.cloned().collect());
            }
            state.shown = Default::default();
        }
        self.save_ledger(cx);
    }

    /// A touch or a key: somebody is there.
    pub(crate) fn owner_acts(&mut self) {
        if !design::current().remembers_agents() {
            return;
        }
        let state = &mut self.shell.digest;
        state.acted = Some(Instant::now());
        // Until the record was read, the last look is not known.
        if !state.loading() {
            state.ledger.look(unix_now());
            state.absence = None;
        }
    }

    /// The agents whose terminals can be read on the screen now, the focused
    /// one first.
    fn agents_on_screen(&self, window: &Window) -> Vec<AgentIdentity> {
        let terminal = &self.terminal;
        let state = &self.shell.digest;
        let inbox = design::current().inbox == Inbox::Main
            && !self.shell.attention.is_dismissed()
            && state
                .roster
                .members
                .iter()
                .any(|m| m.lost.is_none() && m.line.row.status == SidebarStatus::NeedsYou);
        if !terminal.open
            || !terminal.live.connected
            || terminal.navigating.is_some()
            || !window.is_window_active()
            || self.input_modal()
            || self.native_field_open()
            || self.compact_panel_open()
            || inbox
        {
            return Vec::new();
        }
        let Some((_, surface)) = terminal.coherent_frame() else {
            return Vec::new();
        };
        let kind = terminal.herdr_kind();
        let session = terminal.core.as_ref().filter(|_| terminal.core_mode);
        let session = session.map_or("", |core| core.name());
        let member = |pane: &str| {
            state.roster.members.iter().find(|m| {
                let id = m.id();
                id.host == terminal.reconnect.target
                    && id.kind == kind
                    && match kind {
                        HerdrKind::Herdr1 => id.pane == pane,
                        HerdrKind::Herdr2 => split_pane_identity(&id.pane) == (session, pane),
                    }
            })
        };
        let mut panes: Vec<_> = surface
            .panes
            .iter()
            .filter(|pane| pane.inner_rect.width > 0 && pane.inner_rect.height > 0)
            .collect();
        panes.sort_by_key(|pane| !pane.focused);
        panes
            .into_iter()
            .filter_map(|pane| Some(member(&pane.pane_id)?.id().clone()))
            .collect()
    }

    /// Marks what has been on the screen for `DWELL` while somebody was there.
    fn note_on_screen(&mut self, now: Instant, window: &Window, cx: &mut Context<Self>) {
        let shown = self.agents_on_screen(window);
        let state = &mut self.shell.digest;
        if state.shown.0 != shown {
            state.shown = (shown, Some(now));
        }
        let unseen = |state: &DigestState| {
            let mut shown = state.shown.0.iter();
            shown.any(|id| state.ledger.get(id).is_some_and(|entry| !entry.seen))
        };
        let since = state.shown.1.unwrap_or(now);
        let waited = now.saturating_duration_since(since);
        if waited < DWELL {
            if unseen(state) || state.recent.first() != state.shown.0.first() {
                self.draw_after(DWELL - waited, cx);
            }
            return;
        }
        if !state.present(now) {
            return;
        }
        for id in &state.shown.0 {
            state.ledger.see(id);
        }
        if let Some(id) = state.shown.0.first()
            && state.recent.first() != Some(id)
        {
            state.recent.retain(|known| known != id);
            state.recent.insert(0, id.clone());
            state.recent.truncate(RECENT);
        }
    }

    /// Opens the summary once the owner was away and there is something new.
    fn answer_absence(
        &mut self,
        now: Unix,
        minutes: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.shell.digest;
        if state.absence.is_none() && state.ledger.away(now, minutes) {
            state.absence = Some(Absence);
            state.since = state.ledger.looked;
        }
        if state.absence.is_none() {
            let looked = state.ledger.looked.unwrap_or(now);
            let left = (looked + minutes.saturating_mul(60)).saturating_sub(now);
            self.draw_after(Duration::from_secs(left.max(1)), cx);
            return;
        }
        let news = state.count() > 0 || !state.down.is_empty();
        if state.page.is_some() || !news {
            return;
        }
        if self.input_modal() || self.native_field_open() || self.find.is_some() {
            return;
        }
        self.open_digest(window, cx);
    }

    pub(crate) fn digest_open(&self) -> bool {
        self.shell.digest.page.is_some()
    }

    /// Shows the summary over the whole window; it takes the keys.
    pub(crate) fn open_digest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input_modal() || self.digest_open() {
            return;
        }
        self.close_compact_panel();
        self.input_transition(|this| {
            if let Some(core) = &this.terminal.core {
                core.invalidate_input();
            }
            this.terminal.input.detach();
            this.terminal.input.fence();
            this.actions.palette.retire();
            this.actions.consumed.clear();
            this.handoff.sync(None);
            this.handoff.cancel();
            this.handoff.select_mode = false;
            this.shell.frame.overflow_open = false;
        });
        self.shell.digest.walk = None;
        let scroll = ScrollHandle::new();
        self.shell.indicators.digest.share(&scroll);
        self.shell.digest.page = Some(Page {
            focus: cx.focus_handle(),
            scroll,
            order: Vec::new(),
            drawn: Vec::new(),
            moved: None,
            selected: None,
            notice: None,
        });
        self.shell.digest.arrange(Instant::now());
        self.hold_digest_focus(window, cx);
        cx.notify();
    }

    fn hold_digest_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.key_owner() != super::footer::keys::KeyOwner::Digest {
            return;
        }
        let Some(page) = &self.shell.digest.page else {
            return;
        };
        self.terminal.needs_focus = false;
        if !page.focus.is_focused(window) {
            page.focus.focus(window, cx);
            window.dismiss_virtual_keyboard();
            window.notify_text_input_changed(&self.terminal_focus);
        }
    }

    /// Puts the summary away without giving the keys back: something else
    /// opens now.
    pub(crate) fn leave_digest(&mut self) {
        if self.shell.digest.page.take().is_some() {
            self.terminal.restore_keys = true;
        }
    }

    pub(crate) fn close_digest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.digest_open() {
            return;
        }
        self.leave_digest();
        self.owner_acts();
        self.terminal_focus.focus(window, cx);
        self.restore_pending_terminal_keys(window, cx);
        cx.notify();
    }

    /// Everything in the summary was read; questions still wait.
    fn mark_all_seen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.digest.ledger.see_all();
        self.close_digest(window, cx);
    }

    /// Opens an agent of the roster, as its row in AGENTS does. One of a lost
    /// host dials that host and opens there.
    pub(super) fn open_member(
        &mut self,
        member: &Member,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        let id = member.id().clone();
        if member.lost.is_some() {
            return self.reopen_lost(&id, cx);
        }
        match id.kind {
            HerdrKind::Herdr1 => self.sidebar_tap(SidebarTap::Agent {
                host: id.host,
                pane: id.pane,
                boot: member.boot.clone(),
                generation: member.generation,
            }),
            HerdrKind::Herdr2 => self.open_herdr2_row(
                &id.host,
                &member.boot,
                member.generation,
                CoreRow::Agent(id.pane.clone()),
                cx,
            ),
        }
    }

    fn reopen_lost(&mut self, id: &AgentIdentity, cx: &mut Context<Self>) -> crate::Result<()> {
        self.reset_redials();
        match id.kind {
            HerdrKind::Herdr1 => {
                self.select_host_kind(&id.host, HerdrKind::Herdr1);
                self.start_host_connection(id.host.clone(), cx);
                Ok(())
            }
            HerdrKind::Herdr2 => {
                let (session, address) = split_pane_identity(&id.pane);
                let (session, address) = (session.to_owned(), address.to_owned());
                self.connect_named_core(id.host.clone(), session, Some(address), cx)
            }
        }
    }

    /// One row of the summary or the next of its walk.
    fn open_from_digest(
        &mut self,
        id: &AgentIdentity,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = &mut self.shell.digest;
        let guard = Duration::from_millis(design::current().guard_ms);
        if let Some(page) = &state.page
            && page.moved.is_some_and(|moved| moved.elapsed() < guard)
        {
            return;
        }
        let Some(member) = state.roster.member(id).cloned() else {
            return;
        };
        let walk = state.walk.take().unwrap_or_default();
        let page = state.page.take();
        self.owner_acts();
        match self.open_member(&member, cx) {
            Ok(()) => {
                let mut walk = walk;
                walk.insert(id.clone());
                self.shell.digest.walk = Some(walk);
                self.terminal.restore_keys = true;
                self.terminal_focus.focus(window, cx);
            }
            Err(error) => {
                self.shell.digest.page = page.map(|page| Page {
                    notice: Some(error.to_string()),
                    ..page
                });
                self.terminal.live.status = error.to_string();
            }
        }
        cx.notify();
    }

    /// The agent the walk opens next, and how many are left with it.
    fn next_of_walk(&self) -> Option<(groups::Line, usize)> {
        let state = &self.shell.digest;
        let opened = state.walk.as_ref().filter(|_| state.page.is_none())?;
        let mut left = groups::lines(&state.roster, &state.ledger, &[]);
        left.retain(|line| !opened.contains(&line.id));
        let count = left.len();
        Some((left.into_iter().next()?, count))
    }

    /// Keeps the last picture of the shown terminal through a redial, which
    /// starts with an empty one. It is drawn dimmed (`retained.rs`), under
    /// `render_stale_notice`.
    fn keep_last_picture(&mut self) {
        let selection = self.board.selection;
        let picture = &mut self.shell.digest.picture;
        let terminal = &mut self.terminal;
        let frame = terminal.coherent_frame();
        if terminal.live.connected || !terminal.open {
            // The next loss is noticed after the link's last frame was drawn.
            *picture = None;
        } else if let Some(frame) = frame {
            *picture = Some((selection, frame));
        } else if let Some((shown, frame)) = picture
            && *shown == selection
            && !terminal.retains_frame()
        {
            terminal.retain(selection, frame.clone());
        }
    }
}

impl DigestState {
    fn loading(&self) -> bool {
        matches!(self.store, store::Store::Initial | store::Store::Loading)
    }
}

#[cfg(test)]
#[path = "digest/digest_tests.rs"]
mod checks;
