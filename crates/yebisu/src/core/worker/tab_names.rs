//! A tab outside the shared document: how it starts and what it is called.
use crate::core::{
    folder, seen,
    start::Start,
    store::{Saved, Tab},
};
use crate::host_env::Variables;
use sheprd_core_client::{CoreBackend, wire::Terminal as ListedTerminal};

/// A new terminal as `start` says, by default a shell in `folder`.
pub(super) fn spawn_tab(
    backend: &CoreBackend,
    folder: Option<&str>,
    start: &Start,
    env: &Variables,
) -> crate::Result<Tab> {
    new_tab(&folder::run(backend, &start.run(env, folder))?)
}

pub(super) fn new_tab(info: &ListedTerminal) -> crate::Result<Tab> {
    let id = sheprd_backend::TerminalId::new(info.address.clone())?;
    Ok(Tab {
        id: info.address.clone(),
        label: label(info),
        layout: Saved {
            ids: vec![id],
            ..Saved::default()
        },
    })
}

/// What a tab outside the document is called (`seen`).
pub(in crate::core) fn label(info: &ListedTerminal) -> String {
    seen::label(info)
}
