//! What yebisu's own fields hold, and under which conditions a gesture runs:
//! the groups `palette.*`, `find.*`, `search.*`, `rename.*`, `form.FIELD.*`,
//! `sidebar.*` and `mode.*` of the screen facts.
//!
//! They say what yebisu believes, so they are conditions. What is painted of a
//! field is `drawn`, and the text of a native field is read from UIKit.
use super::{
    State, core,
    parts::{ROWS, Words},
    state::WITHHELD,
    system, tap, with,
};
use crate::{
    app::Smoke,
    device_check::{acts, practice},
    input::Input,
    settings::input_options::FIELDS,
    shell::{rename, search},
};
use gpui::{App, Window};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_check::event::Field;

/// How often a host that is read behind a hidden app is counted.
const HEARD: Duration = Duration::from_secs(1);

/// The options that are no two-way choice of `input_options::FIELDS`.
const OPTIONS: &[&str] = &[
    // keep-sorted start
    "board_hidden",
    "compact",
    "copy_on_select",
    "drag_select",
    "terminal_font_family",
    "terminal_font_size",
    "terminal_priority",
    "text_scale_percent",
    "theme",
    // keep-sorted end
];

/// Every option of the settings file by its name there.
pub(super) fn options() -> impl Iterator<Item = &'static str> {
    let choices = FIELDS.iter().map(|field| field.key);
    OPTIONS.iter().copied().chain(choices)
}

#[derive(Default)]
pub(super) struct Fields {
    /// Why each field closed last, or is about to.
    closed: BTreeMap<&'static str, String>,
    /// The form fields of the frame that is being painted.
    forms: BTreeMap<&'static str, Form>,
    /// Form fields that were open before.
    known: Vec<&'static str>,
    /// How far the page of the settings is scrolled, and when that was recorded
    /// last.
    page: Option<f64>,
    paged: Option<(Option<f64>, Instant)>,
    /// Since when the app is not active, and when its hosts were counted last.
    away: bool,
    counted: Option<Instant>,
}

struct Form {
    query: String,
    marked: Option<String>,
    selection: (usize, usize),
}

fn marked(input: &Input) -> Option<String> {
    let marked = input.marked.as_ref()?;
    let text = input
        .text
        .get(input.byte(marked.start)..input.byte(marked.end))?;
    Some(text.to_owned())
}

/// What the group of a field says of its text.
struct Text {
    query: String,
    marked: Option<String>,
    selection: Option<(usize, usize)>,
}

impl From<&Input> for Text {
    fn from(input: &Input) -> Self {
        Self {
            query: input.text.clone(),
            marked: marked(input),
            selection: Some((input.selected.start, input.selected.end)),
        }
    }
}

impl State {
    /// The text facts of `field`, or none of them while it is closed.
    fn text_facts(
        &self,
        group: &str,
        field: Field,
        text: Option<Text>,
        facts: &mut Vec<(String, Value)>,
    ) {
        let (query, marked, selection) = match &text {
            Some(text) => {
                let may = self.may(field, &text.query);
                let told = |fact: Value| if may { fact } else { json!(WITHHELD) };
                let marked = text.marked.as_ref();
                (
                    told(json!(text.query)),
                    marked.map_or(Value::Null, |marked| told(json!(marked))),
                    // Where the caret is tells how long the text is.
                    told(json!(text.selection)),
                )
            }
            None => (Value::Null, Value::Null, Value::Null),
        };
        // `palette.query` is a fact of the app's own already.
        if group != "palette" {
            facts.push((format!("{group}.query"), query));
        }
        facts.push((format!("{group}.marked"), marked));
        facts.push((format!("{group}.selection"), selection));
    }

    /// Why the field closed, once it is.
    fn closed_by(&mut self, group: &'static str, open: bool) -> Value {
        if open {
            self.fields.closed.remove(group);
            Value::Null
        } else {
            json!(self.fields.closed.get(group))
        }
    }

    /// A form's text only when the session named it; any other is `other`, which
    /// fails a claim about it instead of leaving it open.
    fn form_text(&self, text: &str) -> Value {
        if self.asked_for(text) || self.edited(text) {
            json!(text)
        } else {
            json!("other")
        }
    }

