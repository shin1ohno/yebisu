//! Add host: machines the connected hosts know (`hosts/suggestions.rs`). A
//! host is asked only by the button that names it. A row fills the Host field,
//! as a Bonjour row does, or opens a terminal through the host that was asked.
use super::view::button;
use crate::{
    app::Smoke,
    core::{Command, running_only, tab_program::TabProgram},
    hosts::suggestions::{self, Reach, Source, Suggestion},
    shell::{
        HerdrKind,
        add_host::SheetMode,
        style::{color, metric, text},
        text_size::TextPoints as _,
    },
    terminal_view::TerminalView,
};
use gpui::{AnyElement, Context, Role, div, prelude::*, px, rgb};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use yebisu_parity::machines::{self, Address, SshTarget};

const NOTE: &str =
    "Reads Herdr's machine list and Tailscale's devices there. Nothing is added or trusted.";
/// Hosts asked with one tap.
const HOSTS: usize = 3;
const ROW_HEIGHT: f32 = 56.;

/// One connected host to ask, and the Herdr 2 session it is connected to.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asker {
    host: String,
    session: Option<String>,
    generation: u64,
}

#[derive(Clone, Debug)]
struct Row {
    asker: Asker,
    found: Suggestion,
}

#[cfg(test)]
pub(super) type Runner =
    dyn Fn(&str, &str, &Arc<AtomicBool>) -> crate::Result<Vec<u8>> + Send + Sync;

#[derive(Default)]
pub(super) struct Asked {
    /// The stop flag of the ask that runs.
    running: Option<Arc<AtomicBool>>,
    /// The answer: the rows, and one line per host with its result.
    answer: Option<(Vec<Row>, Vec<String>)>,
    /// Bumped with each sheet and each Cancel, so a late reply is dropped.
    epoch: u64,
    /// How long a test's answer is on its way.
    #[cfg(test)]
    pub(super) delay: std::time::Duration,
    #[cfg(test)]
    pub(super) runner: Option<Arc<Runner>>,
}

impl std::fmt::Debug for Asked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Asked")
            .field("running", &self.running)
            .field("answer", &self.answer)
            .finish_non_exhaustive()
    }
}

impl Asked {
    /// Ends the ask that runs, if any, and forgets its answer.
    pub(super) fn reset(&mut self) {
        if let Some(stop) = self.running.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.answer = None;
        self.epoch = self.epoch.wrapping_add(1);
    }
}

/// One host's result in a few words.
fn result_line(host: &str, running: bool, machines: Option<usize>) -> String {
    let count = match machines {
        None => return format!("{host}: no answer"),
        Some(0) => "no machines".to_owned(),
        Some(1) => "1 machine".to_owned(),
        Some(count) => format!("{count} machines"),
    };
    match (running, machines) {
        (true, _) => format!("{host}: {count}"),
        (false, Some(0)) => format!("{host}: Herdr 2 is not running"),
        (false, _) => format!("{host}: Herdr 2 is not running, {count}"),
    }
}

#[cfg(target_os = "ios")]
fn run(host: &str, script: &str, stop: &Arc<AtomicBool>) -> crate::Result<Vec<u8>> {
    let timeout = crate::core::remote_env::with_shell(std::time::Duration::from_secs(8));
    let stopped = || stop.load(Ordering::Relaxed);
    crate::core::remote::run_ssh_command(host, script, timeout, suggestions::OUTPUT_LIMIT, stopped)
        .map(|(_, output)| output)
        .map_err(|error| crate::Error::Ssh(error.to_string()))
}

#[cfg(not(target_os = "ios"))]
fn run(host: &str, _: &str, _: &Arc<AtomicBool>) -> crate::Result<Vec<u8>> {
    Err(crate::Error::Ssh(format!("no SSH here: {host}")))
}

