//! A tab's name and its long-press menu (issue #143): "Rename…" and
//! "Close Tab". The field covers the tab's name after its number ("2 · "),
//! and while it is up the tab is as wide as a tab may get. On Herdr 2 the
//! menu lists Rename disabled, with the reason under it.
use crate::shell::menu_hover::MenuHover as _;
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    shell::{
        close_ask::Shown,
        rename::{RenameAnchor, RenameObject, RenameTarget},
        sidebar::long_press::row_press_layer,
        style::{color, metric, radius, shadow, text, weight},
    },
};
use gpui::{
    AnyElement, Context, FontWeight, Pixels, Point, Role, anchored, deferred, div, prelude::*, px,
    rgb,
};

/// The menu's width (canvas 34).
const MENU_WIDTH: f32 = 224.;

/// An open tab menu: the tab and the connection it was pressed on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabMenu {
    pub(crate) host: String,
    pub(crate) id: String,
    pub(crate) boot: String,
    pub(crate) generation: u64,
    pub(crate) core: bool,
    pub(crate) at: Point<Pixels>,
}

/// "2 · build" as its number part and its name ("2 · ", "build").
pub(crate) fn split_label(label: &str) -> (&str, &str) {
    match label.find(" · ") {
        Some(at) => label.split_at(at + " · ".len()),
        None => (label, ""),
    }
}

impl Smoke {
    /// A tab's label: its number and its name, the name renamable over
    /// `TabLabel`. `focused` is the row's own flag (Herdr 1 and Herdr 2).
    pub(super) fn tab_label(
        &self,
        index: usize,
        label: &str,
        boot: &str,
        id: &str,
        font_weight: FontWeight,
        focused: bool,
    ) -> AnyElement {
        let object = RenameObject::Tab(id.to_owned());
        let plain = self.rename_label(boot, &object).is_none()
            && !self.shell.rename.editing(RenameAnchor::TabLabel, &object);
        let body = div()
            .debug_selector(move || format!("shell-tab-body-{index}"))
            .relative()
            .min_w_0()
            .font_weight(font_weight)
            .when(focused, |body| {
                body.children(crate::qa_ax::mark(
                    crate::qa_ax::ids::TABS_CURRENT,
                    "Current tab",
                ))
            });
        if plain {
            // The room is the semibold name's, drawn or not: selecting a tab
            // changes its weight and moves nothing.
            let shown = div().truncate().child(label.to_owned());
            if font_weight == weight::SEMIBOLD {
                return body.child(shown).into_any_element();
            }
            return body
                .child(
                    div()
                        .truncate()
                        .font_weight(weight::SEMIBOLD)
                        .invisible()
                        .child(label.to_owned()),
                )
                .child(shown.absolute().inset_0())
                .into_any_element();
        }
        let (number, name) = split_label(label);
        let number = if name.is_empty() {
            format!("{number} · ")
        } else {
            number.to_owned()
        };
        body.flex()
            .flex_1()
            .child(div().flex_none().child(number))
            .child(self.renamable(
                div().flex_1().min_w_0().truncate(),
                boot,
                RenameAnchor::TabLabel,
                object,
                name.to_owned(),
            ))
            .into_any_element()
    }

    /// Whether the tab `id` is being renamed (it widens to at least `MAX_TAB_WIDTH`).
    pub(super) fn tab_editing(&self, id: &str) -> bool {
        self.shell
            .rename
            .editing(RenameAnchor::TabLabel, &RenameObject::Tab(id.to_owned()))
    }

    /// A second tap on a tab's label renames it (the first moved there);
    /// on Herdr 2 only a document tab (#144 D3), `begin_rename` says why.
    pub(in crate::shell) fn tab_double_tap(
        &mut self,
        host: &str,
        id: &str,
        boot: &str,
        generation: u64,
    ) {
        let target = RenameTarget {
            host: host.to_owned(),
            kind: self.terminal.herdr_kind(),
            boot: boot.to_owned(),
            generation,
            object: RenameObject::Tab(id.to_owned()),
        };
        self.begin_rename(target, RenameAnchor::TabLabel);
    }

    /// The layer that opens the tab's menu on a long press.
    pub(in crate::shell) fn tab_press_layer(
        &self,
        menu: TabMenu,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        row_press_layer(cx, move |app, at| {
            app.open_tab_menu(&menu, at);
        })
    }

    /// Opens the menu of the tab `menu` names, at the press.
    pub(super) fn open_tab_menu(&mut self, menu: &TabMenu, at: Point<Pixels>) {
        self.shell.rename.tab_menu = Some(TabMenu { at, ..menu.clone() });
    }

    /// The tab menu's rename target and why Rename… is disabled, if it is
    /// (the menu and `qa.state.rename.tab_menu` both read it).
    pub(crate) fn tab_menu_rename(&self, menu: &TabMenu) -> (RenameTarget, Option<&'static str>) {
        let target = RenameTarget {
            host: menu.host.clone(),
            kind: self.terminal.herdr_kind(),
            boot: menu.boot.clone(),
            generation: menu.generation,
            object: RenameObject::Tab(menu.id.clone()),
        };
        let reason = self.rename_unavailable(&target);
        (target, reason)
    }

