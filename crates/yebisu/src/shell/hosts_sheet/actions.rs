//! What each tap in the Hosts and Add host sheets starts. The rules are in
//! `AddHostFlow`; these functions only check them and start the jobs.
use crate::{app::Smoke, setup::Job, shell::add_host::SheetMode};
use gpui::Context;
use std::{cell::Cell, rc::Rc};

impl Smoke {
    /// The sheet takes text input away from a terminal that is still open.
    pub(super) fn hosts_sheet_takes_input(&mut self) {
        if !self.terminal.open {
            return;
        }
        self.actions.palette.retire();
        self.actions.consumed.clear();
        self.terminal.input.detach();
        self.terminal.input.fence();
    }

    pub(crate) fn hosts_open_add(&mut self, mode: SheetMode, host: &str, cx: &mut Context<Self>) {
        if self.setup.busy {
            return;
        }
        self.setup.epoch = self.setup.epoch.wrapping_add(1);
        self.setup.pending = None;
        self.setup.fingerprints.clear();
        self.setup_input.set_text(host.to_owned());
        let over_terminal = self.shell.hosts_sheet.over_terminal || self.terminal.open;
        self.shell.hosts_sheet.open_add(mode, host);
        self.hosts_open_options(mode, host);
        self.et_open(mode, host, cx);
        self.running_only_open(mode, host, cx);
        self.env_open(mode, host, cx);
        self.shell.hosts_sheet.over_terminal = over_terminal;
        self.hosts_sheet_takes_input();
        cx.notify();
        // A saved host is already trusted: Open signs in at once.
        if mode == SheetMode::Open {
            self.hosts_sign_in(cx);
        } else {
            self.read_device_key(cx);
        }
    }

    pub(crate) fn hosts_close(&mut self, cx: &mut Context<Self>) {
        let in_flight = self
            .shell
            .hosts_sheet
            .add
            .as_ref()
            .is_some_and(|session| session.flow.scanning || session.signing_in);
        if in_flight && self.setup.busy {
            self.setup.busy = false;
        }
        // Dismissal also invalidates a deferred device-key read after sign-in.
        if !self.setup.busy && self.shell.hosts_sheet.add.is_some() {
            self.setup.epoch = self.setup.epoch.wrapping_add(1);
        }
        self.note_first_run_closed(cx);
        self.shell.hosts_sheet.close();
        // Keys went to the sheet while it was open (shell/footer/keys.rs).
        if self.terminal.open {
            self.terminal.needs_focus = true;
        }
        cx.notify();
    }

    /// The host field is `setup_input`; the flow follows it until a job runs
    /// or the host is trusted, then the field follows the flow.
    pub(crate) fn hosts_sync_field(&mut self) {
        let Some(session) = self.shell.hosts_sheet.add.as_mut() else {
            return;
        };
        let text = self.setup_input.text.clone();
        // Once edited, the field is the person's, also if it reads the same.
        let nearby = &mut self.shell.hosts_sheet.nearby;
        nearby.filled = nearby.filled.take().filter(|(wrote, _)| *wrote == text);
        if !session.flow.edit_host(&text) && session.flow.typed_host != text {
            self.setup_input.set_text(session.flow.typed_host.clone());
        }
    }

    pub(crate) fn hosts_scan(&mut self, cx: &mut Context<Self>) {
        self.hosts_sync_field();
        self.hosts_sync_options(cx);
        if self.setup.busy || self.nearby_needs_username() {
            return;
        }
        // The scan goes through the typed route (C1.7), bound to it.
        let Some((target, pending)) = self
            .shell
            .hosts_sheet
            .add
            .as_mut()
            .and_then(|session| session.begin_scan().zip(session.pending()))
        else {
            return;
        };
        self.start_job(Job::Scan(target, pending), cx);
    }

    pub(crate) fn hosts_cancel_scan(&mut self, cx: &mut Context<Self>) {
        let Some(session) = self.shell.hosts_sheet.add.as_mut() else {
            return;
        };
        if !session.flow.scanning || !self.setup.busy {
            return;
        }
        session.cancel_scan();
        self.setup.busy = false;
        self.setup.epoch = self.setup.epoch.wrapping_add(1);
        cx.notify();
    }

    pub(crate) fn hosts_trust(&mut self, cx: &mut Context<Self>) {
        self.hosts_sync_field();
        if self.setup.busy {
            return;
        }
        // Trust saves the options the scan used (review N11).
        let (typed, pending) = match self.shell.hosts_sheet.add.as_ref() {
            Some(session) if session.flow.can_trust() => match session.pending() {
                Some(pending) => (session.flow.typed_host.trim().to_owned(), pending),
                None => return,
            },
            _ => return,
        };
        // Keep trust bound to the scanned target (app_setup.rs history).
        let Some((target, key)) = self.setup.pending.take() else {
            return;
        };
        if target != typed {
            return;
        }
        let started = self
            .shell
            .hosts_sheet
            .add
            .as_mut()
            .is_some_and(|session| session.flow.begin_trust());
        if started {
            let name = self.host_name_to_save(&target, cx);
            self.start_job(Job::Trust(target, key, name, pending), cx);
        }
    }

    pub(crate) fn hosts_reject_key(&mut self, cx: &mut Context<Self>) {
        if let Some(session) = self.shell.hosts_sheet.add.as_mut() {
            session.flow.reject_key();
        }
        self.setup.pending = None;
        self.setup.fingerprints.clear();
        cx.notify();
    }

    pub(crate) fn hosts_sign_in(&mut self, cx: &mut Context<Self>) {
        self.hosts_sync_field();
        if self.setup.busy {
            return;
        }
        // Typed options are saved only after the sign-in succeeds (§3.8).
        let Some((target, pending)) = self.shell.hosts_sheet.add.as_mut().and_then(|session| {
            let pending = session.pending()?;
            session.begin_sign_in().map(|target| (target, pending))
        }) else {
            return;
        };
        let open = self.hosts_open_signing_in();
        if open {
            // Retry supersedes a key read still waiting for the previous attempt.
            self.setup.epoch = self.setup.epoch.wrapping_add(1);
            self.hosts_read_key_after_sign_in(cx);
        }
        self.setup_input.set_text(target.clone());
        let name = self.host_name_to_save(&target, cx);
        self.start_job(Job::Authenticate(target, name, pending), cx);
    }

    fn host_name_to_save(&self, target: &str, cx: &Context<Self>) -> Option<String> {
        self.shell
            .hosts_sheet
            .name
            .as_ref()?
            .read(cx)
            .name_to_save(target)
    }

    pub(super) fn hosts_open_signing_in(&self) -> bool {
        self.shell
            .hosts_sheet
            .add
            .as_ref()
            .is_some_and(|session| session.mode == SheetMode::Open && session.signing_in)
    }

    fn hosts_read_key_after_sign_in(&self, cx: &mut Context<Self>) {
        let epoch = self.setup.epoch;
        let subscription = Rc::new(Cell::new(None));
        let cancel = Rc::clone(&subscription);
        // The setup reply and the key owner's worker completion both notify this entity.
        subscription.set(Some(cx.observe_self(move |this, cx| {
            if this.setup.epoch != epoch {
                drop(cancel.take());
            } else if !this.setup.busy
                && !this.settings.as_ref().is_some_and(|host| host.keys.busy())
            {
                // Unknown can still have a replacement worker running. Only reconcile
                // once the owner is idle, and consume this observer before reading.
                drop(cancel.take());
                this.read_device_key(cx);
            }
        })));
    }
}
