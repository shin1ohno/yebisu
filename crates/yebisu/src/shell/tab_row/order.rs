//! Move Left and Move Right in a tab's menu (herdr-app #1003). The keys and
//! the palette move the tab in use (`actions.rs`); the menu moves the tab it
//! was opened on.
use super::menu::TabMenu;
use crate::{
    actions::current_core_session, app::Smoke, board::snapshot, core::Command as CoreCommand,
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
            return self.try_core_command(CoreCommand::MoveTab(menu.id.clone(), forward));
        }
        self.move_herdr1_tab(menu, forward)
    }

    fn move_herdr1_tab(&mut self, menu: &TabMenu, forward: bool) -> crate::Result<()> {
        let shown = snapshot(&self.terminal.live).filter(|shown| shown.boot_id == menu.boot);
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
            sheprd_commands::request(command, &aimed)
        });
        let unavailable = || crate::Error::Ssh("Tab unavailable".into());
        let (method, params) = request.ok_or_else(unavailable)?;
        self.herdr1_request(&menu.boot, method, params)
    }
}
