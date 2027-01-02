//! Show File: the file a path in a pane names, on the pane's host (parity
//! #958, #452, #228). Reading needs a tap that names the file: Show File on
//! the link card, or a Command press on a path the pane draws as it is. A
//! link whose text is not its target shows the card first, as a web link does.
use super::{
    Link, Refusal, Target,
    touch::{CHANGED, Card, ReadFrom},
};
use crate::{
    app::Smoke,
    host_files::{HostPath, reader::Ask},
};
use gpui::{Context, Pixels, Point, Window};

pub(crate) const FILE_LABEL: &str = "Show File";

impl Card {
    /// Whether Show File is offered now: a whole path, after the lift.
    pub(crate) fn ready_file(&self) -> bool {
        !self.held && self.names_path() && self.file_problem().is_none()
    }

    /// Why the path names no one file: said by the card and a Command press.
    pub(crate) fn file_problem(&self) -> Option<&'static str> {
        let unproven = match &self.context {
            ReadFrom::Pane(context) => context.link.as_ref().is_some_and(|link| link.unproven),
            ReadFrom::Mod(_) => false,
        };
        match self.path.as_deref() {
            None if unproven => Some("Not opened: a file path whose end is not certain"),
            None => Some("Not opened: a file path with characters that do not show"),
            Some(path) if super::plain::windows_path(path) => {
                Some("Not opened: a path of Windows, which this app cannot read")
            }
            Some(path) if !whole(path) => Some("Not opened: a file path whose folder is not known"),
            Some(_) => None,
        }
    }
}

/// The machine a file link names, unless it is the pane's own host by the
/// first part of its name (`devbox` for `me@devbox.example`) or this device's
/// word for itself. An IP address counts whole.
pub(super) fn other_machine_named(text: &str, host: &str) -> Option<String> {
    let named = super::copy::machine(text)?;
    let first = short_name(&named);
    (first != "localhost" && first != short_name(host)).then_some(named)
}

fn short_name(host: &str) -> String {
    let host = host.rsplit_once('@').map_or(host, |(_, host)| host);
    let bare = match host.strip_prefix('[').and_then(|h| h.split_once(']')) {
        Some((address, _)) => address,
        None => match host.split_once(':') {
            Some((name, port)) if !port.contains(':') => name,
            _ => host,
        },
    };
    if let Ok(address) = bare.parse::<std::net::IpAddr>() {
        return address.to_string();
    }
    bare.split('.').next().unwrap_or(bare).to_lowercase()
}

/// A path that means the same file from any folder.
fn whole(path: &str) -> bool {
    path.starts_with('/') || path.starts_with("~/")
}

impl Smoke {
    /// The file `card` names and its line, or why it cannot be shown.
    pub(super) fn host_file(&self, card: &Card) -> Result<(HostPath, Option<usize>), &'static str> {
        // A mod's text names no file of a host.
        let ReadFrom::Pane(context) = &card.context else {
            return Err("Not opened: a file path");
        };
        let path = match (card.file_problem(), &card.path) {
            (None, Some(path)) => path,
            (problem, _) => return Err(problem.unwrap_or("Not opened: a file path")),
        };
        let pane = context.pane.as_ref().map(|(pane, ..)| pane.as_str());
        if self.pane_files(pane).is_err() {
            return Err("Not opened: a file path on another machine of this host");
        }
        if crate::shell::demo::is(&context.host) {
            return Err("Not opened: a file path, but the demo has no files");
        }
        if !self.setup.hosts.contains(&context.host) {
            return Err("Not opened: a file path on a host that is not saved");
        }
        let path =
            HostPath::resolve(path, None).map_err(|_| "Not opened: a path too long to read")?;
        let line = card.destination.as_deref().and_then(super::copy::line);
        Ok((path, line))
    }

    /// A Command press on a path at `at`: opens the file, or says why not.
    pub(super) fn command_path(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.url_card_show(at, false, window, cx) {
            return self.refuse_link(&Refusal::Path);
        }
        // The card read the link; only one whose target is hidden stays.
        let hidden = |card: &Card| card.label.is_some() || card.machine.is_some();
        let card = self.terminal.url_actions.card.take_if(|card| !hidden(card));
        if let Some(card) = card {
            // The press would give the terminal the focus after the sheet.
            window.prevent_default();
            self.show_file(&card, window, cx);
        }
    }

    /// Show File, for the card `token` named when it was drawn.
    pub(crate) fn url_card_file(
        &mut self,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.url_card_waits(window) {
            return;
        }
        let actions = &mut self.terminal.url_actions;
        let ready = actions
            .card
            .take_if(|card| card.token == token && card.ready_file());
        let Some(card) = ready else {
            actions.stale += 1;
            crate::qa_ax::count("url_card_stale");
            return;
        };
        if self.url_card_current(&card, Some(window)) {
            self.show_file(&card, window, cx);
        } else {
            self.link_status(CHANGED.into());
        }
        cx.notify();
    }

    fn show_file(&mut self, card: &Card, window: &mut Window, cx: &mut Context<Self>) {
        match self.host_file(card) {
            Ok((path, line)) => {
                if !self.open_files_at(Ask::File(path), line, window, cx) {
                    self.refuse_link_as("Not opened: no connection to the host");
                }
            }
            Err(reason) => self.refuse_link_as(reason),
        }
        cx.notify();
    }
}

/// Whether `link` names a file path.
pub(super) fn names_path(link: &Link) -> bool {
    link.target == Target::Refused(Refusal::Path)
}
