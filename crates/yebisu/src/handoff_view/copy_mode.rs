//! Copy mode (parity #1287): a cursor that hardware keys move over the
//! focused pane, history included, to select and copy its text, with vi's
//! keys as in Herdr. Nothing typed reaches the terminal until it ends.
//!
//! The cursor and the start of a selection are rows of the pane's history, as
//! in `long_selection.rs`, whose `Long` holds what is marked. A key whose
//! rows are not drawn yet waits, in order, while the pane scrolls to them.
#[path = "copy_mode/motion.rs"]
mod motion;

pub(crate) use motion::Mark;

use super::long_selection::{Long, Place, pane_of};
use crate::{
    app::Smoke, find_view::viewport_top, terminal::InputTarget, terminal_painter::Highlight,
    terminal_painter::Tint, terminal_view::Shape,
};
use gpui::{Context, KeyDownEvent, Window};
use motion::{Key, Land, Screen};
use sheprd_client::protocol::{PaneSurfaceFrame, PaneSurfacePane, SurfaceRect};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

const TICK: Duration = Duration::from_millis(30);
/// How long a scroll may take to be drawn before it is asked for again.
const ARRIVES: Duration = Duration::from_millis(600);
/// How long a start may wait for the palette to close.
const STARTS: Duration = Duration::from_secs(2);
/// Keys that wait for a scroll. Past this a held key is dropped.
const MAX_WAITING: usize = 32;

pub(crate) struct CopyMode {
    pane: String,
    rect: SurfaceRect,
    at: Place,
    /// Where the cursor goes in its row, until that is drawn.
    land: Option<Land>,
    /// The column that steps between rows keep.
    want: u16,
    mark: Option<(Place, Mark)>,
    waiting: VecDeque<Key>,
    /// Where the pane was when it was asked to scroll to the cursor.
    sent: Option<(u64, Instant)>,
    scrolled: bool,
    /// How far up the pane was when the mode began.
    entry: Option<u64>,
    /// A task looks after the keys that wait.
    ticking: bool,
}

fn screen<'a>(surface: &'a PaneSurfaceFrame, pane: &PaneSurfacePane, scrolls: bool) -> Screen<'a> {
    let top = viewport_top(pane);
    let height = u32::from(pane.inner_rect.height);
    let rows = match pane.scroll.filter(|_| scrolls) {
        Some(scroll) => {
            0..u32::try_from(scroll.max_offset_from_bottom)
                .unwrap_or(u32::MAX)
                .saturating_add(height)
        }
        None => top..top.saturating_add(height),
    };
    Screen {
        cells: &surface.frame.cells,
        width: surface.frame.width,
        rect: pane.inner_rect,
        top,
        rows,
    }
}

impl CopyMode {
    /// Moves on as far as what is drawn goes. Gives a key that is for `Smoke`
    /// itself: Copy, or a way out.
    fn advance(&mut self, screen: &Screen) -> Option<Key> {
        loop {
            self.at.0 = (self.at.0).clamp(screen.rows.start, screen.rows.end.saturating_sub(1));
            if !screen.draws(self.at.0) {
                if !self.waiting.contains(&Key::Cancel) {
                    return None;
                }
                // Escape gives the way there up, and what it was for.
                self.waiting.clear();
                self.mark = None;
                let last = screen.top + u32::from(self.rect.height.max(1) - 1);
                self.at.0 = self.at.0.clamp(screen.top, last);
                self.land = Some(Land::Column(self.want));
            }
            if let Some(land) = self.land.take() {
                self.at.1 = screen.land(self.at.0, land);
                if !matches!(land, Land::Column(column) if column == self.want) {
                    self.want = self.at.1;
                }
            }
            self.sent = None;
            let key = self.waiting.pop_front()?;
            match (key, self.mark) {
                (Key::Copy | Key::Leave, _) | (Key::Cancel, None) => return Some(key),
                (Key::Cancel, Some(_)) => self.mark = None,
                (Key::Mark(mark), Some((_, now))) if mark == now => self.mark = None,
                (Key::Mark(mark), Some((start, _))) => self.mark = Some((start, mark)),
                (Key::Mark(mark), None) => self.mark = Some((self.at, mark)),
                (Key::OtherEnd, Some((start, mark))) => {
                    self.mark = Some((self.at, mark));
                    (self.at, self.want) = (start, start.1);
                }
                _ => {
                    if let Some((row, land)) = screen.step(key, self.at, self.want) {
                        self.at.0 = row;
                        self.land = Some(land);
                    }
                }
            }
        }
    }

