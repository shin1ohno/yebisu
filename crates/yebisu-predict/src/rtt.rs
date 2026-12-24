//! How long answers take, learned from the answers themselves.

use std::time::Duration;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rtt {
    smooth: Option<Duration>,
    least: Option<Duration>,
}

impl Rtt {
    pub(crate) fn sample(&mut self, took: Duration) {
        self.smooth = Some(self.smooth.map_or(took, |smooth| (smooth * 7 + took) / 8));
        // The floor forgets slowly, so a route that got slower is noticed.
        self.least = Some(self.least.map_or(took, |least| {
            if took < least {
                took
            } else {
                least + (took - least) / 64
            }
        }));
    }

    pub(crate) fn least(&self) -> Duration {
        self.least.unwrap_or_default()
    }

    /// After this long without an answer, a key is taken as swallowed, but
    /// only when the server was heard since.
    pub(crate) fn overdue(&self) -> Duration {
        match self.smooth {
            Some(smooth) => smooth * 2 + Duration::from_millis(250),
            None => Duration::from_millis(1500),
        }
    }
}
