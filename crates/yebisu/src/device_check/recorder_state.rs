//! Facts that last: recorded when they change, and once in full when a tape
//! begins. [`snapshot`] compares the app with what was recorded last; what
//! changes between two frames has a tap of its own where it changes.
use super::{State, core, hosts, native, place, privacy, privacy::Whose, system, tap, with};
use crate::{
    app::Smoke,
    device_check::{guard, prepared},
    edit_menu::Availability,
    shell::{key_band::bar::Placement as Keyboard, sidebar::long_press::PressedRow},
    terminal_view::TerminalView,
    text_gate::Gate,
};
use gpui::{AnyWindowHandle, Window};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_check::event::{Event, Field, Kind, LinkState, Placement, Rect, Size};

/// The name a real host has in the record.
pub(super) const SAVED_HOST: &str = "saved";
/// What stands for a fact that would name a real host or show what is on it.
pub(super) const WITHHELD: &str = "withheld";
/// The app polls every 33 ms ([`pulse`]). Two polls further apart than this
/// are a `stall`, with the whole time between them: the main thread was held up
/// for no longer, and for up to 33 ms less. A check that asks for less than this
/// has no evidence.
pub(crate) const STALL: Duration = Duration::from_millis(50);
/// iPadOS asks another process for the pasteboard's count, so it is read this
/// often, and at once after a copy of yebisu's own.
const PASTEBOARD: Duration = Duration::from_millis(200);

/// A pick closes UIKit's edit menu too, and may come after its views are gone.
const PICKS: Duration = Duration::from_millis(500);

/// Facts whose value is a number, a switch or one of yebisu's own names. Every
/// other fact is recorded for a practice host only.
const OWN_FACTS: &[&str] = &[
    // keep-sorted start
    "active",
    "compact",
    "connected",
    "copy_on_select",
    "drag_select",
    "font_size",
    "generation",
    "key_bar",
    "keyboard",
    "menu",
    "palette",
    "pasting",
    "row_menu",
    "rows",
    "screen",
    "selecting",
    "settings_page",
    "settings_saved",
    "sheet",
    "taps",
    "theme",
    "viewport",
    "zoom",
    // keep-sorted end
];
/// Facts another event tells better, or that change with every frame.
const SKIPPED: &[&str] = &[
    // keep-sorted start
    "host_entry_late_callback",
    "key_bar.changes",
    "key_bar.composition",
    "key_bar.inset",
    "key_bar.sample",
    "key_bar.status_bar",
    "key_bar.terminal",
    "offline_doc",
    "p0_input",
    "palette.field_bounds",
    "palette.painted_frame",
    "palette.painted_session",
    "palette.panel_bounds",
    "palette.rows",
    "palette.selected_bounds",
    "palette.session",
    "peer",
    "second",
    "surface",
    "touch_selection",
    // keep-sorted end
];

/// What was recorded last.
#[derive(Default)]
pub(super) struct Last {
    begun: bool,
    /// A frame was drawn since: `frame` says what is on the screen.
    drawn: bool,
    geometry: Option<Event>,
    focus: Option<Event>,
    /// The keyboard as yebisu places it, and as it was recorded with what UIKit
    /// says of its language and its frame.
    placed: Option<Event>,
    keyboard: Option<Event>,
    links: BTreeMap<String, (LinkState, u64)>,
    screen: BTreeMap<String, Value>,
    /// The facts of the groups (`layout.*`, `find.*`, ...), which others write.
    groups: BTreeMap<String, Value>,
    /// `None` before the first event, `Some(None)` without a selection.
    selection: Option<Option<(String, bool)>>,
    menus: BTreeMap<&'static str, Vec<String>>,
    /// The number of each open menu, and how many there have been.
    ids: BTreeMap<&'static str, u64>,
    counted: u64,
    /// The entry that was picked from a menu still open.
    picked: BTreeMap<&'static str, String>,
    edits: Vec<String>,
    /// UIKit showed the open edit menu, and since when it shows none.
    edit_shown: bool,
    edit_gone: Option<Instant>,
    pasteboard: Option<i64>,
    pasteboard_read: Option<Instant>,
    /// The gate's last answer, for a key nothing takes.
    pub(super) gate: Option<Gate>,
    frame: Frame,
    pub(super) window: Option<AnyWindowHandle>,
    pulse: Option<Instant>,
    /// The app is in the background, where iPadOS may suspend it.
    away: bool,
}

