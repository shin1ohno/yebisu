//! A selection longer than the screen (parity #183). A drag past the top or
//! bottom edge of its pane scrolls that pane under the finger or pointer, and
//! the rows that pass are kept, so the copy is every row between the ends.
//!
//! Its ends are rows of the pane's history. `Handoff::selection` stays the
//! part of it on screen, made anew for each frame, so whatever ends or
//! replaces a selection ends this one too: it counts only while that part is
//! the one it made (`Long::shows`).
use crate::{
    app::Smoke,
    find_view::viewport_top,
    handoff::Selection,
    terminal::{InputTarget, in_rect},
    terminal_view::Shape,
};
use gpui::{Context, DispatchPhase, Hitbox, MouseMoveEvent, Pixels, Point, WeakEntity, Window};
use sheprd_client::protocol::{
    CellData, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, FrameData,
    PaneSurfaceFrame, PaneSurfacePane, SurfaceRect,
};
use std::{
    collections::BTreeMap,
    ops::Range,
    sync::Arc,
    time::{Duration, Instant},
};

/// Between two turns while the drag is outside.
const TICK: Duration = Duration::from_millis(50);
/// How long a turn may take to be drawn before the next one is sent.
const ARRIVES: Duration = Duration::from_millis(600);
/// The most rows of one turn, for a drag far outside.
const FASTEST: u16 = 8;
/// The most cells kept: some 5,000 rows of 100 columns.
const MAX_CELLS: usize = 500_000;

/// A cell of the pane: its row, counted from the top of the history, and its
/// column in the frame.
type Place = (u32, u16);

/// A frame, and the anchor and end in it.
type Part = (Arc<FrameData>, (u16, u16), (u16, u16));

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edge {
    up: bool,
    column: u16,
    lines: u16,
}

pub(crate) struct Long {
    pane: String,
    rect: SurfaceRect,
    /// The rows seen since the drag left the pane, by their place.
    rows: BTreeMap<u32, Vec<CellData>>,
    anchor: Place,
    end: Place,
    /// Select All: whatever the pane has, now and later (`select_all.rs`).
    all: bool,
    /// The drag is outside, and scrolls.
    edge: Option<Edge>,
    /// The offset from the bottom the pane had when a turn was sent.
    sent: Option<(u64, Instant)>,
    /// The part on screen as it was made last.
    shown: Option<Part>,
}

pub(super) fn pane_of<'a>(surface: &'a PaneSurfaceFrame, id: &str) -> Option<&'a PaneSurfacePane> {
    let panes = surface.popup.is_none().then_some(&surface.panes)?;
    panes.iter().find(|pane| pane.pane_id == id)
}

impl Long {
    /// `selection`, in a pane whose history can be scrolled.
    fn begin(selection: &Selection, surface: &PaneSurfaceFrame) -> Option<Self> {
        let (x, y) = selection.anchor;
        let pane = surface.panes.iter().find(|pane| {
            in_rect(pane.inner_rect, x, y)
                && in_rect(pane.inner_rect, selection.end.0, selection.end.1)
        })?;
        // A program that reads the wheel would take the turns.
        if surface.popup.is_some()
            || pane.scroll.is_none()
            || pane.mouse_reporting
            || pane.alternate_screen_active
        {
            return None;
        }
        let rect = pane.inner_rect;
        let place =
            |(column, row): (u16, u16)| (viewport_top(pane) + u32::from(row - rect.y), column);
        Some(Self {
            pane: pane.pane_id.clone(),
            rect,
            rows: BTreeMap::new(),
            anchor: place(selection.anchor),
            end: place(selection.end),
            all: false,
            edge: None,
            sent: None,
            shown: None,
        })
    }

    /// Everything in the pane `id`, when it has a history.
    pub(super) fn all(surface: &PaneSurfaceFrame, id: &str) -> Option<(Self, Selection)> {
        let pane = pane_of(surface, id)?;
        if pane.scroll.is_none() || pane.alternate_screen_active {
            return None;
        }
        let mut long = Self {
            pane: id.to_owned(),
            rect: pane.inner_rect,
            rows: BTreeMap::new(),
            anchor: (0, pane.inner_rect.x),
            end: (0, 0),
            all: true,
            edge: None,
            sent: None,
            shown: None,
        };
        let mut part = long.absorb(surface)?;
        part.dragging = false;
        Some((long, part))
    }

