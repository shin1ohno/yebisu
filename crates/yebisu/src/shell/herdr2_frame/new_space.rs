//! Pick the SSH destination before choosing the daemon on that host.
#[path = "new_space_check.rs"]
mod check;

use self::check::Checked;
pub(super) use self::check::KnownKinds;
#[cfg(test)]
pub(super) use self::check::TestCheck;
use super::new_space_choices;
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    hosts::HostName,
    setup::Setup,
    shell::{
        HerdrKind,
        sidebar::{model::HostLink, view::host_entries},
        style,
    },
};
use gpui::{AnyElement, Context, Window, div, prelude::*, px, rgb};
use std::collections::BTreeMap;

mod folders;
#[cfg(test)]
pub(crate) use folders::script as folder_script;

#[derive(Debug, Eq, PartialEq)]
pub(super) struct HostChoice {
    pub(super) name: HostName,
    pub(super) kinds: Vec<HerdrKind>,
}

#[derive(Debug, Default)]
pub(super) struct Chooser {
    pub(super) hosts: Vec<HostChoice>,
    pub(super) choice: Option<(usize, HerdrKind)>,
    pub(super) selected_host: Option<usize>,
    /// The selected host is being asked for its Herdrs.
    pub(super) checking: bool,
    error: Option<String>,
    /// The folder a Herdr 2 space starts in.
    folders: folders::Folders,
    focus: Option<gpui::FocusHandle>,
}

impl Chooser {
    fn new(hosts: Vec<HostChoice>) -> Self {
        Self {
            hosts,
            ..Self::default()
        }
    }

    pub(super) fn select_host(&mut self, index: usize) {
        self.error = None;
        if self.selected_host != Some(index) {
            self.folders.reset();
        }
        self.selected_host = Some(index);
        self.choice = self
            .hosts
            .get(index)
            .and_then(|host| host.kinds.last())
            .map(|kind| (index, *kind));
    }

    #[cfg(test)]
    pub(super) fn chosen_host(&self) -> Option<&str> {
        let host = self.hosts.get(self.selected_host?)?;
        Some(host.name.destination())
    }

    fn select_kind(&mut self, kind: HerdrKind) {
        self.error = None;
        if let Some((index, _)) = self.choice
            && self.hosts[index].kinds.contains(&kind)
        {
            self.choice = Some((index, kind));
        }
    }

    /// The host Up or Down moves to; the ends hold. With no host chosen,
    /// Down starts at the first and Up at the last.
    fn host_beside(&self, down: bool) -> Option<usize> {
        let last = self.hosts.len().checked_sub(1)?;
        Some(match (self.selected_host, down) {
            (Some(index), true) => (index + 1).min(last),
            (Some(index), false) => index.saturating_sub(1),
            (None, true) => 0,
            (None, false) => last,
        })
    }

    /// Tab: the chosen host's other Herdr.
    fn next_kind(&mut self) {
        let Some((index, kind)) = self.choice else {
            return;
        };
        let next = self.hosts.get(index).and_then(|host| {
            let at = host.kinds.iter().position(|other| *other == kind)?;
            host.kinds.get((at + 1) % host.kinds.len()).copied()
        });
        if let Some(next) = next {
            self.select_kind(next);
        }
    }

    fn position(&self, host: &str) -> Option<usize> {
        let mut hosts = self.hosts.iter();
        hosts.position(|choice| choice.name.destination() == host)
    }

    /// The check of host `index` answered. It only adds to what is shown: a
    /// kind the user picked while it ran stays picked.
    fn finish_check(&mut self, index: usize, result: Checked) {
        if self.selected_host != Some(index) {
            return;
        }
        self.checking = false;
        let kinds = match result {
            Ok(kinds) => kinds,
            Err(reason) => {
                self.error = Some(format!(
                    "Unable to check Herdr versions: {}. Tap the host to try again.",
                    reason.trim_end_matches('.')
                ));
                return;
            }
        };
        let Some(host) = self.hosts.get_mut(index) else {
            return;
        };
        host.kinds.extend(kinds);
        host.kinds = new_space_choices(&host.kinds);
        if self.choice.is_none() {
            self.select_host(index);
        }
    }

    /// The picked host was checked and has no Herdr.
    fn no_herdr(&self) -> bool {
        self.selected_host.is_some()
            && !self.checking
            && self.choice.is_none()
            && self.error.is_none()
    }

