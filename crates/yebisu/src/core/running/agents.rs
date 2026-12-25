//! The agent in a listed terminal, as the lists show it: what its program
//! reported, corrected by what runs there now, and the name a person gave
//! the terminal.
//!
//! Several agents send no status (OSC 7501), or none before their first
//! turn. The same list names the program in the foreground, so a known agent
//! has a row with an unknown state; a shell and any other program have none.
use super::{base, command, shell_is_back};
use crate::shell::{
    herdr2_frame::{CoreStatus, session::one_line},
    sidebar::agent_icon::AgentIcon,
};
use sheprd_core_client::wire::{Status, StatusState, Terminal, TerminalState};
use std::collections::BTreeMap;

/// The label a Herdr client names a terminal with.
const NAME_LABEL: &str = "herdr.name";

/// Which reports of one core's terminals nobody stands behind any more. A
/// core keeps the last report of an agent that quit, so after the shell was
/// back the next program would look like that agent.
#[derive(Clone, Debug, Default)]
pub(crate) struct Reports(BTreeMap<String, Report>);

#[derive(Clone, Debug)]
enum Report {
    /// What sent it still runs.
    Held,
    /// Its agent quit and left this.
    Left(Status),
}

impl Reports {
    /// Takes the reports that were left behind out of `terminals`, one list.
    pub(crate) fn clean(&mut self, terminals: &mut [Terminal]) {
        let before = std::mem::take(&mut self.0);
        for terminal in terminals {
            let Some(status) = &terminal.status else {
                continue;
            };
            let back = shell_is_back(terminal);
            let left = match before.get(&terminal.address) {
                Some(Report::Held) => back,
                Some(Report::Left(left)) => left == status && !runs_again(terminal, status),
                None => false,
            };
            let report = if left {
                terminal.status.take().map(Report::Left)
            } else {
                // A report at the prompt may be of an agent that only starts.
                (!back).then_some(Report::Held)
            };
            if let Some(report) = report {
                self.0.insert(terminal.address.clone(), report);
            }
        }
    }
}

/// Whether the agent that sent `status` is what runs in `terminal`.
fn runs_again(terminal: &Terminal, status: &Status) -> bool {
    let icon = |app: &str| AgentIcon::from_app(Some(app));
    known(terminal).is_some_and(|app| icon(&app) == icon(&status.app))
}

/// The status of `terminal` for the lists.
///
/// - An ended terminal, and one whose shell is back at its prompt, has no
///   agent whatever was reported last.
/// - A known agent that reported nothing has an unknown state.
/// - The name a person gave the terminal stands for the agent's own title.
pub(crate) fn seen(terminal: &Terminal) -> CoreStatus {
    let mut entry = CoreStatus::from(terminal);
    if terminal.state == TerminalState::Finished || shell_is_back(terminal) {
        entry.status = None;
        return entry;
    }
    if entry.status.is_none() {
        entry.status = known(terminal).map(|app| Status {
            app,
            kind: None,
            msg: String::new(),
            progress: None,
            state: StatusState::Other,
            title: String::new(),
        });
    }
    if let (Some(status), Some(name)) = (&mut entry.status, given_name(terminal)) {
        status.title = name;
    }
    entry
}

/// The `herdr.name` label, else the name the terminal was started with.
pub(crate) fn given_name(terminal: &Terminal) -> Option<String> {
    [
        terminal.labels.get(NAME_LABEL).map(String::as_str),
        terminal.name.as_deref(),
    ]
    .into_iter()
    .flatten()
    .map(one_line)
    .find(|name| !name.is_empty())
}

/// The known agent in the live `terminal`, by its program or by its report,
/// and its command line.
pub(crate) fn running(terminal: &Terminal) -> Option<(AgentIcon, Vec<String>)> {
    if terminal.state == TerminalState::Finished || shell_is_back(terminal) {
        return None;
    }
    let reported = || Some(terminal.status.as_ref()?.app.clone());
    let app = known(terminal).or_else(reported)?;
    let agent = AgentIcon::from_app(Some(&app));
    AgentIcon::ALL_KNOWN
        .contains(&agent)
        .then(|| (agent, command(terminal)))
}

