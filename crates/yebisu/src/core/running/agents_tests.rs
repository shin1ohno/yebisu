//! Which agent a listed terminal runs, from what its host says runs there.
use super::*;
use crate::core::{SessionList, poll::record_discovery};
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixListener,
    process::{Command, Stdio},
};

type Outcome = Result<(), Box<dyn std::error::Error>>;

fn argv(argv: &[&str]) -> Vec<String> {
    argv.iter().map(|arg| (*arg).to_owned()).collect()
}

#[test]
fn a_command_line_names_its_agent() {
    use AgentIcon::*;
    for (command, agent) in [
        (&["claude", "--resume", "x"][..], Claude),
        (&["/usr/local/bin/cursor-agent"], Cursor),
        (&["gemini -y"], Gemini),
        (&["C:\\Tools\\codex.exe"], Codex),
        (
            &[
                "agent",
                "/home/u/.local/share/cursor-agent/versions/1/index.js",
            ],
            Cursor,
        ),
        (&["node", "/usr/local/bin/codex"], Codex),
        (
            &[
                "node",
                "--import",
                "tsx",
                "/a/node_modules/@google/gemini-cli/dist/index.js",
            ],
            Gemini,
        ),
        (
            &["node", "/a/node_modules/@anthropic-ai/claude-code/cli.js"],
            Claude,
        ),
        (&["python3.14", "/home/u/.local/bin/kimi"], Kimi),
        (
            &["python3", "-I", "-c", "from hermes_cli import main; main()"],
            Hermes,
        ),
        (&["python", "-m", "hermes_cli.main"], Hermes),
    ] {
        let word = agent.label().to_owned();
        assert_eq!(of_command(&argv(command)), Some(word), "{command:?}");
    }
}

#[test]
fn another_program_is_no_agent() {
    for command in [
        &[][..],
        &["-zsh"],
        &["vim", "claude"],
        &["agent", "--serve"],
        &["ssh-agent"],
        &["node", "server.js", "claude"],
        &["node"],
        &["python3", "build.py", "-m", "claude"],
        &["python3", "-c", "print('claude')"],
        &["python3", "-c"],
        &["tail", "-f", "/var/log/claude"],
    ] {
        assert_eq!(of_command(&argv(command)), None, "{command:?}");
    }
}

/// One answer of the fake core for each request on one connection.
fn serve(listener: &UnixListener, terminals: &Value) -> std::io::Result<()> {
    let (stream, _) = listener.accept()?;
    let mut writer = stream.try_clone()?;
    for line in BufReader::new(stream).lines() {
        let request: Value = serde_json::from_str(&line?)?;
        let result = match request["method"].as_str() {
            Some("hello") => json!({"core": {"id": "c0ffee"}}),
            Some("terminal.list") => json!({"terminals": terminals}),
            _ => json!({"pid": 7}),
        };
        writeln!(writer, "{}", json!({"id": request["id"], "result": result}))?;
    }
    Ok(())
}

/// What `discover.py` prints on a host whose session `work` lists
/// `terminals`; `test` names its folder.
fn discovered(test: &str, terminals: Value) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let home = std::env::temp_dir().join(format!("ag{:x}{test}", std::process::id()));
    let folder = home.join("state/herdr-core/work");
    std::fs::create_dir_all(&folder)?;
    let listener = UnixListener::bind(folder.join("work.sock"))?;
    let core = std::thread::spawn(move || serve(&listener, &terminals));
    let mut script = Command::new("python3")
        .args(["-I", "-"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home)
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_RUNTIME_DIR", home.join("none"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let source = include_bytes!("../../shell/herdr2_frame/discover.py");
    script.stdin.take().ok_or("stdin")?.write_all(source)?;
    let output = script.wait_with_output()?;
    core.join().map_err(|_| "the fake core panicked")??;
    std::fs::remove_dir_all(&home)?;
    Ok(output.stdout)
}

