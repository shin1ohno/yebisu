//! Closing a tab or one terminal asks first (F25, F26), whichever control
//! chose it: the tab's ×, a menu, the palette, a keyboard shortcut or an
//! agent row. Close Space (`space_close.rs`) and Herdr 2's Close pane
//! (`pane_controls.rs`) draw their own questions; the keys and the rule for
//! skipping a question are shared here.
//!
//! No question when nothing can be lost: every terminal has already ended.
//! Settings › Sidebar can also skip it for a plain idle shell. What the host
//! does not tell (Herdr 1 never names the foreground program; a terminal
//! younger than the last list) always asks.
//!
//! The question is bound to the host, the connection, the boot and the
//! terminals it named: when one of them changed, Close is refused.
//!
//! While a question is open the terminal gets no keys: Return closes, Escape
//! cancels, every other key does nothing.
use super::{
    HerdrKind,
    footer::keys::KeyOwner as Owner,
    host_menus::menu_name,
    style::{color, metric, radius, shadow, text},
};
use crate::shell::text_size::TextPoints as _;
use crate::{app::Smoke, board::snapshot, core::Command as CoreCommand};
use gpui::{
    AnyElement, Context, FocusHandle, Pixels, Point, Role, Window, anchored, deferred, div, point,
    prelude::*, px, rgb,
};
use sheprd_client::Method;
use yebisu_parity::compose::DraftKey;

const CONFIRM_WIDTH: f32 = 300.;
/// Why a close shown for a tab or terminal that is gone or changed is refused.
pub(crate) const TARGET_CHANGED: &str = "This tab changed; choose Close again";
pub(crate) const TERMINAL_CHANGED: &str = "This terminal changed; choose Close again";

/// What would end with the terminals of a close, as far as the host tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runs {
    /// Every terminal has already ended.
    Ended,
    /// Plain shells, nothing in their foreground.
    Shells,
    /// This many terminals run a program or an agent (Herdr 2).
    Programs(usize),
    /// This many agents; other programs are not reported (Herdr 1).
    Agents(usize),
    /// The host does not say.
    Unknown,
}

impl Runs {
    /// Whether closing asks first; `ask_shells` is the setting's value.
    pub(crate) fn asks(self, ask_shells: bool) -> bool {
        match self {
            Self::Ended => false,
            Self::Shells => ask_shells,
            Self::Programs(_) | Self::Agents(_) | Self::Unknown => true,
        }
    }

    /// The question's second line for `terminals` terminals.
    pub(crate) fn detail(self, terminals: usize) -> String {
        let many = terminals > 1;
        match self {
            Self::Programs(1) => "A program is running in it and will end.".to_owned(),
            Self::Programs(n) => format!("{n} programs are running in it and will end."),
            Self::Agents(1) => "An agent is running in it and will end.".to_owned(),
            Self::Agents(n) if n > 1 => format!("{n} agents are running in it and will end."),
            Self::Shells if many => format!("Its {terminals} shells end."),
            Self::Shells => "Its shell ends.".to_owned(),
            Self::Ended => "Nothing is running in it.".to_owned(),
            Self::Agents(_) | Self::Unknown if many => {
                format!("Its {terminals} terminals end, with anything running in them.")
            }
            Self::Agents(_) | Self::Unknown => {
                "Its terminal ends, with anything running in it.".to_owned()
            }
        }
    }
}

/// The most hidden panes a question names.
const NAMED: usize = 3;

/// What a tab's close says of the panes it hides, called `names`: they end
/// with it, and the person cannot see them (herdr-app #1251).
fn hidden_detail(names: &[String]) -> Option<String> {
    let named = names.iter().take(NAMED).map(|name| menu_name(name));
    let mut named = named.collect::<Vec<_>>().join(", ");
    if names.len() > NAMED {
        named = format!("{named} and {} more", names.len() - NAMED);
    }
    match names.len() {
        0 => None,
        1 => Some(format!("A hidden pane ends too: {named}.")),
        count => Some(format!("{count} hidden panes end too: {named}.")),
    }
}

/// What a confirmed question closes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum What {
    /// The tab `id` with the terminals the question was about, those it
    /// hides last.
    Tab { id: String, terminals: Vec<String> },
    /// One terminal: Herdr 1's pane id, Herdr 2's address.
    Terminal(String),
    /// Compose drafts whose terminals are gone (`old_drafts.rs`). With none
    /// the card only says why there is nothing to do.
    Drafts(Vec<DraftKey>),
}

