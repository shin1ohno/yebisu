//! Root-mounted command palette overlay.
use super::model::{BrowseRow, Selection, browse, rank_matches};
use crate::{
    actions::{self, Action},
    app::Smoke,
    shell::style::{color, metric, radius, shadow, tint},
};
use gpui::{prelude::*, *};
use sheprd_commands::Command;

/// The touch way to open a link, shown with or without a keyboard.
pub(crate) const TOUCH_LINK_HINT: &str = "Touch and hold a link to open it";

impl Smoke {
    pub(crate) fn shortcuts_settings_line(&self) -> String {
        if self.actions.herdr_prefix {
            // With default keys in use, `shortcut_notice` beside it says so.
            let host = self.setup.host_name(&self.terminal.reconnect.target);
            let server = self.actions.use_server_keybindings;
            let from_host = self
                .actions
                .host_keys
                .uses_host_config(&self.terminal, server);
            return if from_host && !host.display().is_empty() {
                format!("Shortcut style: Herdr prefix · keys from {host}'s Herdr config")
            } else {
                "Shortcut style: Herdr prefix".into()
            };
        }
        let command = if self.terminal.input.options.command_control {
            "Ctrl"
        } else {
            "Local"
        };
        let priority = if self.actions.terminal_priority {
            "Terminal"
        } else {
            "App"
        };
        format!("Command key: {command} · Shortcut priority: {priority}")
    }

