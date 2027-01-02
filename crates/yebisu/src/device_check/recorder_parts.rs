//! What the last frame painted of yebisu's own parts (`drawn`).
//!
//! Every part reports from the paint pass: an element by a mark inside it
//! (`check_part!`), the terminal and the fields from where they paint. A frame
//! is compared with the one before when it is whole ([`frame_done`]): only then
//! is it known what lies over a part, and what is gone.
use super::{State, place, state::WITHHELD, tap, with};
use crate::{device_check::prepared, terminal_painter::Tint};
use gpui::{AnyElement, Bounds, Pixels, Point, Window, canvas, div, point, prelude::*, px, size};
use serde_json::json;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use yebisu_check::event::{Cells, Event, Field, Rect};

/// A row of a list that scrolls, or the matches of Find under running output,
/// are recorded this often while only their place changes, and once more when
/// they rest. Every other part is recorded at once, because it is compared with
/// the keyboard's frame of the same moment.
pub(super) const ROWS: Duration = Duration::from_millis(100);
const MOVING: &[&str] = &[
    // keep-sorted start
    "find.match",
    "palette.row:",
    "row:",
    "setting:",
    "settings.key_",
    "settings.last",
    "settings.path",
    "settings.section:",
    "tab:",
    // keep-sorted end
];
/// The one part that scrolls inside a panel of its own: its rectangle is what can be
/// seen of it, which is the same at its beginning and at its end.
const SCROLLED: &str = "link_card.address";
/// A search for one letter colours thousands of cells.
const MOST_CELLS: usize = 400;
const LONGEST: usize = 400;

/// Opaque panels: what they lie over cannot be seen. The veil behind a dialog
/// is none of them, because it is dimmed and still readable. Nor is the
/// session's own card, which the app knows nothing of.
const PANELS: &[&str] = &[
    // keep-sorted start
    "edit_bar",
    "find",
    "forward_sheet",
    "link_card",
    "palette",
    "settings",
    "sidebar",
    "status_detail",
    "too_small",
    // keep-sorted end
];
/// Panels of which there are several: `dialog:space_close`, `menu:tab`.
const KINDS_OF_PANELS: &[&str] = &["dialog:", "menu:"];

/// Whose a painted text is (rule 5 of docs/device-session.md).
pub(crate) enum Words {
    None,
    /// yebisu's own words.
    Own(String),
    /// The name of a host, or what it sent, with its address.
    Of(String, String),
    /// All that one of yebisu's fields holds.
    Typed(Field, String),
}

/// For the arguments of `check_part!`.
pub(crate) mod words {
    use super::{Field, Words};

