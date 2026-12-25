//! Escape closes the Hosts and Add host sheets, as it closes Settings, New
//! space and Forward port. It is taken before any field sees it: the focus is
//! in the Host, Name or Options field, in the sheet or nowhere.
use super::super::add_host::SheetMode;
use crate::app::Smoke;
use gpui::{Context, Subscription, Window};

/// The interceptor, once installed.
#[derive(Default)]
pub(super) struct EscapeKey(Option<Subscription>);

impl std::fmt::Debug for EscapeKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("EscapeKey")
    }
}

impl Smoke {
    pub(super) fn install_hosts_escape(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.shell.hosts_sheet.escape.0.is_some() {
            return;
        }
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        self.shell.hosts_sheet.escape.0 =
            Some(cx.intercept_keystrokes(move |event, window, app| {
                if window.window_handle() != owner
                    || event.keystroke.key != "escape"
                    || event.keystroke.modifiers.modified()
                {
                    return;
                }
                let _ = view.update(app, |this, cx| {
                    if this.escape_hosts(window, cx) {
                        // The key's repeats and release are not the terminal's.
                        this.actions.consumed.insert("escape".into());
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                });
            }));
    }

    /// True when the key was the sheet's: one layer closed.
    fn escape_hosts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let sheet = &self.shell.hosts_sheet;
        // Settings may cover the sheet. A composition cancels first, and a
        // running job has its own Cancel.
        let composing = self.setup_input.marked.is_some()
            || sheet.name.as_ref().is_some_and(|f| f.read(cx).composing())
            || sheet
                .options
                .as_ref()
                .is_some_and(|f| f.read(cx).composing());
        if !sheet.visible() || self.settings_modal || self.setup.busy || composing {
            return false;
        }
        if sheet.delete.is_some() {
            self.hosts_cancel_delete(cx);
        } else {
            self.hosts_close(cx);
            window.dismiss_virtual_keyboard();
            self.return_keys_to_terminal(window, cx);
        }
        true
    }

    /// Closing Add host with no host saved, however it is closed: the user
    /// has seen it, and the empty frame keeps its Add host button.
    pub(super) fn note_first_run_closed(&mut self, cx: &mut Context<Self>) {
        let adding = self
            .shell
            .hosts_sheet
            .add
            .as_ref()
            .is_some_and(|session| session.mode == SheetMode::Add);
        if !adding || !self.setup.loaded || !self.setup.hosts.is_empty() {
            return;
        }
        if let Some(write) = self.shell.hosts_sheet.first_run.dismiss() {
            cx.background_executor()
                .spawn(async move { write() })
                .detach();
        }
    }

    /// Launch: read the marker off the UI thread (`app.rs`, with `Job::Load`).
    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn read_first_run(&mut self, cx: &mut Context<Self>) {
        // A Simulator check expects the sheet on every launch.
        if crate::launch_restore::qa_launch() {
            return;
        }
        let Some(root) = sheprd_client::local_path::state_dir() else {
            return;
        };
        self.open_first_run(root, cx);
    }

    pub(super) fn open_first_run(&mut self, root: std::path::PathBuf, cx: &mut Context<Self>) {
        let (first_run, read) = super::first_run::FirstRun::open(root);
        self.shell.hosts_sheet.first_run = first_run;
        let read = cx.background_executor().spawn(async move { read() });
        cx.spawn(async move |weak, cx| {
            read.await;
            // The frame that opens the sheet, or leaves it closed.
            let _ = weak.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }
}