    /// The ends of what is marked, whole lines for a selection by line.
    fn ends(&self) -> Option<((Place, Place), Mark)> {
        let (start, mark) = self.mark?;
        let (mut from, mut to) = (start, self.at);
        if mark == Mark::Lines {
            let right = self.rect.x + self.rect.width.max(1) - 1;
            let down = from.0 <= to.0;
            from.1 = if down { self.rect.x } else { right };
            to.1 = if down { right } else { self.rect.x };
        }
        Some(((from, to), mark))
    }

    /// The offset from the bottom that shows the cursor's row, or goes `past`
    /// it when the pane scrolled and it was still not there.
    fn wants_offset(&self, screen: &Screen, past: bool) -> Option<u64> {
        let height = u32::from(self.rect.height);
        let top = if self.at.0 < screen.top {
            self.at.0
        } else if self.at.0 >= screen.top.saturating_add(height) {
            self.at.0.saturating_sub(height.saturating_sub(1))
        } else {
            return None;
        };
        // Output on the way moves the rows: the next time aim past the row,
        // which the host bounds.
        let more = if past { height / 2 } else { 0 };
        let offset = i64::from(screen.rows.end.saturating_sub(height)) - i64::from(top);
        let offset = if self.at.0 < screen.top {
            offset + i64::from(more)
        } else {
            offset - i64::from(more)
        };
        Some(u64::try_from(offset).unwrap_or(0))
    }

    /// The cursor, drawn over the glyph it is on.
    pub(crate) fn cursor(&self, surface: &PaneSurfaceFrame) -> Option<Highlight> {
        let screen = screen(surface, pane_of(surface, &self.pane)?, true);
        if !screen.draws(self.at.0) {
            return None;
        }
        Some(Highlight {
            row: self.rect.y + u16::try_from(self.at.0 - screen.top).ok()?,
            columns: screen.glyph(self.at),
            tint: Tint::CopyCursor,
        })
    }
}

impl Smoke {
    /// Starts copy mode now, or once what covers the terminal is gone.
    pub(crate) fn start_copy_mode(&mut self) {
        self.terminal.copy_mode_asked = Some(Instant::now());
        self.sync_handoff();
    }

    fn begin_copy_mode(&mut self) -> Option<CopyMode> {
        let InputTarget::Pane(id) = &self.handoff.stamp.as_ref()?.destination.target else {
            return None;
        };
        let surface = self.terminal.live.surface.as_ref()?;
        let pane = pane_of(surface, id)?;
        let screen = screen(surface, pane, true);
        let rect = pane.inner_rect;
        // Where the program has its cursor, else the last row with text.
        let cursor =
            surface.frame.cursor.as_ref().filter(|cursor| {
                cursor.visible && crate::terminal::in_rect(rect, cursor.x, cursor.y)
            });
        let at = cursor.map_or_else(
            || {
                let bottom = screen.top + u32::from(rect.height.max(1) - 1);
                let filled = |row: &u32| {
                    let mut line = screen.line(*row).iter();
                    line.any(|cell| !cell.symbol.trim().is_empty())
                };
                let row = (screen.top..=bottom).rev().find(filled);
                (row.unwrap_or(screen.top), rect.x)
            },
            |cursor| (screen.top + u32::from(cursor.y - rect.y), cursor.x),
        );
        Some(CopyMode {
            pane: id.clone(),
            rect,
            at,
            land: Some(Land::Column(at.1)),
            want: at.1,
            mark: None,
            waiting: VecDeque::new(),
            sent: None,
            scrolled: false,
            entry: pane.scroll.map(|scroll| scroll.offset_from_bottom),
            ticking: false,
        })
    }

    /// Keeps the mode and its selection on the newest frame. False when it is
    /// off.
    pub(super) fn sync_copy_mode(&mut self) -> bool {
        if let Some(asked) = self.terminal.copy_mode_asked {
            if self.handoff.stamp.is_some() || asked.elapsed() > STARTS {
                self.terminal.copy_mode_asked = None;
            }
            if self.handoff.stamp.is_some() {
                self.handoff.yield_to_touch();
                self.handoff.selection = None;
                self.handoff.passive_highlight = false;
                self.terminal.input.detach();
                self.handoff.copy_mode = self.begin_copy_mode();
            }
        }
        let Some(mode) = &self.handoff.copy_mode else {
            return false;
        };
        let surface = self.terminal.live.surface.clone();
        let shown = surface
            .as_ref()
            .and_then(|surface| Some((surface, pane_of(surface, &mode.pane)?)))
            .filter(|(_, pane)| pane.inner_rect == mode.rect);
        let Some((surface, pane)) = shown else {
            self.handoff.copy_mode = None;
            self.handoff.selection = None;
            self.handoff.long = None;
            return true;
        };
        self.show_marked(surface, pane);
        true
    }

