//! `yebisu://open?machine=<name>&terminal=<address or name>` (parity #1826):
//! a link that brings one terminal to the front.
//!
//! An address such as `t1` is given out anew by another Herdr, so a link to a
//! terminal without a name also says which Herdr it means, in `herdr=`. A link
//! without that, or with another one, does not lead to an address.
//!
//! Any app or web page can ask the system to open such a link, so it is an
//! untrusted request for one harmless thing: showing a terminal that already
//! exists on a saved host that is already connected. It never connects,
//! trusts or saves a host, changes a session, types, pastes, runs or closes
//! anything, and whatever else the link says is ignored. What it cannot do it
//! says in the status line, and the view stays where it is.
//!
//! After a cold launch or a return to the app the hosts are still connecting
//! on their own. The link then waits for its host, but only while the shown
//! terminal is itself not connected, and for the lists of a connected host.
//! Typing, or going to another host, ends that wait: a view the person uses is
//! never taken away later than the link was opened.
use crate::{
    app::Smoke,
    board::{Target, rows, snapshot},
    shell::{
        HerdrKind,
        herdr2_frame::{HERDR2_SESSION, session::has_tab, sidebar::CoreRow},
        menu_hover::MenuHover as _,
        sidebar::{AgentIdentity, view::SidebarTap},
        style::metric,
    },
};
use gpui::{ClipboardItem, Context, Div, Role, Stateful, div, prelude::*, px};
use sha2::{Digest as _, Sha256};
use std::{
    fmt::Write as _,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Whether the bundle registers the scheme. It is a contract with other apps
/// that waits for the owner's yes: until then no link arrives and the app
/// offers none. The registration is one change of its own: this, Info.plist
/// and test_bundle.py.
pub(crate) const REGISTERED: bool = false;

const PREFIX: &str = "yebisu://open?";
/// The longest link read, and the longest value in one.
const MAX_LINK_BYTES: usize = 2048;
const MAX_VALUE_BYTES: usize = 256;
/// How long a link waits for its host to connect on its own.
pub(crate) const WAIT: Duration = Duration::from_secs(20);

/// What a link asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct DeepLink {
    /// A saved host: its name, or the destination it is saved as.
    pub(crate) machine: String,
    /// The Herdr 2 session, when it is not the default one.
    pub(crate) session: Option<String>,
    /// Its address where `herdr` is given, and its name where not.
    pub(crate) terminal: String,
    /// The [`herdr_mark`] of the Herdr that gave out the address.
    pub(crate) herdr: Option<String>,
}

/// The digits of a [`herdr_mark`].
const MARK_DIGITS: usize = 8;

/// A short mark of the Herdr whose addresses these are. `identity` is Herdr
/// 1's boot ID, as its panes are numbered anew when it starts, and the ID of
/// a Herdr 2 core: its addresses outlive a restart, and start over only when
/// its state is wiped, which gives it a new ID.
fn herdr_mark(identity: &str) -> String {
    let digest = Sha256::digest(identity.as_bytes());
    let mut mark = String::with_capacity(MARK_DIGITS);
    for byte in digest.iter().take(MARK_DIGITS / 2) {
        // Writing to a String does not fail.
        let _ = write!(mark, "{byte:02x}");
    }
    mark
}

/// The link the system handed over last, until the view takes it, and the
/// one that waits for its host.
#[derive(Default)]
pub(crate) struct DeepLinks {
    arrived: Inbox,
    waiting: Option<(DeepLink, Instant)>,
    /// The connected host on the screen while the link waits.
    over: Option<String>,
}

/// Where the platform's callback leaves a link: the newest one only.
#[derive(Clone, Default)]
pub(crate) struct Inbox(Arc<Mutex<Option<String>>>);

impl gpui::Global for Inbox {}

impl Inbox {
    pub(crate) fn put(&self, urls: Vec<String>) {
        // One past the bound still reads as too long.
        let last = urls
            .into_iter()
            .next_back()
            .map(|url| url.chars().take(MAX_LINK_BYTES + 1).collect());
        if last.is_some() {
            *self.0.lock().unwrap_or_else(PoisonError::into_inner) = last;
        }
    }

    fn take(&self) -> Option<String> {
        self.0.try_lock().ok()?.take()
    }
}

impl DeepLinks {
    /// Takes links from `inbox`, which the process fills whichever window it
    /// has (`app.rs`).
    pub(crate) fn receive(&mut self, inbox: Option<Inbox>) {
        self.arrived = inbox.unwrap_or_default();
    }

    /// The person typed: a link that still waits takes nothing away now.
    pub(crate) fn forget_waiting(&mut self) {
        self.waiting = None;
    }
}

