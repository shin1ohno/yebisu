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

/// The agent a command line runs: `claude`, `node /x/codex.js`, `sh -l pi`.
pub(super) fn of_command(name: &str, argv: &[String]) -> Option<&'static str> {
    known(name).or_else(|| argv.iter().take(3).find_map(|word| known(word)))
}