    pub(crate) const fn none() -> Words {
        Words::None
    }
    pub(crate) fn own(text: impl Into<String>) -> Words {
        Words::Own(text.into())
    }
    pub(crate) fn of(address: &str, text: impl Into<String>) -> Words {
        Words::Of(address.to_owned(), text.into())
    }
    pub(crate) fn typed(field: Field, text: &str) -> Words {
        Words::Typed(field, text.to_owned())
    }
    /// The name of a part that belongs to a host: `row:h1/s2`. A saved host has
    /// no name here, so its parts are left out.
    pub(crate) fn hosts_part(kind: &str, address: &str, rest: &str) -> String {
        practice_part(kind, address, rest).unwrap_or_default()
    }
    /// The part that the button `id` of yebisu's is; one that no gesture asks about
    /// has no name, and is left out.
    pub(crate) fn button_part(id: &str) -> String {
        const NAMES: [(&str, &str); 23] = [
            // keep-sorted start
            ("font-minus", "setting:font-smaller"),
            ("font-plus", "setting:font-larger"),
            ("host-reject", "dialog:add_host.reject"),
            ("host-scan", "dialog:add_host.scan"),
            ("host-trust", "dialog:add_host.trust"),
            ("hosts-add", "dialog:hosts.add"),
            ("hosts-add-cancel", "dialog:add_host.cancel"),
            ("hosts-add-connect", "dialog:add_host.connect"),
            ("hosts-close", "dialog:hosts.close"),
            ("open-settings", "hosts_screen.settings"),
            ("pane-close-cancel", "dialog:close_pane.cancel"),
            ("pane-close-confirm", "dialog:close_pane.confirm"),
            ("settings-board", "setting:board"),
            ("settings-key-cancel", "settings.key_cancel"),
            ("settings-key-confirm", "settings.key_confirm"),
            ("settings-key-copy", "settings.key_copy"),
            ("settings-key-replace", "settings.key_replace"),
            ("shell-compact-close-menu", "sidebar.collapse"),
            ("shell-compact-menu", "compact_menu"),
            ("shell-footer-hosts", "sidebar.hosts"),
            ("shell-footer-settings", "sidebar.settings"),
            ("shell-sidebar-toggle", "sidebar.collapse"),
            ("sidebar-search", "sidebar.search"),
            // keep-sorted end
        ];
        for (kind, part) in [
            ("settings-page-", "settings.section:"),
            ("settings-zoom-", "setting:zoom-"),
            ("font-family-", "setting:font-family-"),
        ] {
            if let Some(rest) = id.strip_prefix(kind) {
                return format!("{part}{rest}");
            }
        }
        let known = NAMES.iter().find(|(known, _)| *known == id);
        known.map_or_else(String::new, |(_, part)| (*part).to_owned())
    }
    /// The row of a saved host in the Hosts sheet ([`super::listed_hosts`]).
    pub(crate) fn host_row(address: &str) -> String {
        format!("{}{address}", super::HOST_ROW)
    }
    /// The line `index` of the row or column of panes at `path`, in Resize mode:
    /// `resize_line:0`, or `resize_line:1.0` inside the second of two.
    pub(crate) fn divider_part(path: &[usize], index: usize) -> String {
        let places = path.iter().chain([&index]).map(usize::to_string);
        format!("resize_line:{}", places.collect::<Vec<_>>().join("."))
    }
    fn practice_part(kind: &str, address: &str, rest: &str) -> Option<String> {
        let host = super::prepared::named(address)?;
        // Herdr 2's rows are `default\0<id>`.
        let rest = rest.rsplit('\0').next().unwrap_or(rest);
        Some(if rest.is_empty() {
            format!("{kind}:{host}")
        } else {
            format!("{kind}:{host}/{rest}")
        })
    }
}

/// A part's name, and the field it belongs to when several have one.
pub(super) type Key = (String, Option<Field>);

#[derive(Clone, Debug, PartialEq)]
struct Part {
    text: Option<String>,
    on: Option<bool>,
    rect: Rect,
    whole: bool,
    covered: bool,
    cells: Vec<Cells>,
}

impl Part {
    fn event(&self, (part, field): &Key) -> Event {
        Event::Drawn {
            part: part.clone(),
            field: *field,
            text: self.text.clone(),
            on: self.on,
            rect: Some(self.rect),
            whole: self.whole,
            covered: self.covered,
            cells: self.cells.clone(),
        }
    }

    /// Whether only its place differs from `old`.
    fn moved(&self, old: &Self) -> bool {
        (self.rect != old.rect || self.cells != old.cells) && {
            let here = Self {
                rect: old.rect,
                cells: old.cells.clone(),
                ..self.clone()
            };
            here == *old
        }
    }
}

/// Cells the painter coloured.
struct Fill {
    part: &'static str,
    cells: Cells,
    place: Bounds<Pixels>,
    clip: Bounds<Pixels>,
}

#[derive(Default)]
pub(super) struct Picture {
    /// The parts of the frame that is being painted, in that order.
    painting: Vec<(Key, Part)>,
    fills: Vec<Fill>,
    /// The saved hosts of which the Hosts sheet painted a row, in that frame and in the
    /// last whole one. They never leave the app (`listed_hosts`).
    rows: Vec<String>,
    listed: Vec<String>,
    /// How much of an address longer than its card is cut off above and below.
    cut: Option<(f32, f32)>,
    /// The last whole frame.
    now: Vec<(Key, Part)>,
    /// UIKit's own views, which change without a frame and lie over it.
    native: Vec<(Key, Part)>,
    /// What the record says, and since when.
    shown: BTreeMap<Key, (Part, Instant)>,
}