    fn asked_for(&self, text: &str) -> bool {
        text.is_empty() || self.shown.iter().any(|shown| shown.starts_with(text))
    }

    /// The session's own text with one part replaced by the letter that the gesture asks
    /// for. What is left of it is too long to be the owner's by chance, and a letter
    /// makes no address of it.
    fn edited(&self, text: &str) -> bool {
        const LEFT: usize = 5;
        let typed: Vec<char> = text.chars().collect();
        let own = |shown: &String| {
            let shown: Vec<char> = shown.chars().collect();
            let same = |(a, b): &(&char, &char)| a == b;
            let before = shown.iter().zip(&typed).take_while(same).count();
            let rest = shown.len().min(typed.len()) - before;
            let ends = shown.iter().rev().zip(typed.iter().rev());
            let after = ends.take(rest).take_while(same).count();
            let letter = match typed.get(before..typed.len() - after) {
                Some([letter]) => letter.is_alphabetic(),
                _ => false,
            };
            before + after >= LEFT && letter
        };
        self.shown.iter().any(own) && !self.names_saved(text)
    }

    fn forms(&mut self) {
        let forms = std::mem::take(&mut self.fields.forms);
        let mut facts = Vec::new();
        for (name, form) in &forms {
            let named = |part: &str| format!("form.{name}.{part}");
            facts.push((named("open"), json!(true)));
            facts.push((named("query"), self.form_text(&form.query)));
            let marked = form.marked.as_deref().map(|marked| self.form_text(marked));
            facts.push((named("marked"), json!(marked)));
            // Where the caret is tells how long the text is.
            let selection = if self.asked_for(&form.query) || self.edited(&form.query) {
                json!(form.selection)
            } else {
                json!(WITHHELD)
            };
            facts.push((named("selection"), selection));
        }
        for name in &self.fields.known {
            if !forms.contains_key(name) {
                facts.push((format!("form.{name}.open"), json!(false)));
            }
        }
        for name in forms.keys() {
            if !self.fields.known.contains(name) {
                self.fields.known.push(name);
            }
        }
        self.group("form.", facts);
    }

    /// The fields of the frame that is now whole.
    pub(super) fn settle_fields(&mut self) {
        self.forms();
    }

    /// A page that scrolls is at another place in every frame: it is recorded as
    /// often as its rows, when it comes or goes, and where it rests.
    pub(super) fn settle_page(&mut self, now: Instant) {
        let page = self.fields.page;
        let waits = self.fields.paged.is_some_and(|(old, at)| {
            old.is_some() && page.is_some() && now.duration_since(at) < ROWS
        });
        if self.fields.paged.is_some_and(|(old, _)| old == page) || waits {
            return;
        }
        self.fields.paged = Some((page, now));
        self.facts(vec![("mode.settings.scroll".into(), json!(page))]);
    }

    pub(super) fn fields_begin(&mut self) {
        self.fields.forms.clear();
    }

    /// The app came to the front (`active`) or left it.
    pub(super) fn fields_lifecycle(&mut self, active: bool) {
        self.fields.away = !active;
        self.fields.counted = None;
    }

    /// Counts what hidden and shown practice hosts sent while the app is not
    /// active: a hidden app that stopped reading its hosts stands still.
    pub(super) fn settle_heard(&mut self, now: Instant) {
        let counted = self.fields.counted;
        if !self.fields.away || counted.is_some_and(|at| now.duration_since(at) < HEARD) {
            return;
        }
        self.fields.counted = Some(now);
        let hosts = self.last_links();
        let facts = hosts
            .into_iter()
            .filter_map(|(host, generation)| {
                practice::name(&practice::address(&host))?;
                let heard = core::heard_from(generation)?;
                Some((format!("mode.heard.{host}"), json!(heard)))
            })
            .collect();
        self.group("mode.heard.", facts);
    }
}

