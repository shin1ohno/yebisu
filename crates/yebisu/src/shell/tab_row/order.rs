//! Move Left and Move Right in a tab's menu (herdr-app #1003). The keys and
//! the palette move the tab in use (`actions.rs`); the menu moves the tab it
//! was opened on.
use super::menu::TabMenu;
use crate::{
    actions::current_core_session,
    app::Smoke,
    board::{Navigation, Target, snapshot},
    core::Command as CoreCommand,
};
use gpui::{AnyElement, Context, Div, Stateful, prelude::*};
use sheprd_client::Method;
use sheprd_commands::Command;

impl Smoke {
    /// Whether the tab `menu` was opened on has another beside it.
    fn tab_can_move(&self, menu: &TabMenu) -> bool {
        if menu.core {
            let session = current_core_session(&self.terminal);
            return session.is_some_and(|session| session.tabs.len() > 1);
        }
        let live = &self.terminal.live;
        snapshot(live).is_some_and(|shown| {
            let mut tabs = shown.tabs.iter();
            let space = tabs.find(|tab| tab.tab_id == menu.id);
            let space = space.map(|tab| &tab.workspace_id);
            let tabs = shown.tabs.iter();
            tabs.filter(|tab| Some(&tab.workspace_id) == space).count() > 1
        }) && Method::TabMove.advertised_in(&live.methods)
    }

    /// The menu's two rows, each drawn by `item`; none for a lone tab.
    pub(super) fn tab_move_items(
        &self,
        menu: &TabMenu,
        item: impl Fn(&'static str, &'static str) -> Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !self.tab_can_move(menu) {
            return Vec::new();
        }
        let rows = [
            ("shell-tab-menu-left", "Move Left", false),
            ("shell-tab-menu-right", "Move Right", true),
        ];
        rows.map(|(id, label, forward)| {
            let menu = menu.clone();
            item(id, label)
                .debug_selector(move || id.into())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.shell.rename.tab_menu = None;
                    if let Err(error) = this.move_tab(&menu, forward) {
                        this.terminal.live.status = error.to_string();
                    }
                    window.dismiss_virtual_keyboard();
                    cx.notify();
                }))
                .into_any_element()
        })
        .into()
    }

    /// Moves the tab `menu` names one place, round the end.
    pub(crate) fn move_tab(&mut self, menu: &TabMenu, forward: bool) -> crate::Result<()> {
        if self.terminal.reconnect.target != menu.host
            || self.terminal.link.generation != menu.generation
            || self.terminal.core_mode != menu.core
            || self.input_modal()
        {
            return Err(crate::Error::Ssh("Stale tab; tap again".into()));
        }
        if menu.core {
            return self.try_core_command(CoreCommand::MoveTab {
                id: menu.id.clone(),
                forward,
            });
        }
        self.input_transition(|this| this.move_herdr1_tab(menu, forward))
    }

    fn move_herdr1_tab(&mut self, menu: &TabMenu, forward: bool) -> crate::Result<()> {
        let terminal = &mut self.terminal;
        let mut live = terminal
            .link
            .inbox
            .try_lock()
            .map_err(|_| crate::Error::Ssh("Host busy".into()))?;
        let shown = snapshot(&live).filter(|shown| shown.boot_id == menu.boot);
        // The shared request moves the tab in use: ask it for this one.
        let request = shown.and_then(|shown| {
            let mut tabs = shown.tabs.iter();
            let tab = tabs.find(|tab| tab.tab_id == menu.id)?;
            let mut aimed = shown.clone();
            aimed.focused_workspace_id = Some(tab.workspace_id.clone());
            aimed.focused_tab_id = Some(tab.tab_id.clone());
            let command = if forward {
                Command::MoveTabNext
            } else {
                Command::MoveTabPrevious
            };
            Some((sheprd_commands::request(command, &aimed)?, shown.revision))
        });
        let ((method, params), revision) = request
            .filter(|((method, _), _)| {
                live.connected
                    && live.version_mismatch.get().is_none()
                    && terminal.navigating.is_none()
                    && method.advertised_in(&live.methods)
            })
            .ok_or_else(|| crate::Error::Ssh("Tab unavailable".into()))?;
        let handle = terminal.link.handle.as_ref();
        let handle = handle.ok_or_else(|| crate::Error::Ssh("Disconnected".into()))?;
        let request = handle
            .request(&menu.boot, method, params)
            .map_err(|error| crate::Error::Ssh(error.to_string()))?;
        terminal.navigating = Some(Navigation {
            boot: menu.boot.clone(),
            revision,
            target: Target::Command,
            request: request.clone(),
        });
        terminal.input.detach();
        live.pending_request = Some(request);
        live.completed_request = None;
        live.failed_request = None;
        Ok(())
    }
}
