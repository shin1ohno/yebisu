use super::{of_command, waits_for_commands};

fn words(line: &str) -> Vec<String> {
    line.split(' ').map(str::to_owned).collect()
}

#[test]
fn an_agent_is_the_program_or_the_script_of_an_interpreter() {
    for (name, line, agent) in [
        ("claude", "claude --resume x", Some("claude")),
        ("node", "node /x/bin/codex.js -m high", Some("codex")),
        ("MainThread", "/usr/bin/node /x/codex", Some("codex")),
        (
            "python3",
            "python3.12 -W ignore /work/bin/claude",
            Some("claude"),
        ),
        ("sh", "sh -l pi", Some("pi")),
        ("", "/opt/claude", Some("claude")),
        ("bash", "bash -- /x/amp", Some("amp")),
        ("sh", "sh -c claude", Some("claude")),
        // The name of an agent is only mentioned.
        ("ssh", "ssh claude", None),
        ("vim", "vim codex", None),
        ("less", "less pi", None),
        ("node", "node server.js claude", None),
        ("python3", "python3 -m http.server claude", None),
        ("bash", "bash -c true claude", None),
        ("node", "node -r claude x.js", None),
        ("", "", None),
    ] {
        assert_eq!(of_command(name, &words(line)), agent, "{line}");
    }
}

#[test]
fn a_shell_at_its_prompt_is_told_from_one_that_runs_a_script() {
    for (name, line) in [
        ("sh", "/bin/sh -i"),
        ("zsh", "-zsh"),
        ("bash", "bash --login"),
        ("", "-zsh"),
        ("fish", "fish --no-config"),
    ] {
        assert!(waits_for_commands(name, &words(line)), "{line}");
    }
    for (name, line) in [
        ("claude", "/bin/sh /work/claude"),
        ("sh", "sh -c claude;true"),
        ("bash", "bash -lc x"),
        ("bash", "bash run.sh"),
        ("nu", "nu --commands=ls"),
        ("claude", "claude"),
        ("cat", "cat"),
    ] {
        assert!(!waits_for_commands(name, &words(line)), "{line}");
    }
}
