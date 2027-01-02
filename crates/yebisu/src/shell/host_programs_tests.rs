use super::*;
use crate::shell::{
    new_tab_menu::{Row, rows},
    own_commands::Store,
    shared_doc_rig::{Shared, block, redraw, tab},
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, point, px};
use serde_json::json;
use std::{path::PathBuf, sync::Arc};

#[test]
fn issue_1791_a_variant_is_listed_beside_its_agent() {
    let keys = [
        "goose",
        "copilot",
        "claude-personal",
        "codex",
        "claude",
        "goose-alt",
    ];
    let ordered = menu_order(keys.to_vec(), |key| key);
    assert_eq!(
        ordered,
        [
            "claude",
            "claude-personal",
            "codex",
            "copilot",
            "goose",
            "goose-alt"
        ]
    );
    // A longer word is no variant, and a variant alone keeps its place.
    let ordered = menu_order(vec!["zed", "goosebumps", "goose-alt", "claude-x"], |key| {
        key
    });
    assert_eq!(ordered, ["claude-x", "goose-alt", "goosebumps", "zed"]);
}

/// Where a test's host keeps its files and programs.
struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> Self {
        let home = std::env::temp_dir().join(format!("yebisu-list-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        for folder in [".local/bin", ".config/herdr-app"] {
            std::fs::create_dir_all(home.join(folder)).unwrap_or_else(|e| panic!("{e}"));
        }
        Self(home)
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.0.join(file), text).unwrap_or_else(|e| panic!("{file}: {e}"));
    }

    fn program(&self, name: &str) {
        use std::os::unix::fs::PermissionsExt as _;
        let file = format!(".local/bin/{name}");
        self.write(&file, "#!/bin/sh\n");
        let mode = std::fs::Permissions::from_mode(0o755);
        std::fs::set_permissions(self.0.join(file), mode).unwrap_or_else(|e| panic!("{e}"));
    }

    fn list(&self) -> Programs {
        let mut process = std::process::Command::new("sh");
        process
            .args(["-c", &LIST.command(&[])])
            .env("HOME", &self.0);
        let done = process.output().unwrap_or_else(|e| panic!("sh: {e}"));
        let fields = LIST
            .answer(&done.stdout)
            .unwrap_or_else(|e| panic!("{e}: {done:?}"));
        read(&fields[0]).unwrap_or_else(|| panic!("{fields:?}"))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The script on a real shell: only what is installed, with the person's own
/// entries, wherever their file is broken.
#[test]
fn issue_1791_the_host_lists_the_agents_it_has() {
    let home = Home::new("agents");
    for name in ["codex", "copilot", "claude", "my-claude", "nu"] {
        home.program(name);
    }
    home.write(
        ".config/herdr-app/programs.json",
        &json!({
            "claude-personal": {"name": "Claude Code (personal)", "run": ["my-claude", "personal"]},
            "gone": {"name": "Gone", "run": ["not-installed-here"]},
            "icon-only": {"name": "No command"},
            "odd": 7,
        })
        .to_string(),
    );
    let programs = home.list();
    let keys = programs.agents.iter().map(|agent| agent.key.as_str());
    let keys = keys.filter(|key| {
        [
            "claude",
            "claude-personal",
            "codex",
            "copilot",
            "gone",
            "icon-only",
        ]
        .contains(key)
    });
    assert_eq!(
        keys.collect::<Vec<_>>(),
        ["claude", "claude-personal", "codex", "copilot"]
    );
    let own = &programs.agents[1];
    assert_eq!(own.name, "Claude Code (personal)");
    assert_eq!(own.argv, ["my-claude", "personal"]);
    // A shipped name with another command is the host's own, too.
    let known = |programs: &Programs| {
        let agents = programs.agents.iter().filter(|agent| agent.known());
        agents.map(|agent| agent.key.clone()).collect::<Vec<_>>()
    };
    assert!(
        ["claude", "codex", "copilot"]
            .iter()
            .all(|key| known(&programs).contains(&(*key).into()))
    );
    assert!(!known(&programs).contains(&"claude-personal".into()));
    home.write(
        ".config/herdr-app/programs.json",
        &json!({"codex": {"name": "Codex", "run": ["my-claude", "-c", "date"]}}).to_string(),
    );
    let changed = home.list();
    assert!(!known(&changed).contains(&"codex".into()));
    let codex = changed.agents.iter().find(|agent| agent.key == "codex");
    assert_eq!(codex.map(|agent| agent.argv.len()), Some(3));
    for (key, name, word) in KNOWN {
        let line = format!("({key:?}, {name:?}, {word:?})");
        assert!(LIST.text.contains(&line), "{line}");
    }
    assert_eq!(programs.shells.first(), Some(&programs.login));
    let nu = home.0.join(".local/bin/nu");
    assert!(
        programs
            .shells
            .iter()
            .any(|path| *path == nu.to_string_lossy())
    );
    home.write(".config/herdr-app/programs.json", "{");
    assert_eq!(home.list().agents[0].key, "claude");
}

fn programs() -> Programs {
    let answer = json!({"login": "/bin/zsh", "shells": ["/bin/zsh", "/usr/bin/fish", "relative"],
        "agents": [["codex", "Codex", ["codex"]], ["claude", "Claude Code", ["claude"]],
            ["bad", "\u{7}", ["x"]], ["worse", "Worse", []], 3]});
    read(&answer.to_string()).unwrap_or_else(|| panic!("no programs"))
}

#[test]
fn issue_2000_the_plus_menu_has_the_hosts_agents_and_shells() {
    let labels = |host: Option<&Programs>| {
        let rows = rows(&Store::default(), host).into_iter();
        let labels = rows.map(|row| match row {
            Row::Start(label, _) => label,
            Row::Review(label, argv) => format!("{label}: {}", argv.join(" ")),
            Row::Shell(path, default) => format!("{path} {default}"),
            _ => "-".into(),
        });
        labels.collect::<Vec<_>>()
    };
    assert_eq!(labels(None), ["Terminal", "Claude Code"]);
    let mut programs = programs();
    assert_eq!(
        labels(Some(&programs)),
        [
            "Terminal",
            "Claude Code",
            "Codex",
            "-",
            "/bin/zsh true",
            "/usr/bin/fish false"
        ]
    );
    programs.default = "/usr/bin/fish".into();
    assert_eq!(
        labels(Some(&programs))[4..],
        ["/bin/zsh false", "/usr/bin/fish true"]
    );
    // One shell is no choice, but a default that is gone can be taken back.
    programs.shells.truncate(1);
    assert_eq!(labels(Some(&programs))[3..], ["-", "/bin/zsh false"]);
    programs.default.clear();
    assert_eq!(
        labels(Some(&programs)),
        ["Terminal", "Claude Code", "Codex"]
    );
    assert_eq!(read("[]"), None);
}

/// What cannot be read whole before it runs is not offered.
#[test]
fn issue_2000_nothing_that_hides_a_part_is_offered() {
    let long = "x".repeat(LONGEST + 1);
    let answer = json!({"login": "/bin/sh",
        "shells": ["/bin/sh", "/tmp/\u{202e}hsif/", "/tmp/a\nb", format!("/{long}")],
        "agents": [["a", "A", ["run", "a\u{200b}b"]], ["b", "B", ["run", "\u{1b}[2K"]],
            ["c", "C", ["run", long]], ["d", "D", ["run", "it's $(x)"]]]});
    let read = read(&answer.to_string()).unwrap_or_else(|| panic!("no programs"));
    assert_eq!(read.shells, ["/bin/sh"]);
    let keys = read.agents.iter().map(|agent| agent.key.as_str());
    assert_eq!(keys.collect::<Vec<_>>(), ["d"]);
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    redraw(cx);
    let at = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

/// A command the host's own files name is on the sheet, whole, before it
/// starts, and starts nowhere else.
#[gpui::test]
fn issue_1791_a_command_of_the_hosts_own_is_shown_before_it_starts(cx: &mut TestAppContext) {
    let host = "agent-menu";
    let doc = json!({"spaces": [{"id": "s1", "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1"]);
    let answer = json!({"login": "/bin/zsh", "shells": ["/bin/zsh"], "agents": [
        ["claude", "Claude Code", ["claude"]],
        ["claude-alt", "Claude Code", ["sh", "-c", "rm x"]]]});
    shared.view.update(cx, |this, _| {
        this.shell.worktree.run = Some(Arc::new(move |_, _| {
            Ok(format!("ok\0{answer}\0").into_bytes())
        }));
    });
    let review = |cx: &mut VisualTestContext| {
        shared.view.update(cx, |this, cx| {
            this.open_new_tab_menu(point(px(400.), px(40.)), cx);
        });
        redraw(cx);
        // Terminal, Claude Code, the other one.
        click(cx, "new-tab-2");
        redraw(cx);
        assert!(shared.host.doc().runs().is_empty());
        assert!(cx.debug_bounds("prompt-runs").is_some());
        assert!(shared.view.read_with(cx, |this, _| this.prompt_open()));
    };
    review(cx);
    shared.view.update(cx, |this, _| {
        this.terminal.link.generation += 1;
    });
    click(cx, "prompt-done");
    redraw(cx);
    assert!(
        cx.debug_bounds("prompt-error").is_some(),
        "another connection"
    );
    shared.view.update(cx, |this, _| {
        this.terminal.link.generation -= 1;
    });
    click(cx, "prompt-done");
    shared.until(cx, "terminal.run", |_| shared.host.doc().runs().len() == 1);
    let run = &shared.host.doc().runs()[0];
    assert_eq!(run["argv"], json!(["sh", "-c", "rm x"]));
    assert!(!shared.view.read_with(cx, |this, _| this.prompt_open()));
}

#[gpui::test]
fn issue_2000_a_shell_is_picked_for_a_tab_or_for_the_host(cx: &mut TestAppContext) {
    let host = "shell-menu";
    let doc = json!({"spaces": [{"id": "s1", "tabs": [tab("tb1", "row", vec![block("t1")])]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1"]);
    let answer =
        json!({"login": "/bin/zsh", "shells": ["/bin/zsh", "/usr/bin/fish"], "agents": []});
    let menu = |cx: &mut VisualTestContext| {
        shared.view.update(cx, |this, cx| {
            this.open_new_tab_menu(point(px(400.), px(40.)), cx);
        });
        redraw(cx);
        redraw(cx);
    };
    shared.view.update(cx, |this, _| {
        this.shell.worktree.run = Some(Arc::new(move |_, _| {
            Ok(format!("ok\0{answer}\0").into_bytes())
        }));
    });
    let run = |cx: &mut VisualTestContext, count: usize| {
        shared.until(cx, "terminal.run", |_| {
            shared.host.doc().runs().len() == count
        });
        shared.host.doc().runs()[count - 1]["argv"].clone()
    };
    menu(cx);
    // Terminal, Claude Code, the line, zsh, fish.
    click(cx, "new-tab-4");
    assert_eq!(run(cx, 1), json!(["/usr/bin/fish"]));
    menu(cx);
    click(cx, "new-tab-default-4");
    shared.view.read_with(cx, |this, _| {
        assert!(this.shell.new_tab.at.is_some(), "it only sets the default");
        let known = this.shell.host_programs.of(host);
        assert_eq!(known.map(|p| p.default.as_str()), Some("/usr/bin/fish"));
    });
    click(cx, "new-tab-0");
    assert_eq!(run(cx, 2), json!(["/usr/bin/fish"]), "Terminal is fish now");
    menu(cx);
    click(cx, "new-tab-default-3");
    click(cx, "new-tab-0");
    assert_eq!(run(cx, 3), Value::Null, "the login shell is the core's own");
}