/// `name` is painted with what it holds.
pub(crate) fn form(name: &'static str, input: &Input) {
    with(|state| {
        let form = Form {
            query: input.text.clone(),
            marked: marked(input),
            selection: (input.selected.start, input.selected.end),
        };
        state.fields.forms.insert(name, form);
    });
}

/// The field of `group` closes because of `why`: `escape`, `return`,
/// `close_button`, `outside`, `toggle`, `swipe`, `command`, ...
pub(crate) fn closing(group: &'static str, why: &str) {
    with(|state| {
        let why = why.replace('-', "_");
        state.fields.closed.insert(group, why);
    });
}

pub(crate) fn search_closed(reason: search::DismissReason) {
    use search::DismissReason as Why;
    closing(
        "search",
        match reason {
            Why::Cancel => "close_button",
            Why::Escape => "escape",
            Why::OutsideTap => "outside",
            Why::Requested => "requested",
            Why::Return => "return",
            Why::Selected(_) => "selected",
            Why::SwipedDown => "swipe",
            Why::System => "system",
            Why::WindowClosed => "window_closed",
        },
    );
}

pub(crate) fn rename_closed(reason: rename::FieldDismiss) {
    use rename::FieldDismiss as Why;
    closing(
        "rename",
        match reason {
            Why::Committed => "return",
            Why::Escape => "escape",
            Why::Failed => "failed",
            Why::OutsideTap => "outside",
            Why::Requested => "requested",
            Why::Unchanged => "unchanged",
            Why::WindowClosed => "window_closed",
        },
    );
}

fn palette(app: &Smoke, cx: &App) -> Vec<(String, Value)> {
    let session = app.actions.palette.session.as_ref();
    let text = session.map(|session| Text::from(&session.field.read(cx).input));
    let rows = session.map(|session| app.palette_listed(session.field.read(cx).query()));
    let reason = session.and_then(|session| session.notice.clone());
    let last = app.actions.palette.last_close;
    with(|state| {
        let mut facts = Vec::new();
        state.text_facts("palette", Field::Palette, text, &mut facts);
        // The app says `keyboard` for every key that closes it.
        let closed = match last {
            Some("keyboard") => state.fields.closed.get("palette").cloned(),
            last => last.map(|why| why.replace('-', "_")),
        };
        facts.push((
            "palette.closed_by".into(),
            json!(closed.filter(|_| session.is_none())),
        ));
        // An error may name the host it is about.
        let reason = reason.map(|reason| {
            if state.names_saved(&reason) {
                WITHHELD.to_owned()
            } else {
                reason
            }
        });
        facts.push(("palette.reason".into(), json!(reason)));
        facts.push(("palette.rows".into(), json!(rows)));
        facts
    })
    .unwrap_or_default()
}

fn find(app: &Smoke, cx: &App) -> Vec<(String, Value)> {
    let bar = app.find.as_ref();
    let text = bar.map(|bar| Text::from(&bar.field.read(cx).input));
    let found = bar.and_then(|bar| bar.search.result.as_ref());
    let matches =
        found.filter(|_| bar.is_some_and(|bar| bar.search.state == crate::find::State::Matches));
    with(|state| {
        let mut facts = vec![("find.open".into(), json!(bar.is_some()))];
        state.text_facts("find", Field::Find, text, &mut facts);
        facts.extend([
            (
                "find.reason".into(),
                json!(bar.map(|bar| bar.search.state.label())),
            ),
            (
                // Counted from 1, as the bar shows it.
                "find.match".into(),
                json!(matches.map(|found| found.current_global.unwrap_or(0).saturating_add(1))),
            ),
            (
                "find.matches".into(),
                json!(bar.map(|_| matches.map_or(0, |found| found.total))),
            ),
            (
                "find.closed_by".into(),
                state.closed_by("find", bar.is_some()),
            ),
        ]);
        facts
    })
    .unwrap_or_default()
}