    pub(super) fn is_all(&self, selection: &Selection) -> bool {
        self.all && self.shows(selection)
    }

    /// The pane and how many rows it has, history and screen.
    pub(super) fn extent(&self, surface: &PaneSurfaceFrame) -> Option<(String, u64)> {
        let pane = pane_of(surface, &self.pane)?;
        let history = pane.scroll?.max_offset_from_bottom;
        Some((self.pane.clone(), history + u64::from(self.rect.height)))
    }

    /// The ends, top first.
    fn ends(&self) -> (Place, Place) {
        (self.anchor.min(self.end), self.anchor.max(self.end))
    }

    /// The selected columns of `row`.
    fn columns(&self, row: u32) -> Range<u16> {
        let (first, last) = self.ends();
        if row < first.0 || row > last.0 {
            return 0..0;
        }
        let left = if row == first.0 { first.1 } else { self.rect.x };
        let right = if row == last.0 {
            last.1.saturating_add(1)
        } else {
            self.rect.x + self.rect.width
        };
        left..right
    }

    fn shows(&self, selection: &Selection) -> bool {
        self.shown.as_ref().is_some_and(|(frame, anchor, end)| {
            Arc::ptr_eq(frame, &selection.frame)
                && (*anchor, *end) == (selection.anchor, selection.end)
        })
    }

    /// Takes the rows `surface` draws and gives the part of the selection on
    /// screen. `None` when a selected cell is another one now, or nothing of
    /// it is drawn.
    fn absorb(&mut self, surface: &PaneSurfaceFrame) -> Option<Selection> {
        let pane = pane_of(surface, &self.pane)?;
        if pane.inner_rect != self.rect || self.rect.width == 0 || self.rect.height == 0 {
            return None;
        }
        let top = viewport_top(pane);
        if self.all {
            let last = self.extent(surface)?.1.checked_sub(1)?;
            let right = self.rect.x + self.rect.width - 1;
            self.end = (u32::try_from(last).ok()?, right);
            return self.part(surface, top);
        }
        let width = usize::from(surface.frame.width);
        for line in 0..self.rect.height {
            let row = top + u32::from(line);
            let start = usize::from(self.rect.y + line) * width + usize::from(self.rect.x);
            let cells = &surface.frame.cells;
            let cells = cells.get(start..start + usize::from(self.rect.width))?;
            let columns = self.columns(row);
            let own = usize::from(columns.start.saturating_sub(self.rect.x))
                ..usize::from(columns.end.saturating_sub(self.rect.x));
            if let Some(kept) = self.rows.get(&row)
                && kept.get(own.clone()) != cells.get(own)
            {
                return None;
            }
            self.rows.insert(row, cells.to_vec());
        }
        if let Some(edge) = self.edge {
            let last = u32::from(self.rect.height - 1);
            self.end = (if edge.up { top } else { top + last }, edge.column);
        }
        self.part(surface, top)
    }

    /// The part of the selection that `surface`, `top` its first row, draws.
    fn part(&mut self, surface: &PaneSurfaceFrame, top: u32) -> Option<Selection> {
        let bottom = top + u32::from(self.rect.height - 1);
        let (first, last) = self.ends();
        if last.0 < top || first.0 > bottom {
            return None;
        }
        let cell = |(row, column): Place| {
            if row < top {
                (self.rect.x, self.rect.y)
            } else if row > bottom {
                (
                    self.rect.x + self.rect.width - 1,
                    self.rect.y + self.rect.height - 1,
                )
            } else {
                let line = u16::try_from(row - top).unwrap_or(0);
                (column, self.rect.y + line)
            }
        };
        let (anchor, end) = (cell(self.anchor), cell(self.end));
        let frame = match &self.shown {
            Some((frame, ..)) if **frame == surface.frame => frame.clone(),
            _ => Arc::new(surface.frame.clone()),
        };
        self.shown = Some((frame.clone(), anchor, end));
        Some(Selection {
            frame,
            anchor,
            end,
            dragging: true,
        })
    }

    /// The drag ended.
    pub(super) fn rest(&mut self) {
        self.edge = None;
    }

    fn full(&self) -> bool {
        self.rows.len() * usize::from(self.rect.width) >= MAX_CELLS
    }

