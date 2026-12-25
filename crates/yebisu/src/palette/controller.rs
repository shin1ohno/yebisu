//! Window-owned palette session and catalog projection.
use super::{
    Entry, Owner, PaletteSession,
    field::{Event, Field},
    host_files,
    model::{BrowseRow, Panel, Selection, browse, rank_matches},
};
use crate::{
    actions::{self, Action, presentation::UiContext},
    app::Smoke,
    core::tab_program::Telnet,
};
use gpui::{AppContext, Context, Window};
use sheprd_commands::Command;

impl Smoke {
    pub(super) fn palette_usable_viewport(&self, window: &Window) -> (f32, f32, f32, f32) {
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
        let frame = self.actions.palette.frames;
        let successor = cx.entity().downgrade();
        if let Some(retiring) = self.actions.palette.retiring.as_mut()
            && !retiring.retirement_prepared
        {
            retiring
                .field
                .update(cx, |field, _| field.retire(successor, frame));
            retiring.retirement_prepared = true;
            retiring.retirement_frame = Some(frame);
            self.terminal.input.fence();
            self.retirement.reason = Some("Text input paused · retiring palette keyboard");
            self.terminal.restore_keys = true;
        }
        if self
            .actions
            .palette
            .retiring
            .as_ref()
            .is_some_and(|retiring| {
                retiring.retirement_prepared
                    && retiring.retirement_frame != Some(frame)
                    && !self.terminal.input.requires_gesture()
                    && self.retirement.reason.is_none()
            })
        {
            self.actions.palette.retiring = None;
        }
        let Some(session) = self.actions.palette.session.as_ref() else {
            return;
        };
        let (_, _, width, height) = self.palette_usable_viewport(window);
        let invalid = session.owner != self.palette_owner()
            || !self.terminal.open
            || !session.focus.is_focused(window)
            || self.input_modal()
            || self.find.is_some()
            || self.search_open()
            || self.rename_open()
            || !window.is_window_active()
            || width < 192.
            || height < 252.;
        if invalid {
            if width < 192. || height < 252. {
                self.terminal.live.status = "Window too small for the command palette".into();
            }
            if window.is_window_active() && !self.input_modal() {
                self.close_palette(window, cx);
            } else {
                self.retire_palette_in_window(cx);
                self.terminal.restore_keys = true;
            }
            return;
        }
        let query = session.field.read(cx).query().map(str::to_owned);
        let current = session.selected;
        let available = query
            .as_deref()
            .map_or_else(Vec::new, |query| self.palette_choices(query));
        if !current.is_some_and(|selected| available.contains(&selected))
            && let Some(session) = self.actions.palette.session.as_mut()
        {
            session.selected = available.first().copied();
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
        let reopening = self
            .actions
            .palette
            .retiring
            .as_ref()
            .is_some_and(|retiring| {
                retiring.retirement_prepared
                    && retiring.owner.admits_reopen(&self.palette_owner())
                    && (!self.terminal.live.connected || self.terminal.navigating.is_some())
            });
        if self.actions.palette.retiring.is_some() && !reopening {
            return Err(crate::Error::PaletteUiContext);
        }
        #[cfg(target_os = "ios")]
        let retired_origin = if reopening {
            let Some(origin) = herdr_uikit::native_input_origin(window.window_handle()) else {
                return Err(crate::Error::PaletteUiContext);
            };
            Some(origin)
        } else {
            None
        };
        let focused = self.terminal_focus.is_focused(window)
            || (reopening
                && self
                    .actions
                    .palette
                    .retiring
                    .as_ref()
                    .is_some_and(|session| session.focus.is_focused(window)));
        let (_, _, width, height) = self.palette_usable_viewport(window);
        if width < 192.
            || height < 252.
            || !window.is_window_active()
            || self.input_modal()
            || self.find.is_some()
            || self.native_field_open()
            || !focused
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
        let Some(identity) = self.actions.palette.identity.checked_add(1) else {
            return Err(crate::Error::PaletteUiContext);
        };
        self.actions.palette.identity = identity;
        let field = cx.new(Field::new);
        if reopening {
            field.update(cx, |field, _| {
                field
                    .native_ready
                    .store(false, std::sync::atomic::Ordering::Release);
            });
        }
        let focus = field.read(cx).focus.clone();
        let live = field.read(cx).live.clone();
        let native_ready = field.read(cx).native_ready.clone();
        #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
        let qa = {
            self.actions.palette.next_session = self.actions.palette.next_session.saturating_add(1);
            let qa = std::rc::Rc::new(std::cell::RefCell::new(super::qa::Paint {
                id: self.actions.palette.next_session,
                ..Default::default()
            }));
            if crate::qa_ax::enabled() || cfg!(test) {
                field.update(cx, |field, _| field.qa = Some(qa.clone()));
            }
            qa
        };
        let subscription = cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            match event {
                Event::Changed => {
                    let query = field.read(cx).query().map(str::to_owned);
                    let first = query
                        .as_deref()
                        .and_then(|query| this.palette_choices(query).first().copied());
                    if let Some(session) = this.actions.palette.session.as_mut() {
                        session.selected = first;
                        session.scroll.scroll_to_item(0);
                        session.notice = None;
                    }
                }
                Event::Navigate(backward) => this.navigate_palette(*backward, cx),
                Event::Activate => this.activate_palette(window, cx),
                Event::Close(key) => {
                    this.actions.consumed.insert(key.clone());
                    this.close_palette_for(window, cx, "keyboard");
                }
                Event::OwnEscape => {
                    this.actions.consumed.insert("escape".into());
                }
            }
            cx.notify();
        });
        let selected = selections(&self.palette_catalog(), "").first().copied();
        self.actions.host_keys.clear_press();
        self.keep_selection();
        self.handoff.cancel();
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.terminal.input.detach();
        self.actions.palette.session = Some(PaletteSession {
            identity,
            entry,
            field,
            focus: focus.clone(),
            owner,
            live,
            native_ready,
            #[cfg(target_os = "ios")]
            retired_origin,
            selected,
            links: self.terminal.screen_links(),
            scroll: gpui::ScrollHandle::new(),
            notice: None,
            retirement_prepared: false,
            retirement_frame: None,
            #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
            qa,
            _subscription: subscription,
        });
        if let Some(session) = &self.actions.palette.session {
            self.observation.record(
                serde_json::json!({"kind":"palette-open", "entry":format!("{:?}", session.entry)}),
            );
        }
        focus.focus(window, cx);
        window.request_virtual_keyboard();
        if reopening {
            // The replacement must see the successor's installed input handler.
            // The first callback precedes the next draw; the second follows it.
            let owner = cx.entity().downgrade();
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |_, cx| {
                    if let Some(owner) = owner.upgrade() {
                        owner.update(cx, |this, _| {
                            if this.local_palette_retirement() == Some(identity) {
                                this.request_text_retirement();
                            }
                        });
                    }
                });
            });
        }
        cx.notify();
        Ok(())
    }

    fn navigate_palette(&mut self, backward: bool, cx: &mut Context<Self>) {
        let Some(session) = self.actions.palette.session.as_ref() else {
            return;
        };
        let query = session.field.read(cx).query().map(str::to_owned);
        let selected = session.selected;
        let rows = self.palette_catalog();
        let Some(query) = query else { return };
        let candidates = self.palette_choices(&query);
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
                && let Some(index) = visual_index(&rows, &query, selected, &candidates)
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
        self.retire_palette_in_window(cx);
        self.terminal.restore_keys = true;
        self.restore_terminal_keys(window, cx, "palette-close");
        cx.notify();
    }

    pub(crate) fn retire_palette_in_window(&mut self, cx: &mut Context<Self>) {
        if !self.actions.palette.is_open() {
            return;
        }
        let frame = self.actions.palette.frames;
        let successor = cx.entity().downgrade();
        if let Some(session) = self.actions.palette.session.as_mut() {
            session
                .field
                .update(cx, |field, _| field.retire(successor, frame));
            session.retirement_prepared = true;
            session.retirement_frame = Some(frame);
        }
        self.actions.palette.retire();
        self.terminal.input.fence();
        self.retirement.reason = Some("Text input paused · retiring palette keyboard");
    }

    pub(super) fn activate_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .actions
            .palette
            .session
            .as_ref()
            .is_some_and(|session| session.owner != self.palette_owner())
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
        if selected == Selection::Telnet {
            self.actions.consumed.insert("enter".into());
            let query = self.actions.palette.session.as_ref();
            let query = query.and_then(|session| session.field.read(cx).query());
            let query = query.unwrap_or_default().to_owned();
            match self.run_palette_telnet(&query) {
                Ok(()) => self.close_palette_for(window, cx, "command"),
                Err(reason) => {
                    if let Some(session) = self.actions.palette.session.as_mut() {
                        session.notice = Some(reason);
                    }
                }
            }
            return;
        }
        if let Selection::Panel(index) = selected {
            let Some(panel) = self.palette_panels().into_iter().nth(index) else {
                return;
            };
            self.actions.consumed.insert("enter".into());
            self.close_palette_for(window, cx, "command");
            self.toggle_mod_panel(&panel.id, window, cx);
            return;
        }
        if let Selection::Link(index) = selected {
            self.open_palette_link(index, window, cx);
            return;
        }
        if selected == Selection::Files {
            self.actions.consumed.insert("enter".into());
            match self.run_palette_files(window, cx) {
                Ok(()) => self.actions.palette.last_close = Some("command"),
                Err(reason) => {
                    if let Some(session) = self.actions.palette.session.as_mut() {
                        session.notice = Some(reason);
                    }
                }
            }
            return;
        }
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
        self.actions.consumed.insert("enter".into());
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
            // open_find has installed its successor and moved the old session
            // to retiring; prepare its field before returning to native input.
            self.reconcile_palette(window, cx);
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
        Owner {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            boot: self
                .terminal
                .live
                .snapshot
                .as_ref()
                .map(|snapshot| snapshot.boot_id.clone()),
            selection: self.board.selection,
            destination: crate::terminal_input::destination(
                &self.terminal.live,
                self.terminal.link.generation,
            ),
        }
    }

    /// The mods of this host that are on.
    pub(crate) fn palette_panels(&self) -> Vec<Panel> {
        let dock = crate::shell::mods::region_label(crate::layout::Region::M2);
        let entries = self.mod_entries().into_iter().filter(|entry| !entry.off);
        entries
            .map(|entry| Panel {
                label: format!(
                    "{} {} · {dock}",
                    if entry.shown { "Hide" } else { "Show" },
                    entry.label
                ),
                id: entry.id,
            })
            .collect()
    }

    pub(crate) fn palette_catalog(&self) -> Vec<Action> {
        let mut rows: Vec<Action> = actions::presentation::command_rows(
            &self.terminal,
            &self.actions,
            UiContext {
                focused: true,
                sidebar_forced: self.chrome_state().sidebar_forced,
            },
        );
        // A tab is found by what it is called too, not only by its number.
        let titles = self.tab_titles();
        for row in &mut rows {
            if let Command::TabNumber(number) = row.info.command
                && let Some(title) = usize::from(number)
                    .checked_sub(1)
                    .and_then(|index| titles.get(index)?.as_ref())
            {
                row.label = format!("{} · {title}", row.label);
            }
        }
        rows
    }
}