impl Picture {
    pub(super) fn begin(&mut self) {
        self.painting.clear();
        self.fills.clear();
        self.cut = None;
        self.rows.clear();
    }

    /// Forgets what is in the record, so that everything is recorded again.
    pub(super) fn afresh(&mut self) {
        self.shown.clear();
    }

    /// The names of the parts that can be seen.
    #[cfg(any(test, target_os = "ios"))]
    pub(super) fn visible(&self) -> Vec<String> {
        let seen = self
            .now
            .iter()
            .chain(&self.native)
            .filter(|(_, part)| !part.covered && !part.rect.is_empty());
        seen.map(|((name, _), _)| name.clone()).collect()
    }
}

/// The panel a part is or lies on, which does not cover it.
fn owner((name, field): &Key) -> &str {
    if KINDS_OF_PANELS.iter().any(|kind| name.starts_with(kind)) {
        return name.split('.').next().unwrap_or(name);
    }
    match field {
        Some(Field::Palette) => return "palette",
        Some(Field::Find) => return "find",
        Some(Field::Settings | Field::SettingsFile) => return "settings",
        Some(Field::HostForm) => return "dialog:",
        _ => {}
    }
    match name.split(['.', ':']).next() {
        Some("row") => "sidebar",
        Some("setting") => "settings",
        Some(first) => first,
        None => name,
    }
}

fn is_panel(name: &str) -> bool {
    PANELS.contains(&name)
        || (KINDS_OF_PANELS.iter().any(|kind| name.starts_with(kind)) && !name.contains('.'))
}

/// The middle of `rect`, or the nearest place of it that the session's card,
/// which the owner can move, leaves free.
pub(super) fn sample(rect: &Rect, card: Option<&Rect>) -> Option<(f32, f32)> {
    const AT: [f32; 3] = [0.5, 0.1, 0.9];
    let places = AT.iter().flat_map(|y| AT.iter().map(move |x| (x, y)));
    places
        .map(|(x, y)| (rect.x + rect.w * x, rect.y + rect.h * y))
        .find(|(x, y)| card.is_none_or(|card| !card.contains(*x, *y)))
}

/// Hundredths of a point; finer differences are noise of the layout.
fn rounded(rect: Rect) -> Rect {
    let round = |v: f32| (v * 100.0).round() / 100.0;
    Rect {
        x: round(rect.x),
        y: round(rect.y),
        w: round(rect.w),
        h: round(rect.h),
    }
}

/// What of `rect` is inside `window`: nothing has no size.
fn cut(rect: &Rect, window: &Rect) -> Rect {
    let (x, y) = (rect.x.max(window.x), rect.y.max(window.y));
    Rect {
        x,
        y,
        w: (rect.right().min(window.right()) - x).max(0.0),
        h: (rect.bottom().min(window.bottom()) - y).max(0.0),
    }
}

/// Whether `place` lies inside `clip`, half a point of rounding allowed.
fn inside(clip: &Bounds<Pixels>, place: &Bounds<Pixels>) -> bool {
    let half = px(0.5);
    place.left() >= clip.left() - half
        && place.right() <= clip.right() + half
        && place.top() >= clip.top() - half
        && place.bottom() <= clip.bottom() + half
}

/// A part that UIKit draws, as it was read back.
pub(super) struct Found {
    pub(super) name: String,
    pub(super) words: Words,
    pub(super) on: Option<bool>,
    pub(super) rect: Rect,
    /// UIKit had room for all of its text.
    pub(super) fits: bool,
}

