//! The terminal as it was painted: which surface of which link (`frame`), how
//! its panes lie (`layout.*`), where its history stands (`scrolled`) and which
//! cell a finger is on.
//!
//! All of it is read from the snapshot and the surface handed to the painter,
//! never from the app's own state beside them: a screen that still shows tab 2
//! has to read as tab 2 after the host moved on.
use super::{
    State, place,
    state::{SAVED_HOST, WITHHELD},
    with,
};
use crate::{
    core::{DocCatalog, DocRows, SessionInfo},
    device_check::prepared,
    input_geometry::InputGeometry,
    terminal::InputTarget,
    terminal_view::TerminalView,
};
use gpui::{Bounds, Pixels, Point, Window};
use serde_json::{Value, json};
use sheprd_client::protocol::{CellData, ClientShellSnapshot, PaneSurfaceFrame, SurfaceRect};
use std::{
    collections::BTreeMap,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use yebisu_check::event::{At, By, Cell, Event, Size};

/// The history moves with every frame of a pan; this often is enough to tell a
/// coast from a stop, and [`State::settle_history`] adds where it rests.
const STEPS: Duration = Duration::from_millis(33);

/// The last surface that was painted, and where.
pub(super) struct Painted {
    pub(super) surface: Arc<PaneSurfaceFrame>,
    /// The focused pane, whose the whole frame is when it names no panes.
    pub(super) pane: Option<String>,
    /// The link it came from. A surface that is painted again after a
    /// reconnect stays the old link's.
    generation: u64,
    host: String,
    practice: bool,
    pub(super) geometry: InputGeometry,
    canvas: Bounds<Pixels>,
}

/// The pane in front as it was painted last.
pub(super) struct Focused {
    pub(super) pane: String,
    pub(super) columns: u16,
    pub(super) rows: u16,
    /// Rows with something on them.
    pub(super) filled: u16,
}

impl Canvas {
    /// The surface on the screen, when it is a practice host's.
    pub(super) fn practice(&self) -> Option<&Painted> {
        let painted = self.painted.as_ref()?;
        (self.shown && painted.practice).then_some(painted)
    }

    pub(super) fn focused(&self) -> Option<Focused> {
        let painted = self.painted.as_ref()?;
        let areas = painted.areas();
        let wanted = painted.pane.as_deref();
        // A popup stands for itself.
        let (pane, cells, width, area) = match areas.as_slice() {
            [one] => one,
            all => all.iter().find(|(pane, ..)| Some(*pane) == wanted)?,
        };
        let rows = area.y..area.y.saturating_add(area.height);
        let filled =
            rows.filter(|row| !read(row_of(cells, *width, *area, *row)).0.trim().is_empty());
        Some(Focused {
            pane: (*pane).to_owned(),
            columns: area.width,
            rows: area.height,
            filled: u16::try_from(filled.count()).unwrap_or(u16::MAX),
        })
    }
}

#[derive(Default)]
pub(super) struct Canvas {
    painted: Option<Painted>,
    /// The last picture of each address and the link it came from: a host may
    /// get a new link while another one is shown. Never recorded.
    links: BTreeMap<String, (Weak<PaneSurfaceFrame>, u64)>,
    /// The terminal was painted in the frame on the screen.
    shown: bool,
    /// Where the last picture belongs.
    place: Shown,
    frame: Option<Event>,
    /// Marker lines the running gesture asks about, and those of them that can
    /// be read on the surface painted last; `None` when that is to be read.
    marks: Vec<String>,
    readable: Option<Vec<String>>,
    /// The first painted row of each pane: as it is, as recorded, and when.
    tops: BTreeMap<String, Top>,
}

#[derive(Clone, Copy)]
struct Top {
    now: f64,
    recorded: Option<(f64, Instant)>,
}

/// What a row reads as, and the column each of its bytes stands in.
pub(super) fn read(cells: &[CellData]) -> (String, Vec<u16>) {
    let (mut text, mut columns) = (String::new(), Vec::new());
    let continuing = crate::handoff::cells::continuations(cells);
    for ((column, cell), continues) in (0..).zip(cells).zip(continuing) {
        if continues {
            continue;
        }
        let symbol = if cell.symbol.is_empty() {
            " "
        } else {
            cell.symbol.as_str()
        };
        text.push_str(symbol);
        columns.resize(text.len(), column);
    }
    (text, columns)
}

/// The cells of `area` in row `row` of the frame `cells`, `width` wide.
pub(super) fn row_of(cells: &[CellData], width: u16, area: SurfaceRect, row: u16) -> &[CellData] {
    let start = usize::from(row) * usize::from(width) + usize::from(area.x);
    let end = start + usize::from(area.width.min(width.saturating_sub(area.x)));
    cells.get(start..end.min(cells.len())).unwrap_or_default()
}

impl Painted {
    /// What is in front: the popup, or each pane. With its cells and its area.
    pub(super) fn areas(&self) -> Vec<(&str, &[CellData], u16, SurfaceRect)> {
        let surface = &self.surface;
        if let Some(popup) = &surface.popup {
            let frame = &popup.frame;
            let all = SurfaceRect {
                x: 0,
                y: 0,
                width: frame.width,
                height: frame.height,
            };
            return vec![(&popup.terminal_id, &frame.cells, frame.width, all)];
        }
        let frame = &surface.frame;
        let panes = placed(surface, self.pane.as_deref());
        let panes = panes.into_iter();
        panes
            .map(|(id, rect)| (id, frame.cells.as_slice(), frame.width, rect))
            .collect()
    }

    /// Whether the whole cell is inside the canvas.
    fn shows(&self, column: u16, row: u16) -> bool {
        let half = gpui::px(0.5);
        self.geometry
            .cell_bounds(&self.surface, (column, row))
            .is_some_and(|cell| {
                cell.left() >= self.canvas.left() - half
                    && cell.right() <= self.canvas.right() + half
                    && cell.top() >= self.canvas.top() - half
                    && cell.bottom() <= self.canvas.bottom() + half
            })
    }

    /// Which of `marks` can be read on it from the first to the last letter.
    fn readable(&self, marks: &[String]) -> Vec<String> {
        if marks.is_empty() || !self.practice {
            return Vec::new();
        }
        let mut found = vec![false; marks.len()];
        for (_, cells, width, area) in self.areas() {
            for row in area.y..area.y.saturating_add(area.height) {
                let (text, columns) = read(row_of(cells, width, area, row));
                for (mark, found) in marks.iter().zip(&mut found) {
                    if *found {
                        continue;
                    }
                    *found = text.match_indices(mark.as_str()).any(|(at, _)| {
                        let (first, last) = (columns.get(at), columns.get(at + mark.len() - 1));
                        first.zip(last).is_some_and(|(first, last)| {
                            self.shows(area.x + first, row) && self.shows(area.x + last, row)
                        })
                    });
                }
            }
        }
        let found = marks.iter().zip(found).filter(|(_, found)| *found);
        found.map(|(mark, _)| mark.clone()).collect()
    }

    /// Whether `old` was the same picture at the same place.
    fn is_like(&self, old: &Self) -> bool {
        Arc::ptr_eq(&self.surface, &old.surface)
            && self.canvas == old.canvas
            && self.geometry.same_cells(&old.geometry)
            && self.geometry.slide == old.geometry.slide
    }

    fn cell_at(&self, at: Point<Pixels>) -> Option<Cell> {
        let (column, row) = self.geometry.cell_at(&self.surface, at, None)?;
        let areas = self.areas();
        let (pane, ..) = areas
            .iter()
            .find(|(.., area)| crate::terminal::in_rect(*area, column, row))?;
        Some(Cell {
            pane: (*pane).to_owned(),
            row,
            column,
        })
    }

    fn frame(&self, kept: bool, marks: Vec<String>) -> Event {
        Event::Frame {
            host: self.host.clone(),
            generation: self.generation,
            columns: self.surface.frame.width,
            rows: self.surface.frame.height,
            kept,
            marks,
        }
    }
}

/// The panes of a surface with their cells. One that names none is all of the
/// focused pane's.
fn placed<'a>(
    surface: &'a PaneSurfaceFrame,
    focused: Option<&'a str>,
) -> Vec<(&'a str, SurfaceRect)> {
    if surface.panes.is_empty() {
        let all = SurfaceRect {
            x: 0,
            y: 0,
            width: surface.frame.width,
            height: surface.frame.height,
        };
        return focused.into_iter().map(|pane| (pane, all)).collect();
    }
    let panes = surface.panes.iter();
    panes
        .map(|pane| (pane.pane_id.as_str(), pane.inner_rect))
        .collect()
}

