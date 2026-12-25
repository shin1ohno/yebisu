//! The find bar over a Herdr 2 terminal (issue 89). The core has no search:
//! the connection's worker reads the terminal's history (`core/find.rs`) and
//! this asks it, scrolls the terminal to the match and marks the rows drawn.
use super::{Search, adapter, rows::Matcher};
use crate::{
    app::Smoke,
    core::{
        Command,
        find::{Answers, Ask, Found},
    },
    terminal_view::TerminalView,
};
use gpui::Context;
use sheprd_backend::Size;
use sheprd_client::{
    protocol::{
        CellData, ClientMouseKind, ClientMousePosition, ClientPaneInputEvent, PaneSurfaceFrame,
        PaneSurfacePane,
    },
    scrollback::{CopySearchResult, TextPoint, TextRange},
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// The history travels before the first answer.
pub(crate) const PATIENCE: Duration = Duration::from_secs(12);
/// How long a turn sent may take to be drawn.
const ARRIVES: Duration = Duration::from_secs(1);
/// The reader's rows do not change under an answer, as Herdr 1's do.
const REVISION: u64 = 0;

/// A Herdr 2 find bar's side of the search.
#[derive(Default)]
pub(crate) struct CoreFind {
    /// The reader ends when this is dropped with the bar.
    answers: Arc<Answers>,
    asked: u64,
    /// Where the current match was when it was answered, in the pane's rows,
    /// and the text of its row.
    current: Option<(TextPoint, String)>,
    /// Where the last turn sent leads, until the pane is drawn there: a turn
    /// is relative, so the next one counts from there.
    heading: Option<(u64, Instant)>,
}

/// The rows of `pane`, history and screen.
fn all_rows(pane: &PaneSurfacePane) -> u64 {
    let height = u64::from(pane.inner_rect.height);
    height + pane.scroll.map_or(0, |s| s.max_offset_from_bottom)
}

/// `row` of a reader that searched `searched` rows, as a row of a pane with
/// `rows`: both end at the same line, and the longer one starts earlier.
fn shifted(row: u32, searched: u64, rows: u64) -> Option<u32> {
    let from_end = searched.checked_sub(u64::from(row))?;
    u32::try_from(rows.checked_sub(from_end)?).ok()
}

/// The wheel turn that shows `row` in the middle of `pane`, when it is
/// outside, and the offset from the bottom it leads to. `offset` is where the
/// pane is, or will be after the turns sent. A program that reads the wheel
/// would take it: none for it.
fn wheel_to(pane: &PaneSurfacePane, offset: u64, row: u32) -> Option<(ClientPaneInputEvent, u64)> {
    let scroll = pane.scroll.filter(|_| !pane.mouse_reporting)?;
    let (row, height) = (u64::from(row), u64::from(pane.inner_rect.height));
    let top = scroll.max_offset_from_bottom.saturating_sub(offset);
    if (top..top + height).contains(&row) {
        return None;
    }
    let middle = row.saturating_sub(height / 2);
    let next = scroll.max_offset_from_bottom.saturating_sub(middle);
    let kind = if next > offset {
        ClientMouseKind::ScrollUp
    } else {
        ClientMouseKind::ScrollDown
    };
    let lines = next.abs_diff(offset);
    let event = ClientPaneInputEvent::Mouse {
        kind,
        position: ClientMousePosition::Cell { column: 0, row: 0 },
        geometry: None,
        modifiers: 0,
        lines: u16::try_from(lines).unwrap_or(u16::MAX),
    };
    (lines > 0).then_some((event, next))
}

/// The answer as the bar keeps it: only the current match, by the pane's id.
fn result(pane: String, found: &Found) -> CopySearchResult {
    let current = found.current;
    CopySearchResult {
        pane_id: pane,
        content_revision: REVISION,
        matches: current.iter().map(|(_, range)| *range).collect(),
        total: current.map_or(0, |_| found.total),
        current: current.map(|_| 0),
        current_global: current.map(|(index, _)| index),
    }
}

/// The cells of row `row` of the ones drawn of `pane`.
fn cells_of<'a>(surface: &'a PaneSurfaceFrame, pane: &PaneSurfacePane, row: u16) -> &'a [CellData] {
    let rect = pane.inner_rect;
    let start = usize::from(rect.y + row) * usize::from(surface.frame.width);
    let start = start + usize::from(rect.x);
    let cells = &surface.frame.cells;
    cells
        .get(start..start + usize::from(rect.width))
        .unwrap_or_default()
}