/// The connection a close was chosen on, as the control drew it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) host: String,
    pub(crate) kind: HerdrKind,
    pub(crate) boot: String,
    pub(crate) generation: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct CloseAsk {
    pub(crate) shown: Shown,
    pub(crate) what: What,
    pub(crate) title: String,
    pub(crate) detail: String,
    /// Where it was chosen; without a place it opens over the terminal.
    pub(crate) at: Option<Point<Pixels>>,
}

#[derive(Debug, Default)]
pub(crate) struct CloseState {
    pub(crate) ask: Option<CloseAsk>,
    /// A space's terminals, listed to close one (`close_items.rs`).
    pub(crate) picker: Option<super::close_items::Picker>,
    /// Settings › Sidebar: a plain idle shell closes without a question.
    pub(crate) shells_at_once: bool,
    focus: Option<FocusHandle>,
    /// A question took the keys from the terminal and has not given them back.
    holds_keys: bool,
}

/// The pane rows of Herdr 1's tab `id`, or an empty list without the tab.
fn herdr1_panes(
    shown: &sheprd_client::protocol::ClientShellSnapshot,
    in_close: impl Fn(&sheprd_client::protocol::ClientShellPane) -> bool,
) -> (Vec<String>, Runs) {
    let panes = shown
        .panes
        .iter()
        .filter(|pane| in_close(pane))
        .map(|pane| pane.pane_id.clone())
        .collect::<Vec<_>>();
    let agents = shown
        .agents
        .iter()
        .filter(|agent| panes.contains(&agent.pane_id))
        .count();
    (panes, Runs::Agents(agents))
}

impl Smoke {
    /// The selected connection, as a control drawn now would name it.
    pub(crate) fn close_shown(&self) -> Shown {
        Shown {
            host: self.terminal.reconnect.target.clone(),
            kind: self.terminal.herdr_kind(),
            boot: snapshot(&self.terminal.live)
                .map(|shown| shown.boot_id.clone())
                .unwrap_or_default(),
            generation: self.terminal.link.generation,
        }
    }

    pub(crate) fn close_asks(&self, runs: Runs) -> bool {
        runs.asks(!self.shell.close.shells_at_once)
    }

    /// What runs in Herdr 2's `terminals`, from the status poll's last list.
    pub(crate) fn core_runs(&self, terminals: &[String]) -> Runs {
        let Some((core, busy)) = self
            .terminal
            .core
            .as_ref()
            .and_then(|core| Some((core, core.busy()?)))
        else {
            return Runs::Unknown;
        };
        let running = terminals.iter().filter(|id| busy.contains(id)).count();
        if running > 0 {
            return Runs::Programs(running);
        }
        let (live, ended) = core.lives();
        if terminals.iter().all(|id| ended.contains(id)) {
            Runs::Ended
        } else if terminals
            .iter()
            .all(|id| ended.contains(id) || live.contains(id))
        {
            Runs::Shells
        } else {
            Runs::Unknown
        }
    }

    fn same_connection(&self, shown: &Shown) -> bool {
        self.terminal.reconnect.target == shown.host
            && self.terminal.link.generation == shown.generation
            && self.terminal.herdr_kind() == shown.kind
            && self.terminal.live.connected
            // Herdr 2's connection is one boot; Herdr 1 names its own.
            && (shown.kind == HerdrKind::Herdr2
                || snapshot(&self.terminal.live).is_some_and(|now| now.boot_id == shown.boot))
    }

    /// The terminals of the tab `id` and what runs in them, or `None` when
    /// the tab is gone.
    fn tab_terminals(&self, kind: HerdrKind, id: &str) -> Option<(Vec<String>, Runs)> {
        match kind {
            HerdrKind::Herdr1 => {
                let shown = snapshot(&self.terminal.live)?;
                shown.tabs.iter().find(|tab| tab.tab_id == id)?;
                Some(herdr1_panes(shown, |pane| pane.tab_id == id))
            }
            HerdrKind::Herdr2 => {
                let mut tab = self.core_tabs().into_iter().find(|tab| tab.id == id)?;
                tab.panes.append(&mut tab.blocks.undrawn);
                let runs = self.core_runs(&tab.panes);
                Some((tab.panes, runs))
            }
        }
    }