/// The two native fields. Their text is UIKit's; yebisu hears of a letter only
/// once the input method confirmed it.
fn native(app: &Smoke) -> Vec<(String, Value)> {
    let searching = app.shell.search.session.as_ref();
    let search_open = searching.is_some_and(|s| s.phase == search::Phase::Open);
    let rows = searching.map(|session| session.rows.shown());
    let renaming = app.shell.rename.session.as_ref();
    let rename_open = renaming.is_some_and(|s| s.phase == rename::Phase::Open);
    let held = renaming.and_then(|session| session.held);
    let filter = app.sidebar_filter();
    with(|state| {
        let text = |field: &super::native::NativeField| Text {
            query: field.text.clone(),
            marked: field.marked.as_ref().map(|(text, _)| text.clone()),
            selection: field.selected,
        };
        let uikit = &state.native.last;
        let search = uikit.search.as_ref().map(text).filter(|_| search_open);
        let inline = uikit.inline.as_ref().map(text).filter(|_| rename_open);
        let mut facts = vec![
            ("search.open".into(), json!(search_open)),
            ("rename.open".into(), json!(rename_open)),
        ];
        state.text_facts("search", Field::Search, search, &mut facts);
        state.text_facts("rename", Field::Rename, inline, &mut facts);
        let filter = if state.may(Field::Search, filter) {
            filter
        } else {
            WITHHELD
        };
        facts.extend([
            ("search.rows".into(), json!(rows)),
            (
                "search.closed_by".into(),
                state.closed_by("search", search_open),
            ),
            ("rename.reason".into(), json!(held)),
            (
                "rename.closed_by".into(),
                state.closed_by("rename", rename_open),
            ),
            ("sidebar.filter".into(), json!(filter)),
        ]);
        facts
    })
    .unwrap_or_default()
}

/// How the settings file stands. The reason of a failure may name a path.
fn saved(app: &Smoke) -> Option<&'static str> {
    use crate::settings::SaveStatus;
    Some(match app.settings.as_ref()?.save_status() {
        SaveStatus::Saved => "saved",
        SaveStatus::Saving => "saving",
        SaveStatus::Failed { .. } => "failed",
    })
}

fn mode(app: &Smoke) -> Vec<(String, Value)> {
    let values = app.settings_values();
    let mut facts: Vec<(String, Value)> = options()
        .filter_map(|key| {
            let value = acts::get(&values, key)?;
            Some((format!("mode.options.{key}"), value))
        })
        .collect();
    let page = app.settings_modal.then(|| app.settings_page.id());
    let scroll = app.shell.indicators.settings_content.handle().offset();
    let keyboard = app.hardware_keyboard_attached();
    facts.extend([
        // Not `selecting`, which a tapped cell sets too.
        ("mode.select_mode".into(), json!(app.handoff.select_mode)),
        (
            "mode.input_paused".into(),
            json!(app.terminal.input.requires_gesture()),
        ),
        (
            "mode.report_keys".into(),
            json!(app.terminal.input.report_all),
        ),
        ("mode.settings.section".into(), json!(page)),
        ("mode.settings.status".into(), json!(saved(app))),
    ]);
    let status = app.terminal_status();
    let host = app.terminal.reconnect.target.clone();
    with(|state| {
        // What the status line says, which is drawn in full only when it is open.
        let status = app
            .terminal
            .open
            .then(|| state.words(Words::Of(host, status)));
        facts.push(("mode.status".into(), json!(status.flatten())));
        state.fields.page = page.map(|_| f64::from(f32::from(-scroll.y)).round());
        let uikit = &state.native.last;
        facts.extend([(
            "mode.attached".into(),
            json!({"keyboard": keyboard, "pointer": uikit.pointer}),
        )]);
    });
    facts
}

/// Compares the fields and the conditions with the record, once a frame.
pub(super) fn note(app: &Smoke, _: &Window, cx: &App) {
    if tap::running().is_none() {
        return;
    }
    system::listen();
    let groups = [
        ("palette.", palette(app, cx)),
        ("find.", find(app, cx)),
        ("", native(app)),
        ("", mode(app)),
    ];
    with(|state| {
        state.settle_page(tap::now());
        state.native_facts();
        for (prefix, facts) in groups {
            // A group without a prefix names every fact each time.
            if prefix.is_empty() {
                state.facts(facts);
            } else {
                state.group(prefix, facts);
            }
        }
    });
}