fn hundredths(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

/// Which tab of which space a picture is of.
#[derive(Clone, Default)]
struct Shown {
    spaces: Vec<String>,
    space: Option<String>,
    tabs: Vec<String>,
    tab: Option<String>,
    zoomed: bool,
    /// How many panes the tab has, painted or not.
    panes: usize,
}

impl Shown {
    /// The host's own snapshot says it.
    fn herdr1(snapshot: &ClientShellSnapshot) -> Self {
        let space = snapshot.focused_workspace_id.as_ref();
        let tab = snapshot.focused_tab_id.as_ref();
        let here = || {
            let tabs = snapshot.tabs.iter();
            tabs.filter(|t| Some(&t.workspace_id) == space)
        };
        let spaces = snapshot.workspaces.iter();
        let panes = snapshot.panes.iter();
        Self {
            spaces: spaces.map(|space| space.workspace_id.clone()).collect(),
            space: space.cloned(),
            tabs: here().map(|tab| tab.tab_id.clone()).collect(),
            tab: tab.cloned(),
            zoomed: here().any(|t| Some(&t.tab_id) == tab && t.zoomed),
            panes: panes.filter(|p| Some(&p.tab_id) == tab).count(),
        }
    }

    /// The snapshot yebisu makes of a Herdr 2 frame has one constant for the tab
    /// and one for the space, and no list of either (`core/screen.rs`). Shown are
    /// those that hold the painted `pane`, in the catalog that belongs to the
    /// surface on the screen; nothing when none does.
    fn herdr2(terminal: &TerminalView, pane: &str) -> Option<Self> {
        let core = terminal.core.as_ref()?;
        let sessions = core.sessions(terminal.live.input_epoch);
        let holds = |panes: &[String]| panes.iter().any(|held| held == pane);
        let session = sessions.iter().find(|row| row.name == core.name())?;
        let tab = session.tabs.iter().find(|tab| holds(&tab.panes))?;
        let documented = |session: &SessionInfo| match session.doc.as_ref() {
            Some(DocCatalog {
                state: DocRows::Readable(spaces),
                local,
                ..
            }) => Some((spaces.clone(), !local.is_empty())),
            _ => None,
        };
        let space = documented(session).and_then(|(spaces, _)| {
            let mut spaces = spaces.into_iter();
            let space = spaces.find(|space| space.tabs.iter().any(|tab| holds(&tab.panes)));
            space.map(|space| space.id)
        });
        // As the sidebar lists them: the spaces of the document, then the
        // session itself while it has tabs of its own.
        let spaces = sessions.iter().flat_map(|session| {
            let (spaces, own) = documented(session).unwrap_or((Vec::new(), true));
            let spaces = spaces.into_iter().map(|space| space.id);
            spaces.chain(own.then(|| session.name.clone()))
        });
        Some(Self {
            spaces: spaces.collect(),
            space: Some(space.unwrap_or_else(|| session.name.clone())),
            tabs: session.tabs.iter().map(|tab| tab.id.clone()).collect(),
            tab: Some(tab.id.clone()),
            zoomed: tab.zoomed,
            panes: tab.panes.len(),
        })
    }
}

/// The `layout.*` facts of a painted snapshot and surface.
fn layout(
    terminal: &TerminalView,
    snapshot: &ClientShellSnapshot,
    surface: &PaneSurfaceFrame,
    shown: &Shown,
    scale: f32,
) -> Vec<(&'static str, Value)> {
    let framed = terminal.geometry.framed_panes(surface);
    let (grid, cell) = (terminal.geometry.grid, {
        let geometry = &terminal.geometry;
        (geometry.cell_width, geometry.cell_height)
    });
    let panes: Vec<Value> = placed(surface, snapshot.focused_pane_id.as_deref())
        .into_iter()
        .map(|(id, rect)| {
            let placed = framed.iter().find(|placed| placed.pane.pane_id == id);
            let body = placed.map_or_else(
                || {
                    let at = |x: u16, y: u16| {
                        gpui::point(
                            gpui::px(f32::from(x) * cell.0),
                            gpui::px(f32::from(y) * cell.1),
                        )
                    };
                    let size = at(rect.width, rect.height);
                    Bounds::new(grid.origin + at(rect.x, rect.y), gpui::size(size.x, size.y))
                },
                |placed| placed.body,
            );
            let body = place::rect(body, scale);
            json!({"id": id, "rect": {
                "x": hundredths(body.x), "y": hundredths(body.y),
                "w": hundredths(body.w), "h": hundredths(body.h),
            }})
        })
        .collect();
    let input = terminal
        .input
        .destination
        .as_ref()
        .map(|to| match &to.target {
            InputTarget::Pane(id) | InputTarget::Popup(id) => id,
        });
    vec![
        ("layout.input", json!(input)),
        ("layout.pane", json!(snapshot.focused_pane_id)),
        // One pane of several, without a zoom: the column is too narrow.
        (
            "layout.single",
            json!(panes.len() == 1 && shown.panes > 1 && !shown.zoomed),
        ),
        ("layout.panes", Value::Array(panes)),
        (
            "layout.popup",
            json!(surface.popup.as_ref().map(|popup| &popup.terminal_id)),
        ),
        ("layout.space", json!(shown.space)),
        ("layout.spaces", json!(shown.spaces)),
        ("layout.tab", json!(shown.tab)),
        ("layout.tabs", json!(shown.tabs)),
        ("layout.zoomed", json!(shown.zoomed)),
    ]
}

impl State {
    /// A pane's first painted row, counted from the oldest one.
    fn note_tops(&mut self, terminal: &TerminalView, surface: &PaneSurfaceFrame) {
        let slide = terminal.geometry.slide;
        let tops = surface.panes.iter().filter_map(|pane| {
            let scroll = pane.scroll?;
            let rows = scroll
                .max_offset_from_bottom
                .saturating_sub(scroll.offset_from_bottom);
            // Painted `offset` rows lower, so the first row is an older one.
            let lower = slide
                .filter(|(rect, _)| *rect == pane.inner_rect)
                .map_or(0.0, |(_, offset)| offset);
            let top = (rows as f64 - f64::from(lower)).max(0.0);
            Some((pane.pane_id.clone(), (top * 100.0).round() / 100.0))
        });
        let tops: BTreeMap<String, f64> = tops.collect();
        self.canvas.tops.retain(|pane, _| tops.contains_key(pane));
        for (pane, now) in tops {
            let top = self.canvas.tops.entry(pane).or_insert(Top {
                now,
                recorded: None,
            });
            top.now = now;
        }
    }

    /// Records where the history stands. Called after each frame, and between
    /// two for its last place.
    pub(super) fn settle_history(&mut self, now: Instant) {
        let Some(host) = self
            .canvas
            .painted
            .as_ref()
            .filter(|painted| painted.practice && self.canvas.shown)
            .map(|painted| painted.host.clone())
        else {
            return;
        };
        let mut tops = std::mem::take(&mut self.canvas.tops);
        for (pane, top) in &mut tops {
            let due = top.recorded.is_none_or(|(recorded, at)| {
                recorded != top.now && now.duration_since(at) >= STEPS
            });
            if !due {
                continue;
            }
            top.recorded = Some((top.now, now));
            self.emit(Event::Scrolled {
                at: At {
                    host: host.clone(),
                    pane: pane.clone(),
                },
                by: By::App,
                lines: None,
                top: Some(top.now),
            });
        }
        self.canvas.tops = tops;
    }

    /// The frame is whole: a terminal that was painted before and is not now
    /// has no layout.
    pub(super) fn settle_canvas(&mut self, now: Instant) {
        if self.canvas.shown {
            self.settle_history(now);
        } else {
            self.group("layout.", Vec::new());
            self.canvas.frame = None;
        }
    }

    pub(super) fn canvas_begins(&mut self) {
        self.canvas.shown = false;
    }

    pub(super) fn canvas_afresh(&mut self) {
        self.canvas.frame = None;
        for top in self.canvas.tops.values_mut() {
            top.recorded = None;
        }
    }

    /// The cell of a practice host's terminal at `at`, when nothing lies over
    /// it there.
    pub(super) fn cell_at(&self, at: Point<Pixels>, free: bool) -> Option<Cell> {
        let painted = self.canvas.painted.as_ref()?;
        (free && self.canvas.shown && painted.practice)
            .then(|| painted.cell_at(at))
            .flatten()
    }

    /// The size of a cell, in points.
    pub(super) fn cell_size(&self) -> Option<Size> {
        let painted = self.canvas.painted.as_ref()?;
        let geometry = &painted.geometry;
        (self.canvas.shown && geometry.cell_width > 0.0).then_some(Size {
            w: geometry.cell_width * self.scale,
            h: geometry.cell_height * self.scale,
        })
    }
}

/// The row of the terminal on the screen that reads exactly `text`, with the
/// column each of its characters stands in. Only of a practice host.
pub(crate) fn painted_row(text: &str) -> Option<(u16, Vec<(char, u16)>)> {
    with(|state| {
        let painted = state.canvas.painted.as_ref()?;
        if !painted.practice || !state.canvas.shown {
            return None;
        }
        let areas = painted.areas();
        areas.into_iter().find_map(|(_, cells, width, area)| {
            (area.y..area.y.saturating_add(area.height)).find_map(|row| {
                let (found, columns) = read(row_of(cells, width, area, row));
                let at = found.len() - found.trim_start().len();
                (found.trim() == text).then(|| {
                    let letters = text.char_indices();
                    let place = |index: usize| columns.get(at + index).copied();
                    let placed = letters.filter_map(|(index, c)| Some((c, area.x + place(index)?)));
                    (row, placed.collect())
                })
            })
        })
    })?
}

/// The running gesture asks whether these lines can be read.
pub(crate) fn looks_for(marks: Vec<String>) {
    with(|state| {
        state.canvas.marks = marks;
        state.canvas.readable = None;
    });
}

/// The terminal painted `surface` with the names and places of `snapshot`.
/// `kept`: under the veil, from a link that ended.
pub(crate) fn surface(
    terminal: &TerminalView,
    (snapshot, surface): (&ClientShellSnapshot, &Arc<PaneSurfaceFrame>),
    kept: bool,
    window: &Window,
) {
    with(|state| {
        let target = terminal.reconnect.target.as_str();
        let practice = prepared::named(target);
        let host = practice.unwrap_or(SAVED_HOST).to_owned();
        let before = state.canvas.painted.take();
        let before = before.filter(|before| before.host == host);
        let known = state.canvas.links.get(target);
        let generation = known
            .filter(|(old, _)| kept || old.as_ptr() == Arc::as_ptr(surface))
            .map_or(terminal.link.generation, |(_, generation)| *generation);
        let link = (Arc::downgrade(surface), generation);
        state.canvas.links.insert(target.to_owned(), link);
        let painted = Painted {
            surface: surface.clone(),
            pane: snapshot.focused_pane_id.clone(),
            generation,
            host,
            practice: practice.is_some(),
            geometry: terminal.geometry,
            canvas: terminal
                .canvas_bounds
                .unwrap_or_else(|| window.content_mask().bounds),
        };
        state.canvas.shown = true;
        if before.is_none_or(|before| !painted.is_like(&before)) {
            state.canvas.readable = None;
        }
        let marks = state.canvas.readable.take();
        let marks = marks.unwrap_or_else(|| painted.readable(&state.canvas.marks));
        state.canvas.readable = Some(marks.clone());
        let frame = painted.frame(kept, marks);
        if state.canvas.frame.as_ref() != Some(&frame) {
            state.canvas.frame = Some(frame.clone());
            state.emit(frame);
        }
        let place = if !terminal.core_mode {
            Shown::herdr1(snapshot)
        } else if kept {
            // Its link is over, and the catalog with it.
            state.canvas.place.clone()
        } else {
            let pane = snapshot.focused_pane_id.as_deref();
            let place = pane.and_then(|pane| Shown::herdr2(terminal, pane));
            place.unwrap_or_default()
        };
        let facts = layout(terminal, snapshot, surface, &place, state.scale);
        state.canvas.place = place;
        let may = practice.is_some();
        let facts = facts.into_iter().map(|(name, value)| {
            let value = if may || value.is_null() || value.is_boolean() {
                value
            } else {
                json!(WITHHELD)
            };
            (name.to_owned(), value)
        });
        state.group("layout.", facts.collect());
        if practice.is_some() && !kept {
            state.note_tops(terminal, surface);
        } else {
            state.canvas.tops.clear();
        }
        state.canvas.painted = Some(painted);
    });
}
