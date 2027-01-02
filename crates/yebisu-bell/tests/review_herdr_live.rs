//! Who gets what is typed, and which terminal a program is in, with the real
//! servers. Without the variables of `herdr_live.rs` these tests do nothing.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/rights.rs"]
mod rights;
mod support;

use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt as _,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use support::{
    Events,
    live::{Host, answers, core, herdr},
    start,
};
use yebisu_bell::{
    herdr::locate::Whereabouts,
    origin::Input,
    source::{AgentKey, SourceEvent, herdr::HerdrSource},
};
use yebisu_bell_core::fleet::AgentState;

/// herdr-core with nothing in it, followed by a source.
async fn setup(variables: &[(&str, &str)]) -> Option<(Host, PathBuf, HerdrSource, Events)> {
    let host = Host::new("YEBISU_BELL_HERDR_CORE")?;
    let socket = host.folder.join("run/herdr-core/default.sock");
    let (source, events) = start(host.settings());
    let mut server = host.command();
    server
        .args(["server", "start"])
        .envs(variables.iter().copied());
    assert!(server.status().unwrap().success());
    answers(&socket).await;
    Some((host, socket, source, events))
}

/// Runs `argv` in a new terminal, and returns its record.
fn run(host: &Host, socket: &Path, argv: &[&str]) -> Value {
    let params = json!({"argv": argv, "cwd": host.folder.join("work")});
    core(socket, "terminal.run", params)
}

fn send(socket: &Path, terminal: &Value, line: &str) {
    let params = json!({"terminal": terminal["address"], "text": line, "force": true});
    core(socket, "terminal.send", params);
}

/// The key of an agent in `state` that `wanted` accepts.
async fn agent(
    events: &mut Events,
    state: AgentState,
    wanted: impl Fn(&AgentKey) -> bool,
) -> AgentKey {
    let pick = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } => agents
            .iter()
            .find(|agent| agent.name == "claude" && agent.state == state && wanted(&agent.key))
            .map(|agent| agent.key.clone()),
        _ => None,
    };
    events.find(pick).await.0
}

/// Sends commands for ten times 50 ms. Returns for each: ms since the first,
/// whether it was accepted, and whether a shell ran it.
async fn commands(host: &Host, source: &HerdrSource, key: &AgentKey) -> Vec<(u128, bool, bool)> {
    let begun = Instant::now();
    let mut sent = Vec::new();
    for number in 0..10 {
        let trace = host.folder.join(&format!("work/trace{number}"));
        let text = Input::Text(format!("touch {}\n", trace.display()));
        let typed = source
            .terminals()
            .input(key, &text, &rights::lasting())
            .await;
        sent.push((begun.elapsed().as_millis(), typed.is_ok(), trace));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(500)).await;
    let ran = |(at, accepted, trace): (_, _, PathBuf)| (at, accepted, trace.exists());
    sent.into_iter().map(ran).collect()
}

/// herdr-core looks at the foreground program twice a second. Until then
/// `terminal.get` still names the agent that has ended, but what a person
/// typed for the agent must not run in the shell.
#[tokio::test]
async fn text_for_an_agent_that_ended_in_herdr_core_does_not_reach_the_shell() {
    let Some((host, socket, source, mut events)) = setup(&[]).await else {
        return;
    };
    let program = host.folder.join("agent/claude").display().to_string();
    // The second time as if the agent had ended at once, not after 60 ms.
    for pause in [60, 0] {
        // The agent leaves its terminal in raw mode, so each has its own.
        let shell = run(&host, &socket, &["/bin/sh", "-i"]);
        send(&socket, &shell, &program);
        let key = agent(&mut events, AgentState::Idle, |_| true).await;
        // So that the end comes just after a look of herdr-core.
        tokio::time::sleep(Duration::from_secs(1)).await;
        host.agent("exit");
        tokio::time::sleep(Duration::from_millis(pause)).await;
        let sent = commands(&host, &source, &key).await;
        println!("(ms, accepted, executed) {pause} ms after the end: {sent:?}");
        // Without the pause the first may still reach the living agent.
        assert!(
            sent.iter().all(|(_, _, executed)| !executed),
            "(ms, accepted, executed by the shell): {sent:?}"
        );
        assert!(sent.iter().skip(1).all(|(_, accepted, _)| !accepted));
    }
}

