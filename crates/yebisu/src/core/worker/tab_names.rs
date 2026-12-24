//! A tab outside the shared document: how it starts and what it is called.
use crate::core::{
    folder, running,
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

/// What a tab outside the document is called: the terminal's own name, the
/// program running in it now, its title, or the program it began with.
pub(in crate::core) fn label(info: &ListedTerminal) -> String {
    let began = info.argv.first().map(|arg| running::base(arg));
    let now = info.foreground.as_ref().map(|now| {
        let name = Some(now.name.as_str()).filter(|name| !name.is_empty());
        let name = name.or_else(|| now.argv.first().map(String::as_str));
        running::base(name.unwrap_or_default())
    });
    [info.name.as_deref(), now, info.title.as_deref(), began]
        .into_iter()
        .flatten()
        .map(crate::shell::herdr2_frame::session::one_line)
        .find(|text| !text.is_empty())
        .unwrap_or_else(|| "Shell".to_owned())
}
