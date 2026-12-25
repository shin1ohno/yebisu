//! An address on the pressed terminal's own machine, such as
//! `http://localhost:5173/`. On this iPad `localhost` is the iPad, so the
//! address opens through a port forward of the host whose terminal showed it
//! (docs/port-forward.md). Terminal text never starts a forward: without one
//! the Forward port sheet opens with the port filled in, and its Forward is
//! the user's word for it.
use crate::{
    app::Smoke,
    core::other_machine,
    forwards::State,
    shell::herdr2_frame::session::{one_line, split_pane_identity},
};
use gpui::{Context, Window};
use std::{
    net::Ipv4Addr,
    num::NonZeroU16,
    time::{Duration, Instant},
};
use url::{Host, Url};

/// How long an address waits for its forward to listen.
const WAIT: Duration = Duration::from_secs(60);

/// An address waiting for its forward.
#[derive(Debug)]
pub(crate) struct Page {
    /// The saved host's SSH destination.
    host: String,
    port: NonZeroU16,
    url: String,
    until: Instant,
    /// The sheet is still to be opened, where a window is at hand.
    ask: bool,
}

/// `url` cut around its host and port, which name the machine itself.
struct Loopback<'a> {
    before: &'a str,
    port: NonZeroU16,
    after: &'a str,
}

/// Whether the machine that opens `url` finds itself there, as the URL
/// standard reads the host: `127.1`, `0x7f000001`, `%6cocalhost` and full-width
/// letters name it too.
fn itself(url: &str) -> bool {
    let own = |ip: Ipv4Addr| ip.is_loopback() || ip.is_unspecified();
    let url = Url::parse(url).ok();
    match url.as_ref().and_then(Url::host) {
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost")
        }
        Some(Host::Ipv4(ip)) => own(ip),
        Some(Host::Ipv6(ip)) => {
            ip.is_loopback() || ip.is_unspecified() || ip.to_ipv4_mapped().is_some_and(own)
        }
        None => false,
    }
}

/// The machine that `url`, shown in `pane`, names as its own, when that is
/// not the host of the connection: a Herdr 2 core also shows terminals of the
/// machines it added.
pub(super) fn elsewhere(url: &str, pane: Option<&str>) -> Option<String> {
    let (_, address) = split_pane_identity(pane?);
    let (machine, _) = other_machine(address)?;
    loopback(url).map(|_| one_line(machine))
}

fn loopback(url: &str) -> Option<Loopback<'_>> {
    if !itself(url) {
        return None;
    }
    let start = url.find("://")? + 3;
    let end = url[start..]
        .find(['/', '?', '#'])
        .map_or(url.len(), |at| start + at);
    let start = url[start..end]
        .rfind('@')
        .map_or(start, |at| start + at + 1);
    let port = match url[start..end].rsplit_once(':') {
        Some((_, port)) if !port.is_empty() && !port.ends_with(']') => port.parse().ok()?,
        _ if url[..start].to_ascii_lowercase().starts_with("https") => NonZeroU16::new(443)?,
        _ => NonZeroU16::new(80)?,
    };
    Some(Loopback {
        before: &url[..start],
        port,
        after: &url[end..],
    })
}

/// `url` through a forward listening on `local`.
fn through(url: &str, local: u16) -> Option<String> {
    let Loopback { before, after, .. } = loopback(url)?;
    Some(format!("{before}127.0.0.1:{local}{after}"))
}

impl Smoke {
    /// Takes `url` when it names the pressed terminal's own machine: opens it
    /// through that host's forward, now or once it listens, or asks for one.
    /// `machine` is that machine when only the host's core reaches it: a
    /// forward of the host would show the port of another machine.
    pub(super) fn open_on_host(
        &mut self,
        url: &str,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.forwards.page = None;
        let Some(Loopback { port, .. }) = loopback(url) else {
            return false;
        };
        if let Some(machine) = machine {
            self.link_status(format!(
                "Not opened: port {port} is on {machine} · forward it from there"
            ));
            return true;
        }
        let host = self.terminal.reconnect.target.clone();
        let state = self.forwards.get(&host, port.get()).map(|f| f.state);
        let ask = matches!(state, None | Some(State::Ended(_)));
        self.forwards.page = Some(Page {
            host,
            port,
            url: url.to_owned(),
            until: Instant::now() + WAIT,
            ask,
        });
        if ask {
            cx.notify();
        } else {
            self.link_status(format!("Waiting for port {port} from the host…"));
            self.poll_local_page(cx);
        }
        true
    }

    /// Opens the sheet an address asked for; called by the terminal's render.
    pub(crate) fn ask_for_page_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(page) = self.forwards.page.as_mut().filter(|page| page.ask) else {
            return;
        };
        page.ask = false;
        let (host, port) = (page.host.clone(), page.port);
        self.open_forward_sheet(host.clone(), window, cx);
        if self.shell.forward_sheet.host.as_ref() == Some(&host) {
            self.pick_forward_chip(port.get(), cx);
        } else {
            self.forwards.page = None;
            self.link_status(format!(
                "Not opened: port {port} is on the host · forward it first"
            ));
        }
    }

    /// Whether Forward in the sheet also opens the address that asked for it.
    pub(crate) fn sheet_opens_page(&self) -> bool {
        let page = self.forwards.page.as_ref();
        page.is_some_and(|page| self.shell.forward_sheet.host.as_ref() == Some(&page.host))
    }

    /// Every poll: the waiting address opens once its forward listens, and is
    /// forgotten when the sheet closed without that forward or it ended.
    pub(crate) fn poll_local_page(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.forwards.page.as_ref().filter(|page| !page.ask) else {
            return;
        };
        let (host, port) = (page.host.clone(), page.port.get());
        match self.forwards.get(&host, port).map(|f| f.state) {
            Some(State::Listening { local, .. }) => {
                let Some(url) = self
                    .forwards
                    .page
                    .take()
                    .and_then(|page| through(&page.url, local))
                else {
                    return;
                };
                let hint = self.forwards.open(&host, port).and_then(|(_, hint)| hint);
                if let Some(hint) = hint {
                    self.notifications.set_status(hint);
                }
                let status = format!("Opening port {port} of the host in the browser");
                self.open_system(&url, status, cx);
                cx.notify();
            }
            Some(State::Connecting | State::Paused) if Instant::now() < page.until => {}
            None | Some(State::Ended(_)) if self.sheet_opens_page() => {
                if let Some(page) = &mut self.forwards.page {
                    page.until = Instant::now() + WAIT;
                }
            }
            _ => self.forwards.page = None,
        }
    }
}

#[cfg(test)]
#[path = "../terminal_links_tests/localhost_address.rs"]
mod tests;
