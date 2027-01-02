//! Herdr 1: a zoom that a person took away. The automatic Zoom would put it
//! back at the next frame, so a tab somebody unzoomed is left as it is until
//! there is something new to decide: another pane count or another column
//! width. The height is nothing new, because the software keyboard changes it
//! each time it comes and goes.
use super::{Phase, SinglePaneState, TabView};

/// What the last frame showed of one tab.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Seen {
    boot: String,
    panes: usize,
    zoomed: bool,
    /// The column width at which a person took the zoom away.
    unzoomed_at: Option<f32>,
}

impl SinglePaneState {
    /// Whether yebisu asked to end the zoom of this tab itself.
    pub(super) fn releases(&self, host: &str, tab: u64) -> bool {
        self.entry(host, tab)
            .is_some_and(|entry| matches!(entry.phase, Phase::Releasing | Phase::GaveRelease))
    }

    /// Folds a frame of a tab in. `ours`: what `releases` said before
    /// `observe`, which forgets a zoom that is gone.
    pub(super) fn watch_zoom(
        &mut self,
        (host, boot): (&str, &str),
        view: TabView,
        width: f32,
        ours: bool,
    ) {
        let key = (host.to_owned(), view.key);
        let same = self
            .seen
            .get(&key)
            .filter(|seen| seen.boot == boot && seen.panes == view.panes);
        let unzoomed_at = same
            .and_then(|seen| {
                let now = seen.zoomed && !view.zoomed && !ours;
                seen.unzoomed_at.or(now.then_some(width))
            })
            .filter(|at| (at - width).abs() < 0.5);
        let seen = Seen {
            boot: boot.to_owned(),
            panes: view.panes,
            zoomed: view.zoomed,
            unzoomed_at,
        };
        self.seen.insert(key, seen);
    }

    /// Whether the split on the screen is there because somebody wants it.
    pub(super) fn unzoomed(&self, host: &str, tab: u64) -> bool {
        self.seen
            .get(&(host.to_owned(), tab))
            .is_some_and(|seen| seen.unzoomed_at.is_some())
    }
}