/// Reads a link; `None` when it is not one yebisu makes: another scheme or
/// action, a value missing, given twice, too long, or with a character that
/// does not show.
pub(crate) fn parse(url: &str) -> Option<DeepLink> {
    if url.len() > MAX_LINK_BYTES {
        return None;
    }
    let head = url.get(..PREFIX.len())?;
    let query = url.get(PREFIX.len()..)?;
    if !head.eq_ignore_ascii_case(PREFIX) {
        return None;
    }
    let (mut machine, mut session, mut terminal, mut herdr) = (None, None, None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=')?;
        let slot = match key {
            "machine" => &mut machine,
            "session" => &mut session,
            "terminal" => &mut terminal,
            "herdr" => &mut herdr,
            _ => continue,
        };
        if slot.replace(value_of(value)?).is_some() {
            return None;
        }
    }
    let is_mark = |mark: &String| {
        mark.len() == MARK_DIGITS && mark.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    };
    if herdr.as_ref().is_some_and(|mark| !is_mark(mark)) {
        return None;
    }
    Some(DeepLink {
        machine: machine?,
        session,
        terminal: terminal?,
        herdr,
    })
}

/// A query value with its percent escapes read.
fn value_of(text: &str) -> Option<String> {
    let value = crate::terminal_links::percent_decoded(text)?;
    (!value.trim().is_empty()
        && value.len() <= MAX_VALUE_BYTES
        && crate::terminal_links::all_shown(&value))
    .then_some(value)
}

/// The link that `parse` reads back as `link`.
fn written(link: &DeepLink) -> String {
    let mut url = PREFIX.to_owned();
    let session = link.session.as_ref().map(|session| ("session", session));
    let pairs = [("machine", &link.machine)]
        .into_iter()
        .chain(session)
        .chain([("terminal", &link.terminal)])
        .chain(link.herdr.as_ref().map(|mark| ("herdr", mark)));
    for (index, (key, value)) in pairs.enumerate() {
        if index > 0 {
            url.push('&');
        }
        url.push_str(key);
        url.push('=');
        for &byte in value.as_bytes() {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
                url.push(char::from(byte));
            } else {
                // Writing to a String does not fail.
                let _ = write!(url, "%{byte:02X}");
            }
        }
    }
    url
}

/// What a link finds now.
enum Found {
    /// The row whose tap shows the terminal.
    Terminal(SidebarTap, HerdrKind),
    /// The host is not connected yet.
    NotYet,
    /// The host is connected; its list of terminals is on its way.
    Loading,
    Refused(String),
}

/// The one element of `found`; `Err` says whether there were more.
fn only<T>(mut found: Vec<T>) -> Result<T, bool> {
    match found.pop() {
        Some(one) if found.is_empty() => Ok(one),
        more => Err(more.is_some()),
    }
}

impl Smoke {
    /// Takes a link the system handed over, and tries the waiting one again.
    pub(crate) fn poll_deep_link(&mut self, cx: &mut Context<Self>) {
        self.poll_deep_link_at(Instant::now(), cx);
    }

