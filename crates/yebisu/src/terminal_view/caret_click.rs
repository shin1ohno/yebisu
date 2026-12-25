//! Option + click moves the program's caret to the clicked cell, as iTerm2
//! and Ghostty do (#465): the arrow keys a person would press, Left or Right
//! past each character. Up and Down go to another row only in a full-screen
//! program: in a shell they would bring an old command to the line. There
//! only the rows of one wrapped line count, and Left and Right walk through
//! them. An Option + drag still selects.
use crate::{
    app::Smoke,
    handoff::{Stamp, cells::continuations},
    live::Live,
    terminal_input::GeneratedInput,
    terminal_links::{SOFT_WRAP, UNMARKED},
};
use gpui::{
    Context, KeyDownEvent, Keystroke, Modifiers, MouseDownEvent, MouseUpEvent, Pixels, Point,
};
use sheprd_client::protocol::{CellData, FrameData, PaneSurfaceFrame, SurfaceRect};

/// More presses than this is no caret move in a line being edited. They wait
/// together (`TerminalInput::queue_run`), so this bounds that queue too.
const MAX_PRESSES: usize = 200;

/// The frame the program with the keys draws, and its cells there.
fn focused(surface: &PaneSurfaceFrame) -> Option<(&FrameData, SurfaceRect)> {
    let whole = |frame: &FrameData| SurfaceRect {
        x: 0,
        y: 0,
        width: frame.width,
        height: frame.height,
    };
    if let Some(popup) = &surface.popup {
        return Some((&popup.frame, whole(&popup.frame)));
    }
    let frame = &surface.frame;
    let cursor = frame.cursor.as_ref()?;
    let holds = |rect: SurfaceRect| crate::terminal::in_rect(rect, cursor.x, cursor.y);
    if surface.panes.is_empty() {
        return Some((frame, whole(frame)));
    }
    surface
        .panes
        .iter()
        .find(|pane| pane.focused && holds(pane.inner_rect))
        .map(|pane| (frame, pane.inner_rect))
}

/// Whether the program with the keys is known to draw the whole screen. A
/// popup does not say, and on Herdr 2 only the app's own reader knows
/// (`Live::alternate_screen`).
fn full_screen(live: &Live) -> bool {
    live.surface.as_ref().is_some_and(|surface| {
        let mut panes = surface.panes.iter();
        surface.popup.is_none()
            && (live.alternate_screen
                || panes.any(|pane| pane.focused && pane.alternate_screen_active))
    })
}

/// The Left or Right from the cell `from` to `to` of one line, whose cells
/// that hold no character of their own are `silent`.
fn along(silent: &[bool], from: usize, to: usize) -> (&'static str, usize) {
    let characters =
        |cells: std::ops::Range<usize>| cells.filter(|at| silent.get(*at) == Some(&false)).count();
    if to < from {
        ("left", characters(to..from))
    } else {
        ("right", characters(from..to))
    }
}

/// The column behind the last character of `cells`.
fn text_end(cells: &[&CellData], silent: &[bool]) -> usize {
    let blank = |at: &usize| matches!(cells[*at].symbol.as_str(), "" | " ");
    let last = (0..cells.len()).rev().find(|at| !silent[*at] && !blank(at));
    last.map_or(0, |last| {
        let mut after = last + 1..cells.len();
        after.find(|next| !silent[*next]).unwrap_or(cells.len())
    })
}

/// The arrows along one line that the terminal wrapped over the rows of the
/// cursor and of `to`. Only a Herdr 2 frame marks such rows; on Herdr 1 a row
/// that looks wrapped may be another line, so nothing is sent there.
fn along_wrapped(
    frame: &FrameData,
    rect: SurfaceRect,
    cursor: (u16, u16),
    to: (u16, u16),
) -> Option<(&'static str, usize)> {
    let width = usize::from(rect.width);
    let top = cursor.1.min(to.1);
    let mut cells: Vec<&CellData> = Vec::new();
    let mut silent = Vec::new();
    for row in top..=cursor.1.max(to.1) {
        let start = usize::from(row) * usize::from(frame.width) + usize::from(rect.x);
        let next = frame.cells.get(start..start + width)?;
        if next.first()?.modifier & UNMARKED != 0 {
            return None;
        }
        let tail = continuations(next);
        if let Some(last) = cells.last() {
            if last.modifier & SOFT_WRAP == 0 {
                return None;
            }
            // The blank where a wide character did not fit is no space.
            if last.symbol == " "
                && tail.get(1) == Some(&true)
                && let Some(filler) = silent.last_mut()
            {
                *filler = true;
            }
        }
        cells.extend(next);
        silent.extend(tail);
    }
    let place = |(x, y): (u16, u16)| usize::from(y - top) * width + usize::from(x - rect.x);
    let from = place(cursor);
    let mut target = place(to).min(text_end(&cells, &silent).max(from));
    while target > 0 && silent.get(target).copied().unwrap_or(false) {
        target -= 1;
    }
    Some(along(&silent, from, target))
}

