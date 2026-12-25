//! A tab outside the shared document: how it starts and what it is called.
use crate::core::{
    folder, running,
    store::{Saved, Tab},
    tab_program::TabProgram,
};
use sheprd_core_client::{
    CoreBackend,
    wire::{Run, Terminal as ListedTerminal},
};

/// A new terminal that runs `program`, by default a shell in `folder`.
pub(super) fn spawn_tab(
    backend: &CoreBackend,
    folder: Option<&str>,
    program: &TabProgram,
) -> crate::Result<Tab> {
    let run = Run {
        // A machine this core added has folders of its own.
        cwd: folder.filter(|_| program.on.is_none()),
        argv: &program.argv,
        on: program.on.as_deref(),
        keep: true,
        ..Run::default()
    };
    new_tab(&folder::run(backend, &run)?)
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
