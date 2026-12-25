//! The menu of the + button (a long press or a secondary click; a tap still
//! opens a tab at once), the person's own rows in it and in a space's menu
//! (herdr-app #1596), a tab whose terminal has a name (#1942), and New tab
//! in a space that is not the open one (#1513).
//!
//! `rows` is the menu as data: the shell, the agents and the other shells
//! the host has (`host_programs.rs`), then the person's own.
use super::{
    herdr2_frame::session::split_space_identity,
    host_menus::MenuScope,
    host_programs::Programs,
    own_commands::{Menu, OwnCommand, Store},
    prompt_sheet::{Ask, Prompt},
    sidebar::long_press::row_press_layer,
    style::{color, metric, radius, shadow, text},
};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    core::{Command as CoreCommand, Start},
    edit_menu_gestures::secondary_press,
};
use gpui::{
    AnyElement, Context, MouseDownEvent, Pixels, Point, Role, Window, anchored, deferred, div,
    prelude::*, px, rgb,
};
use sheprd_client::Method;
use sheprd_commands::Command;

pub(crate) const NAMED: &str = "New tab…";
pub(crate) const ADD: &str = "Add a command…";
const NO_SPACE: &str = "This space is not in the herdr-app layout";
/// Offered on a host that has not said what it has.
const CLAUDE: (&str, &str) = ("Claude Code", "claude");
/// The menu scrolls past this.
const MENU_HEIGHT: f32 = 480.;

/// The open menu: where it was pressed.
#[derive(Debug, Default)]
pub(crate) struct NewTabMenuState {
    pub(crate) at: Option<Point<Pixels>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// Starts a program (the shell without one) in a new tab.
    Start(String, Vec<String>),
    /// A program the host's own files name: the sheet shows its command
    /// before it starts.
    Review(String, Vec<String>),
    /// Starts this shell in a new tab; whether it is the one every new
    /// terminal of the host starts.
    Shell(String, bool),
    /// The line between the shipped rows and the person's own.
    Separator,
    /// A row of the person's own, at this place among all of them.
    Own(usize, OwnCommand),
}

/// The + menu: a terminal, the agents, the shells when there is a choice,
/// then the person's own under a line.
pub(crate) fn rows(own: &Store, host: Option<&Programs>) -> Vec<Row> {
    let mut rows = vec![Row::Start("Terminal".to_owned(), Vec::new())];
    let agents = host.map_or(&[][..], |host| &host.agents);
    if !agents.iter().any(|agent| agent.key == CLAUDE.1) {
        rows.push(Row::Start(CLAUDE.0.to_owned(), vec![CLAUDE.1.to_owned()]));
    }
    let agents = agents.iter();
    rows.extend(agents.map(|agent| {
        let row = if agent.known() {
            Row::Start
        } else {
            Row::Review
        };
        row(agent.name.clone(), agent.argv.clone())
    }));
    // A default stays in reach when only the login shell is left.
    let choice = |host: &&Programs| host.shells.len() > 1 || !host.default.is_empty();
    if let Some(host) = host.filter(choice) {
        rows.push(Row::Separator);
        let default = Some(&host.default).filter(|path| !path.is_empty());
        let default = default.unwrap_or(&host.login);
        let shells = host.shells.iter();
        rows.extend(shells.map(|path| Row::Shell(path.clone(), path == default)));
    }
    rows.extend(own_rows(own, Menu::New));
    rows
}

/// The person's own rows of `menu`, under a line when there are any. A
/// space's menu puts them after its shipped items.
pub(crate) fn own_rows(own: &Store, menu: Menu) -> Vec<Row> {
    let mut rows: Vec<Row> = own
        .of(menu)
        .map(|(place, command)| Row::Own(place, command.clone()))
        .collect();
    if !rows.is_empty() {
        rows.insert(0, Row::Separator);
    }
    rows
}