    pub(crate) fn render_palette(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let session = self.actions.palette.session.as_ref()?;
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        {
            let mut paint = session.qa.borrow_mut();
            paint.frame = self.actions.palette.frames;
            paint.panel = None;
            paint.field = None;
            paint.selected = None;
        }
        let (left, top, usable_width, usable_height) = self.palette_usable_viewport(window);
        let width = (usable_width - 32.).min(680.);
        let max_height = (usable_height - 32.).min(780.);
        // The lowest the list gets: one whole row. In a narrow panel its
        // reason takes three lines, in a wide one a single line. The lines
        // below the list give way, so no more than that.
        let least_list = if width < 480. { 108. } else { 64. };
        let rows = self.palette_catalog();
        let query = session.field.read(cx).query().map(str::to_owned);
        let selection = session.selected;
        // Blocks, not a flex column: that would squeeze a row with a reason to
        // its least height, and the next row would lie over the reason.
        let mut list = div()
            .id("palette-results")
            .flex_1()
            .min_h(px(least_list))
            .track_scroll(&session.scroll)
            .overflow_y_scroll();
        if let Some(query) = query {
            if query.trim().is_empty() {
                let mut last_group = None;
                for (group, item) in browse(&rows) {
                    if last_group != Some(group) {
                        let label = match group {
                            0 => "TABS",
                            1 => "PANES",
                            _ => "SPACE AND APP",
                        };
                        list = list.child(
                            div()
                                .px_4()
                                .py_2()
                                .text_color(rgb(color::MUTED))
                                .child(label),
                        );
                        last_group = Some(group);
                    }
                    match item {
                        BrowseRow::Command(index) => {
                            list = list.child(self.palette_row(&rows[index], selection, cx))
                        }
                        BrowseRow::MissingTabs { members, count } => {
                            if let Some(Command::TabNumber(number)) =
                                members.first().map(|index| rows[*index].info.command)
                            {
                                let is_selected = selection == Some(Selection::MissingTabs(number));
                                #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
                                let paint = session.qa.clone();
                                let text = format!("Only {count} tabs here");
                                let selector = format!("palette-missing-tabs-{text}");
                                list = list.child(
                                    div()
                                        .id("palette-missing-tabs")
                                        .debug_selector(move || selector)
                                        .relative()
                                        .px_4()
                                        .min_h(px(metric::TOUCH))
                                        .text_color(rgb(color::MUTED))
                                        .when(is_selected, |row| row.bg(Rgba::from(tint::SELECTED)))
                                        .children({
                                            #[cfg(any(
                                                all(target_os = "ios", target_abi = "sim"),
                                                test
                                            ))]
                                            {
                                                is_selected.then(|| {
                                                    canvas(
                                                        |_, _, _| (),
                                                        move |bounds, _, _, _| {
                                                            paint.borrow_mut().selected =
                                                                Some(super::qa::rect(bounds));
                                                        },
                                                    )
                                                    .absolute()
                                                    .inset_0()
                                                    .into_any_element()
                                                })
                                            }
                                            #[cfg(not(any(
                                                all(target_os = "ios", target_abi = "sim"),
                                                test
                                            )))]
                                            {
                                                None::<AnyElement>
                                            }
                                        })
                                        .child(text.clone())
                                        .children(crate::qa_ax::mark(
                                            crate::qa_ax::ids::PALETTE_MISSING_TABS,
                                            text.clone(),
                                        ))
                                        .children(check_part!(
                                            "palette.row:missing_tabs",
                                            own(text.clone()),
                                            is_selected
                                        ))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(session) =
                                                this.actions.palette.session.as_mut()
                                            {
                                                session.selected =
                                                    Some(Selection::MissingTabs(number));
                                                session.notice = Some(text.clone());
                                            }
                                            cx.notify();
                                        })),
                                );
                            }
                        }
                    }
                }
            } else {
                let ranked = rank_matches(&rows, &query);
                list = list.child(
                    div()
                        .px_4()
                        .py_2()
                        .text_color(rgb(color::MUTED))
                        .child("RESULTS"),
                );
                if ranked.is_empty() {
                    list = list.child(
                        div()
                            .px_4()
                            .py_3()
                            .child(format!("No command matches {query}")),
                    );
                }
                for index in ranked {
                    list = list.child(self.palette_row(&rows[index], selection, cx));
                }
            }
        } else {
            list = list.child(div().px_4().py_3().child("Query is too long"));
        }
        let (available, total) = super::model::counts(&rows);
        let mut notice = session.notice.clone();
        let notice = notice
            .get_or_insert_with(|| "↑ ↓ move · Return runs · Esc closes".to_owned())
            .clone();
        let field = session.field.clone();
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let panel_paint = session.qa.clone();
        let host_kind = if self.terminal.core_mode {
            "Herdr 2"
        } else {
            "Herdr 1"
        };
        let settings_line = self.shortcuts_settings_line();
        let key_notice = self
            .actions
            .herdr_prefix
            .then(|| {
                self.actions
                    .host_keys
                    .shortcut_notice(&self.terminal, self.actions.use_server_keybindings)
            })
            .flatten();
        // In a low window this scrolls by itself, so the row stays whole.
        let footer = div()
            .id("palette-footer")
            .min_h_0()
            .overflow_y_scroll()
            .child(
                div()
                    .debug_selector(|| "palette-footer-keys".into())
                    .px_4()
                    .min_h(px(metric::TOUCH))
                    .text_color(rgb(color::MUTED))
                    .child(
                        drawn_text("palette-notice", notice.clone()).children(check_part!(
                            "palette.notice",
                            own(notice),
                            None
                        )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap_x_4()
                            .child(
                                drawn_text(
                                    "palette-counts",
                                    format!(
                                        "{available} / {total} commands available on {host_kind}"
                                    ),
                                )
                                .min_w_0(),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .debug_selector(|| "palette-touch-hint".into())
                                    .child(TOUCH_LINK_HINT)
                                    .children(check_part!(
                                        "palette.hint",
                                        own(TOUCH_LINK_HINT),
                                        None
                                    )),
                            ),
                    ),
            )
            .child(
                div()
                    .debug_selector(|| "palette-footer-settings".into())
                    .px_4()
                    .min_h(px(metric::TOUCH))
                    .flex()
                    .flex_wrap()
                    .justify_between()
                    .child(
                        drawn_text("palette-footer", settings_line.clone())
                            .min_w_0()
                            .children(check_part!(
                                "palette.footer",
                                of(&self.terminal.reconnect.target, settings_line),
                                None
                            )),
                    )
                    .children(
                        key_notice
                            .map(|text| drawn_text("palette-footer", text.to_owned()).min_w_0()),
                    )
                    .child(
                        div()
                            .id("palette-settings")
                            .debug_selector(|| "palette-settings".into())
                            .relative()
                            .min_h(px(metric::TOUCH))
                            .child("Change in Settings › Input")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::PALETTE_SETTINGS,
                                "Change in Settings › Input",
                            ))
                            .children(check_part!(
                                "palette.settings",
                                own("Change in Settings › Input"),
                                None
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.retire_palette_in_window(cx);
                                this.actions.palette.last_close = Some("settings");
                                this.settings_page = crate::settings_pages::Page::Input;
                                this.begin_settings_modal(window, cx);
                                cx.notify();
                            })),
                    ),
            );
        let panel = div()
            .id("action-palette")
            .debug_selector(|| "action-palette".into())
            .absolute()
            .left(px(left + (usable_width - width) / 2.))
            .top(px(top + ((usable_height - max_height) / 2.).clamp(16., 96.)))
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .rounded(px(radius::POPOVER))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .bg(rgb(color::RAISED))
            .text_color(rgb(color::TEXT))
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::PALETTE_PANEL,
                "Command Palette",
            ))
            .children({
                #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
                {
                    Some(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                panel_paint.borrow_mut().panel = Some(super::qa::rect(bounds));
                            },
                        )
                        .absolute()
                        .inset_0()
                        .into_any_element(),
                    )
                }
                #[cfg(not(any(all(target_os = "ios", target_abi = "sim"), test)))]
                {
                    None::<AnyElement>
                }
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .flex_none()
                    .px_4()
                    .min_h(px(metric::TOUCH))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child("Command Palette")
                    .child(drawn_text("palette-host", host_kind.to_owned()))
                    .child(
                        div()
                            .id("palette-close")
                            .debug_selector(|| "palette-close".into())
                            .relative()
                            .min_h(px(metric::TOUCH))
                            .min_w(px(metric::TOUCH))
                            .child("×")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::PALETTE_CLOSE,
                                "Close",
                            ))
                            .children(check_part!("palette.close", none(), None))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_palette_for(window, cx, "close-button")
                            })),
                    ),
            )
            .child(div().flex_none().child(field))
            .child(list)
            .child(footer)
            .children(check_part!("palette", own(host_kind), None));
        Some(
            div()
                .id("palette-backdrop")
                .debug_selector(|| "palette-backdrop".into())
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .bg(rgba(0x00000099))
                .occlude()
                .children(crate::qa_ax::mark(
                    crate::qa_ax::ids::PALETTE_BACKDROP,
                    "Close command palette",
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| {
                        this.close_palette_for(window, cx, "outside");
                        cx.stop_propagation();
                    }),
                )
                .child(panel)
                .into_any_element(),
        )
    }

    fn palette_row(
        &self,
        row: &Action,
        selection: Option<Selection>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let command = row.info.command;
        let name = row.info.name;
        let selected = selection == Some(Selection::Command(command));
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let paint = self
            .actions
            .palette
            .session
            .as_ref()
            .map(|session| session.qa.clone());
        let shortcuts = actions::presentation::shortcut_labels(&self.terminal, &self.actions, row);
        let keys: String = if shortcuts.is_empty() {
            "—".into()
        } else {
            shortcuts.join(" / ")
        };
        let key_selector = keys.clone();
        div()
            .id(name)
            .relative()
            .debug_selector(move || format!("palette-row-{name}"))
            .min_h(px(metric::TOUCH))
            .px_4()
            .py_2()
            .flex()
            .justify_between()
            .gap_2()
            .when(selected, |row| row.bg(Rgba::from(tint::SELECTED)))
            .text_color(rgb(row_color(row.available)))
            .children({
                #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
                {
                    paint.filter(|_| selected).map(|paint| {
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, _, _| {
                                paint.borrow_mut().selected = Some(super::qa::rect(bounds));
                            },
                        )
                        .absolute()
                        .inset_0()
                        .into_any_element()
                    })
                }
                #[cfg(not(any(all(target_os = "ios", target_abi = "sim"), test)))]
                {
                    None::<AnyElement>
                }
            })
            .child(
                div()
                    // The rest of the row, or a long reason runs out of it.
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(drawn_text(
                        "palette-label",
                        if row.available {
                            row.label.clone()
                        } else {
                            format!("⊘ {}", row.label)
                        },
                    ))
                    .children(row.reason.as_ref().map(|reason| {
                        div()
                            .debug_selector(move || format!("palette-reason-{name}"))
                            .child(drawn_text(
                                &format!("palette-reason-{name}"),
                                reason.clone(),
                            ))
                    })),
            )
            .child(
                div()
                    .debug_selector(move || format!("palette-keycap-{name}-{key_selector}"))
                    .max_w(relative(0.5))
                    .when(!row.available, |keycap| keycap.line_through())
                    .child(keys),
            )
            .children(command_mark(command, row.label.clone()))
            .children(check_part!(
                format!("palette.row:{name}"),
                own(row_words(row)),
                selected
            ))
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(session) = this.actions.palette.session.as_mut() {
                    session.selected = Some(Selection::Command(command));
                }
                this.activate_palette(window, cx);
                cx.notify();
            }))
            .into_any_element()
    }
}

