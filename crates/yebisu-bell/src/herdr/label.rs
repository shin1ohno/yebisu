//! One name per agent program, whatever a server or the program calls it.

/// What Herdr 1 calls the agents it knows, sorted.
const KNOWN: &[&str] = &[
    "agy",
    "amp",
    "claude",
    "cline",
    "codex",
    "copilot",
    "cursor",
    "devin",
    "droid",
    "gemini",
    "grok",
    "hermes",
    "kilo",
    "kimi",
    "kiro",
    "letta",
    "maki",
    "mastracode",
    "muse",
    "omp",
    "opencode",
    "pi",
    "qodercli",
    "qwen",
];

/// Names of the same programs elsewhere.
const ALIASES: &[(&str, &str)] = &[
    ("amp-local", "amp"),
    ("antigravity", "agy"),
    ("claude-code", "claude"),
    ("cursor-agent", "cursor"),
    ("devin-cli", "devin"),
    ("gemini-cli", "gemini"),
    ("ghcs", "copilot"),
    ("github-copilot", "copilot"),
    ("grok-build", "grok"),
    ("hermes-agent", "hermes"),
    ("kilo-code", "kilo"),
    ("kimi-code", "kimi"),
    ("kiro-cli", "kiro"),
    ("letta-code", "letta"),
    ("mastra-code", "mastracode"),
    ("open-code", "opencode"),
    ("opencode2", "opencode"),
    ("qoder", "qodercli"),
    ("qwen-code", "qwen"),
];

/// The agent a program name or path stands for.
pub(super) fn known(name: &str) -> Option<&'static str> {
    let name = name.trim().to_lowercase().replace(' ', "-");
    let name = name.rsplit('/').next().unwrap_or_default();
    let name = name.strip_suffix(".js").unwrap_or(name);
    let name = ALIASES
        .iter()
        .find(|(alias, _)| *alias == name)
        .map_or(name, |(_, label)| *label);
    KNOWN.iter().find(|label| **label == name).copied()
}

/// Programs whose arguments name the program that matters.
const INTERPRETERS: &[&str] = &[
    "bash", "bun", "dash", "deno", "fish", "ksh", "node", "nodejs", "python", "ruby", "sh", "zsh",
];
const SHELLS: &[&str] = &[
    "bash", "dash", "fish", "ksh", "nu", "pwsh", "sh", "tcsh", "zsh",
];
/// Options of interpreters that are followed by a value.
const VALUED: &[&str] = &[
    "--experimental-loader",
    "--import",
    "--loader",
    "--require",
    "-W",
    "-X",
    "-o",
    "-r",
];

/// The agent a command line runs: `claude`, `node /x/codex.js`, `sh -l pi`.
/// Other arguments say nothing: `ssh claude` and `vim codex` run no agent.
pub(super) fn of_command(name: &str, argv: &[String]) -> Option<&'static str> {
    let program = argv.first().map_or("", String::as_str);
    if let Some(agent) = known(name).or_else(|| known(program)) {
        return Some(agent);
    }
    let interprets = [name, program]
        .iter()
        .any(|name| INTERPRETERS.contains(&plain(name)));
    known(script(argv).filter(|_| interprets)?)
}

/// What an interpreter runs: the first argument that is no option.
fn script(argv: &[String]) -> Option<&str> {
    let mut arguments = argv.iter().skip(1).map(String::as_str);
    while let Some(argument) = arguments.next() {
        match argument {
            "--" => return arguments.next(),
            valued if VALUED.contains(&valued) => drop(arguments.next()),
            option if option.starts_with('-') => {}
            file => return Some(file),
        }
    }
    None
}

/// Whether a command line is a shell at its prompt, which runs what is typed.
/// herdr-core decides it in the same way.
pub(super) fn waits_for_commands(name: &str, argv: &[String]) -> bool {
    let program = argv.first().map_or("", String::as_str);
    let shell = [name, program]
        .iter()
        .find(|name| !name.is_empty())
        .is_some_and(|name| SHELLS.contains(&plain(name)));
    let has_work = |argument: &String| match argument.strip_prefix("--") {
        Some(long) => {
            let long = long.split('=').next();
            matches!(long, Some("command" | "commands"))
        }
        None if argument.starts_with('-') => argument.contains('c'),
        None => !argument.starts_with('+'),
    };
    shell && !argv.iter().skip(1).any(has_work)
}

/// A program without its folder, the dash of a login shell and its version:
/// `python` for `/usr/bin/python3.12`.
fn plain(program: &str) -> &str {
    let name = program.rsplit('/').next().unwrap_or_default();
    name.trim_start_matches('-')
        .trim_end_matches(|character: char| character.is_ascii_digit() || character == '.')
}

#[cfg(test)]
#[path = "label_tests.rs"]
mod tests;
