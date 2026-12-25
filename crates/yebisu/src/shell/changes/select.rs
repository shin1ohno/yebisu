//! Lines of a file's difference, chosen to be copied (issue 62).
//!
//! A finger chooses from a long press on, as a plain drag scrolls; a pointer
//! by a press and drag. Whole lines are chosen. The rows of a difference are
//! named by their index, so a selection holds the difference it was made in
//! and is none for any other: another file, another space or a newer answer
//! of the host ends it.
//!
//! What is copied is the code as the file has it, one line per row, without
//! the places and the app's own notes between them. Rows of one version of
//! the file (the new one: added and unchanged lines; or the old one: removed
//! and unchanged lines) are that version's code. A selection with both added
//! and removed lines is no version's: there each line keeps git's sign, so
//! that none is left out and old and new stay apart.
use super::diff::{Diff, Kind, Line};
use crate::{app::Smoke, shell::text_size};
use gpui::{ClipboardItem, Context, Pixels, Point, UniformListScrollHandle, px};
use std::{ops::RangeInclusive, sync::Arc};

/// A press that moved further is a drag.
const TAP: f32 = 4.;
/// A drag this near to the first or last row that shows scrolls the list.
const EDGE: f32 = 24.;

/// The press under way.
struct Press {
    diff: Arc<Diff>,
    row: usize,
    start: Point<Pixels>,
    now: Point<Pixels>,
    moved: bool,
}

struct Picked {
    diff: Arc<Diff>,
    anchor: usize,
    head: usize,
}

/// The rows a person chose, and the press that is choosing them.
#[derive(Default)]
pub(super) struct Selection {
    press: Option<Press>,
    picked: Option<Picked>,
}

/// What Copy gives, and what it says about it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Copied {
    pub(super) text: String,
    pub(super) lines: usize,
    /// Added and removed lines together: each has its sign.
    pub(super) signs: bool,
    /// A character is in it that the view only marks.
    pub(super) hidden: bool,
    /// A line is in it that the view cuts.
    pub(super) cut: bool,
}

fn is_code(line: &Line) -> bool {
    line.number.is_some()
}

impl Selection {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether a finger or a pointer is still choosing.
    pub(super) fn dragging(&self) -> bool {
        self.press.is_some()
    }

    /// The chosen rows of `diff`, places and notes between them included;
    /// `None` when no line of code is chosen.
    pub(super) fn rows(&self, diff: &Arc<Diff>) -> Option<RangeInclusive<usize>> {
        let picked = self.picked.as_ref()?;
        if !Arc::ptr_eq(&picked.diff, diff) {
            return None;
        }
        let rows = picked.anchor.min(picked.head)..=picked.anchor.max(picked.head);
        let lines = diff.lines.get(rows.clone())?;
        lines.iter().any(is_code).then_some(rows)
    }

    pub(super) fn copied(&self, diff: &Arc<Diff>) -> Option<Copied> {
        let rows = self.rows(diff)?;
        let lines: Vec<&Line> = diff
            .lines
            .get(rows)?
            .iter()
            .filter(|l| is_code(l))
            .collect();
        let has = |kind| lines.iter().any(|line| line.kind == kind);
        let mut copied = Copied {
            lines: lines.len(),
            signs: has(Kind::Added) && has(Kind::Removed),
            ..Copied::default()
        };
        for (at, line) in lines.iter().enumerate() {
            if at > 0 {
                copied.text.push('\n');
            }
            if copied.signs {
                copied.text.push_str(line.kind.mark());
            }
            match &line.source {
                Some(source) => {
                    copied.text.push_str(&source.text);
                    copied.hidden |= source.hidden;
                    copied.cut |= source.cut;
                }
                None => copied.text.push_str(&line.text),
            }
        }
        Some(copied)
    }

    /// Whether anything is held for another difference than `diff`.
    fn is_stale(&self, diff: Option<&Arc<Diff>>) -> bool {
        let press = self.press.as_ref().map(|press| &press.diff);
        let picked = self.picked.as_ref().map(|picked| &picked.diff);
        let mut held = press.into_iter().chain(picked);
        held.any(|held| diff.is_none_or(|diff| !Arc::ptr_eq(held, diff)))
    }
}

/// How the rows of a list lie in its view.
pub(super) struct Rows<'a> {
    scroll: &'a UniformListScrollHandle,
    count: usize,
    height: Pixels,
}

impl<'a> Rows<'a> {
    pub(super) fn new(scroll: &'a UniformListScrollHandle, diff: &Diff) -> Self {
        Self {
            scroll,
            count: diff.lines.len(),
            height: text_size::line(super::view::LINE_HEIGHT),
        }
    }

    /// The row at `y`, also where there is none: before 0 or after the last.
    fn index(&self, y: Pixels) -> f32 {
        let list = &self.scroll.0.borrow().base_handle;
        ((y - list.bounds().top() - list.offset().y) / self.height).floor()
    }

    /// The row at `at`.
    fn at(&self, at: Point<Pixels>) -> Option<usize> {
        let index = self.index(at.y);
        (index >= 0. && index < self.count as f32).then_some(index as usize)
    }