impl Smoke {
    /// The connected hosts, the shown one first, each once.
    fn connected_askers(&self) -> Vec<Asker> {
        let shown = (&self.terminal.reconnect.target, &self.terminal);
        let mut askers: Vec<Asker> = Vec::new();
        let views = std::iter::once(shown)
            .chain(&self.board.hidden_core)
            .chain(&self.board.hidden);
        for (host, view) in views {
            if !view.live.connected || !self.setup.hosts.contains(host) {
                continue;
            }
            let session = view.core.as_ref().map(|core| core.name().to_owned());
            match askers.iter_mut().find(|asker| asker.host == *host) {
                Some(asker) if asker.session.is_none() && session.is_some() => {
                    asker.session = session;
                    asker.generation = view.link.generation;
                }
                Some(_) => {}
                None => askers.push(Asker {
                    host: host.clone(),
                    session,
                    generation: view.link.generation,
                }),
            }
        }
        askers.truncate(HOSTS);
        askers
    }

    fn ask_hosts(&mut self, cx: &mut Context<Self>) {
        let askers = self.connected_askers();
        let asked = &mut self.shell.hosts_sheet.suggestions;
        if asked.running.is_some() || askers.is_empty() {
            return;
        }
        let stop = Arc::new(AtomicBool::new(false));
        asked.running = Some(stop.clone());
        asked.answer = None;
        let epoch = asked.epoch;
        #[cfg(test)]
        let runner = asked.runner.clone();
        #[cfg(test)]
        let late = cx.background_executor().timer(asked.delay);
        let work = cx.background_executor().spawn(async move {
            // Whether the host's Herdr 2 runs, and what it printed.
            let ask = |asker: &Asker| -> (bool, crate::Result<Vec<u8>>) {
                // `hc` may start a server that stopped under its connection:
                // a host that takes only a running one is checked first, and
                // else asked for its tailnet alone (herdr-app#2076).
                let mut session = asker.session.as_deref();
                match session.map_or(Ok(()), |name| running_only::admit(&asker.host, name)) {
                    Ok(()) => {}
                    Err(crate::Error::SpaceNotRunning { .. }) => session = None,
                    Err(error) => return (true, Err(error)),
                }
                let running = session.is_some() || asker.session.is_none();
                let output = suggestions::script(session).and_then(|script| {
                    #[cfg(test)]
                    if let Some(runner) = &runner {
                        return runner(&asker.host, &script, &stop);
                    }
                    run(&asker.host, &script, &stop)
                });
                (running, output)
            };
            let answers = askers
                .into_iter()
                .take_while(|_| !stop.load(Ordering::Relaxed))
                .map(|asker| (ask(&asker), asker))
                .collect::<Vec<_>>();
            #[cfg(test)]
            late.await;
            answers
        });
        cx.spawn(async move |weak, cx| {
            let answers = work.await;
            let _ = weak.update(cx, |this, cx| {
                if this.shell.hosts_sheet.suggestions.epoch != epoch {
                    return;
                }
                let mut rows: Vec<Row> = Vec::new();
                let mut results = Vec::new();
                for ((running, answer), asker) in answers {
                    let found = answer
                        .ok()
                        .map(|output| suggestions::parse(&output, &this.setup.hosts));
                    let host = this.setup.host_name(&asker.host);
                    let count = found.as_ref().map(Vec::len);
                    results.push(result_line(host.display(), running, count));
                    for found in found.into_iter().flatten() {
                        // Two hosts of one tailnet list the same machines.
                        let known = matches!(found.reach, Reach::Ssh(_))
                            && rows.iter().any(|row| row.found.reach == found.reach);
                        if !known {
                            let asker = asker.clone();
                            rows.push(Row { asker, found });
                        }
                    }
                }
                let asked = &mut this.shell.hosts_sheet.suggestions;
                asked.running = None;
                asked.answer = Some((rows, results));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn take_suggestion(&mut self, index: usize, cx: &mut Context<Self>) {
        let answer = self.shell.hosts_sheet.suggestions.answer.as_ref();
        let Some(row) = answer.and_then(|(rows, _)| rows.get(index)).cloned() else {
            return;
        };
        match row.found.reach {
            Reach::Ssh(target) => {
                // Only what the Host field takes becomes a row (`parsed`).
                let Ok(address) = Address::parse(&target) else {
                    return;
                };
                let source = match row.found.source {
                    Source::Herdr => machines::Source::Herdr,
                    Source::Tailscale => machines::Source::Tailscale,
                };
                let machine = machines::Suggestion {
                    name: row.found.name,
                    address,
                    jumps: Vec::new(),
                    key_alias: None,
                    seen_on: SshTarget::parse(&row.asker.host).ok(),
                    sources: vec![source],
                };
                self.take_machine(&machine, cx);
            }
            Reach::Through(machine) => self.open_on_machine(&row.asker, machine, cx),
        }
    }

    /// A new terminal on `machine`, in the session that listed it.
    fn open_on_machine(&mut self, asker: &Asker, machine: String, cx: &mut Context<Self>) {
        let current = |view: &TerminalView| {
            view.live.connected
                && view.link.generation == asker.generation
                && view.core.as_ref().map(|core| core.name()) == asker.session.as_deref()
        };
        let listed = self
            .terminal_for(&asker.host, HerdrKind::Herdr2)
            .is_some_and(current);
        if !listed {
            self.shell.hosts_sheet.suggestions.answer = None;
            cx.notify();
            return;
        }
        self.hosts_close(cx);
        self.select_host_kind(&asker.host, HerdrKind::Herdr2);
        let program = TabProgram {
            argv: Vec::new(),
            on: Some(machine),
        };
        if let Err(error) = self.try_core_command(Command::RunTab(program)) {
            self.terminal.live.status = error.to_string();
        }
        cx.notify();
    }

    pub(super) fn suggestions_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.shell.hosts_sheet.add.as_ref()?.mode != SheetMode::Add {
            return None;
        }
        let askers = self.connected_askers();
        let asked = &self.shell.hosts_sheet.suggestions;
        if askers.is_empty() && asked.answer.is_none() {
            return None;
        }
        let names = askers
            .iter()
            .map(|asker| self.setup.host_name(&asker.host).display().to_owned())
            .collect::<Vec<_>>()
            .join(", ");
        let running = asked.running.is_some();
        let (label, note) = if running {
            ("Cancel".to_owned(), format!("Asking {names}\u{2026}"))
        } else {
            (format!("Ask {names} for machines"), NOTE.to_owned())
        };
        let enabled = running || (!askers.is_empty() && self.nearby_editable());
        let mut block = div()
            .flex()
            .flex_col()
            .gap(px(metric::INLINE_GAP))
            .child(
                button("host-suggestions-ask", label, enabled, false).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if running {
                            this.shell.hosts_sheet.suggestions.reset();
                            cx.notify();
                        } else if this.nearby_editable() {
                            this.ask_hosts(cx);
                        }
                    },
                )),
            )
            .child(div().text_color(rgb(color::MUTED)).child(note));
        if let Some((rows, results)) = &asked.answer {
            block = block.children(results.iter().enumerate().map(|(index, line)| {
                div()
                    .debug_selector(move || format!("host-suggestions-result-{index}"))
                    .text_color(rgb(color::MUTED))
                    .child(line.clone())
            }));
            let list = rows.iter().enumerate();
            block = block.children(list.map(|(index, row)| self.suggestion_row(index, row, cx)));
        }
        Some(block.into_any_element())
    }

    fn suggestion_row(&self, index: usize, row: &Row, cx: &mut Context<Self>) -> AnyElement {
        let found = &row.found;
        let host = self.setup.host_name(&row.asker.host);
        let source = match found.source {
            Source::Herdr => "Herdr",
            Source::Tailscale => "Tailscale",
        };
        let state = match found.online {
            Some(true) => " · online",
            Some(false) => " · offline",
            None => "",
        };
        let detail = match &found.reach {
            Reach::Ssh(address) => format!("{address} · {source}{state}"),
            Reach::Through(_) => format!("Open a terminal through {host}{state}"),
        };
        div()
            .id(("host-suggestion", index))
            .debug_selector(move || format!("host-suggestion-{index}"))
            .role(Role::Button)
            .aria_label(format!("{}, {detail}", found.name))
            .min_h(px(ROW_HEIGHT))
            .px(px(metric::INLINE_GAP))
            .flex()
            .flex_col()
            .justify_center()
            .child(div().truncate().child(found.name.clone()))
            .child(
                div()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(detail),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_suggestion(index, cx)))
            .into_any_element()
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "host_suggestions_tests.rs"]
mod tests;
