use crate::{
    app::Smoke,
    core::{Command, SessionTarget},
    shell::HerdrKind,
    shell::footer::keys::KeyOwner,
    terminal_view::TerminalView,
};
use gpui::{AnyElement, Context, div, prelude::*, rgb};

fn dial_core(host: &str, session: &str) -> crate::Result<sheprd_core_client::CoreBackend> {
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    if crate::offline_doc_qa::enabled() {
        return crate::core_mock::connect_offline_qa(host);
    }
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    if std::env::var_os("YEBISU_CORE_QA").is_some() {
        return crate::core_mock::connect();
    }
    #[cfg(target_os = "ios")]
    {
        crate::core::connect(host, session)
    }
    #[cfg(not(target_os = "ios"))]
    {
        Err(crate::Error::Ssh(format!(
            "SSH unavailable in host test: {host}/{session}"
        )))
    }
}

impl Smoke {
    fn core_host(&self) -> String {
        if self.terminal.open {
            self.terminal.reconnect.target.clone()
        } else {
            self.setup_input.text.trim().to_owned()
        }
    }

    pub(crate) fn connect_core(&mut self, cx: &mut Context<Self>) {
        self.remember_connected_core();
        let host = self.core_host();
        let session = self.shell.herdr2.selected_session(&host).to_owned();
        let _ = self.connect_named_core(host, session, None, cx);
    }

    pub(crate) fn remember_connected_core(&mut self) {
        if self.terminal.live.connected
            && let Some(core) = &self.terminal.core
        {
            self.shell
                .herdr2
                .confirm_session(&self.terminal.reconnect.target, core.name());
        }
    }

    pub(crate) fn check_space_connection(&self) -> crate::Result<()> {
        let reason = if self.setup.busy {
            "Wait for host setup to finish before connecting"
        } else if self.terminal.reconnect.suspended {
            "Resume the app before connecting"
        } else {
            return Ok(());
        };
        Err(crate::Error::Ssh(reason.into()))
    }

    pub(crate) fn connect_named_core(
        &mut self,
        host: String,
        name: String,
        focus: Option<String>,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.connect_core_target(
            SessionTarget {
                host,
                name,
                focus,
                expected_core_id: None,
                initial_doc_selection: None,
            },
            cx,
        )
    }

    pub(crate) fn connect_core_target(
        &mut self,
        target: SessionTarget,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        crate::history_device::record_connect_request(
            crate::history_device::current().as_deref(),
            &target.host,
            &target.name,
        )?;
        let result = self.start_named_core(target, cx);
        if let Err(error) = &result {
            self.terminal.live.status = error.to_string();
            cx.notify();
        }
        result
    }

    fn start_named_core(
        &mut self,
        target: SessionTarget,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.check_space_connection()?;
        self.remember_connected_core();
        #[cfg(test)]
        if let Some(backend) = self.terminal.core_test_backend.take() {
            return self.input_transition(|this| {
                this.connect_core_using_inner(target, cx, move |_, _| Ok(backend))
            });
        }
        let dial = self.shell.demo.dial(dial_core);
        self.input_transition(|this| this.connect_core_using_inner(target, cx, dial))
    }

    pub(crate) fn resume_hidden_core(
        &mut self,
        host: String,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let Some(terminal) = self.board.hidden_core.get_mut(&host) else {
            return;
        };
        let target = SessionTarget {
            host,
            name,
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let column = self.shell.single_pane.mailbox().unseen();
        let dial = self.shell.demo.dial(dial_core);
        #[cfg(test)]
        let backend = terminal.core_test_backend.take();
        let result = terminal.start_core(target, column, move |host, name| {
            #[cfg(test)]
            if let Some(backend) = backend {
                return Ok(backend);
            }
            dial(host, name)
        });
        if let Err(error) = result {
            terminal.live.status = error.to_string();
        }
        cx.notify();
    }

    /// Reconnect dials again every hidden Herdr 2 view whose link ended under
    /// it (a lost tunnel, a failed dial: the worker finished but the view
    /// still holds it), at once and whatever `core_redial` has tried (owner,
    /// 2026-11-29). A view stopped on purpose (Background, Detach, its space
    /// removed) no longer holds its session and is left as it is. A view the
    /// app opened by itself is dialed only while its server answers
    /// (`launch_restore/auto_connect.rs`).
    pub(crate) fn redial_ended_hidden_cores(&mut self, cx: &mut Context<Self>) {
        let ended = self
            .board
            .hidden_core
            .iter()
            .filter(|(_, terminal)| {
                terminal.core_mode
                    && !terminal.live.connected
                    && terminal.live.version_mismatch.get().is_none()
            })
            .filter_map(|(host, terminal)| {
                let name = match terminal.core.as_ref() {
                    Some(core) if core.finished() => core.name().to_owned(),
                    Some(_) => return None,
                    // An auto-connected view still waiting for its space.
                    None if terminal.auto_connected => {
                        terminal.reconnect.core_session_on_return.clone()?
                    }
                    None => return None,
                };
                Some((host.clone(), name))
            })
            .collect::<Vec<_>>();
        for (host, name) in ended {
            self.redial_hidden_core(host, name, cx);
        }
    }

    #[cfg(test)]
    pub(crate) fn connect_core_using(
        &mut self,
        cx: &mut Context<Self>,
        connect: impl FnOnce(&str) -> crate::Result<sheprd_core_client::CoreBackend> + Send + 'static,
    ) {
        let target = SessionTarget {
            host: self.core_host(),
            name: "default".into(),
            focus: None,
            expected_core_id: None,
            initial_doc_selection: None,
        };
        let result = self.check_space_connection().and_then(|()| {
            self.input_transition(|this| {
                this.connect_core_using_inner(target, cx, move |host, _| connect(host))
            })
        });
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
            cx.notify();
        }
    }