/// What the frame on the screen drew, collected while it is drawn.
#[derive(Default)]
struct Frame {
    /// GPUI asks the focused element once a frame whether it takes text.
    accepts: Option<(Field, bool)>,
    menus: BTreeMap<&'static str, Vec<String>>,
    /// The terminal was painted, and its geometry recorded with it.
    terminal: bool,
}

/// The owner touched "Confirm replacement", and the session kept the key
/// (`guard`).
pub(crate) fn key_kept() {
    with(|state| {
        state.emit(Event::Screen {
            key: "key_kept".into(),
            value: true.into(),
        });
    });
}

/// A static code of the diagnostics log (docs/logging.md), as the fact
/// `diagnostic`: among others which view UIKit gives the keys to and why the
/// software keyboard went. Any thread; codes come from inside other taps too.
pub(crate) fn diagnostic(code: &'static str) {
    if tap::running().is_some() {
        tap::record(|| Event::Screen {
            key: "diagnostic".into(),
            value: code.into(),
        });
    }
}

/// The element that has the text input answered GPUI.
pub(crate) fn accepts(field: Field, takes: bool) {
    with(|state| state.last.frame.accepts = Some((field, takes)));
}

/// The terminal's answer, with its reason.
pub(crate) fn gate(whose: Whose<'_>, gate: Gate) {
    with(|state| {
        if whose.field == Field::Terminal {
            state.last.gate = Some(gate);
        }
        // While it holds, the keyboard stays but every text is refused.
        state.last.frame.accepts = Some((whose.field, gate == Gate::Accepts));
    });
}

/// A row of the menu `name` is drawn.
pub(crate) fn menu_row(name: &'static str, label: &str) {
    with(|state| {
        let rows = state.last.frame.menus.entry(name).or_default();
        rows.push(label.to_owned());
    });
}

/// What yebisu lets UIKit's Edit commands do now.
pub(crate) fn edits(allowed: Option<Availability>) {
    with(|state| {
        let allowed = allowed.unwrap_or_default();
        state.last.edits = [
            (allowed.copy, "copy"),
            (allowed.cut, "cut"),
            (allowed.paste, "paste"),
            (allowed.select_all, "select_all"),
        ]
        .into_iter()
        .filter(|(allowed, _)| *allowed)
        .map(|(_, name)| name.to_owned())
        .collect();
    });
}

/// UIKit's edit menu opened with what [`edits`] allows. `id` is its token.
pub(crate) fn edit_menu(id: u64) {
    with(|state| {
        let items = state.last.edits.clone();
        (state.last.edit_shown, state.last.edit_gone) = (false, None);
        state.opens("edit", items, id);
    });
}

/// It is over. `why` is the status the SDK gives its token
/// (`Revoked(Inactive)`), or none when yebisu takes it away.
pub(crate) fn edit_menu_over(why: Option<&str>) {
    let why = why.map_or_else(
        || "dismissed".to_owned(),
        |why| {
            let why = why.strip_prefix("Revoked(").unwrap_or(why);
            snake(why.trim_end_matches(')'))
        },
    );
    with(|state| state.closes("edit", &why));
}

/// `ResignedOutside` as `resigned_outside`.
fn snake(name: &str) -> String {
    let mut spelled = String::new();
    for letter in name.chars() {
        if letter.is_uppercase() && !spelled.is_empty() {
            spelled.push('_');
        }
        spelled.extend(letter.to_lowercase());
    }
    spelled
}

/// What is open until the selection goes, whatever is picked from it. Its entries name
/// no host.
const STAYS_OPEN: [&str; 1] = ["edit_bar"];

/// The entry `item` of the menu `name` was picked.
pub(crate) fn picked(name: &'static str, item: &str) {
    with(|state| {
        // A frame is compared with the record by the one after it. Where nothing moved
        // since, the menu that took the finger is not in the record yet.
        state.menus();
        if state.last.menus.contains_key(name) {
            state.last.picked.insert(name, item.to_owned());
        }
    });
}

