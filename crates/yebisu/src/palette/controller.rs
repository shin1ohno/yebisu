//! Window-owned palette session and catalog projection.
use super::{
    Entry, Owner, PaletteSession,
    model::{BrowseRow, Selection, browse, rank_matches},
};
use crate::{
    actions::{self, Action, presentation::UiContext},
    app::Smoke,
    input_port::world::field,
};
use gpui::{Context, Window};
use sheprd_commands::Command;
use yebisu_input::FieldEvent;

impl Smoke {
    /// Left, top, width and height without the safe areas and the keyboard,
    /// for a panel over the whole window.
    pub(crate) fn palette_usable_viewport(&self, window: &Window) -> (f32, f32, f32, f32) {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let height = f32::from(viewport.height);
        let insets = self.platform_insets(window);
        let mut left = f32::from(insets.safe_area.left);
        let right = f32::from(insets.safe_area.right);
        let top = f32::from(insets.safe_area.top);
        let bottom = f32::from(insets.safe_area.bottom);
        let size = crate::layout::Size::new(width, height);
        let keyboard = crate::shell::fit::ime_keyboard(size, &insets.ime);
        let docked = crate::shell::fit::docked_keyboard_height(size, keyboard);
        let mut usable_width = (width - left - right).max(0.);
        let mut usable_height = (height - top - bottom.max(docked)).max(0.);
        if let Some(keyboard) = keyboard.filter(|_| docked == 0.) {
            let panel_width = (usable_width - 32.).clamp(0., 680.);
            let panel_left = left + (usable_width - panel_width) / 2.;
            let horizontal_overlap =
                panel_left < keyboard.right() && keyboard.x < panel_left + panel_width;
            if horizontal_overlap {
                let above = (keyboard.y - top).max(0.);
                if above >= 252. {
                    usable_height = usable_height.min(above);
                } else {
                    let before = (keyboard.x - left).max(0.);
                    let after = (width - right - keyboard.right()).max(0.);
                    if after > before {
                        left = keyboard.right();
                        usable_width = after;
                    } else {
                        usable_width = before;
                    }
                }
            }
        }
        (left, top, usable_width, usable_height)
    }
    pub(crate) fn reconcile_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.actions.palette.session.as_ref() else {
            return;
        };
        let (_, _, width, height) = self.palette_usable_viewport(window);
        let small = width < 192. || height < 252.;
        let covered =
            self.input_modal() || self.find_asked() || self.search_open() || self.rename_open();
        if small || covered || !self.terminal.open {
            if small {
                self.terminal.live.status = "Window too small for the command palette".into();
            }
            self.close_palette(window, cx);
            return;
        }
        let owner = self.palette_owner();
        let ended = session.ended || !session.owner.holds(&owner);
        let current = session.selected;
        let available = selections(&self.palette_catalog(), self.palette_query());
        if let Some(session) = self.actions.palette.session.as_mut() {
            session.ended = ended;
            session.owner = owner;
            if !current.is_some_and(|selected| available.contains(&selected)) {
                session.selected = available.first().copied();
            }
        }
    }

    /// What is typed, marked text included: the rows follow a composition.
    pub(super) fn palette_query(&self) -> &str {
        self.field_text(field::PALETTE).unwrap_or_default()
    }

    /// A key or a text in the palette's field.
    pub(crate) fn palette_field_event(
        &mut self,
        event: FieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            FieldEvent::Changed => {
                let rows = self.palette_catalog();
                let first = selections(&rows, self.palette_query()).first().copied();
                if let Some(session) = self.actions.palette.session.as_mut() {
                    session.selected = first;
                    session.scroll.scroll_to_item(0);
                    session.notice = None;
                }
            }
            FieldEvent::Up => self.navigate_palette(true),
            FieldEvent::Down => self.navigate_palette(false),
            FieldEvent::Submit(_) => self.activate_palette(window, cx),
            FieldEvent::Cancel => self.close_palette_for(window, cx, "keyboard"),
            FieldEvent::Paste => {}
        }
        cx.notify();
    }

    /// The status line that says what was refused is behind the palette.
    pub(crate) fn note_refusal_in_palette(&mut self) {
        if let (Some(session), Some(status)) = (
            self.actions.palette.session.as_mut(),
            &self.actions.key_status,
        ) {
            session.notice = Some(status.text.clone());
        }
    }
    pub(crate) fn toggle_palette(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.toggle_palette_from(window, cx, Entry::Test)
    }

    pub(crate) fn toggle_palette_from(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        entry: Entry,
    ) -> crate::Result<()> {
        self.toggle_palette_with_policy(window, cx, false, entry)
    }

    pub(crate) fn toggle_palette_from_prefix(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        self.toggle_palette_with_policy(window, cx, true, Entry::Prefix)
    }

    fn toggle_palette_with_policy(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        prefix: bool,
        entry: Entry,
    ) -> crate::Result<()> {
        if self.actions.palette.is_open() {
            self.close_palette_for(window, cx, "toggle");
            return Ok(());
        }
        let (_, _, width, height) = self.palette_usable_viewport(window);
        if width < 192.
            || height < 252.
            || !window.is_window_active()
            || !self.terminal_has_keys()
            || !(if prefix {
                actions::catalog_for_keys(&self.terminal, &self.actions, true)
            } else {
                self.palette_catalog()
            })
            .iter()
            .any(|row| row.info.command == Command::Palette && row.available)
        {
            self.terminal.live.status = "Command palette unavailable in this context".into();
            cx.notify();
            return Err(crate::Error::PaletteUiContext);
        }
        let owner = self.palette_owner();
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let qa = {
            self.actions.palette.next_session = self.actions.palette.next_session.saturating_add(1);
            std::rc::Rc::new(std::cell::RefCell::new(super::qa::Paint {
                id: self.actions.palette.next_session,
                ..Default::default()
            }))
        };
        let selected = selections(&self.palette_catalog(), "").first().copied();
        self.actions.host_keys.clear_press();
        self.handoff.cancel();
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.actions.palette.session = Some(PaletteSession {
            #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
            entry,
            owner,
            ended: false,
            selected,
            scroll: gpui::ScrollHandle::new(),
            notice: None,
            #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
            qa,
        });
        self.observation
            .record(serde_json::json!({"kind":"palette-open", "entry":format!("{entry:?}")}));
        self.focus_field(field::PALETTE, window, cx);
        Ok(())
    }

    fn navigate_palette(&mut self, backward: bool) {
        let Some(session) = self.actions.palette.session.as_ref() else {
            return;
        };
        let selected = session.selected;
        let rows = self.palette_catalog();
        let query = self.palette_query().to_owned();
        let candidates = selections(&rows, &query);
        if candidates.is_empty() {
            return;
        }
        let position =
            selected.and_then(|item| candidates.iter().position(|candidate| *candidate == item));
        let next = if backward {
            position.map_or(candidates.len() - 1, |index| {
                (index + candidates.len() - 1) % candidates.len()
            })
        } else {
            position.map_or(0, |index| (index + 1) % candidates.len())
        };
        if let Some(session) = self.actions.palette.session.as_mut() {
            session.selected = candidates.get(next).copied();
            if let Some(selected) = session.selected
                && let Some(index) = visual_index(&rows, &query, selected)
            {
                session.scroll.scroll_to_item(index);
            }
            session.notice = None;
        }
    }

    pub(crate) fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_palette_for(window, cx, "close");
    }

    pub(crate) fn close_palette_for(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        reason: &'static str,
    ) {
        if !self.actions.palette.is_open() {
            return;
        }
        self.actions.palette.last_close = Some(reason);
        self.actions.palette.retire();
        self.sync_input(Some(window), cx);
        cx.notify();
    }

    pub(super) fn activate_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .actions
            .palette
            .session
            .as_ref()
            .is_some_and(|session| session.ended || !session.owner.holds(&self.palette_owner()))
        {
            self.close_palette(window, cx);
            return;
        }
        let Some(selected) = self
            .actions
            .palette
            .session
            .as_ref()
            .and_then(|session| session.selected)
        else {
            return;
        };
        let Selection::Command(command) = selected else {
            if let Selection::MissingTabs(number) = selected {
                let rows = self.palette_catalog();
                let reason = rows
                    .iter()
                    .find(|row| row.info.command == Command::TabNumber(number))
                    .and_then(|row| row.reason.as_deref())
                    .map(str::to_owned);
                if let Some(session) = self.actions.palette.session.as_mut() {
                    session.notice = reason;
                }
            }
            return;
        };
        let rows = self.palette_catalog();
        let Some(row) = rows.iter().find(|row| row.info.command == command) else {
            return;
        };
        if !row.available {
            if let Some(session) = self.actions.palette.session.as_mut() {
                session.notice = Some(format!(
                    "{}: {}",
                    row.label,
                    row.reason.as_deref().map_or("Unavailable", |reason| reason)
                ));
            }
            return;
        }
        if command == Command::Find {
            self.open_find(window, cx);
            if self.find.is_none() {
                // A retry belongs to this still-visible palette, not a later
                // terminal owner. A fresh activation will recheck the inbox.
                self.find_open_retry = None;
                if let Some(session) = self.actions.palette.session.as_mut() {
                    session.notice = Some("Find: host state unavailable".into());
                }
                return;
            }
            self.actions.palette.last_activation = Some(row.info.name);
            self.actions.palette.activations = self.actions.palette.activations.saturating_add(1);
            self.actions.palette.last_close = Some("command");
        } else {
            match self.run_command(command, cx) {
                Ok(()) => {
                    self.actions.palette.last_activation = Some(row.info.name);
                    self.actions.palette.activations =
                        self.actions.palette.activations.saturating_add(1);
                    if self.actions.palette.is_open() {
                        self.close_palette_for(window, cx, "command");
                    } else {
                        self.actions.palette.last_close = Some("successor");
                    }
                }
                Err(error) => {
                    if let Some(session) = self.actions.palette.session.as_mut() {
                        session.notice = Some(format!("{}: {error}", row.label));
                    }
                }
            }
        }
    }
    pub(super) fn palette_owner(&self) -> Owner {
        let view = &self.terminal;
        Owner {
            host: view.reconnect.target.clone(),
            selection: self.board.selection,
            asked: view.switch.asked(),
            target: crate::input_target::place(&view.live, view.link.generation)
                .map(|(target, _)| target),
        }
    }

    pub(crate) fn palette_catalog(&self) -> Vec<Action> {
        actions::presentation::command_rows(
            &self.terminal,
            &self.actions,
            UiContext {
                focused: true,
                sidebar_forced: self.chrome_state().sidebar_forced,
            },
        )
    }
}

