//! What the + menu can start on a host: its agents (herdr-app #1791) and its
//! shells (#2000). A fixed script lists what is installed when the menu
//! opens; the answer is kept for the host. One shell can be the host's
//! default here: every new terminal of this iPad there starts it, a tab, a
//! split and a space alike (`host_shell.rs`).
use super::{herdr2_frame::session::one_line, host_script::Script};
use crate::{app::Smoke, host_shell};
use gpui::Context;
use serde_json::Value;
use std::{collections::BTreeMap, time::Duration};

const LIST: Script = Script {
    name: "The + menu",
    text: include_str!("host_programs/list.py"),
    limit: Duration::from_secs(10),
    failed: "The host did not list its programs",
};

/// The agents that come first, in the official app's order; the rest follow
/// by key.
const FIRST: [&str; 3] = ["claude", "codex", "copilot"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Agent {
    pub(crate) key: String,
    pub(crate) name: String,
    pub(crate) argv: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Programs {
    /// The person's own shell on the host.
    pub(crate) login: String,
    /// Each installed shell's path.
    pub(crate) shells: Vec<String>,
    pub(crate) agents: Vec<Agent>,
    /// The shell every new terminal starts; empty for the login shell.
    pub(crate) default: String,
}

#[derive(Debug, Default)]
pub(crate) struct HostPrograms {
    known: BTreeMap<String, Programs>,
    /// The host being asked.
    asking: Option<String>,
}

impl HostPrograms {
    pub(crate) fn of(&self, host: &str) -> Option<&Programs> {
        self.known.get(host)
    }
}

/// `keys` as the menu lists them: a variant such as `claude-personal` ranks
/// as what stands before its first `-`, after the plain key.
pub(crate) fn menu_order<T>(mut entries: Vec<T>, key: impl Fn(&T) -> &str) -> Vec<T> {
    let rank = |entry: &T| {
        let key = key(entry);
        let base = key.split('-').next().unwrap_or(key);
        let first = FIRST.iter().position(|known| *known == base);
        let first = first.unwrap_or(FIRST.len());
        (first, base.to_owned(), key.to_owned())
    };
    entries.sort_by_cached_key(rank);
    entries
}

/// `list.py`'s JSON; anything that makes no sense is left out.
fn read(text: &str) -> Option<Programs> {
    let value: Value = serde_json::from_str(text).ok()?;
    let word = |value: &Value| {
        let word = value.as_str()?;
        let plain = !word.is_empty() && !word.contains('\0');
        plain.then(|| word.to_owned())
    };
    let agents = value["agents"].as_array()?.iter().filter_map(|entry| {
        let argv = entry[2].as_array()?.iter().map(word);
        Some(Agent {
            key: word(&entry[0])?,
            name: Some(one_line(entry[1].as_str()?)).filter(|name| !name.is_empty())?,
            argv: argv
                .collect::<Option<Vec<_>>>()
                .filter(|argv| !argv.is_empty())?,
        })
    });
    let shells = value["shells"].as_array()?.iter().filter_map(word);
    Some(Programs {
        login: word(&value["login"]).unwrap_or_default(),
        shells: shells.filter(|path| path.starts_with('/')).collect(),
        agents: menu_order(agents.collect(), |agent| &agent.key),
        default: String::new(),
    })
}

/// A shell's name in the menu.
pub(crate) fn shell_name(path: &str) -> String {
    one_line(path.rsplit('/').next().unwrap_or(path))
}

impl Smoke {
    /// Asks the connected host what it has, once, while the + menu is open.
    pub(crate) fn list_host_programs(&mut self, cx: &mut Context<Self>) {
        let host = self.terminal.reconnect.target.clone();
        let programs = &mut self.shell.host_programs;
        if programs.asking.is_some()
            || programs.known.contains_key(&host)
            || !self.terminal.live.connected
        {
            return;
        }
        programs.asking = Some(host.clone());
        self.on_host(&host.clone(), LIST, &[], cx, move |_, answer, cx| {
            let found = answer.ok().and_then(|fields| read(fields.first()?));
            // A host that does not say keeps the plain menu until the app
            // starts again; the menu asks nothing twice.
            let programs = found.unwrap_or_default();
            let name = host.clone();
            let kept = cx
                .background_executor()
                .spawn(async move { host_shell::of(&name) });
            cx.spawn(async move |weak, cx| {
                let default = kept.await;
                let _ = weak.update(cx, |this, cx| {
                    this.shell.host_programs.asking = None;
                    let programs = Programs {
                        default: default.unwrap_or_default(),
                        ..programs
                    };
                    this.shell.host_programs.known.insert(host, programs);
                    cx.notify();
                });
            })
            .detach();
        });
    }

    /// Every new terminal of this host starts `path` from now on; the login
    /// shell is the host's own choice again.
    pub(crate) fn set_default_shell(&mut self, path: &str, cx: &mut Context<Self>) {
        let host = self.terminal.reconnect.target.clone();
        let Some(programs) = self.shell.host_programs.known.get_mut(&host) else {
            return;
        };
        let chosen = if path == programs.login { "" } else { path };
        let before = std::mem::replace(&mut programs.default, chosen.to_owned());
        let (name, chosen) = (host.clone(), chosen.to_owned());
        let saved = cx
            .background_executor()
            .spawn(async move { host_shell::choose(&name, &chosen) });
        cx.spawn(async move |weak, cx| {
            if let Err(error) = saved.await {
                let _ = weak.update(cx, |this, cx| {
                    if let Some(programs) = this.shell.host_programs.known.get_mut(&host) {
                        programs.default = before;
                    }
                    this.terminal.live.status = error.to_string();
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }
}

/// What a host is sent, for `remote_sh_tests.rs`.
#[cfg(test)]
pub(crate) fn script() -> String {
    LIST.command(&[])
}

#[cfg(test)]
#[path = "host_programs_tests.rs"]
mod tests;
