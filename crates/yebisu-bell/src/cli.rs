//! The commands of `yebisu-bell` (docs/bell.md, "Operating it"). They end with
//! 0 when what was asked for is so, with 1 when it is not, and with 2 when the
//! command line makes no sense.
//!
//! What needs the running program goes over [`crate::control`]; what only reads
//! or writes files is done here.

mod args;
mod link;
mod local;
mod pair;
mod print;
mod remote;

pub use args::{Change, Command, HELP, Hooks, Line, Moment, parse};

use crate::{
    Error, Result, config::Config, control::Request, control::client::Client, paths,
    paths::StateDir, serve, serve::Status,
};
use serde::Serialize;
use std::{
    ffi::OsString,
    io::{self, Write as _},
    process::ExitCode,
    time::Duration,
};
use tokio::signal::unix::{SignalKind, signal};

const NOT_RUNNING: Error =
    Error::Unsupported("yebisu-bell is not running here; start it with `yebisu-bell serve`");
/// Threads of the running program. It waits nearly all the time.
const THREADS: usize = 4;
/// For blocking work that is still under way at the end, such as a hanging disk.
const LINGER: Duration = Duration::from_millis(500);

/// Runs one command line, without the program's own name.
pub fn main(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    let line = match parse(arguments) {
        Ok(line) => line,
        Err(wrong) => {
            complain(&format!("{wrong}; see `yebisu-bell --help`"));
            return ExitCode::from(2);
        }
    };
    match run(line) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            complain(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

/// One line to stderr. A closed stderr is nobody to complain to.
fn complain(what: &str) {
    let _ = writeln!(io::stderr(), "yebisu-bell: {what}");
}

/// Where a command prints, and in which form.
struct Out {
    json: bool,
}

impl Out {
    /// Prints `value` as one line when JSON was asked for, and says whether.
    fn json(&self, value: &impl Serialize) -> Result<bool> {
        if self.json {
            let mut line =
                serde_json::to_string(value).map_err(|_| yebisu_bell_core::Error::Json)?;
            line.push('\n');
            self.text(&line)?;
        }
        Ok(self.json)
    }

    fn text(&self, text: &str) -> Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())
            .and_then(|()| out.flush())
            .map_err(|_| Error::Stopped("the output"))
    }
}

/// Whether the answer to the command is a good one.
fn run(line: Line) -> Result<bool> {
    let out = Out { json: line.json };
    match line.command {
        Command::Help => out.text(HELP)?,
        Command::Version => out.text(concat!("yebisu-bell ", env!("CARGO_PKG_VERSION"), "\n"))?,
        command => {
            let state = StateDir::of_this_user()?;
            return within(&state, command, &out);
        }
    }
    Ok(true)
}

fn within(state: &StateDir, command: Command, out: &Out) -> Result<bool> {
    match command {
        Command::Help | Command::Version => Ok(true),
        Command::Serve => serve(state.clone()).map(|()| true),
        Command::Service(change) => local::service(state, change, out),
        Command::Hooks(what) => local::hooks(state, what, out),
        Command::Report { since } => local::report(state, since, out),
        Command::Pair { address } => pair::run(state, address, out).map(|()| true),
        Command::Devices => remote::devices(state, out),
        Command::Revoke { device } => remote::revoke(state, &device, out),
        Command::ApnsCheck => remote::apns_check(state, out),
        Command::AskTest => remote::ask_test(state, out),
        Command::Status => remote::status(state, out),
        Command::LinkNew => link::new(state, out),
        Command::Links => link::list(state, out),
        Command::Unlink { host } => link::unlink(state, host.as_deref(), out),
        Command::Join { code } => link::join(state, &code, out),
        Command::Accept { device } => link::accept(state, &device, out),
    }
}

fn control(state: &StateDir, request: &Request) -> Result<Option<Client>> {
    Client::send(state, request)
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(THREADS)
        .enable_all()
        .build()
        .map_err(|_| Error::Unsupported("the system gave no threads"))
}

fn serve(state: StateDir) -> Result<()> {
    let runtime = runtime()?;
    let result = runtime.block_on(async {
        let mut signals = Vec::new();
        for kind in [
            SignalKind::terminate(),
            SignalKind::interrupt(),
            SignalKind::hangup(),
        ] {
            let failed = paths::failed("listen for signals for", state.path());
            signals.push(signal(kind).map_err(failed)?);
        }
        let [terminate, interrupt, hangup] = signals.as_mut_slice() else {
            return Err(Error::Stopped("the signals"));
        };
        let stop = async {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
                _ = hangup.recv() => {}
            }
        };
        serve::run(state, stop, started).await
    });
    runtime.shutdown_timeout(LINGER);
    result
}

fn started(status: &Status) {
    // Whoever closed the output does not want to know.
    let _ = Out { json: false }.text(&print::started(status));
}

/// The settings, for commands that work without the running program.
fn config(state: &StateDir) -> Result<Config> {
    Config::load(state)
}

#[cfg(test)]
mod tests;