    /// The panes that Herdr 2's drawn tab `id` hides.
    fn hidden_panes(&self, id: &str) -> Vec<String> {
        let mut tabs = self.core_tabs().into_iter();
        let tab = tabs.find(|tab| self.terminal.core_mode && tab.id == id);
        tab.map(|tab| tab.blocks.undrawn).unwrap_or_default()
    }

    /// The tab whose close is what closing the terminal `id` comes to: `id`
    /// is all it draws, and it hides others.
    pub(crate) fn hiding_tab_of(&self, id: &str) -> Option<String> {
        let mut tabs = self.core_tabs().into_iter();
        let tab = tabs.find(|tab| tab.active && tab.panes == [id])?;
        (self.terminal.core_mode && !tab.blocks.undrawn.is_empty()).then_some(tab.id)
    }

    /// What `panes` are called, as on their frames.
    fn pane_names(&self, panes: &[String]) -> Vec<String> {
        let core = self.terminal.core.as_ref();
        let names = core.map(|core| core.given_names(self.terminal.live.input_epoch));
        let names = names.unwrap_or_default();
        let name = |pane: &String| names.get(pane).unwrap_or(pane).clone();
        panes.iter().map(name).collect()
    }

    /// Close was chosen for the tab `id` drawn on `shown`: asks, or closes
    /// at once when nothing can be lost.
    pub(crate) fn ask_close_tab(
        &mut self,
        shown: Shown,
        id: &str,
        at: Option<Point<Pixels>>,
    ) -> crate::Result<()> {
        if self.input_modal() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        let changed = || crate::Error::Ssh(TARGET_CHANGED.into());
        if !self.same_connection(&shown) {
            return Err(changed());
        }
        let (terminals, runs) = self.tab_terminals(shown.kind, id).ok_or_else(changed)?;
        let name = self
            .row_tabs()
            .into_iter()
            .find(|(tab, ..)| tab == id)
            .map(|(_, label, _)| label)
            .unwrap_or_default();
        let hidden = hidden_detail(&self.pane_names(&self.hidden_panes(id)));
        let mut detail = runs.detail(terminals.len());
        if let Some(hidden) = hidden {
            detail = format!("{detail} {hidden}");
        }
        let what = What::Tab {
            id: id.to_owned(),
            terminals,
        };
        self.ask_or_close(
            CloseAsk {
                shown,
                what,
                title: format!("Close tab {}?", menu_name(&name)),
                detail,
                at,
            },
            runs,
        )
    }

    /// Close was chosen for one terminal, `name` on its row: any terminal
    /// of the selected host, whichever tab or space it is in.
    pub(crate) fn ask_close_terminal(
        &mut self,
        shown: Shown,
        id: &str,
        name: &str,
        at: Option<Point<Pixels>>,
    ) -> crate::Result<()> {
        if self.input_modal() {
            return Err(crate::Error::Settings(
                "terminal action blocked by settings".into(),
            ));
        }
        let changed = || crate::Error::Ssh(TERMINAL_CHANGED.into());
        if !self.same_connection(&shown) {
            return Err(changed());
        }
        let runs = match shown.kind {
            HerdrKind::Herdr1 => {
                let now = snapshot(&self.terminal.live).ok_or_else(changed)?;
                let (panes, runs) = herdr1_panes(now, |pane| pane.pane_id == id);
                if panes.is_empty() {
                    return Err(changed());
                }
                runs
            }
            HerdrKind::Herdr2 => {
                if let Some(tab) = self.hiding_tab_of(id) {
                    return self.ask_close_tab(shown, &tab, at);
                }
                self.core_runs(&[id.to_owned()])
            }
        };
        let name = name
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect::<String>();
        let name = name.trim();
        let title = if name.is_empty() {
            "Close this terminal?".to_owned()
        } else {
            format!("Close {}?", menu_name(name))
        };
        self.ask_or_close(
            CloseAsk {
                shown,
                what: What::Terminal(id.to_owned()),
                title,
                detail: runs.detail(1),
                at,
            },
            runs,
        )
    }

