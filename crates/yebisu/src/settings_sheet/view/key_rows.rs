//! Settings › Key bar (issue 2077): which keys are on each surface, and the
//! key editor. Every change is a button; nothing needs a drag. The rules are
//! `settings_pages::key_rows` and `yebisu_parity::key_rows`.
use super::{button, choice_row, group_heading, segment, segments};
use crate::shell::text_size::TextPoints as _;
use crate::{
    app::Smoke,
    qa_ax::{self, ids},
    settings_pages::{
        Page,
        key_rows::{
            Confirm, Editor, Kind, PICKER, PageState, Texts, face, refusal, surface_text,
            zone_title,
        },
    },
    shell::{
        compose_sheet::SECOND_TAP,
        hosts_sheet::{FieldKind, OptionsField},
        key_band::bar::Layout,
        style::{color, metric, radius, text, tint, weight},
    },
};
use gpui::{
    AnyElement, AppContext as _, Context, Div, Entity, EntityId, KeyDownEvent, Pixels, Rgba, Role,
    SharedString, Stateful, Toggled, Window, canvas, div, prelude::*, px, rgb,
};
use std::{cell::Cell, rc::Rc};
use yebisu_parity::key_rows::{Applied, Chord, Edit, Entry, KeyRows, Mods, Surface, Zone};

mod leave;
pub(crate) use leave::Leave;

const PLAIN_TEXT: &str =
    "The text is saved as it is in yebisu's files on this iPad. Do not put a password here.";

/// The page and the open editor's fields.
#[derive(Debug, Default)]
pub(crate) struct KeyRowsView {
    pub(crate) page: PageState,
    fields: Option<Fields>,
    /// What the open editor began with.
    start: Option<(Editor, Texts)>,
    asked: Option<leave::Asked>,
    /// When `page.confirm` was asked.
    confirming: Option<std::time::Instant>,
    /// The field and the sheet's height that `reveal` last looked at.
    revealed: Revealed,
}

type Revealed = Rc<Cell<Option<(EntityId, Pixels)>>>;

#[derive(Debug)]
struct Fields {
    label: Entity<OptionsField>,
    name: Entity<OptionsField>,
    text: Entity<OptionsField>,
}

impl Fields {
    fn all(&self) -> [&Entity<OptionsField>; 3] {
        [&self.label, &self.name, &self.text]
    }

    fn texts(&self, cx: &gpui::App) -> Texts {
        let read = |field: &Entity<OptionsField>| field.read(cx).text().to_owned();
        Texts {
            label: read(&self.label),
            name: read(&self.name),
            text: read(&self.text),
        }
    }
}

