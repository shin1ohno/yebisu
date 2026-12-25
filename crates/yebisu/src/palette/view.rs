//! Root-mounted command palette overlay.
use super::model::{BrowseRow, Selection, browse, rank_matches};
use crate::{
    actions::{self, Action},
    app::Smoke,
    input_port::{InputField, field::Look, world::field},
    shell::style::{color, metric, radius, shadow, text, tint},
};
use gpui::{prelude::*, *};
use sheprd_commands::Command;

/// The touch way to open a link, shown with or without a keyboard.
pub(crate) const TOUCH_LINK_HINT: &str = "Touch and hold a link to open it";
const HINT: &str = "↑ ↓ move · Return runs · Esc closes";
/// The terminal under the palette is not the one it opened over.
pub(super) const ENDED: &str = "The terminal changed · Return or Esc closes";
const PLACEHOLDER: &str = "Search commands";
/// Width and height with room for all of it. In less, the palette is the
/// field, its close button and the rows that fit.
const ROOMY: (f32, f32) = (192., 252.);

impl Smoke {
    pub(crate) fn shortcuts_settings_line(&self) -> String {
        if self.actions.herdr_prefix {
            let host = self.setup.host_name(&self.terminal.reconnect.target);
            return if host.display().is_empty() {
                "Shortcut style: Herdr prefix".into()
            } else {
                format!("Shortcut style: Herdr prefix · keys from {host}'s Herdr config")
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
            paint.frame = self.input_port.frames;
            paint.panel = None;
            paint.field = None;
            paint.selected = None;
        }
        let (left, top, usable_width, usable_height) = self.palette_usable_viewport(window);
        let roomy = usable_width >= ROOMY.0 && usable_height >= ROOMY.1;
        let margin = if roomy { 16. } else { 0. };
        let width = (usable_width - 2. * margin).clamp(0., 680.);
        let max_height = (usable_height - 2. * margin).clamp(0., 780.);
        let rows = self.palette_catalog();
        let query = self.palette_query().to_owned();
        let selection = session.selected;
        let mut list = div()
            .id("palette-results")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .track_scroll(&session.scroll)
            .overflow_y_scroll();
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
                            list = list.child(
                                div()
                                    .id("palette-missing-tabs")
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
                                    .child(format!("Only {count} tabs here"))
                                    .children(crate::qa_ax::mark(
                                        crate::qa_ax::ids::PALETTE_MISSING_TABS,
                                        format!("Only {count} tabs here"),
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(session) = this.actions.palette.session.as_mut()
                                        {
                                            session.selected = Some(Selection::MissingTabs(number));
                                            session.notice =
                                                Some(format!("Only {count} tabs here"));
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
        let counts = super::model::counts(&rows);
        let notice = if session.ended {
            ENDED.to_owned()
        } else {
            session.notice.clone().unwrap_or_else(|| HINT.to_owned())
        };
        let field = self.render_palette_field(session, cx);
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let panel_paint = session.qa.clone();
        let host_kind = if self.terminal.core_mode {
            "Herdr 2"
        } else {
            "Herdr 1"
        };
        let close = Self::palette_close(cx);
        let (head, foot) = if roomy {
            let title = div()
                .px_4()
                .min_h(px(metric::TOUCH))
                .flex()
                .items_center()
                .justify_between()
                .child("Command Palette")
                .child(host_kind)
                .child(close);
            (
                vec![title.into_any_element(), field],
                Vec::from(self.palette_foot(notice, counts, host_kind, cx)),
            )
        } else {
            let field = div().flex_1().min_w_0().child(field);
            let row = div().flex().flex_none().items_center().child(field);
            // What the keys do is no news; anything else is.
            let news = (notice != HINT).then(|| div().px_4().child(notice).into_any_element());
            (
                std::iter::once(row.child(close).into_any_element())
                    .chain(news)
                    .collect(),
                Vec::new(),
            )
        };
        let panel = div()
            .id("action-palette")
            .debug_selector(|| "action-palette".into())
            .absolute()
            .left(px(left + (usable_width - width) / 2.))
            .top(px(
                top + ((usable_height - max_height) / 2.).clamp(margin, 96.)
            ))
            .w(px(width))
            .max_h(px(max_height))
            .flex()
            .flex_col()
            .rounded(px(radius::POPOVER))
            .shadow(vec![shadow::POPOVER.box_shadow()])
            .overflow_hidden()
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
            .children(head)
            .child(list)
            .children(foot);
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

    /// The notice and what the keys do, below the rows.
    fn palette_foot(
        &self,
        notice: String,
        (available, total): (usize, usize),
        host_kind: &'static str,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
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
        [
            div()
                .px_4()
                .min_h(px(metric::TOUCH))
                .text_color(rgb(color::MUTED))
                .child(notice)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap_x_4()
                        .child(format!(
                            "{available} / {total} commands available on {host_kind}"
                        ))
                        .child(
                            div()
                                .debug_selector(|| "palette-touch-hint".into())
                                .child(TOUCH_LINK_HINT),
                        ),
                )
                .into_any_element(),
            div()
                .px_4()
                .min_h(px(metric::TOUCH))
                .flex()
                .flex_wrap()
                .justify_between()
                .child(settings_line)
                .children(key_notice)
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
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.actions.palette.retire();
                            this.actions.palette.last_close = Some("settings");
                            this.settings_page = crate::settings_pages::Page::Input;
                            this.begin_settings_modal(window, cx);
                            cx.notify();
                        })),
                )
                .into_any_element(),
        ]
    }

    fn palette_close(cx: &mut Context<Self>) -> AnyElement {
        div()
            .id("palette-close")
            .debug_selector(|| "palette-close".into())
            .relative()
            .flex_none()
            .min_h(px(metric::TOUCH))
            .min_w(px(metric::TOUCH))
            .child("×")
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::PALETTE_CLOSE,
                "Close",
            ))
            .on_click(
                cx.listener(|this, _, window, cx| {
                    this.close_palette_for(window, cx, "close-button")
                }),
            )
            .into_any_element()
    }

    fn render_palette_field(
        &self,
        session: &super::PaletteSession,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = Look {
            placeholder: PLACEHOLDER,
            size: text::NAME,
            caret_inset: 12.,
        };
        let field = InputField::new(field::PALETTE, "palette-field", look)
            .render(cx)
            .relative()
            .flex_none()
            .h(px(metric::TOUCH))
            .w_full()
            .bg(rgb(0x3b4252))
            .font_family("SauceCodePro Nerd Font Mono")
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::PALETTE_FIELD,
                PLACEHOLDER,
            ));
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let field = {
            let paint = session.qa.clone();
            field.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, _, _| {
                        paint.borrow_mut().field = Some(super::qa::rect(bounds));
                    },
                )
                .absolute()
                .inset_0(),
            )
        };
        #[cfg(not(any(all(target_os = "ios", target_abi = "sim"), test)))]
        let _ = session;
        field.into_any_element()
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
            .text_color(rgb(if row.available {
                color::TEXT
            } else {
                color::MUTED
            }))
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
                    .flex()
                    .flex_col()
                    .child(if row.available {
                        row.label.clone()
                    } else {
                        format!("⊘ {}", row.label)
                    })
                    .children(row.reason.as_ref().map(|reason| {
                        div()
                            .debug_selector(move || format!("palette-reason-{name}"))
                            .child(reason.clone())
                    })),
            )
            .child(
                div()
                    .debug_selector(move || format!("palette-keycap-{name}-{key_selector}"))
                    .when(!row.available, |keycap| keycap.line_through())
                    .child(keys),
            )
            .children(command_mark(command, row.label.clone()))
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
