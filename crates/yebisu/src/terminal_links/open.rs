//! The press that opens a link: a tap or pointer click on a pane with
//! Command held. A finger's tap reaches GPUI without modifiers, so Command
//! is read from the window too, which hardware keyboard presses keep current
//! (`ModifiersChanged`); a pointer click carries its own.
//!
//! A press it takes reaches nothing else: no focus change, no selection, no
//! keyboard request and no byte for the terminal. A press it does not take
//! (no Command, or no link under it) goes on as before.
use super::{
    Link, Refusal, Target, localhost::elsewhere, pane_hyperlink_at, plain, preview::hidden_target,
    touch::pane_identity,
};
use crate::{actions::KeyStatus, app::Smoke};
use gpui::{Context, MouseDownEvent, Pixels, Point, Window};
use sha2::{Digest, Sha256};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::sync::Arc;

/// The shown frame a press read, the frame cell under it, and the link
/// there, if any.
type Pressed = (Arc<PaneSurfaceFrame>, (u16, u16), Option<Link>);

impl Smoke {
    /// Takes a press with Command held over a link in a pane: opens a web
    /// address in the default browser, or says in the status line why the
    /// link opens nothing. Returns whether it took the press.
    pub(crate) fn command_press(
        &mut self,
        event: &MouseDownEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // The window's Command counts only while the keyboard has spoken
        // since the scene last became active (`Hover::trusts_keyboard`).
        let keyboard = self.terminal.link_hover.trusts_keyboard() && window.modifiers().platform;
        if !(event.modifiers.platform || keyboard) {
            return false;
        }
        let Some((surface, cell, link)) = self.link_at(event.position) else {
            return false;
        };
        match link {
            Some(Link {
                target: Target::Web(_),
                unproven: true,
                ..
            }) => {
                if self.resolve_link(&surface, cell, super::resolve::Purpose::CommandOpen) {
                    self.link_status("Checking where the address ends…".into());
                } else {
                    self.refuse_link(&Refusal::Unproven);
                }
            }
            // A label that is not the address, with no preview of it beside
            // the pointer: the card names the address and asks first.
            Some(ref link)
                if hidden_target(&surface, link).is_some_and(|target| {
                    self.terminal.link_hover.previewed.as_deref() != Some(target)
                }) =>
            {
                return self.url_card_show(event.position, false, window, cx);
            }
            // The card names the terminal first: its address says little.
            Some(Link {
                target: Target::Terminal(_),
                ..
            }) => return self.url_card_show(event.position, false, window, cx),
            // Read across rows and not unproven: a wrap Herdr 2's soft-wrap
            // marks proved, which no row shows whole.
            Some(Link {
                target: Target::Web(url),
                continued,
                ..
            }) => {
                let whole = (!continued.is_empty()).then_some(url.as_str());
                let pane = pane_identity(&surface, cell);
                let machine = elsewhere(&url, pane.as_ref().map(|(pane, ..)| pane.as_str()));
                self.open_web_link(&url, whole, machine.as_deref(), cx)
            }
            Some(Link {
                target: Target::Refused(refusal),
                ..
            }) => self.refuse_link(&refusal),
            // An explicit hyperlink whose target is not in the frame's table.
            None if pane_hyperlink_at(&surface, cell.0, cell.1) => {
                self.refuse_link(&Refusal::Malformed)
            }
            None => return false,
        }
        cx.notify();
        true
    }

    /// The shown frame, the cell under `position`, and the link there.
    pub(crate) fn link_at(&self, position: Point<Pixels>) -> Option<Pressed> {
        let (_, surface) = self.terminal.coherent_frame()?;
        let (column, row) = self.terminal.geometry.cell_at(&surface, position, None)?;
        // QA: where the press read, against which frame.
        crate::qa_ax::report("url_press", || {
            serde_json::json!({
                "point": [f32::from(position.x), f32::from(position.y)],
                "cell": [column, row],
                "surface": surface.surface_revision,
                "projection": surface.projection_revision,
                "boot": surface.boot_id,
                "text": surface.frame.cells.iter()
                    .skip(usize::from(row) * usize::from(surface.frame.width))
                    .take(usize::from(surface.frame.width))
                    .map(|cell| cell.symbol.as_str())
                    .collect::<String>(),
            })
        });
        let link = self.terminal.read_link(&surface, column, row);
        Some((surface, (column, row), link))
    }

    pub(super) fn link_status(&mut self, text: String) {
        self.actions.key_status = Some(KeyStatus::new(text, &self.terminal, self.board.selection));
    }

    /// Opens `url`; `joined` is the whole address when Herdr, or a Herdr 2
    /// frame's soft-wrap marks, proved that it wraps, which the status line
    /// then shows, since no row shows it whole. An address on the host itself
    /// opens through a port forward; `machine` is the machine of the terminal
    /// that showed it, when the host only reaches it (`localhost.rs`).
    pub(crate) fn open_web_link(
        &mut self,
        url: &str,
        joined: Option<&str>,
        machine: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        if self.open_on_host(url, machine, cx) {
            return;
        }
        let host = plain::host(url).unwrap_or_default();
        let status = match joined {
            Some(whole) => format!("Opening {whole}"),
            None => format!("Opening {host} in the browser"),
        };
        self.open_system(url, status, cx);
    }

    /// Hands `url` to the system and says `status`.
    pub(super) fn open_system(&mut self, url: &str, status: String, cx: &mut Context<Self>) {
        // GPUI's platform open: on iPadOS UIKit's
        // `openURL:options:completionHandler:` on the main thread (herdr-uikit
        // platform/system.rs), which returns at once; the system opens the
        // default browser. The address is passed as shown, never to a shell.
        cx.open_url(url);
        let host = plain::host(url).unwrap_or_default().to_owned();
        self.link_status(status);
        let digest = digest(url);
        // The app's own receipt of the request it made, for the Simulator
        // XCTest; the log names the host only, as the path may hold a token.
        crate::qa_ax::count("url_open");
        crate::qa_ax::report(
            "url_open_last",
            || serde_json::json!({"url": url, "sha256": digest, "host": host}),
        );
        self.observation.record(serde_json::json!({
            "kind": "url-open",
            "host": host,
            "bytes": url.len(),
            "sha256": digest,
        }));
    }

    /// Opens the address of a link in a mod's text, with the checks and the
    /// status line of a link in a pane.
    pub(crate) fn open_mod_link(&mut self, url: &str, cx: &mut Context<Self>) {
        match plain::web(url).map(plain::target) {
            Some(Target::Web(url)) => self.open_web_link(&url, None, None, cx),
            Some(Target::Refused(refusal)) => self.refuse_link(&refusal),
            Some(Target::Terminal(_)) | None => self.refuse_link(&Refusal::Malformed),
        }
    }

    pub(super) fn refuse_link(&mut self, refusal: &Refusal) {
        let reason = refusal.reason();
        crate::qa_ax::count("url_refused");
        crate::qa_ax::report("url_refused_last", || serde_json::json!(reason));
        self.observation
            .record(serde_json::json!({"kind": "url-refused", "reason": reason}));
        self.link_status(reason);
    }
}

/// The SHA-256 of `url`, in lower-case hex: what logs name instead of it.
pub(super) fn digest(url: &str) -> String {
    Sha256::digest(url.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}