    /// The whole text. `None` when it is too long, or a row was never seen.
    fn text(&self, join_wrapped: bool) -> Option<String> {
        let (first, last) = self.ends();
        let mut cells = Vec::new();
        for row in first.0..=last.0 {
            cells.extend(self.rows.get(&row)?.iter().cloned());
        }
        let frame = FrameData {
            cells,
            width: self.rect.width,
            height: u16::try_from(last.0 - first.0 + 1).ok()?,
            cursor: None,
            hyperlinks: Vec::new(),
            graphics: Vec::new(),
        };
        let column = |column: u16| column.saturating_sub(self.rect.x);
        let whole = Selection {
            anchor: (column(first.1), 0),
            end: (column(last.1), frame.height - 1),
            frame: Arc::new(frame),
            dragging: false,
        };
        whole.whole_text(join_wrapped)
    }
}

impl Smoke {
    /// Follows a pointer that left the terminal with its button down: the
    /// terminal's own listener hears it only inside.
    pub(crate) fn follow_drag_outside(
        entity: WeakEntity<Self>,
        hitbox: Hitbox,
        window: &mut Window,
    ) {
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && !hitbox.is_hovered(window) {
                let _ = entity.update(cx, |this, cx| this.drag_outside(event, cx));
            }
        });
    }

    /// Outside the terminal a drag only matters above or below a pane that
    /// scrolls.
    fn drag_outside(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let surface = self.terminal.live.surface.as_ref();
        let Some((selection, surface)) = self.handoff.selection.as_ref().zip(surface) else {
            return;
        };
        let cell = self
            .terminal
            .geometry
            .cell_at(surface, event.position, Some(selection.anchor));
        let edge = cell.and_then(|cell| self.edge_at(event.position, cell));
        let scrolls = edge.is_some()
            && !matches!(self.terminal.shape, Shape::Block(_))
            && Long::begin(selection, surface).is_some();
        if scrolls || self.handoff.long.is_some() {
            self.selection_move(event, cx);
        }
    }

    /// Keeps a long selection on the newest frame. False when there is none.
    pub(super) fn sync_long_selection(&mut self) -> bool {
        let Some(mut long) = self.handoff.long.take() else {
            return false;
        };
        let Some(selection) = self.handoff.selection.take_if(|s| long.shows(s)) else {
            return false;
        };
        let surface = self.terminal.live.surface.as_ref();
        if let Some(mut part) = surface.and_then(|surface| long.absorb(surface)) {
            part.dragging = selection.dragging;
            self.handoff.selection = Some(part);
            self.handoff.long = Some(long);
        } else {
            self.handoff.touch_owner = None;
        }
        true
    }

    /// The text Copy takes.
    pub(crate) fn selected_text(&self, join_wrapped: bool) -> Option<String> {
        let selection = self.copyable_selection()?;
        match self
            .handoff
            .long
            .as_ref()
            .filter(|long| long.shows(selection))
        {
            Some(long) => long.text(join_wrapped),
            None => self.selection_text(selection, join_wrapped),
        }
    }

    /// The end of a long selection goes to `cell` on screen. False when the
    /// selection is an ordinary one.
    pub(crate) fn stretch_to(&mut self, cell: (u16, u16)) -> bool {
        let Some(surface) = self.terminal.live.surface.clone() else {
            return false;
        };
        let (Some(long), Some(selection)) = (&mut self.handoff.long, &mut self.handoff.selection)
        else {
            return false;
        };
        let Some(pane) =
            pane_of(&surface, &long.pane).filter(|_| long.shows(selection) && !long.all)
        else {
            return false;
        };
        if !in_rect(long.rect, cell.0, cell.1) {
            return false;
        }
        let top = viewport_top(pane);
        long.end = (top + u32::from(cell.1 - long.rect.y), cell.0);
        if let Some(mut part) = long.part(&surface, top) {
            part.dragging = selection.dragging;
            *selection = part;
        }
        true
    }

    /// The drag is at `position`: outside the pane, above or below, it
    /// scrolls until it comes back or ends.
    pub(super) fn selection_edge(
        &mut self,
        position: Point<Pixels>,
        cell: (u16, u16),
        cx: &mut Context<Self>,
    ) {
        let edge = self.edge_at(position, cell);
        let running = self
            .handoff
            .long
            .as_ref()
            .is_some_and(|long| long.edge.is_some());
        if edge.is_some() && self.handoff.long.is_none() {
            // A block is the same columns of the rows on screen.
            if matches!(self.terminal.shape, Shape::Block(_)) {
                return;
            }
            let surface = self.terminal.live.surface.as_ref();
            let selection = self.handoff.selection.as_mut();
            let Some((mut long, selection, surface)) = selection
                .zip(surface)
                .and_then(|(s, surface)| Some((Long::begin(s, surface)?, s, surface)))
            else {
                return;
            };
            if let Some(mut part) = long.absorb(surface) {
                part.dragging = selection.dragging;
                *selection = part;
                self.handoff.long = Some(long);
                // Past the edge a word or a line grows cell by cell.
                self.terminal.shape = Shape::Cells;
            }
        }
        let Some(long) = &mut self.handoff.long else {
            return;
        };
        long.edge = edge;
        if edge.is_none() || running {
            return;
        }
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let goes_on = weak.update(cx, |this, cx| this.turn_under_selection(cx));
                if !goes_on.unwrap_or(false) {
                    return;
                }
            }
        })
        .detach();
    }

    fn edge_at(&self, position: Point<Pixels>, cell: (u16, u16)) -> Option<Edge> {
        let surface = self.terminal.live.surface.as_ref()?;
        let panes = &surface.panes;
        let pane = panes
            .iter()
            .find(|pane| in_rect(pane.inner_rect, cell.0, cell.1))?;
        let rect = pane.inner_rect;
        let geometry = &self.terminal.geometry;
        let top = geometry.cell_bounds(surface, (rect.x, rect.y))?.top();
        let last = (rect.x, rect.y + rect.height.saturating_sub(1));
        let bottom = geometry.cell_bounds(surface, last)?.bottom();
        let (up, outside) = if position.y < top {
            (true, top - position.y)
        } else if position.y > bottom {
            (false, position.y - bottom)
        } else {
            return None;
        };
        // One row more a turn for each two rows of distance.
        let far = f32::from(outside) / (2. * geometry.cell_height.max(1.));
        let lines = 1 + far.min(f32::from(FASTEST - 1)) as u16;
        Some(Edge {
            up,
            column: cell.0,
            // Every row must be drawn once.
            lines: lines.min(rect.height.saturating_sub(1)).max(1),
        })
    }

    /// One turn of the pane under a drag that is outside. False once it no
    /// longer is.
    fn turn_under_selection(&mut self, cx: &mut Context<Self>) -> bool {
        self.sync_handoff();
        let dragging = self.handoff.selection.as_ref().is_some_and(|s| s.dragging);
        let destination = self.handoff.stamp.as_ref().map(|s| s.destination.clone());
        let surface = self.terminal.live.surface.clone();
        let (Some(long), Some(destination), Some(surface), true) =
            (&mut self.handoff.long, destination, surface, dragging)
        else {
            return false;
        };
        let Some(edge) = long.edge else {
            return false;
        };
        cx.notify();
        let Some(scroll) = pane_of(&surface, &long.pane).and_then(|pane| pane.scroll) else {
            return false;
        };
        let offset = scroll.offset_from_bottom;
        if long
            .sent
            .is_some_and(|(from, at)| from == offset && at.elapsed() < ARRIVES)
        {
            return true;
        }
        let left = if edge.up {
            scroll.max_offset_from_bottom.saturating_sub(offset)
        } else {
            offset
        };
        if left == 0 {
            return true;
        }
        if long.full() {
            self.terminal.live.status = "The selection cannot be longer".into();
            return true;
        }
        long.sent = Some((offset, Instant::now()));
        let event = ClientPaneInputEvent::Mouse {
            kind: if edge.up {
                ClientMouseKind::ScrollUp
            } else {
                ClientMouseKind::ScrollDown
            },
            position: ClientMousePosition::Cell { column: 0, row: 0 },
            geometry: None,
            modifiers: 0,
            lines: edge.lines.min(u16::try_from(left).unwrap_or(u16::MAX)),
        };
        let pane = InputTarget::Pane(long.pane.clone());
        if let Err(error) = self.send_wheel(&destination, &pane, vec![event]) {
            self.terminal.live.status = error.to_string();
            return false;
        }
        true
    }
}

#[cfg(test)]
#[path = "long_selection_tests.rs"]
mod tests;