    fn connect_core_using_inner(
        &mut self,
        target: SessionTarget,
        cx: &mut Context<Self>,
        connect: impl FnOnce(&str, &str) -> crate::Result<sheprd_core_client::CoreBackend>
        + Send
        + 'static,
    ) -> crate::Result<()> {
        self.select_host_kind(&target.host, HerdrKind::Herdr2);
        self.actions.palette.retire();
        let column = self.shell.single_pane.mailbox();
        self.terminal.start_core(target, column, connect)?;
        cx.notify();
        Ok(())
    }
    /// Shared by the Detach control and its real-adapter regression.
    pub(crate) fn detach_core_and_blur(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.detach_core();
        window.blur(cx);
        cx.notify();
    }
    pub(crate) fn detach_core(&mut self) {
        self.input_transition(|this| this.detach_core_inner())
    }
    fn detach_core_inner(&mut self) {
        #[cfg(any(test, all(target_os = "ios", not(target_abi = "sim"))))]
        if let Some(qa) = crate::history_device::current() {
            match crate::history_device::arm_reconnect(&qa.launch_id) {
                Ok(true) => {
                    if let Err(error) = qa.record(serde_json::json!({"kind":"qa-detach"})) {
                        crate::history_device::invalidate_reconnect(&qa.launch_id);
                        tracing::warn!(%error, "history detach receipt failed");
                    }
                }
                Ok(false) => (),
                Err(error) => {
                    crate::history_device::invalidate_reconnect(&qa.launch_id);
                    tracing::warn!(%error, "history reconnect cannot be armed");
                }
            }
        }
        self.remember_connected_core();
        self.handoff.cancel();
        // The sidebar keeps the spaces it showed, not connected.
        self.terminal.note_listed();
        self.terminal.reconnect.core_session_on_return = None;
        self.terminal.core.take();
        self.terminal.link.reset();
        self.terminal.input.detach();
        self.terminal.live = crate::live::Live::default();
        self.terminal.live.status = "Detached · tap Reconnect to reattach".into();
        self.terminal.needs_focus = false;
        self.sync_handoff();
    }
    pub(crate) fn paste_core(
        &mut self,
        destination: crate::terminal_input::Destination,
        image_only: bool,
        cx: &mut Context<Self>,
    ) {
        if self.new_space_open() {
            return;
        }
        #[cfg(test)]
        {
            self.handoff.clipboard_reads += 1;
        }
        // Paste image pastes what is there, as it does with text alone (#1285).
        if let Some(files) = crate::clipboard_file::copied(cx) {
            return self.start_core_files(files, cx);
        }
        match crate::terminal_controls::clipboard::read(image_only, cx) {
            Ok(crate::handoff::Payload::Text(text)) if text.len() <= crate::handoff::TEXT_LIMIT => {
                // Acquisition is bounded on the UI thread; mode-aware encoding
                // and wire publication run in the same FIFO worker as keys.
                let sent = self.send_terminal(crate::terminal_input::GeneratedInput {
                    destination,
                    event: sheprd_backend::ClientPaneInputEvent::Paste(text),
                });
                if sent {
                    crate::qa_ax::core::count("pasted_texts");
                } else {
                    self.refuse_paste(crate::paste_notice::NO_INPUT, cx);
                }
            }
            Ok(payload @ crate::handoff::Payload::Image(_)) => self.start_core_image(payload, cx),
            Ok(_) => self.refuse_paste("Paste refused: text exceeds 2 MiB", cx),
            Err(error) => {
                let error = crate::core_paste_view::paste_error(error);
                self.refuse_paste(&error, cx);
                self.terminal.live.status = error;
            }
        }
        cx.notify();
    }
    pub(crate) fn core_command(&mut self, command: Command) {
        if let Err(error) = self.try_core_command(command) {
            self.terminal.live.status = error.to_string();
        }
    }