impl State {
    pub(super) fn words(&self, words: Words) -> Option<String> {
        let (text, may) = match words {
            Words::None => return None,
            Words::Own(text) => {
                let may = !self.names_saved(&text);
                (text, may)
            }
            Words::Of(address, text) => {
                let may = prepared::named(&address).is_some() && !self.names_saved(&text);
                (text, may)
            }
            Words::Typed(field, text) => {
                let may = self.may(field, &text);
                (text, may)
            }
        };
        Some(if may {
            text.chars().take(LONGEST).collect()
        } else {
            WITHHELD.to_owned()
        })
    }

    pub(super) fn add(
        &mut self,
        key: Key,
        text: Option<String>,
        on: Option<bool>,
        place: Bounds<Pixels>,
        clip: &Bounds<Pixels>,
    ) {
        // A part of a saved host, or its terminal: where its caret goes tells
        // how much the owner types there.
        if let Some(address) = key.0.strip_prefix(HOST_ROW) {
            self.parts.rows.push(address.to_owned());
            return;
        }
        // The name of a button may be that of a saved host.
        if key.0.is_empty()
            || (key.1 == Some(Field::Terminal) && !self.practises())
            || self.names_saved(&key.0)
        {
            return;
        }
        if key.0 == SCROLLED {
            let cut = |points: Pixels| (f32::from(points) * self.scale).max(0.0).round();
            let (above, below) = (clip.top() - place.top(), place.bottom() - clip.bottom());
            self.parts.cut = Some((cut(above), cut(below)));
        }
        let part = Part {
            text,
            on,
            rect: rounded(place::rect(place.intersect(clip), self.scale)),
            whole: inside(clip, &place),
            covered: false,
            cells: Vec::new(),
        };
        self.parts.painting.push((key, part));
    }

    /// Whether the terminal on the screen is a practice host's.
    fn practises(&self) -> bool {
        prepared::named(&self.target).is_some()
    }

    /// The coloured cells of the frame, one part for each colour.
    fn gather_fills(&mut self) {
        let mut fills = std::mem::take(&mut self.parts.fills);
        if !self.practises() {
            return;
        }
        fills.sort_by_key(|fill| (fill.part, fill.cells.0, fill.cells.1));
        for fills in fills.chunk_by(|a, b| a.part == b.part) {
            let mut cells: Vec<Cells> = Vec::new();
            for Fill { cells: fill, .. } in fills {
                match cells.last_mut() {
                    Some(last) if last.0 == fill.0 && fill.1 <= last.2.saturating_add(1) => {
                        last.2 = last.2.max(fill.2);
                    }
                    _ => cells.push(*fill),
                }
            }
            cells.truncate(MOST_CELLS);
            let whole = fills.iter().all(|fill| inside(&fill.clip, &fill.place));
            let seen = fills.iter().map(|fill| fill.place.intersect(&fill.clip));
            let Some(place) = seen.reduce(|all, one| all.union(&one)) else {
                continue;
            };
            let part = Part {
                text: None,
                on: None,
                rect: rounded(place::rect(place, self.scale)),
                whole,
                covered: false,
                cells,
            };
            // The terminal is painted before everything that lies over it.
            self.parts
                .painting
                .insert(0, ((fills[0].part.to_owned(), None), part));
        }
    }

    /// Says of each part whether a panel painted after it lies over it.
    fn cover(&mut self) {
        let card = self.card.map(|card| place::rect(card, self.scale));
        let parts = &mut self.parts.painting;
        let panels: Vec<(usize, String, Rect)> = parts
            .iter()
            .enumerate()
            .filter(|(_, ((name, _), part))| is_panel(name) && !part.rect.is_empty())
            .map(|(at, ((name, _), part))| (at, name.clone(), part.rect))
            .collect();
        for (at, (key, part)) in parts.iter_mut().enumerate() {
            let Some((x, y)) = sample(&part.rect, card.as_ref()) else {
                continue;
            };
            let own = owner(key);
            part.covered = panels.iter().any(|(later, panel, rect)| {
                // The text of a form lies on its dialog, whatever its name.
                let its = panel == own || (own == "dialog:" && panel.starts_with(own));
                *later > at && !its && rect.contains(x, y)
            });
        }
    }