pub(super) fn selections(rows: &[Action], query: &str) -> Vec<Selection> {
    if !query.trim().is_empty() {
        return rank_matches(rows, query)
            .into_iter()
            .map(|index| Selection::Command(rows[index].info.command))
            .collect();
    }
    browse(rows)
        .into_iter()
        .filter_map(|(_, row)| match row {
            BrowseRow::Command(index) => Some(Selection::Command(rows[index].info.command)),
            BrowseRow::MissingTabs { members, .. } => {
                members
                    .first()
                    .and_then(|index| match rows[*index].info.command {
                        Command::TabNumber(number) => Some(Selection::MissingTabs(number)),
                        _ => None,
                    })
            }
        })
        .collect()
}

fn visual_index(rows: &[Action], query: &str, wanted: Selection) -> Option<usize> {
    if !query.trim().is_empty() {
        return selections(rows, query)
            .iter()
            .position(|item| *item == wanted)
            .map(|index| index + 1);
    }
    let mut last_group = None;
    let mut index = 0;
    for (group, row) in browse(rows) {
        if last_group != Some(group) {
            index += 1;
            last_group = Some(group);
        }
        let selected = match row {
            BrowseRow::Command(row) => Selection::Command(rows[row].info.command),
            BrowseRow::MissingTabs { members, .. } => {
                let first = *members.first()?;
                let Command::TabNumber(number) = rows[first].info.command else {
                    return None;
                };
                Selection::MissingTabs(number)
            }
        };
        if selected == wanted {
            return Some(index);
        }
        index += 1;
    }
    None
}
