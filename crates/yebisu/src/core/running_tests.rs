//! `running`: which Herdr 2 terminals make Close Space ask first (#231).
use super::{is_shell, runs_program};
use serde_json::{Value, json};
use sheprd_core_client::wire::Terminal;

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn terminal(fields: Value) -> Result<Terminal, serde_json::Error> {
    let mut value = json!({"address": "t1", "state": "live"});
    if let (Some(base), Some(extra)) = (value.as_object_mut(), fields.as_object()) {
        for (key, field) in extra {
            base.insert(key.clone(), field.clone());
        }
    }
    serde_json::from_value(value)
}

#[test]
fn shells_are_named_as_the_official_app_reads_them() {
    for name in [
        "zsh",
        "-zsh",
        "/bin/bash",
        "fish",
        "pwsh.exe",
        "C:\\x\\cmd.EXE",
    ] {
        assert!(is_shell(name), "{name}");
    }
    for name in ["claude", "vim", "node", "zshx", "", "python3"] {
        assert!(!is_shell(name), "{name}");
    }
}

#[test]
fn a_shell_at_its_prompt_runs_nothing() -> Outcome {
    assert!(!runs_program(&terminal(json!({"argv": ["sh"]}))?));
    let idle = json!({"argv": ["/bin/zsh", "-l"],
        "foreground": {"pid": 7, "name": "zsh", "argv": ["-zsh"]}});
    assert!(!runs_program(&terminal(idle)?));
    // No program named at all: herdr-core started its default shell.
    assert!(!runs_program(&terminal(json!({}))?));
    Ok(())
}

#[test]
fn a_program_in_the_foreground_runs_something() -> Outcome {
    let vim =
        json!({"argv": ["zsh"], "foreground": {"pid": 9, "name": "vim", "argv": ["vim", "a.rs"]}});
    assert!(runs_program(&terminal(vim)?));
    // The foreground names no argv: its process name is read.
    let named = json!({"argv": ["zsh"], "foreground": {"pid": 9, "name": "top"}});
    assert!(runs_program(&terminal(named)?));
    // Started as the program itself, with no foreground reported.
    assert!(runs_program(&terminal(json!({"argv": ["claude"]}))?));
    Ok(())
}

#[test]
fn a_reported_status_runs_something_even_in_a_shell() -> Outcome {
    let agent = json!({"argv": ["sh"], "status": {"state": "idle", "app": "claude"}});
    assert!(runs_program(&terminal(agent)?));
    Ok(())
}

#[test]
fn an_ended_terminal_runs_nothing() -> Outcome {
    let ended = json!({"state": "finished", "reason": "exited", "argv": ["claude"],
        "status": {"state": "done"}});
    assert!(!runs_program(&terminal(ended)?));
    Ok(())
}

/// The official app starts a program from its + menu inside the person's
/// login shell; the shell's name is not the program's.
#[test]
fn issue_785_the_login_shell_around_an_agent_does_not_name_it() -> Outcome {
    use crate::shell::sidebar::agent_icon::AgentIcon;
    let fish = [
        "/opt/homebrew/bin/fish",
        "-lic",
        "command $argv[2..]; exec $argv[1] -li",
        "/opt/homebrew/bin/fish",
        "cursor-agent",
    ];
    let zsh = [
        "/bin/zsh",
        "-lic",
        "\"$@\"; exec \"$0\" -li",
        "/bin/zsh",
        "cursor-agent",
    ];
    for argv in [fish, zsh] {
        let agent = terminal(json!({"argv": argv}))?;
        assert_eq!(super::started(&agent), Some("cursor-agent"));
        assert!(runs_program(&agent), "{argv:?}");
        let seen = super::agents::seen(&agent).status.map(|status| status.app);
        let icon = AgentIcon::from_app(seen.as_deref());
        assert_eq!(icon, AgentIcon::Cursor);
        // The shell that the wrapper leaves behind runs nothing.
        let shell = json!({"argv": argv, "foreground":
            {"pid": 7, "name": "fish", "argv": [argv[0], "-li"]}});
        assert!(!runs_program(&terminal(shell)?));
    }
    let plain = terminal(json!({"argv": ["/bin/zsh", "-l"]}))?;
    assert_eq!(super::started(&plain), Some("zsh"));
    assert!(!runs_program(&plain));
    Ok(())
}

#[test]
fn a_shell_with_a_script_or_a_command_is_not_at_its_prompt() -> Outcome {
    for (argv, prompt) in [
        (&["-zsh"][..], true),
        (&["/bin/bash", "--rcfile", "/x/rc", "-i"], true),
        (&["fish", "-li"], true),
        (&["pwsh", "-NoLogo", "-NoExit", "-Command", "x"], true),
        (&["cmd.exe", "/K", "x"], true),
        (&["bash", "agent.sh"], false),
        (&["bash", "-lc", "claude"], false),
        (&["fish", "--command=claude"], false),
        (&["pwsh", "-File", "x.ps1"], false),
        (&["pwsh", "agent.ps1"], false),
        (
            &["powershell.exe", "-NoProfile", "C:\\x\\Agent.PS1", "-y"],
            false,
        ),
        (&["pwsh", "-NoExit", "profile.ps1"], true),
        (&["powershell", "-ExecutionPolicy", "Bypass"], true),
        (&["claude"], false),
    ] {
        let shown = terminal(
            json!({"argv": ["zsh"], "pid": 3, "status": {"state": "idle"},
            "foreground": {"pid": 7, "name": "x", "argv": argv}}),
        )?;
        assert_eq!(super::shell_is_back(&shown), prompt, "{argv:?}");
        assert_eq!(runs_program(&shown), !prompt, "{argv:?}");
    }
    Ok(())
}

/// The exit code is the last command's when the terminal's own process is a
/// shell at its prompt by now, whatever it was started as; what replaced a
/// shell (`exec`) leaves with a code of its own.
#[test]
fn a_command_that_became_a_shell_has_no_exit_code_of_its_own() -> Outcome {
    let shell = &["-zsh"][..];
    let then_shell = &["bash", "-lc", "claude; exec zsh -l"][..];
    for (argv, pid, foreground, own) in [
        (then_shell, 100, then_shell, true),
        (then_shell, 140, &["claude"][..], true),
        (then_shell, 100, shell, false),
        (&["zsh", "-c", "make"], 100, &["make"], true),
        (&["zsh"], 100, shell, false),
        (&["zsh"], 100, &["claude"], true),
        (&["zsh"], 100, &["/bin/bash", "./deploy.sh"], true),
        (&["zsh"], 140, &["/bin/bash", "./deploy.sh"], false),
        (&[], 100, &["zsh"], false),
    ] {
        let shown = terminal(json!({"argv": argv, "pid": 100,
            "foreground": {"pid": pid, "name": "", "argv": foreground}}))?;
        assert_eq!(super::own_command(&shown), own, "{argv:?} {foreground:?}");
    }
    // The core names the process alone.
    let named = json!({"pid": 100, "foreground": {"pid": 100, "name": "zsh"}});
    assert!(!super::own_command(&terminal(named)?));
    Ok(())
}