    /// The painter coloured `cells`, which are at `place`.
    pub(super) fn fill(
        &mut self,
        part: &'static str,
        cells: Cells,
        place: Bounds<Pixels>,
        clip: Bounds<Pixels>,
    ) {
        self.parts.fills.push(Fill {
            part,
            cells,
            place,
            clip,
        });
    }

    /// A part that is painted twice in one frame, such as two edit bars, is two parts:
    /// the later one is `edit_bar#2`.
    fn number_twins(&mut self) {
        let mut seen: BTreeMap<Key, usize> = BTreeMap::new();
        for (key, _) in &mut self.parts.painting {
            let count = seen.entry(key.clone()).or_default();
            *count += 1;
            if *count > 1 {
                key.0 = format!("{}#{count}", key.0);
            }
        }
    }

    pub(super) fn frame_done(&mut self, now: Instant) {
        self.gather_fills();
        self.cover();
        self.number_twins();
        self.parts.now = std::mem::take(&mut self.parts.painting);
        self.parts.listed = std::mem::take(&mut self.parts.rows);
        self.settle_parts(now);
        let (above, below) = self.parts.cut.unzip();
        self.facts(vec![
            ("link_card.cut_above".into(), json!(above)),
            ("link_card.cut_below".into(), json!(below)),
        ]);
    }

    /// Records what differs from the record. Called again between two frames,
    /// for the last place of a row that moved.
    pub(super) fn settle_parts(&mut self, now: Instant) {
        let mut shown = std::mem::take(&mut self.parts.shown);
        let parts = std::mem::take(&mut self.parts.now);
        let native = std::mem::take(&mut self.parts.native);
        // The band yebisu draws itself has the names of UIKit's row.
        let all = || {
            let own = |key: &Key| parts.iter().any(|(there, _)| there == key);
            parts
                .iter()
                .chain(native.iter().filter(move |(key, _)| !own(key)))
        };
        let gone: Vec<Key> = shown
            .keys()
            .filter(|key| !all().any(|(there, _)| there == *key))
            .cloned()
            .collect();
        for key in gone {
            shown.remove(&key);
            let (part, field) = key;
            self.emit(Event::Drawn {
                part,
                field,
                text: None,
                on: None,
                rect: None,
                whole: true,
                covered: false,
                cells: Vec::new(),
            });
        }
        for (key, part) in all() {
            if let Some((old, since)) = shown.get(key) {
                let waits = MOVING.iter().any(|kind| key.0.starts_with(kind))
                    && part.moved(old)
                    && now.duration_since(*since) < ROWS;
                if old == part || waits {
                    continue;
                }
            }
            shown.insert(key.clone(), (part.clone(), now));
            self.emit(part.event(key));
        }
        self.parts.shown = shown;
        self.parts.now = parts;
        self.parts.native = native;
    }

    /// Where UIKit has its own views now, in window points. The key row slides
    /// out below the window before UIKit takes it away.
    pub(super) fn native_parts(&mut self, found: Vec<Found>) {
        let window = self.window;
        let parts = found.into_iter().map(|found| {
            let Found {
                name,
                words,
                on,
                rect,
                fits,
            } = found;
            let part = Part {
                text: self.words(words),
                on,
                rect: rounded(window.map_or(rect, |window| cut(&rect, &window))),
                whole: fits && window.is_none_or(|window| window.holds(&rect, 0.5)),
                covered: false,
                cells: Vec::new(),
            };
            ((name, None), part)
        });
        self.parts.native = parts.collect();
    }
}

/// A row of the Hosts sheet, by the address of its host: no part, and never recorded.
const HOST_ROW: &str = "host-row\0";

/// The hosts in the rows of the Hosts sheet, as it was painted last, for the check
/// that compares them with the saved ones and says only whether they are equal. `None`
/// while the sheet shows none.
pub(crate) fn listed_hosts() -> Option<Vec<String>> {
    with(|state| state.parts.listed.clone()).filter(|listed| !listed.is_empty())
}

/// Whether a part has to say where it is painted.
pub(crate) fn paints() -> bool {
    tap::running().is_some()
}