/// The arguments of the agent itself in `argv`, without those of the
/// interpreter that runs it; none when nothing names the agent.
pub(crate) fn arguments(argv: &[String]) -> &[String] {
    let names = |arg: &String| named(arg).or_else(|| package(arg)).is_some();
    let at = argv.iter().position(names);
    at.and_then(|at| argv.get(at + 1..)).unwrap_or_default()
}

/// The known agent that runs in `terminal` now, by the word it would report.
fn known(terminal: &Terminal) -> Option<String> {
    let process = terminal.foreground.as_ref().map(|fg| fg.name.as_str());
    of_command(&command(terminal)).or_else(|| named(process?))
}

/// An agent's name or its path, as Herdr reads one (`AgentIcon::of_program`).
fn named(program: &str) -> Option<String> {
    // Some agents write their arguments into their process title.
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program);
    let program = program.split_whitespace().next()?;
    let program = base(program);
    Some(match AgentIcon::of_program(program)? {
        AgentIcon::Letter(_) | AgentIcon::Generic => program.to_lowercase(),
        icon => icon.label().to_owned(),
    })
}

fn of_command(argv: &[String]) -> Option<String> {
    let (program, args) = argv.split_first()?;
    if let Some(agent) = named(program) {
        return Some(agent);
    }
    let name = base(program).to_lowercase();
    match name.as_str() {
        // Cursor's CLI is also installed as `agent`; its own files tell it
        // from another program of that name.
        "agent" => argv
            .iter()
            .any(|arg| arg.replace('\\', "/").contains("/cursor-agent/"))
            .then(|| AgentIcon::Cursor.label().to_owned()),
        "bun" | "deno" | "node" | "nodejs" => script(args, &["--import", "--require", "-r"]),
        _ if is_python(&name) => python(args),
        _ => None,
    }
}

fn is_python(name: &str) -> bool {
    name.strip_prefix("python")
        .is_some_and(|version| version.chars().all(|c| c.is_ascii_digit() || c == '.'))
}

/// The agent whose script an interpreter runs: the first argument that is
/// no option, where `values` are the options that take the next one.
fn script(args: &[String], values: &[&str]) -> Option<String> {
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if values.contains(&arg) {
            args.next();
        } else if !arg.starts_with('-') {
            return named(arg).or_else(|| package(arg));
        }
    }
    None
}

fn python(args: &[String]) -> Option<String> {
    let after = |option: &str| {
        let at = args.iter().position(|arg| arg == option)?;
        args.get(at + 1)
    };
    // Only what comes before the script is Python's own.
    let own = args.iter().take_while(|arg| arg.starts_with('-'));
    match own.last().map(String::as_str) {
        Some("-c") => {
            // A launcher: `from hermes_cli import main; main()`.
            let mut words = after("-c")?.split_whitespace();
            let import = matches!(words.next()?, "from" | "import");
            words.next().filter(|_| import).and_then(module)
        }
        Some("-m") => module(after("-m")?),
        _ => script(args, &["-W", "-X"]),
    }
}

/// A Python module of an agent: `hermes_cli.main` is `hermes`.
fn module(name: &str) -> Option<String> {
    let name = name.split(['.', ',', ';']).next()?;
    without_cli(&name.replace('_', "-"))
}

/// The npm package a script belongs to: `…/node_modules/@google/gemini-cli/…`.
fn package(script: &str) -> Option<String> {
    let script = script.replace('\\', "/");
    let (_, inside) = script.rsplit_once("node_modules/")?;
    let mut parts = inside.split('/');
    let name = parts.next()?;
    let name = if name.starts_with('@') {
        parts.next()?
    } else {
        name
    };
    without_cli(name)
}

fn without_cli(name: &str) -> Option<String> {
    named(name).or_else(|| named(name.strip_suffix("-cli")?))
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