impl Smoke {
    /// Edit keys… in the … menu: Settings at the surface that shows now.
    pub(crate) fn open_key_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The press waited in a queue: another panel may have the keyboard.
        if self.input_modal() || self.native_field_open() || self.actions.palette.is_open() {
            return;
        }
        let layout = self.keyboard_bar_model().and_then(|model| model.layout);
        self.shell.key_rows.page = PageState::at(match layout {
            Some(Layout::Bar) => Surface::Bar,
            Some(Layout::Row) | None => Surface::Row,
        });
        self.settings_page = Page::KeyRows;
        self.begin_settings_modal(window, cx);
    }

    /// The sheet or the page closes: a late commit finds no field.
    pub(crate) fn close_key_rows(&mut self, cx: &mut Context<Self>) {
        self.close_key_editor(cx);
        self.shell.key_rows = KeyRowsView::default();
    }

    fn close_key_editor(&mut self, cx: &mut Context<Self>) {
        self.shell.key_rows.page.editor = None;
        self.shell.key_rows.page.confirm = None;
        self.shell.key_rows.start = None;
        self.shell.key_rows.asked = None;
        if let Some(fields) = self.shell.key_rows.fields.take() {
            for field in fields.all() {
                field.update(cx, |field, _| field.set_enabled(false));
            }
        }
    }

    /// Escape closes the key editor before it closes the sheet.
    pub(crate) fn escape_key_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_page != Page::KeyRows || self.shell.key_rows.page.editor.is_none() {
            return false;
        }
        self.leave_settings_page(Leave::Editor, window, cx);
        true
    }

    fn leave_key_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_key_editor(cx);
        self.shell.key_rows.page.notice = None;
        self.settings_focus.focus(window, cx);
        window.dismiss_virtual_keyboard();
        cx.notify();
    }

    /// The sheet keeps every key press but a character for these fields.
    pub(super) fn key_editor_accepts_key(
        &self,
        event: &KeyDownEvent,
        window: &Window,
        cx: &gpui::App,
    ) -> bool {
        let modifiers = event.keystroke.modifiers;
        let typed = event.keystroke.key_char.as_deref();
        self.settings_page == Page::KeyRows
            && !(modifiers.platform || modifiers.control || modifiers.function)
            && typed.is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control))
            && self.shell.key_rows.fields.as_ref().is_some_and(|fields| {
                fields
                    .all()
                    .iter()
                    .any(|field| field.read(cx).active(window))
            })
    }

    /// Makes one change; a refused one says why and changes nothing.
    fn edit_key_rows(&mut self, edit: Edit, cx: &mut Context<Self>) -> Option<Applied> {
        let Some(host) = &mut self.settings else {
            return None;
        };
        let applied = host.key_rows.apply(edit);
        host.flush();
        // "Tap again" was for the next tap.
        self.shell.key_rows.page.confirm = None;
        self.adopt_key_rows(cx);
        cx.notify();
        match applied {
            Ok(applied) => {
                self.shell.key_rows.page.notice = None;
                Some(applied)
            }
            Err(error) => {
                self.shell.key_rows.page.notice = Some(refusal(&error));
                None
            }
        }
    }

    fn add_to_key_rows(&mut self, entry: Entry, cx: &mut Context<Self>) {
        let rows = self.shell.frame.key_rows.clone();
        let edit = self.shell.key_rows.page.add(&rows, entry);
        let to_menu = matches!(
            &edit,
            Edit::Insert {
                zone: Zone::Menu,
                ..
            }
        );
        let beside_menu_key = matches!(
            self.shell.key_rows.page.place(&rows),
            Some((_, Zone::Menu, _))
        );
        if self.edit_key_rows(edit, cx).is_some() {
            let page = &mut self.shell.key_rows.page;
            page.selected = Some(entry);
            if to_menu && !beside_menu_key {
                let (_, name) = face(&rows, entry);
                page.notice = Some(format!(
                    "The {} is full, so {name} is in ⋯.",
                    surface_text(page.surface).0.to_lowercase()
                ));
            }
        }
    }

    fn open_key_editor(&mut self, editor: Editor, texts: Texts, cx: &mut Context<Self>) {
        self.close_key_editor(cx);
        self.shell.key_rows.start = Some((editor.clone(), texts.clone()));
        let mut field = |kind, text| cx.new(|cx| OptionsField::of(kind, text, cx));
        self.shell.key_rows.fields = Some(Fields {
            label: field(FieldKind::KeyLabel, texts.label),
            name: field(FieldKind::KeyName, texts.name),
            text: field(FieldKind::KeyText, texts.text),
        });
        let page = &mut self.shell.key_rows.page;
        page.editor = Some(editor);
        page.notice = None;
        cx.notify();
    }

    fn save_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(fields)) = (
            &self.shell.key_rows.page.editor,
            &self.shell.key_rows.fields,
        ) else {
            return;
        };
        let id = editor.id;
        let draft = match editor.draft(fields.texts(cx)) {
            Ok(draft) => draft,
            Err(reason) => {
                self.shell.key_rows.page.notice = Some(reason.into());
                cx.notify();
                return;
            }
        };
        let edit = match id {
            Some(id) => Edit::UpdateCustom { id, draft },
            None => Edit::AddCustom(draft),
        };
        let Some(applied) = self.edit_key_rows(edit, cx) else {
            return;
        };
        self.leave_key_editor(window, cx);
        // A new key is for the surface that the person is looking at.
        if let Some(id) = applied.added() {
            self.add_to_key_rows(Entry::Custom(id), cx);
        }
    }

    fn confirm_key_rows(&mut self, confirm: Confirm, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let KeyRowsView {
            page, confirming, ..
        } = &mut self.shell.key_rows;
        // The first press asks, the second one does it.
        if page.confirm != Some(confirm) {
            page.confirm = Some(confirm);
            *confirming = Some(now);
            cx.notify();
            return;
        }
        if confirming.is_some_and(|asked| now.saturating_duration_since(asked) < SECOND_TAP) {
            // A double tap did not read the question.
            return;
        }
        page.confirm = None;
        let surface = page.surface;
        let edit = match confirm {
            Confirm::ResetSurface => Edit::ResetSurface(surface),
            Confirm::ResetAll => Edit::ResetAll,
            Confirm::ReplaceFile => return self.replace_refused_key_rows(cx),
            Confirm::DeleteKey => {
                let Some(id) = page.editor.as_ref().and_then(|editor| editor.id) else {
                    return;
                };
                self.leave_key_editor(window, cx);
                Edit::DeleteCustom(id)
            }
        };
        self.shell.key_rows.page.selected = None;
        self.edit_key_rows(edit, cx);
    }

    fn replace_refused_key_rows(&mut self, cx: &mut Context<Self>) {
        if let Some(host) = &mut self.settings {
            host.key_rows.replace_refused();
            host.flush();
        }
        self.adopt_key_rows(cx);
        cx.notify();
    }

    pub(super) fn settings_key_rows(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let view = column(metric::SIDE);
        let Some(host) = &self.settings else {
            return view.child("Settings unavailable").into_any_element();
        };
        if host.key_rows.refused().is_some() {
            // The reason is at the top of the sheet.
            let label = if self.shell.key_rows.page.confirm == Some(Confirm::ReplaceFile) {
                "Tap again to replace it"
            } else {
                "Replace it with the standard keys"
            };
            return view
                .child(
                    "The saved key bar cannot be read, so the standard keys show. The file stays \
                     as it is until you replace it, and yebisu then keeps a copy of it.",
                )
                .child(row().child(
                    button("key-rows-replace", label, true).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.confirm_key_rows(Confirm::ReplaceFile, window, cx);
                        },
                    )),
                ))
                .into_any_element();
        }
        let enabled = host.key_rows.can_edit();
        if self.shell.key_rows.page.editor.is_some() {
            return self.key_editor(enabled, cx);
        }
        let rows = self.shell.frame.key_rows.clone();
        let page = &self.shell.key_rows.page;
        let mut view = view
            .child(self.key_surfaces(cx))
            .child(self.selected_key(&rows, enabled, cx));
        for zone in [Zone::Keys, Zone::Menu] {
            let entries = rows.entries(page.surface, zone);
            let count = match zone {
                Zone::Keys if page.surface != Surface::Compact => {
                    format!(" · {} of {}", entries.len(), rows.limit(page.surface, zone))
                }
                _ => String::new(),
            };
            view = view.child(
                section(zone_title(page.surface, zone), count).child(chips(
                    entries
                        .into_iter()
                        .map(|entry| self.key_chip(&rows, entry, enabled, cx)),
                )),
            );
        }
        if rows.menu_is_unreachable(page.surface) {
            view = view.child(note("⋯ is not on this bar, so its menu cannot be opened."));
        }
        let new = rows.new_keys(page.surface);
        let available = rows.available(page.surface).into_iter();
        let available = available.filter(|entry| !new.contains(entry)).collect();
        if !new.is_empty() {
            view = view.child(self.new_keys(&rows, new, enabled, cx));
        }
        view.child(
            section("AVAILABLE KEYS", String::new())
                .child(self.keys_to_add(&rows, available, enabled, cx)),
        )
        .child(self.custom_keys(&rows, enabled, cx))
        .child(self.key_rows_reset(&rows, enabled, cx))
        .into_any_element()
    }

    fn keys_to_add(
        &self,
        rows: &KeyRows,
        entries: Vec<Entry>,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        chips(entries.into_iter().map(|entry| {
            let (label, name) = face(rows, entry);
            let id = format!("key-rows-add-{}", id_text(rows, entry));
            chip(id, label, false, enabled)
                .aria_label(SharedString::from(format!("Add {name}")))
                .on_click(cx.listener(move |this, _, _, cx| this.add_to_key_rows(entry, cx)))
                .into_any_element()
        }))
    }

    /// Issue 889: a changed bar is a copy, so a key that a later version has
    /// is not on it. The page says so until the key is added or dismissed.
    fn new_keys(
        &self,
        rows: &KeyRows,
        entries: Vec<Entry>,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let surface = self.shell.key_rows.page.surface;
        section("NEW KEYS", String::new())
            .child(note("New in yebisu since you changed this bar."))
            .child(self.keys_to_add(rows, entries, enabled, cx))
            .child(row().child(
                button("key-rows-seen", "Do not add them", enabled).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.edit_key_rows(Edit::SeenNewKeys(surface), cx);
                    },
                )),
            ))
    }

    fn key_surfaces(&self, cx: &mut Context<Self>) -> Div {
        let page = &self.shell.key_rows.page;
        // They go below each other in the narrowest window, which is the one
        // that has the compact row.
        let mut options = segments("Key bar surface")
            .flex_shrink(1.)
            .max_w_full()
            .flex_wrap();
        for surface in [Surface::Row, Surface::Bar, Surface::Compact] {
            options = options.child(
                segment(
                    format!("key-rows-surface-{surface:?}").to_lowercase(),
                    surface_text(surface).0,
                    page.surface == surface,
                    true,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.shell.key_rows.page = PageState::at(surface);
                    cx.notify();
                })),
            );
        }
        column(metric::INLINE_GAP)
            .child(row().child(options))
            .child(note(surface_text(page.surface).1))
    }

    /// The selected key and what can be done with it. It is there without a
    /// selection too, so that the lists below do not move.
    fn selected_key(&self, rows: &KeyRows, enabled: bool, cx: &mut Context<Self>) -> Div {
        let page = &self.shell.key_rows.page;
        let place = page.place(rows);
        let name = place.map(|(entry, ..)| face(rows, entry).1);
        let mut actions = row();
        let steps = [
            ("key-rows-left", "Move left", page.step(rows, false)),
            ("key-rows-right", "Move right", page.step(rows, true)),
            (
                "key-rows-across",
                match (page.surface, place) {
                    (Surface::Compact, Some((_, Zone::Menu, _))) => "To first group",
                    (Surface::Compact, _) => "To second group",
                    (_, Some((_, Zone::Menu, _))) => "To the bar",
                    _ => "To ⋯",
                },
                page.across(rows),
            ),
            (
                "key-rows-remove",
                "Remove",
                place.map(|(entry, ..)| Edit::Remove {
                    surface: page.surface,
                    entry,
                }),
            ),
        ];
        for (id, label, edit) in steps {
            let can = enabled && edit.is_some();
            let control = button(id, label, can);
            actions = actions.child(match edit.filter(|_| can) {
                Some(edit) => control.on_click(cx.listener(move |this, _, _, cx| {
                    this.edit_key_rows(edit.clone(), cx);
                })),
                None => control,
            });
        }
        column(metric::INLINE_GAP)
            .child(
                div()
                    .id("key-rows-selected")
                    .role(Role::Status)
                    .font_weight(weight::SEMIBOLD)
                    .child(name.unwrap_or_else(|| "Tap a key to move or remove it.".into())),
            )
            .child(actions)
            .child(
                div()
                    .id("key-rows-notice")
                    .debug_selector(|| "key-rows-notice".into())
                    .role(Role::Status)
                    .min_h(px(metric::SIDE))
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::YELLOW))
                    .children(page.notice.clone()),
            )
    }

    fn key_chip(
        &self,
        rows: &KeyRows,
        entry: Entry,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let selected = self.shell.key_rows.page.selected == Some(entry);
        let (label, name) = face(rows, entry);
        chip(
            format!("key-rows-key-{}", id_text(rows, entry)),
            label,
            selected,
            enabled,
        )
        .aria_label(SharedString::from(name))
        .aria_selected(selected)
        .on_click(cx.listener(move |this, _, _, cx| {
            let page = &mut this.shell.key_rows.page;
            page.selected = (page.selected != Some(entry)).then_some(entry);
            page.notice = None;
            page.confirm = None;
            cx.notify();
        }))
        .into_any_element()
    }

    fn custom_keys(&self, rows: &KeyRows, enabled: bool, cx: &mut Context<Self>) -> Div {
        let keys = rows.custom_keys().map(|key| {
            let id = key.id();
            let (label, name) = face(rows, Entry::Custom(id));
            chip(format!("key-rows-edit-{id}"), label, false, enabled)
                .aria_label(SharedString::from(format!("Edit {name}")))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let editor = this.shell.frame.key_rows.custom(id).and_then(Editor::of);
                    if let Some((editor, texts)) = editor {
                        this.open_key_editor(editor, texts, cx);
                    }
                }))
                .into_any_element()
        });
        let add = button("key-rows-new", "Add key…", enabled)
            .relative()
            .children(qa_ax::mark(ids::SETTINGS_KEY_BAR_ADD, "Add key…"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.open_key_editor(Editor::new(), Texts::default(), cx);
            }));
        section("YOUR KEYS", String::new())
            .child(note(
                "One tap for a chord such as ⌃⇧P, or for a text you type often. Tap a key to change it.",
            ))
            .child(chips(keys.chain([add.into_any_element()])))
    }

    fn key_rows_reset(&self, rows: &KeyRows, enabled: bool, cx: &mut Context<Self>) -> Div {
        let page = &self.shell.key_rows.page;
        let changed = Surface::ALL
            .into_iter()
            .any(|surface| !rows.is_default(surface));
        let mut view = row();
        for (id, confirm, label, sure, can) in [
            (
                "key-rows-reset",
                Confirm::ResetSurface,
                "Reset this bar",
                "Tap again to reset this bar",
                !rows.is_default(page.surface),
            ),
            (
                "key-rows-reset-all",
                Confirm::ResetAll,
                "Reset all bars",
                "Tap again to reset all bars",
                changed,
            ),
        ] {
            let can = enabled && can;
            let label = if page.confirm == Some(confirm) {
                sure
            } else {
                label
            };
            let control = button(id, label, can);
            view = view.child(if can {
                control.on_click(cx.listener(move |this, _, window, cx| {
                    this.confirm_key_rows(confirm, window, cx);
                }))
            } else {
                control
            });
        }
        column(metric::INLINE_GAP)
            .child(view)
            .child(note("Your keys stay in the list when a bar is reset."))
    }

    fn key_editor(&mut self, enabled: bool, cx: &mut Context<Self>) -> AnyElement {
        self.take_pasted_lines(cx);
        let page = &self.shell.key_rows.page;
        let (Some(editor), Some(fields)) = (&page.editor, &self.shell.key_rows.fields) else {
            return div().into_any_element();
        };
        let mut kinds = segments("What the key sends");
        for (kind, label) in [(Kind::Key, "Key"), (Kind::Text, "Text")] {
            kinds = kinds.child(
                segment(
                    format!("key-editor-{kind:?}").to_lowercase(),
                    label,
                    editor.kind == kind,
                    enabled,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.change_key(cx, |editor| editor.kind = kind);
                })),
            );
        }
        let content = match editor.kind {
            Kind::Key => self.key_picker(editor, enabled, cx),
            Kind::Text => self.key_text(editor, fields, enabled, cx),
        };
        let label = match editor.kind {
            Kind::Key => "Label (from the key if empty)",
            Kind::Text => "Label",
        };
        let save = button("key-editor-save", "Save", enabled)
            .relative()
            .children(qa_ax::mark(ids::SETTINGS_KEY_BAR_SAVE, "Save"))
            .on_click(cx.listener(|this, _, window, cx| this.save_key(window, cx)));
        let mut actions =
            row()
                .child(save)
                .child(
                    button("key-editor-cancel", "Cancel", true).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.leave_settings_page(Leave::Editor, window, cx);
                        },
                    )),
                );
        if editor.id.is_some() {
            let label = if page.confirm == Some(Confirm::DeleteKey) {
                "Tap again to delete this key"
            } else {
                "Delete key"
            };
            actions = actions.child(button("key-editor-delete", label, enabled).on_click(
                cx.listener(|this, _, window, cx| {
                    this.confirm_key_rows(Confirm::DeleteKey, window, cx);
                }),
            ));
        }
        column(metric::SIDE)
            .child(
                div()
                    .id("key-editor-title")
                    .role(Role::Heading)
                    .text_points(text::SHEET_TITLE)
                    .font_weight(weight::SEMIBOLD)
                    .child(if editor.id.is_some() {
                        "Change key"
                    } else {
                        "New key"
                    }),
            )
            .child(row().child(kinds))
            .child(content)
            .child(self.labelled(label, &fields.label))
            .child(self.labelled("Name for VoiceOver (optional)", &fields.name))
            .child(
                div()
                    .id("key-editor-notice")
                    .debug_selector(|| "key-editor-notice".into())
                    .role(Role::Status)
                    .min_h(px(metric::SIDE))
                    .text_color(rgb(color::YELLOW))
                    .children(page.notice.clone()),
            )
            .child(actions)
            .into_any_element()
    }

    fn change_key(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Editor)) {
        let page = &mut self.shell.key_rows.page;
        if let Some(editor) = &mut page.editor {
            change(editor);
            page.notice = None;
            page.confirm = None;
        }
        cx.notify();
    }

    fn key_picker(&self, editor: &Editor, enabled: bool, cx: &mut Context<Self>) -> Div {
        let mut mods = row();
        for (id, label, name, on) in [
            ("ctrl", "⌃ Control", "Control", editor.mods.ctrl),
            ("alt", "⌥ Option", "Option", editor.mods.alt),
            ("shift", "⇧ Shift", "Shift", editor.mods.shift),
            ("cmd", "⌘ Command", "Command", editor.mods.cmd),
        ] {
            mods = mods.child(
                chip(format!("key-editor-mod-{id}"), label.into(), on, enabled)
                    .role(Role::Switch)
                    .aria_label(name)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_key(cx, |editor| toggle(&mut editor.mods, id));
                    })),
            );
        }
        let mut view = column(metric::INSET)
            .child(
                div()
                    .id("key-editor-preview")
                    .debug_selector(|| "key-editor-preview".into())
                    .role(Role::Status)
                    .text_points(text::PAGE_TITLE)
                    .child(
                        editor
                            .chord_label()
                            .unwrap_or_else(|| "Choose a key".into()),
                    ),
            )
            .child(mods);
        for keys in PICKER {
            view = view.child(chips(keys.iter().map(|&key| {
                let label = Chord::new(key, Mods::NONE).map_or_else(|_| key.into(), |c| c.label());
                let name = Chord::new(key, Mods::NONE).map_or_else(|_| key.into(), |c| c.spoken());
                let selected = editor.key.as_deref() == Some(key);
                chip(format!("key-editor-pick-{key}"), label, selected, enabled)
                    .aria_label(SharedString::from(name))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_key(cx, |editor| editor.key = Some(key.to_owned()));
                    }))
                    .into_any_element()
            })));
        }
        view
    }

    fn key_text(
        &self,
        editor: &Editor,
        fields: &Fields,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = match &editor.lines {
            Some(lines) => row()
                .child(
                    div()
                        .id("key-editor-lines")
                        .debug_selector(|| "key-editor-lines".into())
                        .child(match lines.lines().count() {
                            1 => "1 line with its line break, sent as one paste".to_owned(),
                            count => format!("{count} lines, sent as one paste"),
                        }),
                )
                .child(button("key-editor-clear", "Clear", enabled).on_click(
                    cx.listener(|this, _, _, cx| this.change_key(cx, |editor| editor.lines = None)),
                )),
            None => self.labelled("Text", &fields.text),
        };
        let enter = |on: bool, label| {
            segment(
                format!("key-editor-return-{}", u8::from(on)),
                label,
                editor.enter == on,
                enabled,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.change_key(cx, |editor| editor.enter = on);
            }))
        };
        column(metric::INSET)
            .child(body)
            .child(
                row().child(
                    button("key-editor-paste", "Paste text", enabled)
                        .on_click(cx.listener(|this, _, _, cx| this.paste_key_text(cx))),
                ),
            )
            .child(choice_row(
                "Press Return after the text",
                Some("A shell then runs it."),
                segments("Press Return after the text")
                    .child(enter(false, "Off"))
                    .child(enter(true, "On")),
            ))
            .child(note(PLAIN_TEXT))
    }

    fn labelled(&self, label: &'static str, field: &Entity<OptionsField>) -> Div {
        column(metric::TIGHT_GAP)
            .relative()
            .child(note(label))
            .child(field.clone())
            .child(self.reveal(field.clone()))
    }

    /// Scrolls the sheet to `field` when it begins to take text and when the
    /// sheet changes its height then: the on-screen keyboard makes it shorter
    /// from below, where the fields are.
    fn reveal(&self, field: Entity<OptionsField>) -> impl IntoElement + use<> {
        let list = self.shell.indicators.settings_content.handle().clone();
        let revealed = self.shell.key_rows.revealed.clone();
        canvas(
            move |bounds, window, cx| {
                if !field.read(cx).active(window) {
                    return;
                }
                let sheet = list.bounds();
                let now = Some((field.entity_id(), sheet.size.height));
                if revealed.replace(now) == now {
                    return;
                }
                let margin = px(metric::INSET);
                let below = bounds.bottom() + margin - sheet.bottom();
                let above = sheet.top() + margin - bounds.top();
                let shift = if below > px(0.) {
                    -below
                } else {
                    above.max(px(0.))
                };
                if shift != px(0.) {
                    let mut offset = list.offset();
                    offset.y += shift;
                    list.set_offset(offset);
                    window.defer(cx, |window, _| window.refresh());
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .inset_0()
    }

    fn paste_key_text(&mut self, cx: &mut Context<Self>) {
        let Some(pasted) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.shell.key_rows.page.notice = Some("There is no text to paste.".into());
            cx.notify();
            return;
        };
        self.set_key_text(pasted, cx);
    }

    fn set_key_text(&mut self, pasted: String, cx: &mut Context<Self>) {
        let mut line = None;
        self.change_key(cx, |editor| line = editor.take_paste(pasted));
        if let (Some(line), Some(fields)) = (line, &self.shell.key_rows.fields) {
            fields.text.update(cx, |field, cx| {
                field.set_text(line);
                cx.notify();
            });
        }
    }

    /// ⌘V of a text with line breaks, which the one-line field handed over.
    fn take_pasted_lines(&mut self, cx: &mut Context<Self>) {
        let lines = self
            .shell
            .key_rows
            .fields
            .as_ref()
            .and_then(|fields| fields.text.update(cx, |field, _| field.take_lines()));
        if let Some(lines) = lines {
            self.set_key_text(lines, cx);
        }
    }
}

fn toggle(mods: &mut Mods, id: &str) {
    let flag = match id {
        "ctrl" => &mut mods.ctrl,
        "alt" => &mut mods.alt,
        "shift" => &mut mods.shift,
        _ => &mut mods.cmd,
    };
    *flag = !*flag;
}

/// What an entry's element ids end in; never a label or a text.
fn id_text(rows: &KeyRows, entry: Entry) -> String {
    match entry {
        Entry::Arrows => "arrows".into(),
        Entry::More => "more".into(),
        Entry::Builtin(_) | Entry::Custom(_) => rows
            .button(entry, Mods::NONE)
            .map_or_else(String::new, |key| key.name.into_owned()),
    }
}

fn column(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

fn row() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(metric::INLINE_GAP))
}