/// The mark of a part, a child that fills it and paints nothing. It goes last
/// into its parent, so that a panel comes after what lies on it.
pub(crate) fn part(
    name: impl Into<String>,
    text: Words,
    on: impl Into<Option<bool>>,
) -> AnyElement {
    let (name, on) = (name.into(), on.into());
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let clip = window.content_mask().bounds;
            with(|state| {
                let text = state.words(text);
                state.add((name, None), text, on, bounds, &clip);
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// `content` with a mark over its last line: whether the end of a list that
/// scrolls can be seen. Without a tape it stays as it is.
pub(crate) fn ends(name: &'static str, content: AnyElement) -> AnyElement {
    /// As high as a line of text.
    const LINE: f32 = 16.0;
    if !paints() {
        return content;
    }
    let mark = part(name, Words::None, None);
    div()
        .relative()
        .child(content)
        .child(
            div()
                .absolute()
                .left_0()
                .bottom_0()
                .w_full()
                .h(px(LINE))
                .child(mark),
        )
        .into_any_element()
}

/// The composition of `field`: the marked part `text` of the glyphs it painted,
/// which read `all`. One whose text may not be recorded is left out, as its mark
/// is: its width would tell how long it is.
pub(super) fn composition(
    state: &mut State,
    field: Field,
    (text, all): (&str, &str),
    place: Bounds<Pixels>,
    clip: &Bounds<Pixels>,
) {
    if state.may(field, all) {
        let key = ("composition".into(), Some(field));
        state.add(key, Some(text.to_owned()), None, place, clip);
    }
}

/// The caret of `field`, which holds `content`, is painted at `place`. It is
/// left out with a text that may not be recorded: it tells how long that is.
pub(crate) fn caret(field: Field, content: &str, place: Bounds<Pixels>, window: &Window) {
    let clip = window.content_mask().bounds;
    let place = Bounds::new(
        place.origin,
        size(place.size.width.max(px(1.0)), place.size.height),
    );
    with(|state| {
        if state.may(field, content) {
            state.add(("caret".into(), Some(field)), None, None, place, &clip);
        }
    });
}

/// Where the cells `columns` of `row` are, on a grid at `origin`.
fn cells_at(
    row: u16,
    columns: &std::ops::Range<u16>,
    origin: Point<Pixels>,
    (width, height): (f32, f32),
) -> Bounds<Pixels> {
    Bounds::new(
        origin
            + point(
                px(f32::from(columns.start) * width),
                px(f32::from(row) * height),
            ),
        size(
            px(f32::from(columns.end.saturating_sub(columns.start)) * width),
            px(height),
        ),
    )
}

fn fill(
    part: &'static str,
    row: u16,
    columns: std::ops::Range<u16>,
    origin: Point<Pixels>,
    cell: (f32, f32),
    window: &Window,
) {
    if columns.is_empty() {
        return;
    }
    let clip = window.content_mask().bounds;
    let cells = Cells(row, columns.start, columns.end - 1);
    let place = cells_at(row, &columns, origin, cell);
    with(|state| state.fill(part, cells, place, clip));
}

/// The painter filled these cells with a tint.
pub(crate) fn tinted(
    row: u16,
    columns: std::ops::Range<u16>,
    tint: Tint,
    origin: Point<Pixels>,
    cell: (f32, f32),
    window: &Window,
) {
    let part = match tint {
        Tint::Selection => "highlight",
        Tint::CurrentMatch => "find.match",
        Tint::Match => "find.matches",
        Tint::CopyCursor => "copy_cursor",
    };
    fill(part, row, columns, origin, cell, window);
}

/// The painter underlined this cell of a link.
pub(crate) fn underlined(
    row: u16,
    column: u16,
    origin: Point<Pixels>,
    cell: (f32, f32),
    window: &Window,
) {
    let columns = column..column.saturating_add(1);
    fill("underline", row, columns, origin, cell, window);
}

/// The whole frame is on the screen.
pub(super) fn frame_done() {
    with(|state| state.frame_done(tap::now()));
}