pub(super) fn selections(rows: &[Action], query: &str) -> Vec<Selection> {
    if !query.trim().is_empty() {
        let telnet = Telnet::parse(query).map(|_| Selection::Telnet);
        let commands = rank_matches(rows, query)
            .into_iter()
            .map(|index| Selection::Command(rows[index].info.command));
        let files = host_files::found(query).then_some(Selection::Files);
        return telnet.into_iter().chain(commands).chain(files).collect();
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

/// The drawn row of `wanted`, one of `choices`, headings counted.
fn visual_index(
    rows: &[Action],
    query: &str,
    wanted: Selection,
    choices: &[Selection],
) -> Option<usize> {
    let place = choices.iter().position(|item| *item == wanted)?;
    if !query.trim().is_empty() {
        return Some(place + 1);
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
    // After every command row: the mods' panels under their heading, then the links under theirs.
    let first = |kind: fn(&Selection) -> bool| choices.iter().position(kind);
    let panels = choices
        .iter()
        .filter(|item| matches!(item, Selection::Panel(_)))
        .count();
    let (first, above) = match wanted {
        Selection::Panel(_) => (first(|item| matches!(item, Selection::Panel(_)))?, 0),
        Selection::Link(_) => (
            first(|item| matches!(item, Selection::Link(_)))?,
            if panels == 0 { 0 } else { panels + 1 },
        ),
        _ => return None,
    };
    Some(index + above + 1 + place.checked_sub(first)?)
}
