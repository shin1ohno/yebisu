//! Every script yebisu sends, started by a login shell that is not POSIX.
use super::command;
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    process::{Command, Output},
};

/// The words of `line` as nushell, fish and csh all read them: bare words
/// and single-quoted ones. Anything else is a parse error, as those shells
/// give for `for`, `if`, `&&`, `2>`, a here-document or `'\''`.
fn login_shell(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut rest = line;
    while !rest.is_empty() {
        let (word, after) = if let Some(quoted) = rest.strip_prefix('\'') {
            quoted.split_once('\'').ok_or("an open quote")?
        } else {
            rest.split_at(rest.find(' ').unwrap_or(rest.len()))
        };
        let quoted = rest.starts_with('\'');
        let plain = |ch: char| ch.is_ascii_alphanumeric() || "/-_.".contains(ch);
        if quoted && (word.contains(['\n', '!']) || word.contains(r"\\")) {
            return Err(format!("{word:?} differs between shells"));
        }
        if !quoted && (word.is_empty() || !word.chars().all(plain)) {
            return Err(format!("{word:?} is shell syntax"));
        }
        if quoted && word.ends_with('\\') {
            return Err("an escaped quote".into());
        }
        words.push(word.to_owned());
        rest = match after.strip_prefix(' ') {
            Some(rest) => rest,
            None if after.is_empty() => after,
            None => return Err(format!("{after:?} follows a word")),
        };
    }
    if words.first().is_none_or(|first| !first.starts_with('/')) {
        return Err("no program".into());
    }
    Ok(words)
}

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("yr{:x}{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".local/bin")).unwrap_or_else(|e| panic!("home: {e}"));
        Self(dir)
    }

    fn program(&self, name: &str, text: &str) {
        let path = self.0.join(".local/bin").join(name);
        std::fs::write(&path, text).unwrap_or_else(|e| panic!("{name}: {e}"));
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run(words: &[String], home: &Path) -> Output {
    Command::new(&words[0])
        .args(&words[1..])
        .env_clear()
        .env("HOME", home)
        .env("SHELL", "")
        .env("PATH", "/usr/bin:/bin")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("{words:?}: {e}"))
}

/// Each script's name and text.
fn scripts() -> Vec<(&'static str, String)> {
    let mut all = crate::core::remote_scripts();
    let suggestions = crate::hosts::suggestions::script(Some("default"));
    all.push((
        "suggestions",
        suggestions.unwrap_or_else(|e| panic!("suggestions: {e}")),
    ));
    all.push(("port scan", crate::forwards::scan::COMMAND.to_owned()));
    all.push((
        "space names",
        crate::shell::herdr2_frame::names::command(&["/tmp".into()]),
    ));
    all.push((
        "other machines",
        crate::shell::hosts_sheet::lookup_script().to_owned(),
    ));
    all.push((
        "changes",
        crate::shell::changes::list_script("/usr/bin").unwrap_or_else(|e| panic!("changes: {e}")),
    ));
    all.push((
        "Ghostty colours",
        crate::theme_picker::ghostty::read::command(),
    ));
    all.push((
        "EternalTerminal start",
        yebisu_et::bootstrap::COMMAND.to_owned(),
    ));
    let fixed = [
        (
            "New space folders",
            crate::shell::herdr2_frame::folder_script(),
        ),
        ("+ menu programs", crate::shell::host_programs::script()),
        ("worktree", crate::shell::worktree::script()),
    ];
    all.extend(fixed);
    let hosts = crate::host_files::HostPath::resolve("/etc/hosts", None)
        .unwrap_or_else(|e| panic!("{e:?}"));
    all.push(("file read", crate::host_files::script::read(&hosts)));
    all.push(("folder list", crate::host_files::script::list(&hosts)));
    all.push((
        "Herdr keys",
        crate::actions::herdr_keys::READ_CONFIG.to_owned(),
    ));
    #[cfg(not(target_os = "ios"))]
    all.push((
        "settings file",
        crate::host_settings::authority::fixture_script("/tmp/no such.toml")
            .unwrap_or_else(|e| panic!("settings file: {e:?}")),
    ));
    all
}

