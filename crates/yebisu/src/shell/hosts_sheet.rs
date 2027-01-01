//! L7: the Hosts sheet and the first-run screen (S-14). Owner: L7.
//!
//! The sheet lists the saved hosts, opens the three-step Add host sheet, and
//! shows this iPad's public key. `HostsSheetState` holds the rules (what
//! opens when, how a job reply moves the flow); `view` draws it and
//! `actions` starts the background jobs. Every rule is tested on the state,
//! not through pixels.
use super::{
    HerdrKind,
    add_host::{AddHostSession, AddHostStep, ScanOutcome, SheetMode},
};
use crate::{app::Smoke, setup::Reply};
use gpui::{AnyElement, Context, Window};
use sheprd_client::ssh::HostKeyScan;

mod actions;
mod connect_errors;
pub(crate) mod connect_scan;
pub(crate) mod delete;
mod delete_view;
mod escape;
mod field_paint;
mod field_selection;
pub(crate) mod first_run;
pub(crate) mod host_state;
mod host_suggestions;
mod host_transfer;
mod install_guide;
mod job_focus;
mod jump_lines_view;
pub(crate) mod jump_rows;
mod load_failed;
mod name_field;
#[path = "../nearby/mod.rs"]
mod nearby;
mod nearby_view;
pub(crate) mod options_env;
mod options_et;
pub(in crate::shell) mod options_field;
pub(crate) mod options_summary;
mod options_view;
mod running_only;
mod setup_command;
mod suggest;
mod view;
pub(crate) use view::button as sheet_button;

#[cfg(target_os = "ios")]
pub(crate) use connect_errors::stored_chain;
pub(crate) use connect_errors::{connect_error, saved_chain, tunnel_error};
pub(crate) use field_paint::FieldPaint;
/// The script a look on a saved host sends, for the wrapper's test.
#[cfg(test)]
pub(crate) fn lookup_script() -> &'static str {
    nearby::lookup::COMMAND
}
pub(crate) use options_field::{FieldKind, OptionsField};

/// Developer controls live in the Hosts sheet and only in a Simulator build.
pub(crate) const fn developer_buttons_allowed(ios: bool, simulator: bool) -> bool {
    ios && simulator
}

/// Labels of the developer controls for a build; empty outside the Simulator.
pub(crate) fn developer_items(allowed: bool) -> Vec<&'static str> {
    if allowed {
        vec![
            "Developer: simulate save failure",
            "Developer: P0 rendering check",
        ]
    } else {
        Vec::new()
    }
}

pub(crate) const DEVELOPER_BUTTONS: bool =
    developer_buttons_allowed(cfg!(target_os = "ios"), cfg!(target_abi = "sim"));

#[derive(Debug, Default)]
pub(crate) struct HostsSheetState {
    /// The host list sheet is open.
    pub(crate) list_open: bool,
    /// The Add host sheet, when open. It sits over the list.
    pub(crate) add: Option<AddHostSession>,
    name: Option<gpui::Entity<name_field::NameField>>,
    /// The SSH options field of the open Add host or Edit host sheet.
    options: Option<gpui::Entity<OptionsField>>,
    /// The open Edit host sheet's Herdr 2 transport (E2b).
    et: options_et::EtEdit,
    running_only: running_only::RunningOnly,
    /// The open Edit host sheet's variables for new terminals.
    pub(crate) env: options_env::EnvEdit,
    /// The jump hosts' lines the worker made for the open sheet.
    pub(crate) lines: jump_lines_view::LineCache,
    /// The Host field as last drawn; its text is `Smoke::setup_input`.
    pub(crate) host_field: FieldPaint,
    nearby: nearby_view::NearbySheet,
    /// The machines found in a pasted config or on a saved host.
    sources: suggest::Sources,
    /// The first-run auto-open already happened (it happens once).
    pub(crate) auto_opened: bool,
    /// Add host was closed on an earlier launch: it stays closed.
    pub(crate) first_run: first_run::FirstRun,
    /// Escape for the sheets (`escape.rs`), from the first draw on.
    escape: escape::EscapeKey,
    /// The sheet was opened over a connected terminal (footer Hosts); any other
    /// sheet belongs to the first-run frame and closes when a terminal opens.
    pub(crate) over_terminal: bool,
    /// A terminal was open since the first-run frame was last drawn.
    pub(crate) saw_terminal: bool,
    /// Sign-in found a Herdr to open; the view opens it after the reply.
    pub(crate) pending_open: Option<HerdrKind>,
    /// The open Delete Host confirmation (#250).
    pub(crate) delete: Option<delete::DeleteConfirm>,
    /// Each Hosts row's sideways scroll (a left swipe shows its Delete).
    pub(crate) swipes: delete::Swipes,
    /// Which saved hosts answer.
    pub(crate) states: host_state::HostStates,
}