/// What a row reads as, for the device session.
#[cfg(any(test, feature = "device-check"))]
fn row_words(row: &Action) -> String {
    let sign = if row.available { "" } else { "⊘ " };
    let reason = row.reason.as_deref().map(|reason| format!(" · {reason}"));
    format!("{sign}{}{}", row.label, reason.unwrap_or_default())
}

/// A text whose debug selector (tests only) is made from the text it draws.
pub(crate) fn drawn_text(place: &str, text: String) -> Div {
    let selector = format!("{place}-{text}");
    div().debug_selector(move || selector).child(text)
}

/// A row that cannot run is grey, its name, reason and struck-out keys alike.
fn row_color(available: bool) -> u32 {
    if available { color::TEXT } else { color::MUTED }
}

fn command_mark(command: Command, label: String) -> Option<AnyElement> {
    use crate::qa_ax::{self, ids};
    match command {
        Command::Tab => qa_ax::mark(ids::PALETTE_ROW_TAB, label),
        Command::CloseTab => qa_ax::mark(ids::PALETTE_ROW_CLOSE_TAB, label),
        Command::NextTab => qa_ax::mark(ids::PALETTE_ROW_NEXT_TAB, label),
        Command::PreviousTab => qa_ax::mark(ids::PALETTE_ROW_PREVIOUS_TAB, label),
        Command::RenameTab => qa_ax::mark(ids::PALETTE_ROW_RENAME_TAB, label),
        Command::TabNumber(1) => qa_ax::mark(ids::PALETTE_ROW_TAB_1, label),
        Command::TabNumber(2) => qa_ax::mark(ids::PALETTE_ROW_TAB_2, label),
        Command::TabNumber(3) => qa_ax::mark(ids::PALETTE_ROW_TAB_3, label),
        Command::TabNumber(4) => qa_ax::mark(ids::PALETTE_ROW_TAB_4, label),
        Command::TabNumber(5) => qa_ax::mark(ids::PALETTE_ROW_TAB_5, label),
        Command::TabNumber(6) => qa_ax::mark(ids::PALETTE_ROW_TAB_6, label),
        Command::TabNumber(7) => qa_ax::mark(ids::PALETTE_ROW_TAB_7, label),
        Command::TabNumber(8) => qa_ax::mark(ids::PALETTE_ROW_TAB_8, label),
        Command::TabNumber(9) => qa_ax::mark(ids::PALETTE_ROW_TAB_9, label),
        Command::SplitRight => qa_ax::mark(ids::PALETTE_ROW_SPLIT_RIGHT, label),
        Command::SplitDown => qa_ax::mark(ids::PALETTE_ROW_SPLIT_DOWN, label),
        Command::ClosePane => qa_ax::mark(ids::PALETTE_ROW_CLOSE_PANE, label),
        Command::NextPane => qa_ax::mark(ids::PALETTE_ROW_NEXT_PANE, label),
        Command::PreviousPane => qa_ax::mark(ids::PALETTE_ROW_PREVIOUS_PANE, label),
        Command::FocusLeft => qa_ax::mark(ids::PALETTE_ROW_FOCUS_LEFT, label),
        Command::FocusRight => qa_ax::mark(ids::PALETTE_ROW_FOCUS_RIGHT, label),
        Command::FocusUp => qa_ax::mark(ids::PALETTE_ROW_FOCUS_UP, label),
        Command::FocusDown => qa_ax::mark(ids::PALETTE_ROW_FOCUS_DOWN, label),
        Command::Zoom => qa_ax::mark(ids::PALETTE_ROW_ZOOM, label),
        Command::RenamePane => qa_ax::mark(ids::PALETTE_ROW_RENAME_PANE, label),
        Command::ResizeMode => qa_ax::mark(ids::PALETTE_ROW_RESIZE_MODE, label),
        Command::ResizeLeft => qa_ax::mark(ids::PALETTE_ROW_RESIZE_LEFT, label),
        Command::ResizeRight => qa_ax::mark(ids::PALETTE_ROW_RESIZE_RIGHT, label),
        Command::ResizeUp => qa_ax::mark(ids::PALETTE_ROW_RESIZE_UP, label),
        Command::ResizeDown => qa_ax::mark(ids::PALETTE_ROW_RESIZE_DOWN, label),
        Command::Workspace => qa_ax::mark(ids::PALETTE_ROW_WORKSPACE, label),
        Command::RenameWorkspace => qa_ax::mark(ids::PALETTE_ROW_RENAME_WORKSPACE, label),
        Command::Find => qa_ax::mark(ids::PALETTE_ROW_FIND, label),
        Command::ToggleSidebar => qa_ax::mark(ids::PALETTE_ROW_TOGGLE_SIDEBAR, label),
        Command::IncreaseFontSize => qa_ax::mark(ids::PALETTE_ROW_ZOOM_IN, label),
        Command::DecreaseFontSize => qa_ax::mark(ids::PALETTE_ROW_ZOOM_OUT, label),
        Command::ResetFontSize => qa_ax::mark(ids::PALETTE_ROW_ZOOM_RESET, label),
        _ => None,
    }
}

#[cfg(test)]
#[path = "view_tests.rs"]
mod tests;
