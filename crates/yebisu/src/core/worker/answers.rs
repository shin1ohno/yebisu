//! Which of the person's switches the next publication answers, and with
//! which terminal.
use crate::core::store::Workspace;
use std::sync::Arc;

/// The answers kept: a state the UI never saw may have held one.
const KEPT: usize = 16;

/// The last command that is over, and the terminal each of the last commands
/// led to. One without a terminal did not happen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Answered {
    pub answered: u64,
    pub led: Arc<Vec<(u64, String)>>,
}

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
    waits: Option<(u64, Shows)>,
    /// The answered command whose terminal is not noted yet.
    open: Option<u64>,
    led: Arc<Vec<(u64, String)>>,
    published: Answered,
}

fn shown(workspace: &Workspace) -> Option<&str> {
    let layout = &workspace.tabs.get(workspace.active)?.layout;
    layout.ids.get(layout.active).map(|id| id.as_str())
}

impl Answers {
    /// The command is done, unless `refuse` or `wait` say otherwise. A
    /// newer one ends the wait of an older.
    pub(super) fn take(&mut self, serial: u64, workspace: &Workspace) {
        if serial > 0 {
            self.note(workspace);
            self.answered = serial;
            self.waits = None;
            self.open = Some(serial);
        }
    }
    /// The last command is over: what `workspace` shows now is what it led to.
    fn note(&mut self, workspace: &Workspace) {
        if self.waits.is_some() {
            return;
        }
        let led = self.open.take().zip(shown(workspace).map(str::to_owned));
        if let Some(led) = led {
            let all = Arc::make_mut(&mut self.led);
            all.push(led);
            if all.len() > KEPT {
                all.remove(0);
            }
        }
    }
    /// Nothing happened: there is no such terminal, or it was not allowed.
    pub(super) fn refuse(&mut self, serial: u64) {
        if serial > 0 {
            self.waits = None;
            self.open = None;
        }
    }
    pub(super) fn wait(&mut self, serial: u64, shows: Shows) {
        if serial > 0 {
            self.waits = Some((serial, shows));
        }
    }
    /// What the publication of `workspace` says.
    pub(super) fn of(&mut self, workspace: &Workspace) -> Answered {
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
        self.note(workspace);
        Answered {
            answered,
            led: Arc::clone(&self.led),
        }
    }
    /// Whether that was not published yet.
    pub(super) fn news(&mut self, workspace: &Workspace) -> Option<Answered> {
        let now = self.of(workspace);
        (now != self.published).then(|| {
            self.published = now.clone();
            now
        })
    }
}

#[cfg(test)]
#[path = "answers_tests.rs"]
mod tests;