    fn ask_or_close(&mut self, ask: CloseAsk, runs: Runs) -> crate::Result<()> {
        self.shell.panes.close = None;
        self.shell.panes.resize = None;
        self.shell.sidebar.close_confirm = None;
        if !self.close_asks(runs) {
            return self.close_now(ask);
        }
        crate::qa_ax::count("close_asked");
        self.shell.close.ask = Some(ask);
        Ok(())
    }

    /// The question's Close. A question runs once.
    pub(crate) fn confirm_close(&mut self) -> crate::Result<()> {
        match self.shell.close.ask.take() {
            Some(ask) => self.close_now(ask),
            None => Err(crate::Error::NativeMenu("no close to confirm")),
        }
    }

    fn close_now(&mut self, ask: CloseAsk) -> crate::Result<()> {
        let shown = ask.shown;
        match ask.what {
            What::Tab { id, terminals } => {
                let same = self.same_connection(&shown)
                    && self
                        .tab_terminals(shown.kind, &id)
                        .is_some_and(|(now, _)| now == terminals);
                if !same {
                    return Err(crate::Error::Ssh(TARGET_CHANGED.into()));
                }
                match shown.kind {
                    HerdrKind::Herdr1 => {
                        self.close_tab_by_id(&shown.host, &id, &shown.boot, shown.generation)
                    }
                    HerdrKind::Herdr2 => match self.hidden_panes(&id) {
                        hidden if hidden.is_empty() => {
                            self.core_tab_action(&shown.host, shown.generation, &id, true)
                        }
                        hidden => self.try_core_command(CoreCommand::CloseTabHiding { id, hidden }),
                    },
                }
            }
            What::Terminal(id) => {
                if !self.same_connection(&shown) {
                    return Err(crate::Error::Ssh(TERMINAL_CHANGED.into()));
                }
                match shown.kind {
                    HerdrKind::Herdr1 => {
                        self.input_transition(|this| this.close_herdr1_pane(&shown, &id))
                    }
                    HerdrKind::Herdr2 => self.try_core_command(CoreCommand::CloseTerminal(id)),
                }
            }
            What::Drafts(keys) => {
                self.delete_old_drafts(&keys);
                Ok(())
            }
        }
    }

    /// Herdr 1's `pane.close` for any pane of the selected host, with the
    /// checks a tab's close has (`close_tab_by_id`).
    fn close_herdr1_pane(&mut self, shown: &Shown, id: &str) -> crate::Result<()> {
        if self.terminal.reconnect.suspended || self.terminal.live.version_mismatch.get().is_some()
        {
            return Err(crate::Error::Ssh(super::tab_row::HOST_UNAVAILABLE.into()));
        }
        self.note_close();
        self.handoff.cancel();
        self.handoff.selection = None;
        self.actions.palette.retire();
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host busy".into()))?;
        let now =
            snapshot(&live).ok_or_else(|| crate::Error::Ssh("Waiting for snapshot".into()))?;
        if now.boot_id != shown.boot || !now.panes.iter().any(|pane| pane.pane_id == id) {
            return Err(crate::Error::Ssh(TERMINAL_CHANGED.into()));
        }
        if !live.connected
            || live.version_mismatch.get().is_some()
            || live.surface.as_ref().is_some_and(|s| s.popup.is_some())
            || terminal.navigating.is_some()
            || !Method::PaneClose.advertised_in(&live.methods)
        {
            return Err(crate::Error::Ssh(super::tab_row::HOST_UNAVAILABLE.into()));
        }
        let revision = now.revision;
        let handle = terminal
            .link
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = handle
            .request(
                &shown.boot,
                Method::PaneClose,
                serde_json::json!({ "pane_id": id }),
            )
            .map_err(|e| crate::Error::Ssh(e.to_string()))?;
        terminal.navigating = Some(crate::board::Navigation {
            boot: shown.boot.clone(),
            revision,
            target: crate::board::Target::Command,
            request: request.clone(),
        });
        terminal.input.detach();
        live.pending_request = Some(request);
        live.completed_request = None;
        live.failed_request = None;
        Ok(())
    }