/// What the last frame drew is recorded; the next one draws its own.
pub(super) fn next_frame() {
    with(|state| {
        state.last.frame = Frame::default();
        state.last.drawn = true;
        state.parts.begin();
        state.canvas_begins();
        state.fields_begin();
    });
}

/// The field that owns text input over whatever the screen shows.
fn owner(app: &Smoke, window: &Window) -> Field {
    if app.settings_modal {
        let path = app.host_entry_focus.as_ref();
        if path.is_some_and(|focus| focus.is_focused(window)) {
            Field::SettingsFile
        } else {
            Field::Settings
        }
    } else if app.search_open() {
        Field::Search
    } else if app.rename_open() {
        Field::Rename
    } else if app.actions.palette.is_open() {
        Field::Palette
    } else if app.shell.hosts_sheet.add.is_some() || app.forward_sheet_open() {
        Field::HostForm
    } else if app.terminal.open && !app.input_modal() {
        if app.find.is_some() {
            Field::Find
        } else {
            Field::Terminal
        }
    } else {
        Field::Nowhere
    }
}

/// Whose a text callback of `Smoke` itself is: the terminal's, or the host
/// field's of the Add host sheet.
pub(crate) fn whose(app: &Smoke) -> Whose<'_> {
    let field = if app.terminal_owns_text_input() {
        Field::Terminal
    } else if app.smoke_mode {
        Field::Nowhere
    } else {
        Field::HostForm
    };
    Whose {
        field,
        target: Some(target(app)),
    }
}

/// The address the terminal on the screen is connected to; empty without one.
fn target(app: &Smoke) -> &str {
    if app.terminal.open {
        &app.terminal.reconnect.target
    } else {
        ""
    }
}

/// A key comes to `app` now, which may have changed since its last frame.
pub(super) fn aim(app: &Smoke, window: &Window) {
    let whose = Whose {
        field: owner(app, window),
        target: Some(target(app)),
    };
    let palette = app.actions.palette.session.as_ref();
    let held = palette.map(|session| session.qa.borrow().query.clone());
    with(|state| {
        state.aim(&whose);
        state.field = whose.field;
        state.held = held.unwrap_or_default();
    });
}