    /// The row that shows nearest to `at`.
    fn nearest(&self, at: Point<Pixels>) -> usize {
        let bounds = self.scroll.0.borrow().base_handle.bounds();
        // The lower edge itself is the row after the last one that shows.
        let y = at.y.min(bounds.bottom() - px(1.)).max(bounds.top());
        // A negative number becomes 0.
        (self.index(y) as usize).min(self.count.saturating_sub(1))
    }

    /// Where `rows` are in the view: from its top edge, and its height.
    pub(super) fn span(&self, rows: &RangeInclusive<usize>) -> (Pixels, Pixels, Pixels) {
        let list = &self.scroll.0.borrow().base_handle;
        let y = |row: usize| self.height * row as f32 + list.offset().y;
        (
            y(*rows.start()),
            y(rows.end() + 1),
            list.bounds().size.height,
        )
    }

    /// Scrolls by up to three rows toward `at` when it is at or past an edge.
    fn follow(&self, at: Point<Pixels>) -> bool {
        let list = self.scroll.0.borrow().base_handle.clone();
        let bounds = list.bounds();
        let (up, down) = (
            bounds.top() + px(EDGE) - at.y,
            at.y - (bounds.bottom() - px(EDGE)),
        );
        let past = up.max(down);
        if past <= px(0.) {
            return false;
        }
        let step = self.height * (past / px(EDGE)).ceil().min(3.);
        let offset = list.offset();
        let y = if up > down {
            offset.y + step
        } else {
            offset.y - step
        };
        let y = y.max(-list.max_offset().y).min(px(0.));
        list.set_offset(Point { y, ..offset });
        y != offset.y
    }
}

impl Smoke {
    /// The difference on the screen and how its rows lie.
    fn changes_rows<R>(
        &mut self,
        act: impl FnOnce(&mut Selection, &Arc<Diff>, Rows) -> R,
    ) -> Option<R> {
        let state = &mut self.shell.changes;
        let (diff, scroll) = state
            .shown()
            .and_then(|kept| Some((kept.diff.clone()?, kept.diff_scroll.clone())))?;
        let rows = Rows::new(&scroll, &diff);
        Some(act(&mut state.lines, &diff, rows))
    }

    /// A press on the rows ends the selection; one of a held finger (`holds`)
    /// chooses the line under it at once. Whether there is one.
    pub(super) fn changes_press(
        &mut self,
        at: Point<Pixels>,
        holds: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        cx.notify();
        let pressed = self.changes_rows(|lines, diff, rows| {
            lines.clear();
            let row = rows.at(at)?;
            lines.press = Some(Press {
                diff: diff.clone(),
                row,
                start: at,
                now: at,
                moved: false,
            });
            lines.picked = holds.then(|| Picked {
                diff: diff.clone(),
                anchor: row,
                head: row,
            });
            Some(())
        });
        pressed.flatten().is_some()
    }

    /// The press went to `at`: the lines from where it began up to there.
    pub(super) fn changes_drag(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let changed = self.changes_rows(|lines, diff, rows| {
            if lines.is_stale(Some(diff)) {
                lines.clear();
                return true;
            }
            let Some(press) = &mut lines.press else {
                return false;
            };
            press.now = at;
            let by = at - press.start;
            press.moved |= by.x.abs() > px(TAP) || by.y.abs() > px(TAP);
            if !press.moved {
                return false;
            }
            let head = rows.nearest(at);
            let before = lines.picked.as_ref().map(|picked| picked.head);
            lines.picked = Some(Picked {
                diff: diff.clone(),
                anchor: press.row,
                head,
            });
            before != Some(head)
        });
        if changed == Some(true) {
            cx.notify();
        }
    }

    /// The finger or the button went up; what it chose stays.
    pub(super) fn changes_release(&mut self, cx: &mut Context<Self>) {
        if self.shell.changes.lines.press.take().is_some() {
            cx.notify();
        }
    }

    /// Cancel, Escape, or a touch that was taken away.
    pub(super) fn changes_deselect(&mut self, cx: &mut Context<Self>) {
        self.shell.changes.lines.clear();
        cx.notify();
    }

    /// Every poll: a drag held at an edge goes on through the list, and a
    /// selection in what is no longer shown is let go.
    pub(super) fn poll_changes_selection(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.shell.changes;
        let stale = {
            let diff = state.shown().and_then(|kept| kept.diff.as_ref());
            state.lines.is_stale(diff)
        };
        if stale {
            state.lines.clear();
            cx.notify();
        }
        let press = state.lines.press.as_ref();
        let Some(at) = press.filter(|press| press.moved).map(|press| press.now) else {
            return;
        };
        if self.changes_rows(|_, _, rows| rows.follow(at)) == Some(true) {
            cx.notify();
        }
        // Also after a wheel moved the rows under a pointer that rests.
        self.changes_drag(at, cx);
    }

    /// What Copy would give now.
    pub(super) fn changes_copied(&self) -> Option<Copied> {
        let state = &self.shell.changes;
        state.lines.copied(state.shown()?.diff.as_ref()?)
    }

    /// Copy and Command-C. The selection ends, which shows that it is done.
    pub(super) fn copy_changes(&mut self, cx: &mut Context<Self>) {
        if let Some(copied) = self.changes_copied() {
            cx.write_to_clipboard(ClipboardItem::new_string(copied.text));
            crate::qa_ax::count("changes_copy");
            self.changes_deselect(cx);
        }
    }
}