    pub(crate) fn poll_deep_link_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        // The saved hosts are read once, off this thread, at launch.
        if !self.setup.loaded {
            return;
        }
        if let Some(url) = self.deep_links.arrived.take() {
            self.deep_links.waiting = None;
            self.deep_links.over = None;
            match parse(&url) {
                Some(link) => self.open_deep_link(link, now + WAIT, now, cx),
                None => self.refuse_deep_link("it is not a link yebisu made".into(), cx),
            }
        } else if let Some((link, until)) = self.deep_links.waiting.take() {
            // The person went to another host meanwhile.
            let over = self.deep_links.over.take();
            if over.is_some_and(|host| host != self.terminal.reconnect.target) {
                return;
            }
            self.open_deep_link(link, until, now, cx);
        }
    }

    fn open_deep_link(
        &mut self,
        link: DeepLink,
        until: Instant,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        if self.input_modal() || self.native_field_open() || self.new_space_open() {
            self.refuse_deep_link("close the open panel first".into(), cx);
            return;
        }
        match self.find_deep_link(&link) {
            Found::Terminal(tap, kind) => {
                let went = match (&tap, kind) {
                    (
                        SidebarTap::Agent {
                            host,
                            pane,
                            boot,
                            generation,
                        },
                        HerdrKind::Herdr2,
                    ) => self.open_herdr2_row(
                        host,
                        boot,
                        *generation,
                        CoreRow::Agent(pane.clone()),
                        cx,
                    ),
                    _ => self.sidebar_tap(tap),
                };
                match went {
                    Ok(()) => self.show_only_terminal(),
                    Err(error) => self.refuse_deep_link(error.to_string(), cx),
                }
                cx.notify();
            }
            Found::NotYet if now < until && !self.terminal.live.connected => {
                self.deep_links.waiting = Some((link, until));
            }
            Found::Loading if now < until => {
                let shown = &self.terminal;
                self.deep_links.over =
                    (shown.live.connected).then(|| shown.reconnect.target.clone());
                self.deep_links.waiting = Some((link, until));
            }
            Found::NotYet => {
                let machine = &link.machine;
                let says = format!("{machine} is not connected; open the link again when it is");
                self.refuse_deep_link(says, cx);
            }
            Found::Loading => {
                let says = format!("{} did not list its terminals", link.machine);
                self.refuse_deep_link(says, cx);
            }
            Found::Refused(reason) => self.refuse_deep_link(reason, cx),
        }
    }

    fn refuse_deep_link(&mut self, reason: String, cx: &mut Context<Self>) {
        self.notifications
            .set_status(format!("Link not opened: {reason}"));
        cx.notify();
    }

    /// The saved host `machine` names: its destination, or else its name.
    fn deep_link_host(&self, machine: &str) -> Result<String, String> {
        let hosts = &self.setup.hosts;
        if let Some(host) = hosts.iter().find(|host| *host == machine) {
            return Ok(host.clone());
        }
        let named = hosts
            .iter()
            .filter(|host| self.setup.host_name(host).display() == machine)
            .collect();
        only(named).cloned().map_err(|more| match more {
            true => format!("more than one saved host is named {machine}"),
            false => format!("no saved host is named {machine}"),
        })
    }

    /// Where `link` leads now, read from what the app already holds.
    fn find_deep_link(&self, link: &DeepLink) -> Found {
        let host = match self.deep_link_host(&link.machine) {
            Ok(host) => host,
            Err(reason) => return Found::Refused(reason),
        };
        let mut connected = false;
        let mut loading = false;
        let mut untabbed = false;
        // The Herdrs that have the address a link names, but not as the link
        // means it: with another mark, or none.
        let (mut addressed, mut elsewhere) = (Vec::new(), false);
        let mut named = Vec::new();
        for kind in [HerdrKind::Herdr1, HerdrKind::Herdr2] {
            let Some(view) = self
                .terminal_for(&host, kind)
                .filter(|view| view.live.connected && !view.reconnect.suspended)
            else {
                continue;
            };
            let Some(shown) = snapshot(&view.live) else {
                continue;
            };
            connected = true;
            let tap = |pane: String| {
                let tap = SidebarTap::Agent {
                    host: host.clone(),
                    pane,
                    boot: shown.boot_id.clone(),
                    generation: view.link.generation,
                };
                (tap, kind)
            };
            let meant = |identity: &str| link.herdr == Some(herdr_mark(identity));
            if kind == HerdrKind::Herdr1 {
                if link.session.is_some() {
                    continue;
                }
                let meant = meant(&shown.boot_id);
                for row in rows(&view.live) {
                    let Target::Agent(pane) = row.target else {
                        continue;
                    };
                    let name = shown.panes.iter().find(|p| p.pane_id == pane);
                    if pane == link.terminal {
                        if meant {
                            addressed.push(tap(pane));
                        } else {
                            elsewhere = true;
                        }
                    } else if link.herdr.is_none()
                        && name.and_then(|p| p.label.as_ref()) == Some(&link.terminal)
                    {
                        named.push(tap(pane));
                    }
                }
                continue;
            }
            let Some(core) = view.core.as_ref() else {
                continue;
            };
            // Another session would have to be connected first.
            if core.name() != link.session.as_deref().unwrap_or(HERDR2_SESSION) {
                continue;
            }
            let terminals = core.terminals();
            let pane = |address: &str| match &link.session {
                Some(session) => format!("{session}\0{address}"),
                None => address.to_owned(),
            };
            // Showing a terminal that has no tab would make one.
            let sessions = core.sessions(view.live.input_epoch);
            let session = sessions.iter().find(|row| row.name == core.name());
            // The two lists come one after the other.
            loading |= terminals.latest().is_none() || session.is_none();
            let mut in_tab = |address: &str| {
                let tab = session.is_some_and(|row| has_tab(row, address));
                untabbed |= !tab;
                tab
            };
            if terminals.title(&link.terminal).is_some() {
                if !core.core_id().is_some_and(|id| meant(&id)) {
                    elsewhere = true;
                } else if in_tab(&link.terminal) {
                    addressed.push(tap(pane(&link.terminal)));
                }
            }
            let names = match link.herdr {
                Some(_) => Vec::new(),
                None => terminals.named(&link.terminal),
            };
            for address in names {
                if in_tab(&address) {
                    named.push(tap(pane(&address)));
                }
            }
        }
        if addressed.is_empty() && elsewhere {
            let terminal = &link.terminal;
            return Found::Refused(match link.herdr {
                Some(_) => format!(
                    "{terminal} may be another terminal now, as Herdr started anew; copy its link again"
                ),
                None => format!("{terminal} is an address without its Herdr; copy its link again"),
            });
        }
        let found = if addressed.is_empty() {
            named
        } else {
            addressed
        };
        match only(found) {
            Ok((tap, kind)) => Found::Terminal(tap, kind),
            Err(true) => Found::Refused(format!(
                "more than one terminal is named {} on {}",
                link.terminal, link.machine
            )),
            Err(false) if !connected => Found::NotYet,
            Err(false) if loading => Found::Loading,
            Err(false) if untabbed => Found::Refused(format!(
                "{} is in no tab; open it from yebisu",
                link.terminal
            )),
            Err(false) => {
                Found::Refused(format!("no terminal {} on {}", link.terminal, link.machine))
            }
        }
    }

    /// The link to the terminal of an agent row: by the names a person gave,
    /// which outlive its address, when each names one thing; else by its
    /// address and the Herdr that gave it out. `Err` says why there is none.
    pub(crate) fn deep_link_to(&self, id: &AgentIdentity) -> Result<String, &'static str> {
        if !self.setup.hosts.contains(&id.host) {
            return Err("No link: save this host first");
        }
        let name = self.setup.host_name(&id.host).display().to_owned();
        let machine = match self.deep_link_host(&name) {
            Ok(host) if host == id.host => name,
            _ => id.host.clone(),
        };
        let (session, address) = match id.pane.split_once('\0') {
            Some((session, address)) if id.kind == HerdrKind::Herdr2 => (Some(session), address),
            _ => (None, id.pane.as_str()),
        };
        let view = self.terminal_for(&id.host, id.kind);
        let core = view
            .and_then(|view| view.core.as_ref())
            .filter(|core| core.name() == session.unwrap_or(HERDR2_SESSION));
        let named = core.and_then(|core| {
            let terminals = core.terminals();
            terminals
                .name(address)
                .filter(|name| terminals.title(name).is_none() && terminals.named(name).len() == 1)
        });
        let (terminal, herdr) = match named {
            Some(name) => (name, None),
            None => {
                let identity = match id.kind {
                    HerdrKind::Herdr1 => view
                        .and_then(|view| snapshot(&view.live))
                        .map(|shown| shown.boot_id.clone()),
                    // The core of an added machine gives out `box/t7`, and
                    // this one does not say which core that is.
                    HerdrKind::Herdr2 => core
                        .filter(|_| !address.contains('/'))
                        .and_then(|core| core.core_id()),
                };
                let identity = identity.ok_or("No link: give this terminal a name first")?;
                (address.to_owned(), Some(herdr_mark(&identity)))
            }
        };
        let url = written(&DeepLink {
            machine,
            session: session.map(str::to_owned),
            terminal,
            herdr,
        });
        match parse(&url) {
            Some(_) => Ok(url),
            None => Err("No link: a name is too long or has hidden characters"),
        }
    }

    /// Copy Link in an agent row's menu.
    pub(crate) fn copy_deep_link(&mut self, id: &AgentIdentity, cx: &mut Context<Self>) {
        let said = match self.deep_link_to(id) {
            Ok(url) => {
                cx.write_to_clipboard(ClipboardItem::new_string(url));
                "Link copied"
            }
            Err(reason) => reason,
        };
        self.notifications.set_status(said);
        cx.notify();
    }
}

/// Copy Link, the last row of an agent row's menu.
pub(crate) fn copy_link_row(id: AgentIdentity, cx: &mut Context<Smoke>) -> Option<Stateful<Div>> {
    REGISTERED.then(|| copy_row(id, cx))
}

fn copy_row(id: AgentIdentity, cx: &mut Context<Smoke>) -> Stateful<Div> {
    div()
        .id("sidebar-agent-copy-link")
        .debug_selector(|| "sidebar-agent-copy-link".into())
        .role(Role::Button)
        .aria_label("Copy Link")
        .flex()
        .items_center()
        .h(px(metric::MENU_ITEM))
        .px(px(metric::SIDE))
        .menu_hover(true)
        .child("Copy Link")
        .on_click(cx.listener(move |this, _, _, cx| {
            this.shell.sidebar.dismiss_menus();
            this.copy_deep_link(&id, cx);
        }))
}

#[cfg(test)]
#[path = "deep_link_tests.rs"]
mod tests;
