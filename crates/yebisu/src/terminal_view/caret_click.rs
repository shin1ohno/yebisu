//! Option + click moves the program's caret to the clicked cell, as iTerm2
//! and Ghostty do (#465): the arrow keys a person would press, Up or Down to
//! the row, then Left or Right past each character. An Option + drag still
//! selects.
use crate::{app::Smoke, handoff::cells::continuations};
use gpui::{
    Context, KeyDownEvent, Keystroke, Modifiers, MouseDownEvent, MouseUpEvent, Pixels, Point,
};
use sheprd_client::protocol::{FrameData, PaneSurfaceFrame, SurfaceRect};

/// More presses than this is no caret move in a line being edited, and must
/// not fill the input queue.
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

/// The arrows from the cursor to the cell `to`: a key and how often. None
/// when the cursor is hidden, as a program that draws its own does, or `to`
/// is in another pane.
fn arrows(surface: &PaneSurfaceFrame, to: (u16, u16)) -> Option<[(&'static str, usize); 2]> {
    let (frame, rect) = focused(surface)?;
    let cursor = frame.cursor.as_ref().filter(|cursor| cursor.visible)?;
    if !crate::terminal::in_rect(rect, to.0, to.1)
        || !crate::terminal::in_rect(rect, cursor.x, cursor.y)
    {
        return None;
    }
    let row = usize::from(to.1) * usize::from(frame.width);
    let cells = frame
        .cells
        .get(row + usize::from(rect.x)..row + usize::from(rect.x) + usize::from(rect.width))?;
    let tail = continuations(cells);
    let from = usize::from(cursor.x - rect.x);
    // Past a line's text there is nothing to stand on but its end.
    let text_end = (0..cells.len())
        .rev()
        .find(|at| !tail[*at] && !matches!(cells[*at].symbol.as_str(), "" | " "))
        .map_or(0, |at| {
            (at + 1..cells.len())
                .find(|next| !tail[*next])
                .unwrap_or(cells.len())
        });
    let end = if cursor.y == to.1 {
        text_end.max(from)
    } else {
        text_end
    };
    let mut target = usize::from(to.0 - rect.x).min(end);
    // The second cell of a wide character is the character.
    while target > 0 && tail.get(target).copied().unwrap_or(false) {
        target -= 1;
    }
    let characters =
        |cells: std::ops::Range<usize>| cells.filter(|at| tail.get(*at) == Some(&false)).count();
    let vertical = if to.1 < cursor.y {
        ("up", usize::from(cursor.y - to.1))
    } else {
        ("down", usize::from(to.1 - cursor.y))
    };
    let horizontal = if target < from {
        ("left", characters(target..from))
    } else {
        ("right", characters(from..target))
    };
    (vertical.1 + horizontal.1 <= MAX_PRESSES).then_some([vertical, horizontal])
}

/// The cell the last press landed on, if only Option was held for it.
#[derive(Default)]
pub(crate) struct CaretPress(Option<(u16, u16)>);

impl Smoke {
    fn caret_cell(&self, position: Point<Pixels>) -> Option<(u16, u16)> {
        let surface = self.terminal.live.surface.as_ref()?;
        self.terminal.geometry.cell_at(surface, position, None)
    }

    /// A left press on the terminal, before it means anything else.
    pub(super) fn caret_press(&mut self, event: &MouseDownEvent) {
        let alone = event.modifiers == Modifiers::alt()
            && event.click_count == 1
            && !self.handoff.select_mode;
        self.terminal.caret_press =
            CaretPress(alone.then(|| self.caret_cell(event.position)).flatten());
    }

    /// The left button went up on the terminal, after `selection_up`.
    pub(super) fn caret_click(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let Some(cell) = self.terminal.caret_press.0.take() else {
            return;
        };
        // A press that moved to another cell selected something.
        let moved = |selection: &crate::handoff::Selection| selection.anchor != selection.end;
        if self.caret_cell(event.position) != Some(cell)
            || self.handoff.selection.as_ref().is_some_and(moved)
        {
            return;
        }
        let Some(arrows) = self
            .terminal
            .live
            .surface
            .as_ref()
            .and_then(|surface| arrows(surface, cell))
        else {
            return;
        };
        self.handoff.selection = None;
        self.handoff.passive_highlight = false;
        self.refresh_terminal_input();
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
                if let Some(input) = self.terminal.input.key_down(&press, report_all) {
                    self.send_terminal(input);
                }
                if let Some(release) = self.terminal.input.key_up(key) {
                    self.send_terminal(release);
                }
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
#[path = "caret_click_tests.rs"]
mod tests;