impl HostsSheetState {
    pub(crate) fn open_list(&mut self) {
        self.list_open = true;
        self.states.opened();
    }

    pub(crate) fn open_add(&mut self, mode: SheetMode, host: &str) {
        self.delete = None;
        self.swipes.close_all();
        self.name = None;
        self.options = None;
        self.et.reset();
        self.running_only.reset();
        self.env.reset();
        self.lines.forget();
        self.nearby.reset();
        self.sources = suggest::Sources::default();
        self.add = Some(AddHostSession::new(mode, host));
    }

    pub(crate) fn close(&mut self) {
        self.list_open = false;
        self.states.closed();
        self.add = None;
        self.delete = None;
        self.swipes.close_all();
        self.name = None;
        self.options = None;
        self.et.reset();
        self.running_only.reset();
        self.env.reset();
        self.lines.forget();
        self.nearby.reset();
        self.sources = suggest::Sources::default();
        self.over_terminal = false;
    }

    /// Called every frame. A sheet of the first-run frame does not stay on
    /// top of a terminal that opened behind it.
    pub(crate) fn note_terminal(&mut self, open: bool) {
        if !open {
            return;
        }
        self.saw_terminal = true;
        if self.visible() && !self.over_terminal {
            self.close();
        }
    }

    pub(crate) fn visible(&self) -> bool {
        self.list_open || self.add.is_some()
    }

    /// With no host saved the Add host sheet opens by itself, once, after the
    /// startup load answered, unless it was closed on an earlier launch; with
    /// hosts saved the list opens instead. The same happens again when a
    /// terminal that was open has closed.
    pub(crate) fn auto_open(&mut self, loaded: bool, host_count: usize) -> bool {
        let returning = std::mem::take(&mut self.saw_terminal);
        if returning {
            self.auto_opened = false;
        }
        if self.auto_opened || !(loaded || returning) {
            return false;
        }
        if host_count == 0 {
            // Not read yet: ask again on the next frame.
            let Some(closed) = self.first_run.closed() else {
                self.saw_terminal = returning;
                return false;
            };
            self.auto_opened = true;
            if closed {
                return false;
            }
            self.open_add(SheetMode::Add, "");
        } else {
            self.auto_opened = true;
            self.open_list();
        }
        true
    }

    /// The saved hosts could not be read: the list opens by itself, once, to
    /// say so. It is neither a first run nor an empty list, so `auto_open`
    /// has nothing to do after this.
    pub(crate) fn auto_open_failed(&mut self) {
        if std::mem::take(&mut self.saw_terminal) {
            self.auto_opened = false;
        }
        if !std::mem::replace(&mut self.auto_opened, true) {
            self.open_list();
        }
    }

    /// Reading them again worked: `auto_open` decides anew what opens, unless
    /// the user is in a sheet of their own.
    pub(crate) fn hosts_known_again(&mut self) {
        if self.add.is_none() && !self.over_terminal {
            self.close();
            self.auto_opened = false;
        }
    }