    /// Close tab or Close pane from the palette, a shortcut or the … menu:
    /// the tab or terminal in use. True when `command` was one of them.
    pub(crate) fn ask_close_command(
        &mut self,
        command: sheprd_commands::Command,
    ) -> Option<crate::Result<()>> {
        use sheprd_commands::Command;
        let shown = self.close_shown();
        let core = shown.kind == HerdrKind::Herdr2;
        let missing = || crate::Error::Ssh("Target unavailable".into());
        match command {
            Command::CloseTab => {
                let id = if core {
                    self.core_tabs()
                        .into_iter()
                        .find(|tab| tab.active)
                        .map(|tab| tab.id)
                } else {
                    snapshot(&self.terminal.live).and_then(|s| s.focused_tab_id.clone())
                };
                Some(match id {
                    Some(id) => self.ask_close_tab(shown, &id, None),
                    None => Err(missing()),
                })
            }
            Command::ClosePane if !core => {
                let id = snapshot(&self.terminal.live).and_then(|s| s.focused_pane_id.clone());
                Some(match id {
                    Some(id) => {
                        let name = self.herdr1_terminal_name(&id);
                        self.ask_close_terminal(shown, &id, &name, None)
                    }
                    None => Err(missing()),
                })
            }
            _ => None,
        }
    }

    /// What Herdr 1's pane `id` is called in a question: its own name, its
    /// agent's, or "pane N" of its tab.
    pub(crate) fn herdr1_terminal_name(&self, id: &str) -> String {
        let Some(shown) = snapshot(&self.terminal.live) else {
            return String::new();
        };
        let agent = shown.agents.iter().find(|agent| agent.pane_id == id);
        let pane = shown.panes.iter().find(|pane| pane.pane_id == id);
        let named = [
            agent.and_then(|agent| agent.name.as_deref()),
            agent.and_then(|agent| agent.display_agent.as_deref()),
            agent.and_then(|agent| agent.agent.as_deref()),
            pane.and_then(|pane| pane.label.as_deref()),
        ]
        .into_iter()
        .flatten()
        .find(|name| !name.trim().is_empty());
        if let Some(name) = named {
            return name.to_owned();
        }
        let number = pane.and_then(|pane| {
            shown
                .panes
                .iter()
                .filter(|other| other.tab_id == pane.tab_id)
                .position(|other| other.pane_id == id)
        });
        number.map_or_else(String::new, |at| format!("pane {}", at + 1))
    }

    /// Whether a question about closing something is open, whoever draws it.
    pub(crate) fn close_question_open(&self) -> bool {
        self.shell.close.ask.is_some()
            || self.shell.panes.close.is_some()
            || self.shell.sidebar.close_confirm.is_some()
    }

    fn cancel_close_question(&mut self) {
        self.shell.close.ask = None;
        self.shell.panes.close = None;
        self.shell.sidebar.close_confirm = None;
    }

    fn answer_close_question(&mut self) {
        let result = if self.shell.close.ask.is_some() {
            self.confirm_close()
        } else if self.shell.panes.close.is_some() {
            self.confirm_close_pane()
        } else {
            self.confirm_space_close()
        };
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
    }