/// The core forgets an agent's report when the terminal's own shell is in
/// front again, but not in a shell that was started inside that shell.
#[tokio::test]
async fn text_for_an_agent_that_ended_in_an_inner_shell_does_not_reach_it() {
    let Some((host, socket, source, mut events)) = setup(&[]).await else {
        return;
    };
    let shell = run(&host, &socket, &["/bin/sh", "-i"]);
    send(&socket, &shell, "/bin/sh -i");
    let program = host.folder.join("agent/claude").display().to_string();
    send(&socket, &shell, &program);
    let key = agent(&mut events, AgentState::Idle, |_| true).await;
    host.agent("exit");
    let gone = |event: &SourceEvent| match event {
        SourceEvent::Agents { agents, .. } => agents.is_empty().then_some(()),
        _ => None,
    };
    events.find(gone).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let params = json!({"terminal": shell["address"]});
    let still = core(&socket, "terminal.get", params);
    assert_eq!(
        still["status"]["state"], "idle",
        "herdr-core forgets it now"
    );
    let sent = commands(&host, &source, &key).await;
    assert!(
        sent.iter()
            .all(|(_, accepted, executed)| !accepted && !executed),
        "{sent:?}"
    );
}

/// A named key waits in herdr-core for three seconds after any typing, and by
/// then the agent that was there may be another program.
#[tokio::test]
async fn enter_after_a_text_is_pressed_at_once() {
    let Some((host, socket, source, mut events)) = setup(&[]).await else {
        return;
    };
    let program = host.folder.join("agent/claude").display().to_string();
    run(&host, &socket, &[&program]);
    let key = agent(&mut events, AgentState::Idle, |_| true).await;
    let terminals = source.terminals();
    let begun = Instant::now();
    let text = Input::Text("日本語 yes".to_owned());
    terminals
        .input(&key, &text, &rights::lasting())
        .await
        .unwrap();
    let names = ["1", "enter"].map(str::to_owned).to_vec();
    terminals
        .input(&key, &Input::Keys(names), &rights::lasting())
        .await
        .unwrap();
    assert_eq!(host.keys("\r").await, "日本語 yes1\r");
    let took = begun.elapsed();
    println!("text, a key and enter in {} ms", took.as_millis());
    assert!(took < Duration::from_secs(1), "{took:?}");
}

