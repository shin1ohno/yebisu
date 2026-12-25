//! Whether a Herdr 2 terminal runs something Close Space would interrupt
//! (#231, owner decision 2026-11-26): a program or an agent asks first; a
//! shell alone closes at once.
//!
//! A terminal runs something when it reported a status of its own (an
//! agent's OSC 7501) or when its foreground process group's leader (else
//! the program it was started with) is not a shell. The shells are the
//! official app's (`herdr-app/defaults/programs.json` `shells`), and a name
//! is read as its `base` does (`herdr-app/src/programs.rs`): the last path
//! part, without a login shell's leading `-` or a Windows `.exe`.
use sheprd_core_client::wire::{Foreground, Terminal, TerminalState};

pub(crate) mod agents;

// keep-sorted start
const SHELLS: [&str; 15] = [
    "bash",
    "cmd",
    "csh",
    "dash",
    "elvish",
    "fish",
    "ion",
    "ksh",
    "nu",
    "powershell",
    "pwsh",
    "sh",
    "tcsh",
    "xonsh",
    "zsh",
];
// keep-sorted end

/// A program name as the official app compares it.
pub(super) fn base(name: &str) -> &str {
    let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let name = name.trim_start_matches('-');
    match name.len().checked_sub(4) {
        Some(i) if name.is_char_boundary(i) && name[i..].eq_ignore_ascii_case(".exe") => &name[..i],
        _ => name,
    }
}

/// Whether `name` is one of the shells.
pub(crate) fn is_shell(name: &str) -> bool {
    SHELLS.contains(&base(name))
}

/// The name of a foreground program; `None` when the core names none.
pub(super) fn program_name(foreground: &Foreground) -> Option<&str> {
    let name = foreground.argv.first().unwrap_or(&foreground.name);
    Some(base(name)).filter(|name| !name.is_empty())
}

/// The options of a shell whose value is the next argument.
const SHELL_VALUES: [&str; 6] = ["+O", "+o", "--init-file", "--rcfile", "-O", "-o"];

/// Whether `arg` leaves the shell at its prompt: neither a script nor `-c`,
/// alone or among other letters, with the command to run.
fn is_plain_option(arg: &str) -> bool {
    match arg.strip_prefix("--") {
        Some(long) => long != "command" && !long.starts_with("command="),
        None => arg.starts_with('-') && !arg.contains('c'),
    }
}

/// Whether `argv` is a shell that waits at its prompt: it was given neither
/// a script nor a command to run.
fn waits(argv: &[String]) -> bool {
    let Some((shell, rest)) = argv.split_first() else {
        return false;
    };
    if !is_shell(shell) {
        return false;
    }
    let has = |names: &[&str]| {
        rest.iter()
            .any(|arg| names.iter().any(|name| arg.eq_ignore_ascii_case(name)))
    };
    match base(shell) {
        "cmd" => return !has(&["/c"]),
        "powershell" | "pwsh" => {
            let runs = ["-c", "-command", "-encodedcommand", "-f", "-file"];
            // PowerShell needs no option for a script: `pwsh agent.ps1`.
            let script = |arg: &String| arg.to_lowercase().ends_with(".ps1");
            return has(&["-noexit"]) || !(has(&runs) || rest.iter().any(script));
        }
        _ => {}
    }
    let mut args = rest.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        if SHELL_VALUES.contains(&arg) {
            args.next();
        } else if !is_plain_option(arg) {
            return false;
        }
    }
    true
}

/// `argv` without the login shell that the official app starts a program
/// in: `fish -lic 'command $argv[2..]; exec $argv[1] -li' fish <program>`,
/// and `zsh -lic '"$@"; exec "$0" -li' zsh <program>`.
fn unwrapped(argv: &[String]) -> &[String] {
    if let [shell, flags, script, again, program @ ..] = argv
        && !program.is_empty()
        && is_shell(shell)
        && is_shell(again)
        && flags.starts_with('-')
        && flags.ends_with('c')
        && (script.contains("exec $argv[1] ") || script.contains("exec \"$0\" "))
    {
        return program;
    }
    argv
}

/// The command line that runs in `terminal` now, without the official app's
/// login shell around it: the foreground's, else the one it was started
/// with. Empty when nothing names one.
pub(crate) fn command(terminal: &Terminal) -> Vec<String> {
    let own = || unwrapped(&terminal.argv).to_vec();
    let Some(foreground) = &terminal.foreground else {
        return own();
    };
    if foreground.argv.first().is_some_and(|name| !name.is_empty()) {
        return unwrapped(&foreground.argv).to_vec();
    }
    if foreground.name.is_empty() {
        return own();
    }
    vec![foreground.name.clone()]
}

/// The program `terminal` was started as, without a login shell around it.
pub(crate) fn started(terminal: &Terminal) -> Option<&str> {
    let program = unwrapped(&terminal.argv).first()?;
    program.rsplit('/').next()
}

/// Whether the shell in the foreground of `terminal` waits for a command. One
/// without its command line counts when it is the terminal's own process,
/// started as a shell alone.
pub(crate) fn at_prompt(terminal: &Terminal) -> bool {
    let Some(foreground) = &terminal.foreground else {
        return false;
    };
    if !foreground.argv.is_empty() {
        return waits(&foreground.argv);
    }
    is_shell(&foreground.name) && terminal.pid == Some(foreground.pid) && waits(&terminal.argv)
}

/// Whether the agent that `terminal` reported has quit: its shell is back.
/// A core that does not name the terminal's own process says too little.
pub(crate) fn shell_is_back(terminal: &Terminal) -> bool {
    terminal.pid.is_some() && at_prompt(terminal)
}

/// Whether the live `terminal` runs a program or an agent. An ended one
/// runs nothing; one that names no program runs its default shell. A status
/// left behind by an agent that quit runs nothing either.
pub(crate) fn runs_program(terminal: &Terminal) -> bool {
    if terminal.state != TerminalState::Live {
        return false;
    }
    if terminal.status.is_some() && !shell_is_back(terminal) {
        return true;
    }
    command(terminal)
        .first()
        .is_some_and(|name| !name.is_empty() && !is_shell(name))
}

/// Whether the process of `terminal` is a command or an agent, so
/// that its exit code is theirs. A shell leaves with the status of the last
/// command it ran, and so does the login shell that the official app runs an
/// agent in, once the agent has quit. The process can become another program
/// (`exec`): what it is now counts, not what it was started as.
pub(crate) fn own_command(terminal: &Terminal) -> bool {
    let argv = &terminal.argv;
    let foreground = terminal.foreground.as_ref();
    let itself = foreground.is_some_and(|now| Some(now.pid) == terminal.pid);
    if itself && at_prompt(terminal) {
        // `bash -lc 'claude; exec bash'`, once Claude has quit.
        return false;
    }
    if argv.is_empty() || waits(argv) {
        // `exec claude` typed into a shell.
        let now = command(terminal);
        return itself && !now.is_empty() && !waits(&now);
    }
    let bare = unwrapped(argv).len() == argv.len();
    bare || (terminal.foreground.is_some() && !at_prompt(terminal))
}

/// The addresses of the live terminals in `terminals` that run a program or
/// an agent: what Close Space asks about (#231, #249).
pub(crate) fn busy(terminals: &[Terminal]) -> Vec<String> {
    terminals
        .iter()
        .filter(|terminal| runs_program(terminal))
        .map(|terminal| terminal.address.clone())
        .collect()
}

#[cfg(test)]
#[path = "running_tests.rs"]
mod tests;
