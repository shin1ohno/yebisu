//! How long answers take, learned from the answers themselves.

use std::time::Duration;

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Rtt {
    smooth: Option<Duration>,
    least: Option<Duration>,
    /// The least of these samples and of those before them, some at a time.
    lately: Option<Duration>,
    before: Option<Duration>,
    samples: u8,
}

/// Samples between two looks at what is quick now.
const SPAN: u8 = 32;

impl Rtt {
    pub(crate) fn sample(&mut self, took: Duration) {
        if self.samples == SPAN {
            (self.before, self.lately, self.samples) = (self.lately, None, 0);
        }
        self.samples += 1;
        self.lately = Some(self.lately.map_or(took, |least| least.min(took)));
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

    /// The quickest of the last answers: a stall does not raise it.
    pub(crate) fn quickest(&self) -> Duration {
        [self.lately, self.before]
            .into_iter()
            .flatten()
            .min()
            .unwrap_or_default()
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