    /// Draws what is marked as the selection.
    fn show_marked(&mut self, surface: &PaneSurfaceFrame, pane: &PaneSurfacePane) {
        self.handoff.selection = None;
        let before = self.handoff.long.take();
        let Some(mode) = &mut self.handoff.copy_mode else {
            return;
        };
        let Some((ends, mark)) = mode.ends() else {
            return;
        };
        let mut long = Long::marked(pane, mark, ends, before);
        if long.see(surface).is_none() {
            // A cell of it is another one now.
            mode.mark = None;
            return;
        }
        if let Some(mut part) = long.part(surface, viewport_top(pane)) {
            part.dragging = false;
            self.terminal.shape = match mark {
                Mark::Block => Shape::Block(part.anchor),
                Mark::Cells | Mark::Lines => Shape::Cells,
            };
            self.handoff.selection = Some(part);
        }
        self.handoff.long = Some(long);
    }

    /// A key of a hardware keyboard while copy mode is on. False when it is
    /// off, and for Command chords, which stay the app's.
    pub(crate) fn copy_mode_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        if self.handoff.copy_mode.is_none() || keystroke.modifiers.platform {
            return false;
        }
        self.actions.consumed.insert(keystroke.key.clone());
        cx.stop_propagation();
        window.prevent_default();
        let modifiers = keystroke.modifiers;
        if !modifiers.alt
            && !modifiers.function
            && let Some(key) = Key::read(&keystroke.key, modifiers.shift, modifiers.control)
            && (!event.is_held || key.repeats())
        {
            self.copy_mode_step(key, cx);
        }
        true
    }

    /// Text that came without a key of its own, read as keys.
    pub(crate) fn copy_mode_text(&mut self, text: &str, cx: &mut Context<Self>) {
        for key in text.chars().take(MAX_WAITING).filter_map(Key::typed) {
            self.copy_mode_step(key, cx);
        }
    }

    fn copy_mode_step(&mut self, key: Key, cx: &mut Context<Self>) {
        self.refresh_terminal_input();
        self.sync_handoff();
        let Some(mode) = &mut self.handoff.copy_mode else {
            return;
        };
        // The ways out wait for no scroll, which may never come.
        if key == Key::Leave {
            self.leave_copy_mode();
            return cx.notify();
        }
        if mode.waiting.len() < MAX_WAITING {
            mode.waiting.push_back(key);
        }
        self.advance_copy_mode(cx);
        cx.notify();
    }

    fn advance_copy_mode(&mut self, cx: &mut Context<Self>) {
        let surface = self.terminal.live.surface.clone();
        let shown = surface.as_ref().zip(self.handoff.copy_mode.as_ref());
        let Some((surface, pane)) =
            shown.and_then(|(surface, mode)| Some((surface, pane_of(surface, &mode.pane)?)))
        else {
            return;
        };
        let screen = screen(surface, pane, self.scrolls_history(pane));
        let Some(mode) = &mut self.handoff.copy_mode else {
            return;
        };
        let done = mode.advance(&screen);
        let offset = mode.wants_offset(&screen, false);
        self.show_marked(surface, pane);
        match done {
            Some(Key::Copy) => {
                if self.handoff.selection.is_some() && self.copy_selection_with(false, cx) {
                    self.leave_copy_mode();
                }
                return;
            }
            Some(_) => return self.leave_copy_mode(),
            None => {}
        }
        let (Some(offset), Some(mode)) = (offset, &mut self.handoff.copy_mode) else {
            return;
        };
        let from = pane.scroll.map_or(0, |scroll| scroll.offset_from_bottom);
        let recent = |(sent, at): (u64, Instant)| sent == from && at.elapsed() < ARRIVES;
        if !mode.sent.is_some_and(recent) {
            let past = mode.sent.is_some_and(|(sent, _)| sent != from);
            let offset = mode.wants_offset(&screen, past).unwrap_or(offset);
            mode.sent = Some((from, Instant::now()));
            mode.scrolled = true;
            self.scroll_history(&pane.pane_id, offset);
        }
        self.tick_copy_mode(cx);
    }

    /// Goes on with the keys that wait once the pane has scrolled.
    fn tick_copy_mode(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = &mut self.handoff.copy_mode else {
            return;
        };
        if std::mem::replace(&mut mode.ticking, true) {
            return;
        }
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(TICK).await;
            let _ = weak.update(cx, |this, cx| {
                if let Some(mode) = &mut this.handoff.copy_mode {
                    mode.ticking = false;
                }
                this.sync_handoff();
                this.advance_copy_mode(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Back to typing, with the pane scrolled to where it was.
    fn leave_copy_mode(&mut self) {
        if let Some(mode) = self.handoff.copy_mode.take()
            && let Some(offset) = mode.entry.filter(|_| mode.scrolled)
        {
            self.scroll_history(&mode.pane, offset);
        }
        self.end_selection();
    }
}

#[cfg(test)]
#[path = "copy_mode_tests.rs"]
mod tests;
