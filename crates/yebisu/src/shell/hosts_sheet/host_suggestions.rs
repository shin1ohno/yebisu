//! Add host: what the Herdr and the tailnet of a connected host know
//! (`hosts/suggestions.rs`), as a second part of a look (`suggest.rs`). An
//! address becomes a row like any other source's. A machine that only the
//! host's Herdr can reach opens a terminal through that host.
use crate::{
    app::Smoke,
    core::{Command, running_only, tab_program::TabProgram},
    hosts::suggestions::{self, Reach, Source, Suggestion},
    shell::{
        HerdrKind,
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
use yebisu_parity::machines::{self, Address, Candidate, SshTarget};

const ROW_HEIGHT: f32 = 56.;

/// A connected host, and the Herdr 2 session it is connected to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Asker {
    host: String,
    session: Option<String>,
    generation: u64,
}

/// A machine that opens through the host that knows it.
#[derive(Clone, Debug)]
pub(super) struct Through {
    asker: Asker,
    machine: String,
    online: Option<bool>,
}

/// Runs the script on the host, in a test's place of SSH.
#[cfg(test)]
pub(super) type Runner =
    Arc<dyn Fn(&str, &str, &Arc<AtomicBool>) -> crate::Result<Vec<u8>> + Send + Sync>;

/// What a connected host answered.
#[derive(Debug, Default)]
pub(super) struct Known {
    /// Whether its Herdr 2 runs, when it is connected to one.
    pub(super) running: bool,
    pub(super) answered: bool,
    /// The addresses its Herdr dials; their names are the person's own.
    pub(super) herdr: Vec<Candidate>,
    pub(super) tailnet: Vec<Candidate>,
    /// Host, name and state of each address that came with one.
    pub(super) online: Vec<(String, String, bool)>,
    pub(super) through: Vec<Through>,
}

/// One host's result in a few words.
pub(super) fn result_line(host: &str, running: bool, machines: usize) -> String {
    let count = match machines {
        0 => "no machines".to_owned(),
        1 => "1 machine".to_owned(),
        count => format!("{count} machines"),
    };
    match (running, machines) {
        (true, _) => format!("{host}: {count}"),
        (false, 0) => format!("{host}: Herdr 2 is not running"),
        (false, _) => format!("{host}: Herdr 2 is not running, {count}"),
    }
}

#[cfg(target_os = "ios")]
fn run(host: &str, script: &str, stop: &AtomicBool) -> crate::Result<Vec<u8>> {
    let timeout = crate::core::remote_env::with_shell(std::time::Duration::from_secs(8));
    let stopped = || stop.load(Ordering::Acquire);
    crate::core::remote::run_ssh_command(host, script, timeout, suggestions::OUTPUT_LIMIT, stopped)
        .map(|(_, output)| output)
        .map_err(|error| crate::Error::Ssh(error.to_string()))
}

#[cfg(not(target_os = "ios"))]
fn run(host: &str, _: &str, stop: &AtomicBool) -> crate::Result<Vec<u8>> {
    let stopped = stop.load(Ordering::Acquire);
    Err(crate::Error::Ssh(format!("no SSH here: {host}, {stopped}")))
}

/// Asks the host for its Herdr's machines and its tailnet. Blocks.
pub(super) fn ask(
    asker: &Asker,
    saved: &[String],
    stop: &Arc<AtomicBool>,
    #[cfg(test)] runner: Option<&Runner>,
) -> Known {
    // `hc` may start a server that stopped under its connection: a host that
    // takes only a running one is checked first, and else asked for its
    // tailnet alone (herdr-app#2076).
    let mut session = asker.session.as_deref();
    let mut known = Known {
        running: true,
        ..Known::default()
    };
    // A Cancel while its files were read: this check would dial it again.
    if stop.load(Ordering::Acquire) {
        return known;
    }
    match session.map_or(Ok(()), |name| running_only::admit(&asker.host, name)) {
        Ok(()) => {}
        Err(crate::Error::SpaceNotRunning { .. }) => {
            session = None;
            known.running = false;
        }
        Err(_) => return known,
    }
    if stop.load(Ordering::Acquire) {
        return known;
    }
    let output = suggestions::script(session).and_then(|script| {
        #[cfg(test)]
        if let Some(runner) = runner {
            return runner(&asker.host, &script, stop);
        }
        run(&asker.host, &script, stop)
    });
    if let Ok(output) = output {
        known.answered = true;
        for found in suggestions::parse(&output, saved) {
            known.take(asker, found);
        }
    }
    known
}

impl Known {
    fn take(&mut self, asker: &Asker, found: Suggestion) {
        let (source, list) = match found.source {
            Source::Herdr => (machines::Source::Herdr, &mut self.herdr),
            Source::Tailscale => (machines::Source::Tailscale, &mut self.tailnet),
        };
        match found.reach {
            // Only what the Host field takes becomes a row.
            Reach::Ssh(target) => {
                let Ok(address) = Address::parse(&target) else {
                    return;
                };
                if let Some(online) = found.online {
                    let host = address.host().to_owned();
                    self.online.push((host, found.name.clone(), online));
                }
                list.push(Candidate {
                    seen_on: SshTarget::parse(&asker.host).ok(),
                    ..Candidate::new(source, &found.name, address)
                });
            }
            Reach::Through(machine) => self.through.push(Through {
                asker: asker.clone(),
                machine,
                online: found.online,
            }),
        }
    }
}

pub(super) fn state(online: Option<bool>) -> &'static str {
    match online {
        Some(true) => " · online",
        Some(false) => " · offline",
        None => "",
    }
}