    /// What Create makes; not before the folder shown is known.
    fn selection(&self) -> Option<(&str, HerdrKind)> {
        self.choice_now().filter(|_| !self.folders.waiting())
    }

    /// The host and Herdr chosen, whether or not they are ready to use.
    fn choice_now(&self) -> Option<(&str, HerdrKind)> {
        let (index, kind) = self.choice?;
        Some((self.hosts.get(index)?.name.destination(), kind))
    }

    fn host(&self) -> Option<&str> {
        self.choice_now().map(|(host, _)| host)
    }

    /// Herdr 2's command for the chosen folder; `ticket` names the space it
    /// makes (`DocCatalog::made`).
    fn command(&self, ticket: u64) -> crate::core::Command {
        match self.folders.chosen() {
            Some(folder) => crate::core::Command::NewDocSpaceIn(ticket, folder.to_owned()),
            None => crate::core::Command::NewDocSpace(ticket),
        }
    }
}

fn host_choices(
    setup: &Setup,
    links: impl IntoIterator<Item = (String, HerdrKind)>,
) -> Vec<HostChoice> {
    let mut hosts = BTreeMap::<String, Vec<HerdrKind>>::new();
    for (host, kind) in links {
        hosts.entry(host).or_default().push(kind);
    }
    let mut ordered = Vec::new();
    for host in &setup.hosts {
        ordered.push(make_host(
            setup.host_name(host),
            hosts.remove(host).unwrap_or_default(),
        ));
    }
    ordered.extend(
        hosts
            .into_iter()
            .map(|(host, kinds)| make_host(setup.host_name(&host), kinds)),
    );
    ordered
}

fn make_host(name: HostName, kinds: Vec<HerdrKind>) -> HostChoice {
    HostChoice {
        name,
        kinds: new_space_choices(&kinds),
    }
}

/// The host's own words, and what to do about a shell it cannot start.
fn refusal_text(reason: &str) -> String {
    let reason = super::session::one_line(reason);
    if reason.contains("cannot start") {
        format!(
            "{reason}. If this is the login shell, set shell = [\"/bin/zsh\", \"-l\"] in \
             ~/.config/herdr-core/config.toml on that host."
        )
    } else {
        reason
    }
}

fn kind_label(kind: HerdrKind) -> &'static str {
    match kind {
        HerdrKind::Herdr1 => "Herdr 1",
        HerdrKind::Herdr2 => "Herdr 2",
    }
}

impl Smoke {
    /// New space's entry point for the sidebar and the rail.
    pub(crate) fn open_new_space(&mut self, cx: &mut Context<Self>) {
        if self.input_modal() || self.new_space_open() {
            return;
        }
        self.remember_connected_core();
        let entries = host_entries(
            &self.shell.sidebar,
            &self.terminal,
            self.board.hidden.iter().chain(&self.board.hidden_core),
        );
        let remembered = self
            .shell
            .herdr2
            .selected
            .keys()
            .cloned()
            .map(|host| (host, HerdrKind::Herdr2));
        let mut hosts = host_choices(
            &self.setup,
            entries
                .into_iter()
                .filter(|entry| entry.link == HostLink::Connected)
                .map(|entry| (entry.host, entry.kind))
                .chain(remembered),
        );
        for host in &mut hosts {
            let known = self.shell.herdr2.known_kinds.of(host.name.destination());
            host.kinds.extend_from_slice(known);
            host.kinds = new_space_choices(&host.kinds);
        }
        self.show_new_space(Chooser::new(hosts), cx);
    }

    fn show_new_space(&mut self, mut chooser: Chooser, cx: &mut Context<Self>) {
        self.shell.herdr2.asked_space = None;
        self.input_transition(|this| {
            if let Some(core) = &this.terminal.core {
                core.invalidate_input();
            }
            this.terminal.input.detach();
            this.terminal.input.fence();
            this.terminal.needs_focus = false;
            this.actions.palette.retire();
            // A sheet that comes back may do so before the Return that asked
            // for the space is let go: its repeats stay consumed.
            if chooser.error.is_none() {
                this.actions.consumed.clear();
            }
            this.cover_selection();
            this.handoff.cancel();
            this.handoff.select_mode = false;
            chooser.focus = Some(cx.focus_handle());
            this.shell.herdr2.new_space = Some(chooser);
        });
        cx.notify();
    }

    pub(crate) fn new_space_open(&self) -> bool {
        self.shell.herdr2.new_space.is_some()
    }