    /// Move the Add host flow with a finished background job. Replies for a
    /// job the user cancelled never get here (`Setup::epoch`); a scan reply
    /// for other options than the scan on screen is dropped by the flow.
    pub(crate) fn observe(&mut self, result: &crate::Result<Reply>) {
        let Some(session) = self.add.as_mut() else {
            return;
        };
        match result {
            Ok(Reply::Scanned(target, options, scan, fingerprints)) => {
                let outcome = match scan {
                    HostKeyScan::New(_) => ScanOutcome::New {
                        fingerprint: fingerprints.clone(),
                    },
                    HostKeyScan::Trusted => ScanOutcome::Pinned {
                        fingerprint: fingerprints.clone(),
                    },
                    HostKeyScan::Refused(failure) => ScanOutcome::Failed(
                        connect_errors::scan_text(*failure, &options.jumps, target),
                    ),
                };
                session.finish_bound_scan(target, options, outcome);
            }
            Ok(Reply::Mismatch {
                target,
                options,
                expected,
                seen,
            }) => session.finish_bound_scan(
                target,
                options,
                ScanOutcome::Mismatch {
                    expected: expected.clone(),
                    seen: seen.clone(),
                },
            ),
            Ok(Reply::Saved(..)) => session.finish_trust(Ok(())),
            Ok(Reply::SignedIn(_, _, probe)) => {
                self.pending_open = session.finish_sign_in(Ok(*probe));
            }
            Ok(_) => {}
            Err(error) => {
                let reason = error.to_string();
                if session.signing_in {
                    session.key_refused = matches!(error, crate::Error::UntrustedHost);
                    self.pending_open = session.finish_sign_in(Err(reason));
                } else if session.flow.scanning && session.flow.step == AddHostStep::Trust {
                    session.finish_trust(Err(reason));
                } else if session.flow.scanning {
                    let target = session.flow.typed_host.trim().to_owned();
                    session.finish_scan(&target, ScanOutcome::Failed(reason));
                }
            }
        }
    }
}

impl Smoke {
    /// Footer Hosts: open the host list. `true` means handled.
    pub(crate) fn open_hosts(&mut self, cx: &mut Context<Self>) -> bool {
        self.shell.hosts_sheet.open_list();
        self.shell.hosts_sheet.states.tapped();
        self.shell.hosts_sheet.over_terminal = self.terminal.open;
        self.hosts_sheet_takes_input();
        cx.notify();
        true
    }

    /// The Hosts or Add host sheet is on screen. Integrator files that guard
    /// terminal input with `settings_modal` should guard with this too.
    pub(crate) fn hosts_sheet_modal(&self) -> bool {
        self.shell.hosts_sheet.visible() && self.terminal.open
    }

    pub(crate) fn render_hosts_sheet(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.install_hosts_escape(window, cx);
        self.release_focus_during_job(window, cx);
        self.draw_hosts_sheet(window, cx)
    }

    /// The empty frame (and, through `render_hosts_sheet`, the sheet over it)
    /// whenever no terminal is open. `None` only while a terminal is open.
    pub(crate) fn render_first_run(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.draw_first_run(window, cx)
    }

    /// Reply hook: called after `Setup::apply`, opens the Herdr sign-in found.
    pub(crate) fn open_pending_herdr(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.shell.hosts_sheet.pending_open.take() else {
            return;
        };
        if let Some(session) = &self.shell.hosts_sheet.add {
            let host = session.flow.typed_host.trim().to_owned();
            self.setup_input.set_text(host);
        }
        self.shell.hosts_sheet.close();
        match kind {
            HerdrKind::Herdr1 => self.connect_terminal(cx),
            HerdrKind::Herdr2 => self.connect_core(cx),
        }
    }
}

#[cfg(test)]
#[path = "hosts_sheet_tests.rs"]
mod tests;