impl Smoke {
    /// `host` with its connection, a Herdr 2 one first; `None` when it is not
    /// connected.
    pub(super) fn connected_asker(&self, host: &str) -> Option<Asker> {
        let views = [HerdrKind::Herdr2, HerdrKind::Herdr1];
        let mut views = views
            .iter()
            .filter_map(|kind| self.terminal_for(host, *kind));
        let view = views.find(|view| view.live.connected)?;
        Some(Asker {
            host: host.to_owned(),
            session: view.core.as_ref().map(|core| core.name().to_owned()),
            generation: view.link.generation,
        })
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
            self.shell.hosts_sheet.sources.forget_through(&asker.host);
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

    fn take_through(&mut self, index: usize, cx: &mut Context<Self>) {
        let row = self.shell.hosts_sheet.sources.through().nth(index).cloned();
        if let Some(row) = row.filter(|_| self.nearby_editable()) {
            self.open_on_machine(&row.asker, row.machine, cx);
        }
    }

    /// The rows of the machines that open through a host.
    pub(super) fn through_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let rows = self.shell.hosts_sheet.sources.through().enumerate();
        rows.map(|(index, row)| self.through_row(index, row, cx))
            .collect()
    }

    fn through_row(&self, index: usize, row: &Through, cx: &mut Context<Self>) -> AnyElement {
        let host = self.setup.host_name(&row.asker.host);
        let detail = format!("Open a terminal through {host}{}", state(row.online));
        div()
            .id(("host-suggestion", index))
            .debug_selector(move || format!("host-suggestion-{index}"))
            .role(Role::Button)
            .aria_label(format!("{}, {detail}", row.machine))
            .min_h(px(ROW_HEIGHT))
            .px(px(metric::INLINE_GAP))
            .flex()
            .flex_col()
            .justify_center()
            .text_color(rgb(color::TEXT))
            .child(div().truncate().child(row.machine.clone()))
            .child(
                div()
                    .truncate()
                    .text_points(text::SECONDARY)
                    .text_color(rgb(color::MUTED))
                    .child(detail),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.take_through(index, cx)))
            .into_any_element()
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "host_suggestions_tests.rs"]
mod tests;