/// The arrows from the cursor to the cell `to`: a key and how often. None
/// when the cursor is hidden, as a program that draws its own does, or `to`
/// is in another pane, or in a row that only a `full_screen` program lets
/// the caret go to.
fn arrows(
    surface: &PaneSurfaceFrame,
    to: (u16, u16),
    full_screen: bool,
) -> Option<[(&'static str, usize); 2]> {
    let (frame, rect) = focused(surface)?;
    let cursor = frame.cursor.as_ref().filter(|cursor| cursor.visible)?;
    if !crate::terminal::in_rect(rect, to.0, to.1)
        || !crate::terminal::in_rect(rect, cursor.x, cursor.y)
    {
        return None;
    }
    if cursor.y != to.1 && !full_screen {
        let run = along_wrapped(frame, rect, (cursor.x, cursor.y), to)?;
        return (run.1 <= MAX_PRESSES).then_some([("up", 0), run]);
    }
    let row = usize::from(to.1) * usize::from(frame.width);
    let cells = frame
        .cells
        .get(row + usize::from(rect.x)..row + usize::from(rect.x) + usize::from(rect.width))?;
    let tail = continuations(cells);
    // Past a line's text there is nothing to stand on but its end.
    let text_end = text_end(&cells.iter().collect::<Vec<_>>(), &tail);
    let column = usize::from(cursor.x - rect.x);
    // Up and Down leave the caret no further than the end of a shorter row;
    // one Left too many there goes on to the row before.
    let (from, end) = if cursor.y == to.1 {
        (column, text_end.max(column))
    } else {
        (column.min(text_end), text_end)
    };
    let mut target = usize::from(to.0 - rect.x).min(end);
    // The second cell of a wide character is the character.
    while target > 0 && tail.get(target).copied().unwrap_or(false) {
        target -= 1;
    }
    let vertical = if to.1 < cursor.y {
        ("up", usize::from(cursor.y - to.1))
    } else {
        ("down", usize::from(to.1 - cursor.y))
    };
    let horizontal = along(&tail, from, target);
    (vertical.1 + horizontal.1 <= MAX_PRESSES).then_some([vertical, horizontal])
}

/// The cell the last press landed on and the place it is in, if only Option
/// was held for it.
#[derive(Default)]
pub(crate) struct CaretPress(Option<((u16, u16), Stamp)>);

impl Smoke {
    fn caret_cell(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        let surface = self.terminal.live.surface.as_ref()?;
        self.terminal.geometry.cell_at(surface, position, None)
    }

    /// A left press on the terminal, after `selection_down`.
    pub(super) fn caret_press(&mut self, event: &MouseDownEvent) {
        let alone = event.modifiers == Modifiers::alt()
            && event.click_count == 1
            && !self.handoff.select_mode;
        let cell = alone.then(|| self.caret_cell(event.position)).flatten();
        self.terminal.caret_press = CaretPress(cell.zip(self.handoff.stamp.clone()));
    }

    /// The pointer moved: a press that left its cell is a drag, also when it
    /// comes back.
    pub(super) fn caret_moved(&mut self, position: Point<Pixels>) {
        let Some(pressed) = self.terminal.caret_press.0.as_ref().map(|(cell, _)| *cell) else {
            return;
        };
        if self.caret_cell(position) != Some(pressed) {
            self.terminal.caret_press = CaretPress::default();
        }
    }

    /// The left button went up on the terminal, after `selection_up`.
    pub(super) fn caret_click(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some((cell, stamp)) = self.terminal.caret_press.0.take() else {
            return;
        };
        // Another pane, host or start of Herdr since the press.
        self.sync_handoff();
        if self.handoff.stamp.as_ref() != Some(&stamp) {
            return;
        }
        // A press that moved to another cell selected something.
        let moved = |selection: &crate::handoff::Selection| selection.anchor != selection.end;
        if self.caret_cell(event.position) != Some(cell)
            || self.handoff.selection.as_ref().is_some_and(moved)
        {
            return;
        }
        let live = &self.terminal.live;
        let full_screen = full_screen(live);
        let surface = live.surface.as_ref();
        let Some(arrows) = surface.and_then(|surface| arrows(surface, cell, full_screen)) else {
            return;
        };
        self.handoff.selection = None;
        self.handoff.passive_highlight = false;
        self.refresh_terminal_input();
        let mut run = Vec::new();
        for (key, times) in arrows {
            let press = KeyDownEvent {
                keystroke: Keystroke {
                    key: key.into(),
                    ..Keystroke::default()
                },
                is_held: false,
                prefer_character_input: false,
            };
            for _ in 0..times {
                let report_all = self.terminal.input.report_all;
                run.extend(self.terminal.input.key_down(&press, report_all));
                run.extend(self.terminal.input.key_up(key));
            }
        }
        self.send_run(run);
        cx.notify();
    }

    /// All of `run` or none of it: a part of a move leaves the caret where
    /// nobody pointed.
    fn send_run(&mut self, run: Vec<GeneratedInput>) {
        if self.find.is_some()
            || self.find_handoff.paused
            || self.handoff.blocks_input()
            || self.handoff.preparing
        {
            return;
        }
        let sent = run.clone();
        if self.terminal.input.queue_run(run) {
            // As `send_terminal`: Up may have put an old command on the line.
            self.find_jump = None;
            self.deep_links.forget_waiting();
            for input in &sent {
                self.shell.resume_offer.sent(input);
            }
            self.flush_terminal();
        }
    }
}

#[cfg(test)]
#[path = "caret_click_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "caret_rows_tests.rs"]
mod rows_tests;
