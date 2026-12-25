//! What a screen teaches about the editor when it shows none of the guesses.

use super::{
    Editor,
    habits::{Act, Habits},
    others::{others, trailing},
    read::{self, Sign},
    resolve::differing,
    view::{Mode, View},
};
use crate::grid::Grid;
use std::time::Duration;

impl Editor {
    /// An editor that was there before this connection may be in any mode,
    /// and not every one names it. What the keys did tells: the confirmed
    /// view in the one mode in which they lead to this screen, and how many
    /// of them do.
    pub(super) fn shown_mode(&self, grid: &Grid) -> Option<(View, usize)> {
        let base = self.base.as_ref()?;
        let habits = self.habits()?;
        let unknown = base.mode == Mode::Unknown && habits.kind.vi() && base.page.is_some();
        if !unknown || self.pending.is_empty() {
            return None;
        }
        let mut found = None;
        for mode in [Mode::Insert, Mode::Normal] {
            let start = View {
                mode,
                ..base.clone()
            };
            let views = self.trial(habits, &start, self.pending.len());
            let views: Vec<&View> = views.iter().collect();
            let shown = self.fit(habits, &start, &views, grid, None, 1);
            let changed = |count: usize| {
                let last = count.checked_sub(1).and_then(|last| views.get(last));
                last.and_then(|last| last.page.as_ref())
                    .zip(start.page.as_ref())
                    .is_some_and(|(now, was)| now.lines != was.lines)
            };
            if let Some((count, true)) = shown
                && changed(count)
            {
                if found.is_some() {
                    return None;
                }
                found = Some((start, count));
            }
        }
        found
    }

    /// Tries what other setups do. When the screen shows one of those, this
    /// editor is known to do it that way.
    pub(super) fn taught(
        &mut self,
        now: Duration,
        newest: usize,
        grid: &Grid,
        mode: Option<Mode>,
        sign: Option<Sign>,
    ) -> bool {
        let Some(habits) = self.habits() else {
            return false;
        };
        let Some(base) = self.base.as_ref() else {
            return false;
        };
        let mut starts = vec![habits.clone()];
        if let Some(sign) = trailing(grid).filter(|sign| habits.trail != Some(*sign)) {
            let mut start = habits.clone();
            start.trail = Some(sign);
            starts.push(start);
        }
        // The explanation that needs the fewest keys: with more of them many
        // a wrong one fits too.
        let mut found: Option<(usize, Habits, Act, View)> = None;
        'acts: for (index, sent) in self.pending.iter().take(newest).enumerate() {
            if !sent.view.clear() {
                break;
            }
            // A row that is too short tells more than a column.
            let past = |act: &&Act| matches!(act, Act::Past | Act::Rows | Act::Full);
            let acts = sent.acts.iter();
            for act in acts
                .clone()
                .filter(past)
                .chain(acts.filter(|act| !past(act)))
            {
                let tries = starts.iter().enumerate().flat_map(|(at, start)| {
                    let same = (at > 0).then(|| start.clone());
                    same.into_iter().chain(others(start, *act))
                });
                for other in tries {
                    // Lines that go on in another way are other lines.
                    let again = (other.wrap != habits.wrap)
                        .then(|| self.read_again(&other, base))
                        .flatten();
                    for base in again.iter().chain([base]) {
                        let views = self.trial(&other, base, newest);
                        let views: Vec<&View> = views.iter().collect();
                        let fit = self.fit(&other, base, &views, grid, mode, index + 1);
                        let Some((count, true)) = fit else {
                            continue;
                        };
                        if found.as_ref().is_none_or(|(least, ..)| count < *least) {
                            found = Some((count, other.clone(), *act, base.clone()));
                        }
                        if count == index + 1 {
                            break 'acts;
                        }
                    }
                }
            }
        }
        let Some((_, other, act, base)) = found else {
            return false;
        };
        self.base = Some(base);
        if let Some(habits) = self.habits_mut() {
            *habits = other;
            habits.learned(act);
            if let Act::Margin(rows) = act {
                habits.moved(rows, true);
            }
        }
        self.count_repair(newest);
        self.replay();
        if let Some((count, whole)) = self.shown(newest, grid, mode, 0) {
            self.confirm(now, true, count, whole, grid, sign);
        }
        true
    }

    /// The confirmed view as `habits` read its screen.
    fn read_again(&self, habits: &Habits, base: &View) -> Option<View> {
        let page = base.page.as_ref()?;
        let area = self.area?;
        let caret = self.earlier.caret?;
        area.contains(caret.x, caret.y).then_some(())?;
        let mut read = read::page(&self.earlier, &area, habits, area.top)?.page;
        read.top = page.top;
        let laid = self.laid(habits, &read)?;
        (differing(&laid, &self.earlier).is_empty()).then_some(())?;
        Some(View {
            page: Some(read),
            begun: None,
            ..base.clone()
        })
    }

    fn trial(&self, habits: &Habits, base: &View, count: usize) -> Vec<View> {
        let mut views: Vec<View> = Vec::with_capacity(count);
        for sent in self.pending.iter().take(count) {
            let before = views.last().unwrap_or(base);
            let (next, _) = self.step(habits, before, &sent.key);
            views.push(next);
        }
        views
    }
}