fn section(title: &'static str, count: String) -> Div {
    column(metric::INLINE_GAP).child(
        row().gap_0().child(group_heading(title)).child(
            div()
                .text_points(text::SMALL)
                .text_color(rgb(color::MUTED))
                .child(count),
        ),
    )
}

fn note(note: &'static str) -> Div {
    div()
        .text_points(text::SECONDARY)
        .text_color(rgb(color::MUTED))
        .child(note)
}

fn chips(chips: impl IntoIterator<Item = AnyElement>) -> Div {
    row().gap(px(metric::TIGHT_GAP)).children(chips)
}

/// A key as the lists draw it.
fn chip(id: String, label: String, selected: bool, enabled: bool) -> Stateful<Div> {
    div()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .role(Role::Button)
        .when(!enabled, |chip| {
            chip.a11y_synthetic_children(|builder| builder.parent_node().set_disabled())
        })
        .min_w(px(metric::TOUCH))
        .h(px(metric::TOUCH))
        .px(px(metric::INLINE_GAP))
        .flex()
        .items_center()
        .justify_center()
        .rounded(radius::of(radius::CONTROL))
        .border_1()
        .border_color(rgb(if selected {
            color::ACCENT
        } else {
            color::RAISED
        }))
        .when(selected, |chip| chip.bg::<Rgba>(tint::SELECTED.into()))
        .text_color(rgb(if enabled { color::TEXT } else { color::MUTED }))
        .cursor_pointer()
        .child(label)
}

#[cfg(test)]
#[path = "key_rows_tests.rs"]
mod tests;