/// The matches in the rows drawn of `pane`, in the pane's rows, with the
/// number of the current one.
pub(crate) fn drawn(
    surface: &PaneSurfaceFrame,
    pane: &PaneSurfacePane,
    search: &Search,
    core: &CoreFind,
) -> (Vec<TextRange>, Option<usize>) {
    let mut matcher = Matcher::new(&search.query);
    let top = crate::find_view::viewport_top(pane);
    for row in 0..pane.inner_rect.height {
        matcher.row(top + u32::from(row), cells_of(surface, pane, row));
    }
    let found = matcher.finish();
    // The reader can be some rows ahead of what is drawn, so the row's text
    // tells which match it is, and the place only between equal rows.
    let current = core.current.as_ref().and_then(|(at, line)| {
        let same = found.iter().enumerate().filter(|(_, range)| {
            range.start.col == at.col
                && u16::try_from(range.start.row - top)
                    .is_ok_and(|row| super::rows::text(cells_of(surface, pane, row)) == *line)
        });
        same.min_by_key(|(_, range)| range.start.row.abs_diff(at.row))
            .map(|(index, _)| index)
    });
    (found, current)
}

impl CoreFind {
    /// How far `pane` is from its bottom once the turns sent are drawn.
    fn offset(&mut self, pane: &PaneSurfacePane) -> u64 {
        let drawn = pane.scroll.map_or(0, |scroll| scroll.offset_from_bottom);
        self.heading = self
            .heading
            .filter(|(offset, sent)| *offset != drawn && sent.elapsed() < ARRIVES);
        self.heading.map_or(drawn, |(offset, _)| offset)
    }

    fn ask(
        &mut self,
        terminal: &TerminalView,
        pane: &PaneSurfacePane,
        search: &mut Search,
    ) -> bool {
        let rows = all_rows(pane);
        let shown = crate::find_view::viewport_top(pane) + u32::from(pane.inner_rect.height);
        let cursor = TextPoint { row: shown, col: 0 };
        let Some(params) = search.next(REVISION, cursor) else {
            return false;
        };
        let sent = Size::new(pane.inner_rect.width, pane.inner_rect.height)
            .ok()
            .zip(terminal.core.as_ref())
            .and_then(|(size, core)| {
                self.asked += 1;
                let id = format!("core-find-{}", self.asked);
                let ask = Ask {
                    id: id.clone(),
                    pane: params.pane_id.clone(),
                    query: params.query.clone(),
                    direction: params.direction,
                    previous: params.previous,
                    above_end: u32::try_from(rows.saturating_sub(u64::from(shown))).ok()?,
                    rows,
                    size,
                    answers: Arc::downgrade(&self.answers),
                };
                core.send(Command::Find(ask)).ok().map(|()| id)
            });
        match sent {
            Some(id) => search.sent(id, &params, Instant::now()),
            None => search.send_failed(),
        }
        true
    }
}

impl Smoke {
    /// `poll_find` for a Herdr 2 terminal: the same bar and the same states.
    pub(crate) fn poll_core_find(&mut self, cx: &mut Context<Self>) {
        let terminal = &self.terminal;
        let Some(bar) = self.find.as_mut() else {
            return;
        };
        let target = &terminal.reconnect.target;
        let scope = adapter::scope(&terminal.live, target, terminal.link.generation);
        let valid = crate::find_view::available(terminal)
            && Arc::ptr_eq(&bar.inbox, &terminal.link.inbox)
            && scope.as_ref() == Some(&bar.search.scope);
        let (true, Some(core)) = (valid, bar.core.as_mut()) else {
            self.retire_find(cx);
            self.terminal.needs_focus = true;
            cx.notify();
            return;
        };
        let id = &bar.search.scope.pane;
        let Some(pane) = crate::find_view::pane(&terminal.live, id).cloned() else {
            return;
        };
        if bar.search.expire(Instant::now()) {
            cx.notify();
        }
        let offset = core.offset(&pane);
        if let Some((id, answer)) = core.answers.take() {
            let scope = bar.search.scope.clone();
            let found = answer.as_ref().ok().cloned();
            let answer = answer.map(|found| result(scope.pane.clone(), &found));
            if bar.search.answer(&scope, &id, answer) {
                if let Some((found, (_, at))) =
                    found.and_then(|f| f.current.map(|current| (f, current)))
                {
                    let row = shifted(at.start.row, found.rows, all_rows(&pane));
                    core.current = row.map(|row| (TextPoint { row, ..at.start }, found.line));
                    let wheel = row.and_then(|row| wheel_to(&pane, offset, row));
                    let destination = crate::terminal_input::destination(
                        &terminal.live,
                        terminal.link.generation,
                    );
                    if let (Some((event, next)), Some(destination), Some(session)) =
                        (wheel, destination, &terminal.core)
                    {
                        core.heading = Some((next, Instant::now()));
                        if session
                            .send(Command::Wheel {
                                destination,
                                pane: scope.pane,
                                event,
                            })
                            .is_err()
                        {
                            bar.search.state = super::State::SendFailed;
                        }
                    }
                }
                cx.notify();
            }
        }
        if core.ask(terminal, &pane, &mut bar.search) {
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "core_find_tests.rs"]
pub(crate) mod tests;