/// The shells a host's account may have, as far as this machine has them:
/// the real ones, where `login_shell` is only a model.
#[test]
fn every_remote_script_runs_the_same_from_real_login_shells() {
    const SHELLS: [&str; 9] = [
        "sh", "bash", "dash", "zsh", "fish", "tcsh", "csh", "mksh", "nu",
    ];
    let home = Home::new("real");
    home.program("hc", "#!/bin/sh\nprintf '%s ' \"$@\"\n");
    let run = |shell: &str, line: &str| {
        Command::new(shell)
            .args(["-c", line])
            .env_clear()
            .env("HOME", &home.0)
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .stdin(std::process::Stdio::null())
            .output()
    };
    let shells: Vec<&str> = SHELLS
        .into_iter()
        .filter(|shell| run(shell, "exit 0").is_ok())
        .collect();
    assert!(shells.contains(&"sh"), "{shells:?}");
    for (name, script) in scripts() {
        let line = command(&script);
        let meant = run("/bin/sh", &script).unwrap_or_else(|e| panic!("{name}: {e}"));
        for shell in &shells {
            let sent = run(shell, &line).unwrap_or_else(|e| panic!("{shell}: {e}"));
            assert_eq!(sent.status.code(), meant.status.code(), "{shell}: {name}");
            assert_eq!(
                String::from_utf8_lossy(&sent.stdout),
                String::from_utf8_lossy(&meant.stdout),
                "{shell}: {name}"
            );
        }
    }
}

/// An old csh stops at a word of 8 KiB ("Word too long"), which the listing
/// script passes; the parts come out joined, wherever they were cut.
#[test]
fn issue_240_a_long_script_is_sent_in_words_an_old_csh_takes() {
    let text = "a\\b'c!d\u{3042}".repeat(2_500);
    let script = format!("printf %s '{}'", text.replace('\'', r"'\''"));
    let words = login_shell(&command(&script)).unwrap_or_else(|e| panic!("parse error: {e}"));
    assert!(words.len() > 6 && words.iter().all(|word| word.len() < 8_000));
    let home = Home::new("long");
    let sent = run(&words, &home.0);
    assert!(sent.status.success());
    assert!(
        String::from_utf8_lossy(&sent.stdout) == text,
        "not the text"
    );
}

#[test]
fn issue_240_every_remote_script_starts_from_any_login_shell() {
    let home = Home::new("all");
    home.program("hc", "#!/bin/sh\nprintf '%s ' \"$@\"\n");
    let scripts = scripts();
    assert!(scripts.len() >= 13, "a script is not covered");
    for (name, script) in scripts {
        // The control: sent as it is, the login shell refuses it.
        assert!(login_shell(&script).is_err(), "{name} needs no wrapping");
        let words =
            login_shell(&command(&script)).unwrap_or_else(|e| panic!("{name}: parse error: {e}"));
        let both = || {
            let sent = run(&words, &home.0);
            let plain = ["/bin/sh".into(), "-c".into(), script.clone()];
            (sent, run(&plain, &home.0))
        };
        let (mut sent, mut meant) = both();
        // Other tests open and close ports between the two scans.
        for _ in 0..20 {
            if name != "port scan" || sent.stdout == meant.stdout {
                break;
            }
            (sent, meant) = both();
        }
        assert_eq!(sent.status.code(), meant.status.code(), "{name}");
        assert_eq!(
            String::from_utf8_lossy(&sent.stdout),
            String::from_utf8_lossy(&meant.stdout),
            "{name}"
        );
        assert_eq!(
            String::from_utf8_lossy(&sent.stderr).replace("sh: 1:", "sh:"),
            String::from_utf8_lossy(&meant.stderr).replace("sh: 1:", "sh:"),
            "{name}"
        );
    }
}

#[test]
fn issue_240_an_installed_herdr2_is_found_from_any_login_shell() {
    let home = Home::new("found");
    home.program("hc", "#!/bin/sh\n");
    let words = login_shell(&command(&crate::core::remote_core::installed_script()))
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(run(&words, &home.0).stdout, b"installed\0");
}

#[test]
fn a_script_arrives_byte_for_byte() {
    let home = Home::new("bytes");
    let text = "it's \\n \\\\ \"$HOME\" `id` 100% ! é\n\ttwo";
    let script = format!("cat <<'END'\n{text}\nEND\nexit 7\n");
    let words = login_shell(&command(&script)).unwrap_or_else(|e| panic!("{e}"));
    let output = run(&words, &home.0);
    assert_eq!(String::from_utf8_lossy(&output.stdout), format!("{text}\n"));
    assert_eq!(output.status.code(), Some(7));
}
