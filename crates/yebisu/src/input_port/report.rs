//! What Settings > About says of typing: how often something typed did not
//! arrive and why, and a record of the last calls to the core. Neither has
//! a character of what was typed.
use crate::{app::Smoke, input_target::refused};
use yebisu_input::Why;

/// How often each refusal was told since the app started.
#[derive(Default)]
pub(crate) struct Refused([u32; Why::ALL.len()]);

impl Refused {
    pub(crate) fn count(&mut self, why: Why) {
        for (count, one) in self.0.iter_mut().zip(Why::ALL) {
            if one == why {
                *count = count.saturating_add(1);
            }
        }
    }
    /// One line for each reason that occurred.
    fn text(&self) -> String {
        let lines: Vec<String> = Why::ALL
            .into_iter()
            .zip(self.0)
            .filter(|(_, count)| *count > 0)
            .map(|(why, count)| format!("{count} x {}", refused::text(why)))
            .collect();
        if lines.is_empty() {
            "Everything typed since the app started was accepted.".into()
        } else {
            lines.join("\n")
        }
    }
}

pub(crate) struct Report {
    pub(crate) refused: String,
    /// The text to copy; `None` while nothing is recorded.
    pub(crate) record: Option<String>,
}

impl Smoke {
    pub(crate) fn typing_report(&self) -> Report {
        Report {
            refused: self.input_port.refused.text(),
            // `yebisu_input::Recorder` will have it.
            record: None,
        }
    }
}