    /// "Move beside this pane" of tab `id`: the tab goes, whole and running,
    /// to the right of the pane in use (herdr-app #1648); or why it cannot.
    pub(crate) fn tab_move(
        &self,
        id: &str,
    ) -> (Option<crate::core::Command>, Option<&'static str>) {
        let tabs = self.core_tabs();
        let moved = tabs.iter().find(|tab| tab.id == id);
        let open = tabs.iter().find(|tab| tab.active);
        let (Some(moved), Some(open)) = (moved, open) else {
            return (None, Some("The tab changed"));
        };
        if moved.active {
            return (None, Some("Open the tab to put it beside first"));
        }
        if moved.protected || open.protected {
            return (None, Some(crate::core::PROTECTED));
        }
        let Some(pane) = open.panes.get(open.focused_pane) else {
            return (None, Some("The tab changed"));
        };
        let command = crate::core::Command::Move {
            what: crate::core::Moved::Tab(id.to_owned()),
            beside: pane.clone(),
            side: crate::core::Side::Right,
        };
        (Some(command), None)
    }

    /// The open tab menu, drawn over everything at the press. `rename`: the
    /// row can show the rename field (the compact tab list cannot).
    pub(in crate::shell) fn render_tab_menu(
        &mut self,
        rename: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let menu = self.shell.rename.tab_menu.clone()?;
        if self.input_modal() || menu.core != self.terminal.core_mode {
            self.shell.rename.tab_menu = None;
            return None;
        }
        let (target, reason) = self.tab_menu_rename(&menu);
        let item = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .role(Role::MenuItem)
                .aria_label(label)
                .flex()
                .flex_col()
                .justify_center()
                .min_h(px(metric::MENU_ITEM))
                .px(px(metric::SIDE))
                .child(label)
        };
        let close = menu.clone();
        let moving = menu.core.then(|| self.tab_move(&menu.id));
        let list = div()
            .id("shell-tab-menu")
            .debug_selector(|| "shell-tab-menu".into())
            .role(Role::Menu)
            .w(px(MENU_WIDTH))
            .py(px(metric::MENU_PADDING))
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.rename.tab_menu = None;
                cx.notify();
            }))
            .when(rename, |menu| {
                menu.child(
                    item("shell-tab-menu-rename", "Rename…")
                        .menu_hover(reason.is_none())
                        .text_color(rgb(if reason.is_some() {
                            color::DISABLED
                        } else {
                            color::TEXT
                        }))
                        .children(crate::qa_ax::mark(
                            crate::qa_ax::ids::TAB_MENU_RENAME,
                            "Rename tab",
                        ))
                        .children(reason.map(|why| {
                            div()
                                .text_points(text::SMALL)
                                .text_color(rgb(color::DISABLED))
                                .child(why)
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.shell.rename.tab_menu = None;
                            match reason {
                                Some(why) => this.terminal.live.status = why.into(),
                                None => this.begin_rename(target.clone(), RenameAnchor::TabLabel),
                            }
                            cx.notify();
                        })),
                )
            })
            .children(moving.map(|(command, reason)| {
                let command = std::cell::RefCell::new(command);
                item("shell-tab-menu-move", "Move beside this pane")
                    .debug_selector(|| "shell-tab-menu-move".into())
                    .menu_hover(reason.is_none())
                    .when(reason.is_some(), |row| row.text_color(rgb(color::DISABLED)))
                    .children(reason.map(|why| {
                        div()
                            .text_points(text::SMALL)
                            .text_color(rgb(color::DISABLED))
                            .child(why)
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shell.rename.tab_menu = None;
                        match command.borrow_mut().take() {
                            Some(command) => this.core_command(command),
                            None => this.terminal.live.status = reason.unwrap_or_default().into(),
                        }
                        cx.notify();
                    }))
            }))
            .children(self.tab_move_items(&menu, item, cx))
            .child(
                item("shell-tab-menu-close", "Close Tab")
                    .debug_selector(|| "shell-tab-menu-close".into())
                    .menu_hover(true)
                    .children(crate::qa_ax::mark(
                        crate::qa_ax::ids::TAB_MENU_CLOSE,
                        "Close tab",
                    ))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.shell.rename.tab_menu = None;
                        let shown = Shown {
                            host: close.host.clone(),
                            kind: this.terminal.herdr_kind(),
                            boot: close.boot.clone(),
                            generation: close.generation,
                        };
                        if let Err(error) = this.ask_close_tab(shown, &close.id, Some(close.at)) {
                            this.terminal.live.status = error.to_string();
                        }
                        window.dismiss_virtual_keyboard();
                        cx.notify();
                    })),
            );
        Some(
            deferred(anchored().position(menu.at).snap_to_window().child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }
}
