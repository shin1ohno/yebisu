//! When a followed terminal's screen is read next. Neither server reports
//! output, so screens are read on a timer; typing raises [`Typed`] for the
//! terminal, and its readers read at once and again shortly after, so the echo
//! comes back without waiting out the timer.

use crate::source::AgentKey;
use std::{collections::VecDeque, time::Duration};
use tokio::{
    sync::broadcast::{self, error::RecvError},
    time::Instant,
};

/// How often a terminal's screen is read while a device follows it.
const SCREEN_INTERVAL: Duration = Duration::from_millis(300);
/// Reads after input reaches a terminal, from when it did: at once for a shell
/// echoing in place, then twice more for a program slower to redraw.
const ECHO_READS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(50),
    Duration::from_millis(150),
];
/// Typing signals held for a slow reader; one that falls behind reads as if
/// its terminal was typed into.
const TYPED_QUEUE: usize = 64;

/// The terminals devices type into, as they do.
#[derive(Debug)]
pub(super) struct Typed(broadcast::Sender<AgentKey>);

impl Default for Typed {
    fn default() -> Self {
        Self(broadcast::channel(TYPED_QUEUE).0)
    }
}

impl Typed {
    /// Input reached `key`.
    pub(super) fn typed(&self, key: &AgentKey) {
        // No reader is not a failure: nobody watches that terminal.
        let _ = self.0.send(key.clone());
    }

    /// The read timing for one reader of `key`.
    pub(super) fn pace(&self, key: &AgentKey) -> Pace {
        Pace {
            echoes: VecDeque::new(),
            key: key.clone(),
            typed: Some(self.0.subscribe()),
        }
    }
}

/// One reader's timing: every [`SCREEN_INTERVAL`], and the [`ECHO_READS`]
/// after its terminal is typed into.
pub(super) struct Pace {
    /// Reads due for an echo, earliest first.
    echoes: VecDeque<Instant>,
    key: AgentKey,
    /// `None` once the sender is gone, which leaves only the timer.
    typed: Option<broadcast::Receiver<AgentKey>>,
}

impl Pace {
    /// Waits until the screen is due to be read again.
    pub(super) async fn wait(&mut self) {
        let regular = Instant::now() + SCREEN_INTERVAL;
        loop {
            let due = self
                .echoes
                .front()
                .map_or(regular, |echo| regular.min(*echo));
            let typed = async {
                match &mut self.typed {
                    Some(typed) => typed.recv().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                () = tokio::time::sleep_until(due) => break,
                signal = typed => match signal {
                    Ok(key) if key == self.key => self.typed_now(),
                    Ok(_) => {}
                    Err(RecvError::Lagged(_)) => self.typed_now(),
                    Err(RecvError::Closed) => self.typed = None,
                },
            }
        }
        // This read covers every echo due by now.
        let now = Instant::now();
        while self.echoes.front().is_some_and(|echo| *echo <= now) {
            self.echoes.pop_front();
        }
    }

    fn typed_now(&mut self) {
        let now = Instant::now();
        self.echoes = ECHO_READS.iter().map(|delay| now + *delay).collect();
    }
}
