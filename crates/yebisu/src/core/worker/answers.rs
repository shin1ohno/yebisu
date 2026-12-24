//! Which of the person's switches the next publication answers.
use crate::core::store::Workspace;

/// What a document command shows once a read has its change. Its intent is
/// written behind the worker's back.
pub(super) enum Shows {
    Tab(String),
    /// Any space but this one.
    NotSpace(String),
}

/// Commands carry a serial when the person may be moved by them
/// (`Session::request`); others have 0 and answer nothing.
#[derive(Default)]
pub(super) struct Answers {
    answered: u64,
    refused: u64,
    waits: Option<(u64, Shows)>,
    published: (u64, u64),
}

impl Answers {
    /// The command is done, unless `refuse` or `wait` say otherwise. A
    /// newer one ends the wait of an older.
    pub(super) fn take(&mut self, serial: u64) {
        if serial > 0 {
            self.answered = serial;
            self.waits = None;
        }
    }
    /// Nothing happened: there is no such terminal, or it was not allowed.
    pub(super) fn refuse(&mut self, serial: u64) {
        if serial > 0 {
            self.refused = serial;
            self.waits = None;
        }
    }
    pub(super) fn wait(&mut self, serial: u64, shows: Shows) {
        if serial > 0 {
            self.waits = Some((serial, shows));
        }
    }
    /// What the publication of `workspace` says: the last command answered
    /// and the last one refused.
    pub(super) fn of(&mut self, workspace: &Workspace) -> (u64, u64) {
        self.waits.take_if(|(_, shows)| match shows {
            Shows::Tab(id) => workspace
                .tabs
                .get(workspace.active)
                .is_some_and(|tab| tab.id == *id),
            Shows::NotSpace(id) => workspace.doc_view.space.as_ref() != Some(id),
        });
        let answered = match &self.waits {
            Some((serial, _)) => serial - 1,
            None => self.answered,
        };
        (answered, self.refused)
    }
    /// Whether that was not published yet.
    pub(super) fn news(&mut self, workspace: &Workspace) -> Option<(u64, u64)> {
        let now = self.of(workspace);
        (now != self.published).then(|| {
            self.published = now;
            now
        })
    }
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