/// The other sessions of a host come from `discover.py`; an agent there reads
/// the same as one in the session on screen.
#[test]
fn the_other_sessions_say_as_much_about_their_agents() -> Outcome {
    let hermes = "from hermes_cli import main; main()";
    let terminals = json!([
        {"address": "t1", "state": "live", "labels": {"herdr.name": "Fix login"},
         "foreground": {"pid": 2, "name": "python3.14", "argv": ["python3", "-I", "-c", hermes]}},
        {"address": "t2", "state": "live", "parent": "c0ffee/t1", "name": "api",
         "status": {"state": "working", "app": "claude"},
         "foreground": {"pid": 3, "name": "bash", "argv": ["bash", "/x/run.sh"]}},
        {"address": "t3", "state": "live", "pid": 4, "status": {"state": "idle", "app": "agy"},
         "foreground": {"pid": 4, "name": "zsh", "argv": ["-zsh"]}},
    ]);
    let output = discovered("facts", terminals)?;

    let lists = SessionList::default();
    record_discovery(&lists, None, "host", Some(&output))?;
    let lists = lists.lock().map_err(|e| e.to_string())?;
    let row = lists
        .discovery
        .rows
        .iter()
        .flatten()
        .find(|row| row.name == "work");
    let agents = row
        .ok_or("the session's row")?
        .statuses
        .iter()
        .map(|entry| {
            let status = entry.status.as_ref();
            (
                entry.address.as_str(),
                status.map(|s| (s.app.as_str(), s.title.as_str())),
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        agents,
        [
            ("t1", Some(("hermes", "Fix login"))),
            ("t2", Some(("claude", "api"))),
            ("t3", None),
        ]
    );
    let facts = lists.discovery.facts.get("work").ok_or("facts")?;
    let parent = facts.get("t2").and_then(|facts| facts.parent.as_deref());
    assert_eq!(parent, Some("t1"));
    Ok(())
}

/// A mute set in another session of the host reaches the agent's row here:
/// its menu offers to take it back (herdr-app issue 1601).
#[gpui::test]
fn issue_1601_a_mute_in_another_session_reaches_its_row(cx: &mut gpui::TestAppContext) {
    use crate::shell::sidebar::tests::agent_menu::{Input, end_herdr2, herdr2, menu, send};
    let agent = |address: &str, labels: Value| {
        json!({"address": address, "state": "live", "labels": labels,
            "status": {"state": "working", "app": "claude", "title": address}})
    };
    let terminals = json!([
        agent("t1", json!({"herdr.mute": "1", "other": "x"})),
        agent("t2", json!({"herdr.mute": ""})),
    ]);
    let output = discovered("mute", terminals).unwrap_or_else(|e| panic!("discover.py: {e}"));
    let (view, _receipts, root, cx) = herdr2(cx, "mute-elsewhere");
    view.update(cx, |this, cx| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("a Herdr 2 session"));
        record_discovery(&core.sessions, None, "pro-dev", Some(&output))
            .unwrap_or_else(|e| panic!("record: {e}"));
        this.note_inbox_update();
        this.poll_inbox(cx);
        cx.notify();
    });
    cx.run_until_parked();
    for (row, offer) in [
        (r"sidebar-core-agent-pro-dev-work\u{0}t1", "unmute"),
        (r"sidebar-core-agent-pro-dev-work\u{0}t2", "mute"),
    ] {
        send(cx, row, Input::LongPress);
        let items = menu(&view, cx)["items"].clone();
        let offers = |item: &str| {
            items
                .as_array()
                .is_some_and(|all| all.contains(&json!(item)))
        };
        assert!(offers(offer), "{row}: {items}");
        view.update(cx, |this, cx| {
            this.shell.sidebar.close_menus();
            cx.notify();
        });
        cx.run_until_parked();
    }
    end_herdr2(&view, cx, &root);
}