/// Withholds what the facts say of a row of the sidebar that belongs to a real
/// host. The sidebar lists every host, whichever one the terminal shows.
pub(super) fn withhold_others(app: &Smoke, facts: &mut [(&'static str, Value)]) {
    let sidebar = &app.shell.sidebar;
    let space = sidebar
        .long_press
        .as_ref()
        .and_then(|menu| match &menu.row {
            PressedRow::Space { host, .. } => Some(host.as_str()),
            PressedRow::Host(_) | PressedRow::Forward { .. } => None,
        });
    let close = sidebar.close_confirm.as_ref();
    let close = close.map(|asked| asked.target.host.as_str());
    for (name, value) in facts {
        let host = match *name {
            "agent_menu" => value["host"].as_str(),
            "row_menu_space" => space,
            "space_close" => close,
            _ => None,
        };
        if host.is_some_and(|host| prepared::named(host).is_none()) {
            *value = json!(WITHHELD);
        }
    }
}

/// Whether UIKit's own field, which GPUI knows nothing of, has the keyboard:
/// the SDK says `Opened` once it is first responder.
fn native_field_opened(app: &Smoke) -> bool {
    use crate::shell::{rename, search};
    let search = app.shell.search.session.as_ref().map(|s| s.phase);
    let rename = app.shell.rename.session.as_ref().map(|s| &s.phase);
    search == Some(search::Phase::Open) || matches!(rename, Some(rename::Phase::Open))
}

/// Compares the app with the record and records what changed. The session's
/// runner calls it every frame; so does the app's own render.
pub(crate) fn snapshot(app: &Smoke, window: &Window) {
    let scale = app.text_scale.in_force;
    native::look(window.window_handle(), true);
    let viewport = window.viewport_size();
    // Read before the state is borrowed: the app's functions may have taps.
    let Some(first) = with(|state| {
        state.aim(&whose(app));
        state.scale = scale;
        state.window = Some(Rect {
            w: f32::from(viewport.width) * scale,
            h: f32::from(viewport.height) * scale,
            ..Rect::default()
        });
        state.settle_callback();
        state.last.window = Some(window.window_handle());
        !std::mem::replace(&mut state.last.begun, true)
    }) else {
        return;
    };
    let mut saved = privacy::saved_names(app.setup.hosts.iter().map(|host| {
        let shown = app.setup.host_name(host).display().to_owned();
        (host.as_str(), shown)
    }));
    // Its addresses are the owner's also before yebisu saved them.
    saved.extend(prepared::names());
    let owner = owner(app, window);
    let keyboard = keyboard(app, window);
    let mut facts = app.qa_ax_fields(window);
    facts.extend(app.qa_ax_window_fields(window));
    // The slots of `qa.state` keep what the last Herdr 2 worker wrote, which may
    // be a hidden host's. These are the shown one's own.
    let (layout, document) = core::facts(&app.terminal);
    facts.retain(|(name, _)| !["core", "herdr_doc"].contains(name));
    facts.extend([("core", layout), ("herdr_doc", document)]);
    let agent = facts
        .iter()
        .find(|(name, _)| *name == "agent_menu")
        .and_then(|(_, menu)| menu["items"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|item| item.as_str().map(str::to_owned))
        .collect();
    withhold_others(app, &mut facts);
    let opened = native_field_opened(app);
    let selection = app.handoff.selection.as_ref().and_then(|selection| {
        let text = selection.surface_text(app.terminal.live.surface.as_ref()?, false)?;
        Some((text, selection.anchor != selection.end))
    });
    with(|state| {
        // Every key is settled long before a frame; never hold events back.
        state.settle_key(None);
        state.knows(saved);
        state.focus(owner, opened);
        state.last.placed = Some(keyboard);
        state.settle_keyboard();
        state.screen(flat(facts));
        state.selection(selection);
        state.menu("agent", agent);
        state.menus();
        let now = tap::now();
        state.pasteboard(now);
        state.settle_place(now);
    });
    links(app);
    // While a terminal is painted its geometry is recorded there, once the
    // new size and the new grid belong together. A window without room for one
    // paints none.
    let painted = with(|state| !state.last.drawn || state.last.frame.terminal);
    if first || !app.terminal.open || painted == Some(false) {
        measure(&app.terminal, window, first);
    }
}

/// Where the keyboard is, in the words of the record.
fn keyboard(app: &Smoke, window: &Window) -> Event {
    let viewport = window.viewport_size();
    let size = crate::layout::Size::new(f32::from(viewport.width), f32::from(viewport.height));
    let scale = app.text_scale.in_force;
    let ime = app.platform_insets(window).ime;
    let hardware = app.hardware_keyboard_attached();
    let docked = crate::shell::fit::software_keyboard_docked(size, &ime, scale);
    let placement = match app.shell.fit.keyboard_placement {
        Keyboard::Floating => Placement::Floating,
        // Full width and off the bottom edge: undocked, whole or split. UIKit
        // reports no difference (herdr-uikit `keyboard_placement`).
        Keyboard::Undocked => Placement::Split,
        // The bar a hardware keyboard leaves at the bottom is no keyboard.
        Keyboard::Docked | Keyboard::Hidden if docked => Placement::Docked,
        Keyboard::Docked if !hardware => Placement::Docked,
        Keyboard::Docked | Keyboard::Hidden => Placement::Hidden,
    };
    let frame = crate::shell::fit::ime_keyboard(size, &ime)
        .filter(|_| matches!(placement, Placement::Docked | Placement::Split))
        .map_or_else(Rect::default, |rect| Rect {
            x: rect.x * scale,
            y: rect.y * scale,
            w: rect.width * scale,
            h: rect.height * scale,
        });
    Event::Keyboard {
        placement,
        frame,
        hardware,
        language: None,
    }
}

/// The facts by name; one of several parts becomes `name.part`, so a check can
/// name the part.
fn flat(facts: Vec<(&'static str, Value)>) -> Vec<(&'static str, String, Value)> {
    facts
        .into_iter()
        .flat_map(|(name, value)| match value {
            Value::Object(parts) => parts
                .into_iter()
                .map(|(part, value)| (name, format!("{name}.{part}"), value))
                .collect(),
            value => vec![(name, name.to_owned(), value)],
        })
        .filter(|(name, key, _)| !SKIPPED.contains(name) && !SKIPPED.contains(&key.as_str()))
        .collect()
}

/// The terminal is painted, in the size yebisu asked the host for.
pub(crate) fn geometry(terminal: &TerminalView, window: &Window) {
    with(|state| {
        state.last.frame.terminal = true;
        state.resized = false;
    });
    measure(terminal, window, true);
}

/// The window, and the terminal in it if it is `painted`.
fn measure(terminal: &TerminalView, window: &Window, painted: bool) {
    let viewport = window.viewport_size();
    with(|state| {
        let size = terminal.size.filter(|_| terminal.open);
        let area = terminal.canvas_bounds.filter(|_| terminal.open && painted);
        let event = Event::Geometry {
            width: f32::from(viewport.width) * state.scale,
            height: f32::from(viewport.height) * state.scale,
            columns: size.map_or(0, |size| size.surface_size.cols),
            rows: size.map_or(0, |size| size.surface_size.rows),
            terminal: area.map_or_else(Rect::default, |area| place::rect(area, state.scale)),
            cell: Some(Size {
                w: terminal.geometry.cell_width * state.scale,
                h: terminal.geometry.cell_height * state.scale,
            })
            .filter(|cell| painted && size.is_some() && cell.w > 0.0),
            screen: state.native.last.screen,
        };
        if state.last.geometry.as_ref() != Some(&event) {
            state.last.geometry = Some(event.clone());
            state.emit(event);
        }
    });
}

/// Every connection, by the practice host's name. A real one is nameless.
fn links(app: &Smoke) {
    let mut now = BTreeMap::new();
    for terminal in app.board.terminals(&app.terminal) {
        let address = terminal.reconnect.target.as_str();
        if address.is_empty() {
            continue;
        }
        let name = prepared::named(address).unwrap_or(SAVED_HOST);
        // The selected terminal comes first; it stands for the nameless ones.
        now.entry(name.to_owned())
            .or_insert_with(|| (link_state(terminal), terminal.link.generation));
    }
    with(|state| {
        // A host that left the app keeps no connection.
        for (host, (link, generation)) in &state.last.links {
            if *link != LinkState::Disconnected && !now.contains_key(host) {
                now.insert(host.clone(), (LinkState::Disconnected, *generation));
            }
        }
        for (host, (link, generation)) in now {
            if state.last.links.get(&host) != Some(&(link, generation)) {
                state.last.links.insert(host.clone(), (link, generation));
                state.emit(Event::Link {
                    host,
                    state: link,
                    generation,
                });
            }
        }
    });
    hosts::greetings(app.board.terminals(&app.terminal));
}

/// The Herdr that yebisu speaks with the host of `terminal`.
pub(super) fn kind(terminal: &TerminalView) -> Kind {
    if terminal.core_mode {
        Kind::Herdr2
    } else {
        Kind::Herdr1
    }
}

pub(super) fn link_state(terminal: &TerminalView) -> LinkState {
    let live = &terminal.live;
    if live.version_mismatch.get().is_some() {
        LinkState::VersionMismatch
    } else if live.connected {
        LinkState::Connected
    } else if terminal.reconnect.suspended {
        LinkState::Disconnected
    } else if terminal.core_mode {
        match &terminal.core {
            Some(session) if !session.finished() => LinkState::Connecting,
            _ => LinkState::Disconnected,
        }
    } else if terminal
        .link
        .drained
        .load(std::sync::atomic::Ordering::Acquire)
    {
        LinkState::Disconnected
    } else {
        LinkState::Connecting
    }
}

/// Called every 33 ms on the main thread: a late call means that something held
/// the thread, so no frame was drawn either.
pub(crate) fn pulse() {
    with(|state| {
        let now = tap::now();
        let last = state.last.pulse.take();
        if !state.last.away {
            state.last.pulse = Some(now);
        }
        if let Some(gap) = last.map(|last| now.duration_since(last))
            && gap > STALL
        {
            let ms = u64::try_from(gap.as_millis()).unwrap_or(u64::MAX);
            state.emit(Event::Stall { ms });
        }
        if let Some(window) = state.last.window {
            state.sample_presses(window);
        }
        state.settle_callback();
        state.settle_place(now);
        state.settle_parts(now);
        state.settle_history(now);
        state.settle_heard(now);
        state.settle_page(now);
        state.settle_edit_menu(now);
        state.settle_keyboard();
    });
    if let Some(Some(window)) = with(|state| state.last.window.filter(|_| !state.last.away)) {
        native::look(window, false);
    }
}

/// The app goes to the background or comes back: a suspended thread is not a
/// stalled one, and its first poll may come before iPadOS says that it is back.
pub(crate) fn lifecycle(phase: gpui::AppLifecyclePhase) {
    use gpui::AppLifecyclePhase as P;
    use yebisu_check::event::Phase;
    match phase {
        P::Background => guard::lifecycle(true),
        P::Active => guard::lifecycle(false),
        _ => {}
    }
    with(|state| {
        state.last.pulse = None;
        state.last.away = matches!(phase, P::Background | P::Disconnected);
        state.fields_lifecycle(phase == P::Active);
        state.emit(Event::Lifecycle {
            phase: match phase {
                P::Active => Phase::Active,
                P::Inactive => Phase::Inactive,
                P::Background => Phase::Background,
                P::Foreground => Phase::Foreground,
                P::Disconnected => Phase::Disconnected,
            },
            utc: system::utc(),
        });
    });
}

impl State {
    /// Where the software keyboard was recorded last.
    pub(super) fn keyboard_place(&self) -> Option<(Placement, Rect)> {
        match self.last.keyboard.as_ref()? {
            Event::Keyboard {
                placement, frame, ..
            } => Some((*placement, *frame)),
            _ => None,
        }
    }

    /// The input language that UIKit named last.
    pub(super) fn native_language(&self) -> Option<String> {
        self.native.last.language.clone()
    }

    fn focus(&mut self, owner: Field, opened: bool) {
        self.field = owner;
        if !self.last.drawn {
            return; // Nobody was asked yet whether it takes text.
        }
        let takes_text = match owner {
            Field::Search | Field::Rename => opened,
            owner => self.last.frame.accepts == Some((owner, true)),
        };
        let focus = Event::Focus {
            field: owner,
            takes_text,
            client: self.native.last.client,
            responder: self.native.responder().map(str::to_owned),
        };
        if self.last.focus.as_ref() != Some(&focus) {
            self.last.focus = Some(focus.clone());
            self.emit(focus);
        }
    }

    /// UIKit may change the language, or move a keyboard that floats, without a
    /// frame of yebisu's. Where a floating or an undocked one is only the layout
    /// guide says; of a docked one it tells the end of the movement at once,
    /// while the keyboard and the inset the SDK takes from the guide still rise.
    fn settle_keyboard(&mut self) {
        let Some(Event::Keyboard {
            placement,
            frame,
            hardware,
            ..
        }) = self.last.placed.clone()
        else {
            return;
        };
        let guide = self.native.last.keyboard;
        let keyboard = Event::Keyboard {
            placement,
            frame: guide
                .filter(|_| matches!(placement, Placement::Floating | Placement::Split))
                .unwrap_or(frame),
            hardware,
            language: self.native.last.language.clone(),
        };
        if self.last.keyboard.as_ref() != Some(&keyboard) {
            self.last.keyboard = Some(keyboard.clone());
            self.emit(keyboard);
        }
    }

    fn screen(&mut self, facts: Vec<(&'static str, String, Value)>) {
        let practising = prepared::named(&self.target).is_some();
        let mut now = BTreeMap::new();
        for (name, key, value) in facts {
            let own = OWN_FACTS.contains(&name);
            let may = match value.as_str() {
                Some(query) if key == "palette.query" => self.may(Field::Palette, query),
                _ => (own || practising) && !self.names_saved(&value.to_string()),
            };
            let value = if value.is_null() || may {
                value
            } else {
                json!(WITHHELD)
            };
            now.insert(key, value);
        }
        // A part that went with its whole (`palette.query` of a closed palette).
        for key in self.last.screen.keys() {
            if !now.contains_key(key) {
                now.insert(key.clone(), Value::Null);
            }
        }
        for (key, value) in now {
            if self.last.screen.get(&key) != Some(&value) {
                self.last.screen.insert(key.clone(), value.clone());
                self.emit(Event::Screen { key, value });
            }
        }
    }

    /// All facts of the group that begins with `prefix`; one that is missing is
    /// null from now on.
    pub(super) fn group(&mut self, prefix: &str, facts: Vec<(String, Value)>) {
        let gone: Vec<String> = self
            .last
            .groups
            .iter()
            .filter(|(key, value)| key.starts_with(prefix) && !value.is_null())
            .filter(|(key, _)| !facts.iter().any(|(name, _)| name == *key))
            .map(|(key, _)| key.clone())
            .collect();
        let gone = gone.into_iter().map(|key| (key, Value::Null));
        for (key, value) in facts.into_iter().chain(gone) {
            let known = self.last.groups.get(&key);
            if known == Some(&value) {
                continue;
            }
            self.last.groups.insert(key.clone(), value.clone());
            self.emit(Event::Screen { key, value });
        }
    }

    /// Facts that are told one by one, as far as they changed.
    pub(super) fn facts(&mut self, facts: Vec<(String, Value)>) {
        for (key, value) in facts {
            if self.last.groups.get(&key) != Some(&value) {
                self.last.groups.insert(key.clone(), value.clone());
                self.emit(Event::Screen { key, value });
            }
        }
    }

    /// The practice hosts with a link, and its generation.
    pub(super) fn last_links(&self) -> Vec<(String, u64)> {
        let links = self.last.links.iter();
        links
            .filter(|(host, (link, _))| {
                host.as_str() != SAVED_HOST && *link != LinkState::Disconnected
            })
            .map(|(host, (_, generation))| (host.clone(), *generation))
            .collect()
    }

    fn selection(&mut self, now: Option<(String, bool)>) {
        let now = now.filter(|(text, _)| self.may(Field::Terminal, text));
        if self.last.selection.as_ref() == Some(&now) {
            return;
        }
        self.last.selection = Some(now.clone());
        let range = now.as_ref().is_some_and(|(_, range)| *range);
        self.emit(Event::Selection {
            text: now.map(|(text, _)| text),
            range,
        });
    }

    /// Menus yebisu draws itself, from the rows of the frame on the screen.
    fn menus(&mut self) {
        let drawn = self.last.frame.menus.clone();
        let gone: Vec<_> = self
            .last
            .menus
            .keys()
            .filter(|name| !["agent", "edit"].contains(name) && !drawn.contains_key(*name))
            .copied()
            .collect();
        for (name, items) in drawn {
            self.menu(name, items);
        }
        for name in gone {
            self.menu(name, Vec::new());
        }
    }

    /// A menu yebisu draws has these items now; none when it is closed.
    fn menu(&mut self, name: &'static str, items: Vec<String>) {
        let known = self.last.menus.get(name);
        if items.is_empty() {
            self.closes(name, "closed");
        } else if known != Some(&items) {
            // The same menu with other items keeps its number.
            let id = self.last.ids.get(name).copied().unwrap_or_else(|| {
                self.last.counted += 1;
                self.last.counted
            });
            self.opens(name, items, id);
        } else if STAYS_OPEN.contains(&name) && self.last.picked.contains_key(name) {
            self.picked_from_a_bar(name, items);
        }
    }

    /// The bar stays where it is after Copy, so its end would tell of that too late.
    fn picked_from_a_bar(&mut self, name: &'static str, items: Vec<String>) {
        let picked = self.last.picked.remove(name);
        let id = self.last.ids.get(name).copied();
        self.emit(Event::Menu {
            name: name.into(),
            items,
            ended: None,
            id,
            picked,
        });
    }

    fn opens(&mut self, name: &'static str, items: Vec<String>, id: u64) {
        self.last.ids.insert(name, id);
        self.last.menus.insert(name, items.clone());
        self.last.picked.remove(name);
        let named = |item: &String| self.names_saved(item);
        let items = items
            .into_iter()
            .map(|item| if named(&item) { WITHHELD.into() } else { item })
            .collect();
        self.emit(Event::Menu {
            name: name.into(),
            items,
            ended: None,
            id: Some(id),
            picked: None,
        });
    }

    /// UIKit closes its edit menu on a touch beside it and tells nobody: the
    /// SDK's delegate hears of no end, and its status stays `Current`
    /// (`window/edit_menu/delegate.rs`). The number of its views tells.
    pub(super) fn settle_edit_menu(&mut self, now: Instant) {
        if !self.last.menus.contains_key("edit") {
            return;
        }
        match self.native.last.edit_menus {
            Some(0) if self.last.edit_shown => {
                let since = *self.last.edit_gone.get_or_insert(now);
                if now.duration_since(since) >= PICKS {
                    self.closes("edit", "gone");
                }
            }
            Some(0) | None => {}
            Some(_) => {
                self.last.edit_shown = true;
                self.last.edit_gone = None;
            }
        }
    }

    fn closes(&mut self, name: &'static str, why: &str) {
        if self.last.menus.remove(name).is_none() {
            return;
        }
        let picked = self.last.picked.remove(name).map(|picked| {
            if self.names_saved(&picked) {
                WITHHELD.to_owned()
            } else {
                picked
            }
        });
        let ended = if picked.is_some() { "picked" } else { why };
        let id = self.last.ids.remove(name);
        self.emit(Event::Menu {
            name: name.into(),
            items: Vec::new(),
            ended: Some(ended.into()),
            id,
            picked,
        });
    }

    /// The pasteboard's change count, with the text only when yebisu wrote it
    /// and [`copying`](super::copying) allowed it. Its content is never read:
    /// iPadOS would ask the owner first.
    pub(super) fn pasteboard(&mut self, now: Instant) {
        let fresh = |read: Instant| now.duration_since(read) < PASTEBOARD;
        if self.copying.is_some() || !self.last.pasteboard_read.is_some_and(fresh) {
            self.look_at_the_pasteboard(now);
        }
    }

    pub(super) fn look_at_the_pasteboard(&mut self, now: Instant) {
        let copied = self.copying.take();
        self.last.pasteboard_read = Some(now);
        let Some(change) = pasteboard_count() else {
            return;
        };
        let known = self.last.pasteboard.replace(change);
        let own = copied.is_some();
        let text = copied.flatten();
        // The first count is where the owner's pasteboard stood, not a copy.
        if known.is_none_or(|known| known == change) {
            return;
        }
        self.emit(Event::Clipboard {
            change,
            text,
            own: Some(own),
            put: Some(!own && self.put == Some(change)),
            types: pasteboard_types(),
        });
    }
}

#[cfg(target_os = "ios")]
#[allow(
    unsafe_code,
    reason = "UIPasteboard's non-atomic properties are read on the main thread only"
)]
pub(super) fn pasteboard_count() -> Option<i64> {
    let board = objc2_ui_kit::UIPasteboard::generalPasteboard();
    // SAFETY: GPUI renders and handles input on the main thread, where every
    // other pasteboard access of the app happens too.
    let count = unsafe { board.changeCount() };
    i64::try_from(count).ok()
}

/// The types of the pasteboard's first item. UIKit names them without asking
/// the owner; their content is never read here.
#[cfg(target_os = "ios")]
#[allow(
    unsafe_code,
    reason = "UIPasteboard's non-atomic properties are read on the main thread only"
)]
fn pasteboard_types() -> Vec<String> {
    let board = objc2_ui_kit::UIPasteboard::generalPasteboard();
    // SAFETY: as in `pasteboard_count`.
    let types = unsafe { board.pasteboardTypes() };
    system::public_types(types.iter().map(|name| name.to_string()))
}
#[cfg(not(target_os = "ios"))]
fn pasteboard_types() -> Vec<String> {
    #[cfg(test)]
    return system::public_types(super::rig::pasteboard_types());
    #[cfg(not(test))]
    Vec::new()
}

/// Off iOS a test says how often the pasteboard changed.
#[cfg(not(target_os = "ios"))]
pub(super) fn pasteboard_count() -> Option<i64> {
    #[cfg(test)]
    return super::rig::pasteboard_count();
    #[cfg(not(test))]
    None
}