    fn close_new_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shell.herdr2.new_space = None;
        self.return_keys_to_terminal(window, cx);
    }

    /// The chooser's keys: Up and Down pick the host, Tab the Herdr, Return
    /// creates, Escape closes. Only Escape acts on a repeat, so a held arrow
    /// does not probe every host it passes.
    fn new_space_key(
        &mut self,
        event: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            self.close_new_space(window, cx);
            return;
        }
        let modifiers = event.keystroke.modifiers;
        let plain =
            !modifiers.modified() || (key == "tab" && modifiers == gpui::Modifiers::shift());
        if event.is_held || !plain {
            return;
        }
        match key {
            "up" | "down" => {
                let index = self
                    .shell
                    .herdr2
                    .new_space
                    .as_ref()
                    .and_then(|chooser| chooser.host_beside(key == "down"));
                if let Some(index) = index {
                    self.select_new_space_host(index, cx);
                    let list = self.shell.indicators.new_space.handle();
                    list.scroll_to_item(index);
                }
            }
            "tab" => {
                if let Some(chooser) = self.shell.herdr2.new_space.as_mut() {
                    chooser.next_kind();
                }
            }
            "enter" => {
                // Its repeats must not reach the terminal that takes the keys.
                self.actions.consumed.insert(key.to_owned());
                self.create_space(window, cx);
            }
            _ => return,
        }
        cx.notify();
    }

    fn create_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((host, kind)) = self
            .shell
            .herdr2
            .new_space
            .as_ref()
            .and_then(Chooser::selection)
            .map(|(host, kind)| (host.to_owned(), kind))
        else {
            return;
        };
        if let Err(error) = self.check_space_connection() {
            let reason = error.to_string();
            self.terminal.live.status.clone_from(&reason);
            if let Some(chooser) = self.shell.herdr2.new_space.as_mut() {
                chooser.error = Some(reason);
            }
            cx.notify();
            return;
        }
        if kind == HerdrKind::Herdr2 && self.list_unread(cx) {
            cx.notify();
            return;
        }
        let asked = self.shell.herdr2.new_space.take();
        self.close_new_space(window, cx);
        self.start_asked_space(asked, host, kind, cx);
        cx.notify();
    }

    /// New space for the machine row's + (F27): `host` is already chosen.
    pub(in crate::shell) fn open_new_space_on(&mut self, host: &str, cx: &mut Context<Self>) {
        self.open_new_space(cx);
        let index = self.shell.herdr2.new_space.as_ref().and_then(|chooser| {
            chooser
                .hosts
                .iter()
                .position(|choice| choice.name.destination() == host)
        });
        if let Some(index) = index {
            self.select_new_space_host(index, cx);
        }
    }

    /// Creates a space on `host`, connecting to it first when needed.
    pub(in crate::shell) fn start_space(
        &mut self,
        host: String,
        kind: HerdrKind,
        cx: &mut Context<Self>,
    ) {
        self.start_asked_space(None, host, kind, cx);
    }

    /// `start_space` for the sheet `asked`, which comes back when the host
    /// refuses the space.
    fn start_asked_space(
        &mut self,
        asked: Option<Chooser>,
        host: String,
        kind: HerdrKind,
        cx: &mut Context<Self>,
    ) {
        let ticket = self.next_space_ticket();
        let joining = self.group_of_new_space(&host, kind, ticket);
        let command = asked.as_ref().map(|chooser| chooser.command(ticket));
        match kind {
            HerdrKind::Herdr1 => self.new_herdr1_space(&host, cx),
            HerdrKind::Herdr2 => {
                // #144 decision 10: a space in the `default` core's
                // herdr-app document, never another session. A connection
                // to that core takes the command before its worker starts.
                let connected = self.terminal.core_mode
                    && self.terminal.reconnect.target == host
                    && self
                        .terminal
                        .core
                        .as_ref()
                        .is_some_and(|core| core.name() == super::HERDR2_SESSION);
                let started = connected
                    || self
                        .connect_named_core(host, super::HERDR2_SESSION.into(), None, cx)
                        .is_ok();
                if started {
                    let command = command.unwrap_or(crate::core::Command::NewDocSpace(ticket));
                    let sent = self.try_core_command(command);
                    let generation = self.terminal.link.generation;
                    let core = self.terminal.core.as_ref();
                    let ask = core.map(|core| core.statuses_mailbox().asked_space());
                    self.shell.herdr2.asked_space = asked
                        .filter(|_| sent.is_ok())
                        .zip(ask)
                        .map(|(chooser, ask)| (chooser, generation, ask));
                    if let Err(error) = sent {
                        self.terminal.live.status = error.to_string();
                    }
                }
            }
        }
        self.await_new_space(joining);
    }

    fn select_new_space_host(&mut self, index: usize, cx: &mut Context<Self>) {
        let state = &mut self.shell.herdr2;
        let Some(chooser) = state.new_space.as_mut() else {
            return;
        };
        chooser.checking = false;
        let Some(host) = chooser.hosts.get_mut(index) else {
            return;
        };
        // An answer that came while another host was picked counts too.
        let known = state.known_kinds.of(host.name.destination());
        host.kinds.extend_from_slice(known);
        host.kinds = new_space_choices(&host.kinds);
        chooser.select_host(index);
        let Some(host) = chooser.hosts.get_mut(index) else {
            return;
        };
        // The demo's Herdr is known, and there is nothing to check over SSH.
        if crate::shell::demo::is(host.name.destination()) {
            host.kinds = vec![HerdrKind::Herdr2];
            chooser.select_host(index);
            return;
        }
        let destination = host.name.destination().to_owned();
        let now = cx.background_executor().now();
        if state.known_kinds.fresh(&destination, now) {
            return;
        }
        // Asking starts programs on the host: one check of it runs at a time,
        // and one that runs is waited for, also in a panel opened anew.
        if !state.host_checks.contains_key(&destination) {
            let Some(worker) = check::start(state, &destination, cx) else {
                return;
            };
            let host = destination.clone();
            let task = cx.spawn(async move |weak, cx| {
                let result = worker.await;
                let _ = weak.update(cx, |this, cx| this.host_checked(&host, result, cx));
            });
            state.host_checks.insert(destination, task);
        }
        if let Some(chooser) = state.new_space.as_mut() {
            chooser.checking = true;
        }
    }

    fn host_checked(&mut self, host: &str, result: Checked, cx: &mut Context<Self>) {
        let state = &mut self.shell.herdr2;
        state.host_checks.remove(host);
        if let Ok(kinds) = &result {
            let now = cx.background_executor().now();
            state.known_kinds.record(host, kinds, now);
        }
        if let Some(chooser) = state.new_space.as_mut()
            && let Some(index) = chooser.position(host)
        {
            chooser.finish_check(index, result);
        }
        cx.notify();
    }

    fn new_herdr1_space(&mut self, host: &str, cx: &mut Context<Self>) {
        use sheprd_commands::Command::Workspace;
        self.select_host_kind(host, HerdrKind::Herdr1);
        if crate::actions::catalog(&self.terminal)
            .iter()
            .any(|action| action.info.command == Workspace && action.available)
        {
            if let Err(error) = self.run_action(Workspace) {
                self.terminal.live.status = error.to_string();
            }
            return;
        }
        self.start_host_connection(host.to_owned(), cx);
        let host = host.to_owned();
        let selection = self.board.selection;
        cx.spawn(async move |weak, cx| {
            for _ in 0..100 {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let finished = weak
                    .update(cx, |this, cx| {
                        if this.terminal.reconnect.target != host
                            || this.board.selection != selection
                            || this.terminal.core_mode
                        {
                            return true;
                        }
                        let ready = crate::actions::catalog(&this.terminal)
                            .iter()
                            .any(|action| action.info.command == Workspace && action.available);
                        if ready {
                            if let Err(error) = this.run_action(Workspace) {
                                this.terminal.live.status = error.to_string();
                            }
                            cx.notify();
                        }
                        ready
                    })
                    .unwrap_or(true);
                if finished {
                    return;
                }
            }
            let _ = weak.update(cx, |this, cx| {
                if this.terminal.reconnect.target == host && this.board.selection == selection {
                    this.terminal.live.status = "Herdr 1 did not connect to create a space".into();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Brings the sheet back with the reason when the host refused the space
    /// asked for last, as long as its connection is the one drawn. It takes
    /// the keyboard, so it waits while the user types.
    fn show_refused_space(&mut self, window: &Window, cx: &mut Context<Self>) {
        let asked = self.shell.herdr2.asked_space.as_ref();
        let Some((generation, ask)) = asked.map(|(_, generation, ask)| (*generation, *ask)) else {
            return;
        };
        if generation != self.terminal.link.generation || !self.terminal.core_mode {
            self.shell.herdr2.asked_space = None;
            return;
        }
        // It waits behind another sheet or field.
        if self.keys_elsewhere(window, cx) || self.actions.palette.is_open() {
            return;
        }
        if let Some(left) = self.terminal.input.typing_for() {
            self.shell.herdr2.refusal_wait = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(left).await;
                let _ = weak.update(cx, |_, cx| cx.notify());
            }));
            return;
        }
        let core = self.terminal.core.as_ref();
        let refused = core.and_then(|core| core.statuses_mailbox().take_space_refusal(ask));
        if let Some(reason) = refused
            && let Some((mut chooser, ..)) = self.shell.herdr2.asked_space.take()
        {
            chooser.error = Some(refusal_text(&reason));
            self.show_new_space(chooser, cx);
        }
    }

    pub(crate) fn prepare_new_space(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(all(target_os = "ios", target_abi = "sim", not(test)))]
        self.advance_wave1_fixture(window, cx);
        self.remember_connected_core();
        self.show_refused_space(window, cx);
        let Some(focus) = self
            .shell
            .herdr2
            .new_space
            .as_ref()
            .and_then(|chooser| chooser.focus.as_ref())
        else {
            return;
        };
        self.terminal.needs_focus = false;
        // The folder step's path field is in the sheet too.
        if !focus.contains_focused(window, cx) {
            focus.focus(window, cx);
            window.dismiss_virtual_keyboard();
            window.notify_text_input_changed(&self.terminal_focus);
        }
    }

    #[cfg(all(target_os = "ios", target_abi = "sim", not(test)))]
    fn advance_wave1_fixture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if std::env::var_os("YEBISU_CORE_QA").is_none() || !self.terminal.live.connected {
            return;
        }
        let Ok(scenario) = std::env::var("YEBISU_WAVE1_HERDR2_QA") else {
            return;
        };
        if !matches!(scenario.as_str(), "sidebar" | "new-space") {
            return;
        }
        let stage = self.shell.herdr2.wave1_qa_step;
        if stage >= 4 || (stage == 3 && self.core_tabs().len() < 2) {
            return;
        }
        self.shell.herdr2.wave1_qa_step += 1;
        cx.defer_in(window, move |this, window, cx| {
            match stage {
                0 | 1 => {
                    let session = if stage == 0 { "setup" } else { "yebisu" };
                    let _ = this.connect_named_core("qa@pro-dev".into(), session.into(), None, cx);
                }
                2 => {
                    if let Err(error) = this.run_action(sheprd_commands::Command::Tab) {
                        tracing::warn!(%error, "Create Wave 1 fixture tab");
                    }
                }
                _ => {
                    if let Some(core) = &this.terminal.core {
                        let output = br#"["setup",["fixture",[{"address":"t1","state":"live","name":"zsh","status":{"title":"External QA agent","state":"working"}}]]]
["archived",null]
"#;
                        let root = crate::core::workspace_root();
                        if let Err(error) = core.publish_discovery(root.as_deref(), "qa@pro-dev", output) {
                            tracing::warn!(%error, "Publish Wave 1 fixture sessions");
                        }
                    }
                    if scenario != "new-space" {
                        window.dismiss_virtual_keyboard();
                        cx.notify();
                        return;
                    }
                    this.setup.hosts = vec!["qa@pro-dev".into(), "qa@mini".into()];
                    this.open_new_space(cx);
                    if let Some(chooser) = this.shell.herdr2.new_space.as_mut() {
                        chooser.hosts[0].kinds = vec![HerdrKind::Herdr1, HerdrKind::Herdr2];
                        chooser.hosts[1].kinds = vec![HerdrKind::Herdr1];
                        chooser.select_host(0);
                    }
                }
            }
            cx.notify();
        });
    }

    pub(crate) fn render_new_space(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let chooser = self.shell.herdr2.new_space.as_ref()?;
        let focus = chooser.focus.as_ref()?;
        let picked = chooser.choice;
        let selected_host = chooser.selected_host;
        let checking = chooser.checking;
        let no_kind = chooser.no_herdr();
        let hosts = chooser.hosts.iter().enumerate().map(|(index, host)| {
            choice_button(
                ("new-space-host", index),
                host.name.to_string(),
                selected_host == Some(index),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.select_new_space_host(index, cx);
                cx.notify();
            }))
        });
        let kinds = picked
            .into_iter()
            .flat_map(|(index, selected)| {
                chooser.hosts[index]
                    .kinds
                    .iter()
                    .copied()
                    .map(move |kind| (kind, selected))
            })
            .map(|(kind, selected)| {
                choice_button(
                    ("new-space-kind", kind as usize),
                    kind_label(kind).to_owned(),
                    kind == selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(chooser) = this.shell.herdr2.new_space.as_mut() {
                        chooser.select_kind(kind);
                    }
                    cx.notify();
                }))
            });
        let mut host_list = div()
            .id("new-space-hosts")
            .flex()
            .flex_col()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.shell.indicators.new_space.handle())
            .children(hosts);
        if chooser.hosts.is_empty() {
            host_list = host_list.child("Add a host before creating a space");
        }
        let host_list = host_list.child(self.shell.indicators.new_space.thumb());
        let enabled = chooser.selection().is_some();
        let panel = div()
            .id("new-space-panel")
            .track_focus(focus)
            .flex()
            .flex_col()
            .w_full()
            .max_w(px(style::metric::SETTINGS_LIST))
            .max_h_full()
            .p(px(style::metric::SIDE))
            .gap(px(style::metric::ROW_GAP))
            .rounded(style::radius::of(style::radius::SHEET))
            .bg(rgb(style::color::SURFACE))
            .text_color(rgb(style::color::TEXT))
            .shadow(vec![style::shadow::SHEET.box_shadow()])
            .child(
                div()
                    .font_weight(style::weight::SEMIBOLD)
                    .text_points(style::text::SHEET_TITLE)
                    .child("New space"),
            )
            .child(host_list)
            .child(div().flex().children(kinds))
            // One line that stays, so an answer does not move the buttons.
            .when(selected_host.is_some(), |panel| {
                let (name, status) = if checking {
                    ("new-space-checking", "Checking Herdr versions…")
                } else if no_kind {
                    (
                        "new-space-no-herdr",
                        "No Herdr connection available for this host",
                    )
                } else {
                    ("new-space-checked", "\u{a0}")
                };
                panel.child(
                    div()
                        .debug_selector(|| name.into())
                        .text_color(rgb(style::color::MUTED))
                        .child(status),
                )
            })
            .children(self.render_folders(cx))
            .children(chooser.error.as_ref().map(|reason| {
                div()
                    .debug_selector(|| "new-space-error".into())
                    .text_color(rgb(style::color::RED))
                    .child(reason.clone())
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(
                        choice_button(("new-space-cancel", 0), "Cancel".into(), false).on_click(
                            cx.listener(|this, _, window, cx| this.close_new_space(window, cx)),
                        ),
                    )
                    .child(
                        choice_button(("new-space-create", 0), "Create".into(), enabled)
                            .when(!enabled, |button| {
                                button.text_color(rgb(style::color::DISABLED))
                            })
                            .when(enabled, |button| {
                                button.on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.create_space(window, cx)
                                    }),
                                )
                            }),
                    ),
            )
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                let mut chooser = this.shell.herdr2.new_space.iter();
                let own = chooser.any(|chooser| {
                    let focus = chooser.focus.as_ref();
                    focus.is_some_and(|focus| focus.is_focused(window))
                });
                // Keys typed into the folder's path are the field's.
                if !own {
                    return;
                }
                this.new_space_key(event, window, cx);
                cx.stop_propagation();
                window.prevent_default();
            }));
        Some(
            div()
                .id("new-space-overlay")
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .p(px(style::metric::SIDE))
                .bg(gpui::Rgba::from(style::tint::SHEET_SCRIM))
                .occlude()
                .child(panel)
                .into_any_element(),
        )
    }
}

fn choice_button(
    id: (&'static str, usize),
    label: String,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || format!("{}-{}", id.0, id.1))
        .min_h(px(style::metric::TOUCH))
        .flex()
        .items_center()
        .px(px(style::metric::SIDE))
        .rounded(style::radius::of(style::radius::CONTROL))
        .when(selected, |row| {
            row.bg(rgb(style::color::RAISED))
                .text_color(rgb(style::color::ACCENT))
        })
        .child(label)
}

#[cfg(test)]
#[path = "new_space_check_tests.rs"]
mod check_tests;
#[cfg(test)]
#[path = "new_space_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "new_space_key_tests.rs"]
mod key_tests;