impl Smoke {
    /// Opens the + menu; only Herdr 2 starts a program with a tab.
    pub(crate) fn open_new_tab_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.terminal.core_mode || self.input_modal() {
            return;
        }
        self.open_own_commands(cx);
        self.shell.new_tab.at = Some(at);
        cx.notify();
    }

    /// A new tab in the drawn space whose terminal runs `argv` and is called
    /// `name` in the core.
    pub(crate) fn start_tab(&mut self, name: &str, argv: Vec<String>) -> crate::Result<()> {
        self.shell.new_tab.at = None;
        self.try_core_command(CoreCommand::Open(Start {
            name: name.to_owned(),
            argv,
            ..Start::default()
        }))
    }

    /// The document space the row `shown` is, on the connected Herdr 2 host.
    fn shared_space(&self, shown: &MenuScope) -> Option<String> {
        let connected = self.terminal.core_mode
            && self.terminal.live.connected
            && shown.host == self.terminal.reconnect.target
            && self.shown_space_exists(shown);
        let (_, space) = split_space_identity(shown.space.as_deref()?);
        space.filter(|_| connected).map(str::to_owned)
    }

    /// A new tab in the space `shown`, running `argv`. The open space stays
    /// the open one; a tab in it is shown, as New tab does.
    pub(crate) fn start_tab_in(
        &mut self,
        shown: &MenuScope,
        argv: Vec<String>,
    ) -> crate::Result<()> {
        if !self.terminal.core_mode {
            return self.workspace_tab(shown);
        }
        let space = self.shared_space(shown);
        let space = space.ok_or(crate::Error::NativeMenu(NO_SPACE))?;
        self.try_core_command(CoreCommand::Open(Start {
            space: Some(space),
            argv,
            ..Start::default()
        }))
    }

    /// Herdr 1's `tab.create` in the space `shown`, without the focus when
    /// it is not the open one.
    fn workspace_tab(&mut self, shown: &MenuScope) -> crate::Result<()> {
        if *shown == self.current_menu_scope() {
            return self.run_action(Command::Tab);
        }
        let gone = || crate::Error::NativeMenu("menu target changed");
        if shown.host != self.terminal.reconnect.target || !self.shown_space_exists(shown) {
            return Err(gone());
        }
        let live = &self.terminal.live;
        if !live.connected || !Method::TabCreate.advertised_in(&live.methods) {
            return Err(crate::Error::NativeMenu("menu item unavailable"));
        }
        let boot = crate::board::snapshot(live).map(|shown| shown.boot_id.clone());
        let handle = self.terminal.link.handle.as_ref();
        let (Some(boot), Some(handle)) = (boot, handle) else {
            return Err(gone());
        };
        let params = serde_json::json!({"workspace_id": shown.space, "focus": false});
        let asked = handle.request(&boot, Method::TabCreate, params);
        asked
            .map(|_| ())
            .map_err(|error| crate::Error::Ssh(error.to_string()))
    }

    /// Runs the person's own command at `place`: in the space `shown`, or
    /// where the user is.
    fn run_own_command(&mut self, place: usize, shown: Option<&MenuScope>) -> crate::Result<()> {
        let command = self.shell.own_commands.all().get(place).cloned();
        let command = command.ok_or(crate::Error::NativeMenu("menu target changed"))?;
        match shown {
            Some(shown) => self.start_tab_in(shown, command.argv),
            None => self.start_tab("", command.argv),
        }
    }

    /// What a space's long-press menu has after its shipped items: New
    /// worktree… and the person's own rows.
    pub(crate) fn own_space_rows(
        &self,
        shown: &MenuScope,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        // After the shipped items: a worktree of the space, then the own rows.
        let worktree = self.worktree_origin(shown).map(|origin| {
            item("space-new-worktree".into(), super::worktree::NEW.into())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.ask_worktree(origin.clone(), cx);
                }))
                .into_any_element()
        });
        // Only Herdr 2 starts a program with a tab.
        let shared = self.shared_space(shown).is_some();
        let rows = shared.then(|| own_rows(&self.shell.own_commands, Menu::Space));
        let rows = rows.unwrap_or_default().into_iter();
        let rows = rows.map(|row| match row {
            Row::Own(place, command) => {
                let shown = shown.clone();
                item(format!("space-own-{place}"), command.name)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.shell.sidebar.long_press = None;
                        if let Err(error) = this.run_own_command(place, Some(&shown)) {
                            this.terminal.live.status = error.to_string();
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            }
            _ => separator(),
        });
        worktree.into_iter().chain(rows).collect()
    }

    /// The press layer and the secondary click of the + button.
    pub(crate) fn new_tab_press(&self, button: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        if !self.terminal.core_mode {
            return button;
        }
        div()
            .id("shell-new-tab-press")
            .relative()
            .flex_none()
            .h_full()
            // The pointer's second button, or a Control-click, before the
            // button takes the press as a tap.
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                if secondary_press(event.button, &event.modifiers) {
                    this.open_new_tab_menu(event.position, cx);
                    cx.stop_propagation();
                }
            }))
            .child(button)
            .child(row_press_layer(cx, |app, at| {
                if app.terminal.core_mode && !app.input_modal() {
                    app.shell.new_tab.at = Some(at);
                }
            }))
            .into_any_element()
    }

    /// The open + menu, drawn over everything at the press.
    pub(crate) fn render_new_tab_menu(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let at = self.shell.new_tab.at?;
        if self.input_modal() || !self.terminal.core_mode {
            self.shell.new_tab.at = None;
            return None;
        }
        // A long press opens the menu before the file is read.
        self.open_own_commands(cx);
        self.list_host_programs(cx);
        let mut list = div()
            .id("shell-new-tab-menu")
            .debug_selector(|| "shell-new-tab-menu".into())
            .role(Role::Menu)
            .w(px(metric::MENU_WIDTH))
            .py(px(metric::MENU_PADDING))
            .max_h(px(MENU_HEIGHT))
            .overflow_y_scroll()
            .rounded(radius::of(radius::POPOVER))
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .occlude()
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.shell.new_tab.at = None;
                cx.notify();
            }));
        let host = self.shell.host_programs.of(&self.terminal.reconnect.target);
        for (index, row) in rows(&self.shell.own_commands, host).into_iter().enumerate() {
            list = list.child(match row {
                Row::Separator => separator(),
                Row::Start(label, argv) => item(format!("new-tab-{index}"), label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let result = this.start_tab("", argv.clone());
                        this.told(result, cx);
                    }))
                    .into_any_element(),
                Row::Review(label, argv) => item(format!("new-tab-{index}"), format!("{label}…"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.shell.new_tab.at = None;
                        let link = &this.terminal;
                        let ask = Ask::Program {
                            host: link.reconnect.target.clone(),
                            generation: link.link.generation,
                            argv: argv.clone(),
                        };
                        this.open_prompt(Prompt::new(ask, cx), window, cx);
                    }))
                    .into_any_element(),
                Row::Shell(path, default) => {
                    let argv = vec![path.clone()];
                    whole_item(format!("new-tab-{index}"), path.clone())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let result = this.start_tab("", argv.clone());
                            this.told(result, cx);
                        }))
                        .child(default_shell(index, path, default, cx))
                        .into_any_element()
                }
                Row::Own(place, command) => {
                    let edited = command.clone();
                    item(format!("new-tab-own-{place}"), command.name)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.shell.new_tab.at = None;
                            let result = this.run_own_command(place, None);
                            this.told(result, cx);
                        }))
                        .child(edit(place, edited, cx))
                        .into_any_element()
                }
            });
        }
        // The rows of a space's menu are edited here too: that menu is short
        // and already has the shipped items.
        for (place, command) in self.shell.own_commands.of(Menu::Space) {
            let label = format!("{} · space menu", command.name);
            let command = command.clone();
            list = list.child(
                item(format!("new-tab-space-{place}"), label)
                    .text_color(rgb(color::MUTED))
                    .child(edit(place, command, cx)),
            );
        }
        list = list
            .child(separator())
            .child(
                item("new-tab-named".into(), NAMED.into()).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.shell.new_tab.at = None;
                        this.open_prompt(Prompt::new(Ask::NamedTab, cx), window, cx);
                    },
                )),
            )
            .child(item("new-tab-add".into(), ADD.into()).on_click(cx.listener(
                |this, _, window, cx| {
                    this.shell.new_tab.at = None;
                    this.open_prompt(Prompt::new(Ask::Command(None, None), cx), window, cx);
                },
            )));
        Some(
            deferred(anchored().position(at).snap_to_window().child(list))
                .with_priority(1)
                .into_any_element(),
        )
    }

    fn told(&mut self, result: crate::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
    }
}

