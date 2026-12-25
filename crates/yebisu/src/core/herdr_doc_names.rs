//! Which folders of unnamed spaces the host is asked to name, and when. Each
//! question is one ssh command that runs git once per folder on the host, so
//! a folder is never asked about twice and never again on a timer.
use super::super::herdr_doc::View;
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

/// Names `folders` on a host, by folder; `None` when the host gave no answer.
/// The last argument says that the reader was stopped.
pub(super) type Namer =
    Box<dyn Fn(&str, &[String], &dyn Fn() -> bool) -> Option<BTreeMap<String, String>> + Send>;

/// The application's namer. `None` in host tests and in the Simulator QA
/// mode, which have no host to ask.
pub(super) fn host_namer() -> Option<Namer> {
    #[cfg(all(target_os = "ios", not(test)))]
    if !(cfg!(target_abi = "sim") && std::env::var_os("YEBISU_CORE_QA").is_some()) {
        return Some(Box::new(|host, folders, stopped| {
            crate::shell::herdr2_frame::names::ask(host, folders, stopped)
        }));
    }
    None
}

/// The folders one connection last asked about, and when.
#[derive(Default)]
pub(super) struct Asked(Option<(Vec<String>, Instant)>);

impl Asked {
    /// The folders to ask about now, noted as asked: each folder of the
    /// unnamed spaces once, when the set of them changed and `period` has
    /// passed since the last question. Whatever the host answered, the same
    /// set is not asked about again (issue 1561).
    pub(super) fn next(
        &mut self,
        view: &View,
        now: Instant,
        period: Duration,
    ) -> Option<Vec<String>> {
        let folders = unnamed(view);
        let settled = self.0.as_ref().is_some_and(|(asked, at)| {
            *asked == folders || now.saturating_duration_since(*at) < period
        });
        if folders.is_empty() || settled {
            return None;
        }
        self.0 = Some((folders.clone(), now));
        Some(folders)
    }

    /// Whether no folder of `view` still waits to be asked about.
    pub(super) fn settled(&self, view: &View) -> bool {
        let folders = unnamed(view);
        folders.is_empty() || self.0.as_ref().is_some_and(|(asked, _)| *asked == folders)
    }
}

/// The folders of the spaces without a name, each once.
fn unnamed(view: &View) -> Vec<String> {
    let mut folders = view
        .spaces
        .iter()
        .filter(|space| space.name.trim().is_empty() && !space.folder.is_empty())
        .map(|space| space.folder.clone())
        .collect::<Vec<_>>();
    folders.sort();
    folders.dedup();
    folders
}

#[cfg(test)]
#[path = "herdr_doc_names_tests.rs"]
mod tests;
