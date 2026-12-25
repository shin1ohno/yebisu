//! The demo herd: made-up machines that need no network (docs/parity.md). The
//! herd is `yebisu_parity::demo`; `link` connects it as a Herdr 2 core, so
//! everything after the dial is the code a real host uses.
//!
//! The demo is never saved: its host is in no list of saved hosts, and every
//! record on disk holds saved hosts only. Its host name never resolves, and
//! the places that reach a host over SSH refuse it before they try
//! (`core::remote`).
mod link;

use super::{HerdrKind, hosts_sheet::sheet_button};
use crate::{app::Smoke, launch_restore::Entry};
use gpui::{AnyElement, Context, Div, Stateful, Window, div, prelude::*, px, rgb};

use super::style::{color, metric, text};
use super::text_size::TextPoints as _;

/// The start button, in the first-run sidebar and the Add host sheet.
const TRY: &str = "Try the demo";
const TRY_DETAIL: &str = "Two made-up computers. No network, nothing is saved.";
/// Ends the demo, in the Hosts sheet and in the host's menu.
pub(crate) const LEAVE: &str = "Leave demo";
/// Why the demo's host has no Edit and no Forward port.
pub(crate) const NO_NETWORK: &str = "The demo has no network";

/// The running demo, if one was started. It outlives its connections, so a
/// Reconnect shows the same herd; a new launch starts without one.
#[derive(Debug, Default)]
pub(crate) struct DemoState {
    herd: Option<link::Herd>,
    /// The saved host that was on screen last. Leaving the demo shows it
    /// again, and the launch record keeps it while the demo is shown.
    before: Option<Entry>,
}

/// Whether `host` is the demo's, which no SSH connection may be tried for.
pub(crate) fn is(host: &str) -> bool {
    host == yebisu_parity::demo::HOST
}

/// The demo's name where its host is shown, `None` for a real host.
pub(crate) fn name(host: &str) -> Option<&'static str> {
    is(host).then_some(yebisu_parity::demo::NAME)
}

impl DemoState {
    pub(crate) fn running(&self) -> bool {
        self.herd.is_some()
    }

    pub(crate) fn before(&self) -> Option<Entry> {
        self.before.clone()
    }

    /// The dial of a Herdr 2 connection: the demo's host reaches the herd in
    /// this app, every other host goes to `dial`.
    pub(crate) fn dial(
        &self,
        dial: fn(&str, &str) -> crate::Result<sheprd_core_client::CoreBackend>,
    ) -> impl FnOnce(&str, &str) -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static
    {
        let herd = self.herd.clone();
        move |host, session| {
            if !is(host) {
                return dial(host, session);
            }
            let ended = || crate::Error::Ssh("The demo has ended".into());
            herd.ok_or_else(ended)?.connect()
        }
    }
}

impl Smoke {
    /// Opens the demo herd, or shows it again when it runs already.
    pub(crate) fn start_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.setup.busy {
            return;
        }
        self.hosts_close(cx);
        self.note_before_demo();
        let host = yebisu_parity::demo::HOST;
        let started = self.shell.demo.running();
        if !started {
            self.shell.demo.herd = Some(link::Herd::start());
        }
        if started && self.host_connected(host) {
            self.select_host_kind(host, HerdrKind::Herdr2);
        } else {
            let session = super::herdr2_frame::HERDR2_SESSION.to_owned();
            // A refused start shows its reason in the terminal's status.
            let _ = self.connect_named_core(host.to_owned(), session, None, cx);
        }
        self.return_keys_to_terminal(window, cx);
        cx.notify();
    }

    /// Ends the demo: its views close, its herd goes, and what was open
    /// before it is shown again; with nothing else open, the first screen.
    pub(crate) fn leave_demo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let host = yebisu_parity::demo::HOST;
        self.hosts_close(cx);
        if self.terminal.reconnect.target == host
            && let Some((next, kind)) = self.host_after_demo()
        {
            self.select_host_kind(&next, kind);
        }
        self.forget_host_connections(host, cx);
        self.shell.demo.herd = None;
        self.return_keys_to_terminal(window, cx);
        cx.notify();
    }

    /// Keeps the saved host on screen; called on every poll, so it is still
    /// known once the demo has taken its place.
    pub(crate) fn note_before_demo(&mut self) {
        if !is(&self.terminal.reconnect.target) {
            self.shell.demo.before = self.shown_entry();
        }
    }

    /// The host that was shown before the demo, else the first in Hosts
    /// order that has a view behind it.
    fn host_after_demo(&self) -> Option<(String, HerdrKind)> {
        // A view the app opened by itself was never the person's choice.
        let view = |host: &String, kind| {
            let view = self.terminal_for(host, kind);
            view.is_some_and(|view| !view.auto_connected)
        };
        let before = self.shell.demo.before.iter();
        let before = before.map(|entry| (&entry.host, entry.kind));
        let hosts = self.setup.hosts.iter();
        let hosts = hosts.flat_map(|h| [HerdrKind::Herdr1, HerdrKind::Herdr2].map(|k| (h, k)));
        let mut open = before.chain(hosts).filter(|(host, kind)| view(host, *kind));
        open.next().map(|(host, kind)| (host.clone(), kind))
    }

    fn demo_button(&self, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        sheet_button(id, TRY, !self.setup.busy, false)
            .on_click(cx.listener(|this, _, window, cx| this.start_demo(window, cx)))
    }

    /// The start button in the first-run screen's sidebar.
    pub(crate) fn first_run_demo(&self, cx: &mut Context<Self>) -> AnyElement {
        self.demo_button("first-run-demo", cx).into_any_element()
    }

    /// The Add host sheet's offer, for a person with no computer at hand.
    pub(crate) fn demo_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        (!self.shell.demo.running()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                .child(
                    self.demo_button("add-host-demo", cx)
                        .relative()
                        .children(crate::qa_ax::mark(crate::qa_ax::ids::DEMO_TRY, TRY)),
                )
                .child(
                    div()
                        .text_points(text::SECONDARY)
                        .text_color(rgb(color::MUTED))
                        .child(TRY_DETAIL),
                )
                .into_any_element()
        })
    }

    /// The Hosts sheet's row of a running demo.
    pub(crate) fn demo_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.shell.demo.running().then(|| {
            let open = sheet_button("host-open-demo", "Open", !self.setup.busy, true)
                .on_click(cx.listener(|this, _, window, cx| this.start_demo(window, cx)));
            let leave = sheet_button("host-leave-demo", LEAVE, true, false)
                .relative()
                .on_click(cx.listener(|this, _, window, cx| this.leave_demo(window, cx)))
                .children(crate::qa_ax::mark(crate::qa_ax::ids::DEMO_LEAVE, LEAVE));
            div()
                .flex()
                .items_center()
                .gap(px(metric::INLINE_GAP))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(yebisu_parity::demo::NAME),
                )
                .child(open)
                .child(leave)
                .into_any_element()
        })
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "demo_tests.rs"]
mod tests;
