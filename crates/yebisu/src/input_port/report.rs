//! What Settings > About says of typing: how often something typed did not
//! arrive and why, and a record of the last calls to the core. Neither has
//! a character of what was typed.
use crate::{app::Smoke, input_target::refused};
use yebisu_input::Why;

/// How often each refusal was told since the app started.
#[derive(Default)]
pub(crate) struct Refused {
    counts: [u32; Why::ALL.len()],
    /// The reason of the run of refusals that goes on.
    run: Option<Why>,
}

impl Refused {
    /// Whether it begins a run. Only that goes to the log: a line for each
    /// key would keep the length and the rhythm of a password on disk.
    pub(crate) fn count(&mut self, why: Why) -> bool {
        for (count, one) in self.counts.iter_mut().zip(Why::ALL) {
            if one == why {
                *count = count.saturating_add(1);
            }
        }
        self.run.replace(why) != Some(why)
    }
    /// Something typed arrived.
    pub(crate) fn end_run(&mut self) {
        self.run = None;
    }
    /// One line for each reason that occurred.
    fn text(&self) -> String {
        let lines: Vec<String> = Why::ALL
            .into_iter()
            .zip(self.counts)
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
    /// The text to copy (docs/input-core.md, "What a device reports").
    pub(crate) record: String,
}

impl Smoke {
    pub(crate) fn typing_report(&self) -> Report {
        Report {
            refused: self.input_port.refused.text(),
            record: self.input_port.core.trace().record().to_string(),
        }
    }
}