/// Keys this program writes itself are byte for byte those of the core.
#[tokio::test]
async fn keys_look_as_the_core_would_write_them() {
    const LISTENER: &str = "#!/bin/sh\nstty raw -echo\nprintf \"$1\"\ncat >\"$2\"\n";
    // No quiet time: the core's own keys are compared one after the other.
    let Some((host, socket, source, mut events)) = setup(&[("HC_QUIET_MS", "0")]).await else {
        return;
    };
    let program = host.folder.join("agent/listen/claude");
    std::fs::create_dir(program.parent().unwrap()).unwrap();
    std::fs::write(&program, LISTENER).unwrap();
    let private = std::fs::Permissions::from_mode(0o700);
    std::fs::set_permissions(&program, private).unwrap();
    let program = program.display().to_string();

    let mut names: Vec<String> = [
        "enter",
        "tab",
        "backspace",
        "space",
        "esc",
        "shift+tab",
        "up",
        "down",
        "left",
        "right",
        "slash",
        "minus",
        "backtick",
        "A",
        "f1",
        "f5",
        "ctrl+up",
        "alt+x",
        "shift+up",
    ]
    .map(str::to_owned)
    .to_vec();
    names.extend("az09`\\[],=-.';/".chars().map(String::from));
    // Without Tab and Enter, which the core refuses in this form.
    let letters = ('a'..='z').filter(|letter| !matches!(letter, 'i' | 'm'));
    names.extend(letters.map(|letter| format!("ctrl+{letter}")));
    for (number, modes) in [
        "",
        "\\033[?1h",
        "\\033[>1u",
        "\\033[?1h\\033[>1u",
        "\\033[>3u",
        "\\033[>7u",
        "\\033[>15u",
        "\\033[>4;2m",
        "\\033[?1049h\\033[>1u",
    ]
    .iter()
    .enumerate()
    {
        let file = host.folder.join(&format!("work/keys{number}"));
        let argv = [&program, *modes, file.to_str().unwrap()];
        let terminal = run(&host, &socket, &argv);
        let here = |key: &AgentKey| matches!(key, AgentKey::Core { address, .. } if terminal["address"] == *address);
        let key = agent(&mut events, AgentState::Unknown, here).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        let got = async |before: usize| {
            let end = Instant::now() + Duration::from_secs(2);
            loop {
                let bytes = std::fs::read(&file).unwrap();
                if bytes.len() > before || Instant::now() > end {
                    return String::from_utf8_lossy(&bytes[before..]).into_owned();
                }
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let length = || usize::try_from(std::fs::metadata(&file).unwrap().len()).unwrap();
        for name in &names {
            let before = length();
            let pressed = Input::Keys(vec![name.clone()]);
            source
                .terminals()
                .input(&key, &pressed, &rights::lasting())
                .await
                .unwrap();
            let ours = got(before).await;
            let before = length();
            let core_name = match name.as_str() {
                "A" => "shift+a",
                "backtick" => "`",
                "minus" => "-",
                "slash" => "/",
                other => other,
            };
            let params = json!({"terminal": terminal["address"], "keys": [core_name]});
            core(&socket, "terminal.keys", params);
            assert_eq!(ours, got(before).await, "{name} with {modes}");
        }
    }
}

/// `herdr-core server start` in a pane of Herdr 1 hands that pane's variables
/// to every terminal it opens, and both may have an agent.
#[tokio::test]
async fn an_agent_in_a_core_that_was_started_in_a_pane_is_told_by_its_ancestors() {
    let Some(mut outer) = Host::new("YEBISU_BELL_HERDR") else {
        return;
    };
    let herdr_socket = outer.folder.join("config/herdr/herdr.sock");
    outer.server = Some(outer.command().arg("server").spawn().unwrap());
    answers(&herdr_socket).await;
    let made = herdr(
        &herdr_socket,
        "workspace.create",
        json!({"cwd": outer.folder.join("work")}),
    );
    let pane = made["root_pane"]["pane_id"].as_str().unwrap().to_owned();
    let inherited = [
        ("HERDR_SOCKET_PATH", herdr_socket.to_str().unwrap()),
        ("HERDR_PANE_ID", &pane),
    ];
    let Some((host, socket, source, _events)) = setup(&inherited).await else {
        return;
    };
    let program = host.folder.join("agent/claude").display().to_string();
    let terminal = run(
        &host,
        &socket,
        &["/bin/sh", "-c", &format!("env >env; {program}; true")],
    );
    let line = format!("{}\n", outer.folder.join("agent/claude").display());
    let params = json!({"pane_id": pane, "text": line});
    herdr(&herdr_socket, "pane.send_text", params);

    // What a hook in the core's terminal sees.
    let end = Instant::now() + Duration::from_secs(5);
    let env = loop {
        let env = std::fs::read_to_string(host.folder.join("work/env")).unwrap_or_default();
        if env.contains("HC_TERMINAL_ID=") || Instant::now() > end {
            break env;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    let whereabouts = Whereabouts::from_env(|name| {
        let mut values = env.lines().filter_map(|line| line.split_once('='));
        values
            .find(|(known, _)| *known == name)
            .map(|(_, value)| value.into())
    });
    assert_eq!(whereabouts.herdr_pane.as_ref(), Some(&pane), "{env}");
    // Until both servers know their agent.
    let locator = source.locator();
    let both = async {
        while locator.locate(&whereabouts).await.is_some()
            || herdr(&herdr_socket, "pane.get", json!({"pane_id": pane}))["pane"]["agent"].is_null()
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    };
    let both = tokio::time::timeout(Duration::from_secs(10), both).await;
    both.expect("it is never ambiguous");

    let in_core = u32::try_from(terminal["pid"].as_u64().unwrap()).unwrap();
    let key = locator.locate_process(&whereabouts, in_core).await;
    assert!(
        matches!(&key, Some(AgentKey::Core { address, .. }) if terminal["address"] == *address),
        "{key:?}"
    );
    let info = herdr(&herdr_socket, "pane.process_info", json!({"pane_id": pane}));
    let in_pane = info["process_info"]["foreground_processes"][0]["pid"].as_u64();
    let in_pane = u32::try_from(in_pane.unwrap()).unwrap();
    let key = locator.locate_process(&whereabouts, in_pane).await;
    assert!(
        matches!(&key, Some(AgentKey::Herdr { pane: found, .. }) if *found == pane),
        "{key:?}"
    );
    // This test runs in neither.
    let elsewhere = locator
        .locate_process(&whereabouts, std::process::id())
        .await;
    assert_eq!(elsewhere, None);
}