/// The part of a shell's row that makes it the host's default.
fn default_shell(index: usize, path: String, default: bool, cx: &mut Context<Smoke>) -> AnyElement {
    let (label, ink) = if default {
        ("✓ Default", color::MUTED)
    } else {
        ("Make default", color::ACCENT)
    };
    row_end(format!("new-tab-default-{index}"))
        .aria_label(format!("{label}: {path}"))
        .text_color(rgb(ink))
        .child(label)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.set_default_shell(&path, cx);
            cx.stop_propagation();
        }))
        .into_any_element()
}

/// A second thing to press at the end of a row.
fn row_end(id: String) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(gpui::ElementId::Name(id.into()))
        .debug_selector(move || selector)
        .role(Role::Button)
        .flex_none()
        .h(px(metric::TOUCH))
        .px(px(metric::INLINE_GAP))
        .flex()
        .items_center()
        .text_points(text::SECONDARY)
}

/// The part of an own row that edits it instead of running it.
fn edit(place: usize, command: OwnCommand, cx: &mut Context<Smoke>) -> AnyElement {
    row_end(format!("new-tab-edit-{place}"))
        .aria_label(format!("Edit {}", command.name))
        .text_color(rgb(color::ACCENT))
        .child("Edit")
        .on_click(cx.listener(move |this, _, window: &mut Window, cx| {
            this.shell.new_tab.at = None;
            let ask = Ask::Command(Some(place), Some(command.clone()));
            this.open_prompt(Prompt::new(ask, cx), window, cx);
            cx.stop_propagation();
        }))
        .into_any_element()
}

fn item(id: String, label: String) -> gpui::Stateful<gpui::Div> {
    let text = div().min_w_0().truncate().child(label.clone());
    item_of(id, label, text)
}

/// An item whose label is what runs: it takes the lines it needs.
fn whole_item(id: String, label: String) -> gpui::Stateful<gpui::Div> {
    let text = div().min_w_0().flex_1().child(label.clone());
    item_of(id, label, text)
}

fn item_of(id: String, label: String, text: gpui::Div) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(gpui::ElementId::Name(id.into()))
        .debug_selector(move || selector)
        .role(Role::MenuItem)
        .aria_label(label)
        .min_h(px(metric::MENU_ITEM.max(metric::TOUCH)))
        .px(px(metric::SIDE))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(metric::INLINE_GAP))
        .child(text)
}

fn separator() -> AnyElement {
    div()
        .h(px(metric::LINE))
        .my_1()
        .bg(rgb(color::SEPARATOR))
        .into_any_element()
}

#[cfg(test)]
#[path = "new_tab_menu_tests.rs"]
mod tests;
