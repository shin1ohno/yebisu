//! An address on the pressed terminal's own machine, such as
//! `http://localhost:5173/`. On this iPad `localhost` is the iPad, so the
//! address opens through a port forward of the host whose terminal showed it
//! (docs/port-forward.md). Terminal text never starts a forward: without one
//! the Forward port sheet opens with the port filled in, and its Forward is
//! the user's word for it.
use super::plain;
use crate::{app::Smoke, forwards::State};
use gpui::{Context, Window};
use std::{
    net::{Ipv4Addr, Ipv6Addr},
    num::NonZeroU16,
    time::{Duration, Instant},
};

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

/// The IPv4 address a browser reads in a host of numbers, as the URL standard
/// does: `127.1`, `0x7f000001` and `0` are addresses too.
fn ipv4(name: &str) -> Option<Ipv4Addr> {
    let parts = name.split('.').map(|part| {
        let hex = part.strip_prefix("0x");
        let octal = part.strip_prefix('0').filter(|rest| !rest.is_empty());
        let (digits, radix) = match (hex, octal) {
            (Some(""), _) => return Some(0),
            (Some(hex), _) => (hex, 16),
            (None, Some(octal)) => (octal, 8),
            (None, None) => (part, 10),
        };
        let digits = Some(digits).filter(|digits| !digits.starts_with('+'))?;
        u32::from_str_radix(digits, radix).ok()
    });
    let parts = parts.collect::<Option<Vec<_>>>()?;
    let (last, before) = parts.split_last().filter(|(_, before)| before.len() < 4)?;
    let mut address = 0;
    for (part, shift) in before.iter().zip([24, 16, 8]) {
        address |= u32::from(u8::try_from(*part).ok()?) << shift;
    }
    let room = u32::MAX >> (8 * before.len());
    (*last <= room).then(|| Ipv4Addr::from(address | last))
}

/// Whether the machine that opens `name` finds itself there.
fn itself(name: &str) -> bool {
    let own = |ip: Ipv4Addr| ip.is_loopback() || ip.is_unspecified();
    name == "localhost"
        || name.ends_with(".localhost")
        || ipv4(name).is_some_and(own)
        || name.parse::<Ipv6Addr>().is_ok_and(|ip| {
            ip.is_loopback() || ip.is_unspecified() || ip.to_ipv4_mapped().is_some_and(own)
        })
}

fn loopback(url: &str) -> Option<Loopback<'_>> {
    let host = plain::host(url)?;
    let name = host.trim_end_matches('.').to_ascii_lowercase();
    if !itself(&name) {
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
    pub(super) fn open_on_host(&mut self, url: &str, cx: &mut Context<Self>) -> bool {
        self.forwards.page = None;
        let Some(Loopback { port, .. }) = loopback(url) else {
            return false;
        };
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