    pub(crate) fn try_core_command(&mut self, command: Command) -> crate::Result<()> {
        self.find_jump = None;
        self.input_transition(|this| {
            // A question about a close holds the keys, not the app's commands.
            let blocked = this.input_modal() && this.key_owner() != KeyOwner::CloseQuestion;
            if blocked || this.terminal.reconnect.suspended {
                return Err(crate::Error::Ssh("Herdr 2 command unavailable".into()));
            }
            let core = this
                .terminal
                .core
                .as_ref()
                .ok_or_else(|| crate::Error::Ssh("Herdr 2 is not connected".into()))?;
            core.invalidate_input();
            this.terminal.input.detach();
            this.handoff.cancel();
            this.handoff.selection = None;
            let closes = matches!(
                command,
                Command::CloseTab(_)
                    | Command::CloseTabHiding { .. }
                    | Command::ClosePane(_)
                    | Command::CloseTerminal(_)
                    | Command::CloseDocSpace(_)
                    | Command::CloseNamedSpace { .. }
            );
            let changes = crate::actions::moves::changes_panes(&command);
            use Command::{NewDocSpace, NewDocSpaceIn};
            let asks = matches!(command, NewDocSpace(_) | NewDocSpaceIn(..));
            let sent = core.send(crate::core::aimed(command, &this.terminal.live));
            if closes && sent.is_ok() {
                this.shell.inbox.unasked_after_close();
            }
            if asks && sent.is_ok() {
                core.statuses_mailbox().ask_space();
            }
            // A Herdr 2 switch has no navigation to finish; restore now.
            if sent.is_ok() {
                if changes {
                    this.note_pane_change();
                }
                this.terminal.restore_keys = true;
            }
            sent
        })
    }

    pub(crate) fn render_core_controls(&mut self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .gap_4()
            .px_4()
            .py_2()
            .bg(rgb(0x3b4252))
            .child(
                div()
                    .id("core-split")
                    .child(crate::shell::herdr2_frame::panes::SPLIT)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.core_command(Command::Split);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("core-first")
                    .child(crate::shell::herdr2_frame::panes::PANE_1)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.core_command(Command::Focus(0));
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("core-second")
                    .child(crate::shell::herdr2_frame::panes::PANE_2)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.core_command(Command::Focus(1));
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("core-orientation")
                    .child(crate::shell::herdr2_frame::panes::ORIENTATION)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.core_command(Command::Orientation);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("core-detach")
                    .child(crate::shell::herdr2_frame::panes::DETACH)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.detach_core_and_blur(window, cx);
                    })),
            )
            .into_any_element()
    }
}

impl TerminalView {
    fn start_core(
        &mut self,
        target: SessionTarget,
        column: crate::shell::single_pane::Mailbox,
        connect: impl FnOnce(&str, &str) -> crate::Result<sheprd_core_client::CoreBackend>
        + Send
        + 'static,
    ) -> crate::Result<()> {
        let discovery = self
            .core
            .take()
            .map(|core| core.retire_for_switch(&target))
            .unwrap_or_default();
        self.navigating = None;
        let generation = self.link.reset_for_core();
        self.core_mode = true;
        self.reconnect.begin(target.host.clone());
        self.reconnect.core_session_on_return = None;
        self.kept_row_dial = false;
        self.input.detach();
        self.live = crate::live::Live::default();
        self.size = None;
        self.open = true;
        self.needs_focus = true;
        self.reconnect_pending = false;
        #[cfg(target_os = "ios")]
        let root = {
            #[cfg(all(target_abi = "sim", feature = "test-support"))]
            if crate::offline_doc_qa::enabled() {
                None
            } else {
                crate::core::workspace_root()
            }
            #[cfg(not(all(target_abi = "sim", feature = "test-support")))]
            {
                crate::core::workspace_root()
            }
        };
        #[cfg(not(target_os = "ios"))]
        let root = None;
        // The demo is never saved, its layout included.
        let root = root.filter(|_: &std::path::PathBuf| !crate::shell::demo::is(&target.host));
        let host = target.host.clone();
        let name = target.name.clone();
        let column = column.for_connection(self.last_core_size(&host, &name));
        self.core = Some(crate::core::Session::start_named(
            target,
            generation,
            self.link.inbox.clone(),
            move || {
                // An ET session the dial starts is this link's (E3).
                let backend = crate::et::registry::dialing(generation, || {
                    crate::core::running_only::admit(&host, &name)?;
                    connect(&host, &name)
                })?;
                // The dial left a copy of its key and pins; this connection's
                // generation is the only one it may be read under.
                crate::host_settings::authority::owner().bind(&host, generation);
                crate::settings::key_memory::accepted(&host);
                Ok(backend)
            },
            root,
            column,
            discovery,
        )?);
        Ok(())
    }
}