    /// Before each frame: a question whose connection is gone closes, an
    /// open one holds the keys, and the last one gives them back.
    pub(crate) fn prepare_close_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale = |shown: &Shown| !self.same_connection(shown);
        if self
            .shell
            .close
            .ask
            .as_ref()
            .is_some_and(|ask| stale(&ask.shown))
        {
            self.shell.close.ask = None;
        }
        let space_stale = self
            .shell
            .sidebar
            .close_confirm
            .as_ref()
            .is_some_and(|confirm| {
                confirm.target.host != self.terminal.reconnect.target
                    || confirm.target.generation != self.terminal.link.generation
                    || confirm.target.kind != self.terminal.herdr_kind()
            });
        if space_stale {
            self.shell.sidebar.close_confirm = None;
        }
        if self.shell.panes.close.is_some() {
            self.settle_pane_controls();
        }
        if !self.terminal.open
            || !matches!(self.key_owner(), Owner::CloseQuestion | Owner::Terminal)
        {
            // Nothing draws a question without a terminal on screen, and one
            // under a sheet opened since (Settings, from the keyboard) would
            // keep that sheet's keys.
            self.cancel_close_question();
        }
        if self.close_question_open() {
            let focus = self
                .shell
                .close
                .focus
                .get_or_insert_with(|| cx.focus_handle())
                .clone();
            if !self.shell.close.holds_keys {
                self.shell.close.holds_keys = true;
                self.take_terminal_input();
            }
            self.terminal.needs_focus = false;
            if !focus.is_focused(window) {
                focus.focus(window, cx);
                window.dismiss_virtual_keyboard();
                window.notify_text_input_changed(&self.terminal_focus);
            }
        } else if self.shell.close.holds_keys {
            self.shell.close.holds_keys = false;
            // Another sheet may own the keys now; the restore waits for it,
            // for a close still on its way and for the terminal's next frame.
            if !self.input_modal() {
                if let Some(bar) = &self.find {
                    // Find stayed open under the question, and the terminal
                    // takes no key while it does.
                    bar.focus_handle().focus(window, cx);
                    window.request_virtual_keyboard();
                } else if self.terminal.open {
                    self.terminal_focus.focus(window, cx);
                    self.terminal.restore_keys = true;
                    self.refresh_terminal_input();
                }
            }
        }
    }

    /// The keys of an open question, and the question itself. The space's and
    /// the pane's are drawn here too, so that they stay on screen when the
    /// sidebar or the compact drawer closes, or no terminal fits the window.
    pub(crate) fn render_close_question(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.close_question_open() {
            return None;
        }
        let focus = self.shell.close.focus.clone()?;
        let card = self.render_close_ask_card(cx);
        let space = self.render_space_close_confirm(cx);
        let pane = self.render_pane_close_ask(cx);
        Some(
            div()
                .id("close-question")
                .absolute()
                .top_0()
                .left_0()
                .track_focus(&focus)
                .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        _ if event.is_held => {}
                        "escape" => this.cancel_close_question(),
                        "enter" => this.answer_close_question(),
                        _ => {}
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                    cx.notify();
                }))
                .children(card)
                .children(space)
                .children(pane)
                .into_any_element(),
        )
    }

    fn render_close_ask_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ask = self.shell.close.ask.clone()?;
        let grid = self.terminal.geometry.grid;
        let at = ask.at.unwrap_or_else(|| {
            point(
                grid.center().x - px(CONFIRM_WIDTH / 2.),
                grid.origin.y + px(metric::SIDE),
            )
        });
        let label = match &ask.what {
            What::Tab { .. } => Some("Close Tab"),
            What::Terminal(_) => Some("Close Terminal"),
            What::Drafts(keys) => (!keys.is_empty()).then_some("Delete Drafts"),
        };
        let card = div()
            .id("close-ask")
            .debug_selector(|| "close-ask".into())
            .role(Role::Dialog)
            .aria_label(ask.title.clone())
            .w(px(CONFIRM_WIDTH))
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.close.ask = None;
                cx.notify();
            }))
            .child(
                div()
                    .px(px(metric::SIDE))
                    .py(px(metric::MENU_PADDING))
                    .child(ask.title)
                    .child(
                        div()
                            .text_points(text::SECONDARY)
                            .text_color(rgb(color::MUTED))
                            .child(ask.detail),
                    ),
            )
            .child(
                button("close-ask-cancel", "Cancel", color::TEXT)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::CLOSE_ASK_CANCEL,
                        "Cancel close",
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.shell.close.ask = None;
                        cx.notify();
                    })),
            )
            .children(label.map(|label| {
                button("close-ask-confirm", label, color::RED)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::CLOSE_ASK_CONFIRM,
                        label,
                    ))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Err(error) = this.confirm_close() {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    }))
            }));
        let layer =
            crate::front_layer::front_layer(card.into_any_element(), self.front_layers.clone());
        Some(
            deferred(anchored().position(at).snap_to_window().child(layer))
                .with_priority(2)
                .into_any_element(),
        )
    }
}

fn button(id: &'static str, label: &'static str, ink: u32) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .debug_selector(move || id.into())
        .role(Role::Button)
        .aria_label(label)
        .relative()
        .flex()
        .items_center()
        .h(px(metric::MENU_ITEM.max(metric::TOUCH)))
        .px(px(metric::SIDE))
        .text_color(rgb(ink))
        .child(label)
}

#[cfg(test)]
#[path = "close_ask_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "close_edges_tests.rs"]
mod edges_tests;

#[cfg(test)]
#[path = "close_hidden_tests.rs"]
mod hidden_tests;
