//! `yebisu-bell hook claude` against daemons that misbehave in every way:
//! whatever happens, it ends with 0 and prints nothing but a real decision.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Hook, State, event, question};
use serde_json::{Value, json};
use std::{
    io::{Read as _, Write as _},
    os::unix::{
        fs::PermissionsExt as _,
        net::{UnixListener, UnixStream},
        process::CommandExt as _,
    },
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

const DECISION: &str = r#"{"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"deny","message":"いいえ。\n「rm」は使わず 🍵"}}}"#;

fn listen(state: &State) -> UnixListener {
    let listener = UnixListener::bind(state.socket()).unwrap();
    std::fs::set_permissions(state.socket(), std::fs::Permissions::from_mode(0o600)).unwrap();
    listener
}

fn accept(listener: &UnixListener) -> UnixStream {
    let (stream, _) = listener.accept().unwrap();
    // macOS refuses this for a client that has left already, and then no read
    // waits either.
    match stream.set_read_timeout(Some(Duration::from_secs(5))) {
        Err(error)
            if cfg!(target_os = "macos") && error.kind() == std::io::ErrorKind::InvalidInput => {}
        limited => limited.unwrap(),
    }
    stream
}

/// The next frame, or `None` at the end.
fn receive(stream: &mut UnixStream) -> Option<Value> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).ok()?;
    let mut bytes = vec![0; usize::try_from(u32::from_be_bytes(length)).unwrap()];
    stream.read_exact(&mut bytes).unwrap();
    Some(serde_json::from_slice(&bytes).unwrap())
}

fn send(stream: &mut UnixStream, message: &Value) {
    let bytes = message.to_string().into_bytes();
    let length = u32::try_from(bytes.len()).unwrap();
    stream.write_all(&length.to_be_bytes()).unwrap();
    stream.write_all(&bytes).unwrap();
}

/// A hook that has been told to wait.
fn held(state: &State) -> (Hook, UnixStream) {
    let listener = listen(state);
    let hook = Hook::start(state.path(), &question("ls"));
    let mut stream = accept(&listener);
    receive(&mut stream).unwrap();
    send(&mut stream, &json!({"do": "hold"}));
    (hook, stream)
}

#[test]
fn nothing_installed_or_running() {
    let state = State::new();
    let missing = state.path().join("missing");
    // No directory, then no socket.
    Hook::start(&missing, &question("ls"))
        .finish()
        .assert_silent();
    Hook::start(state.path(), &question("ls"))
        .finish()
        .assert_silent();
    // A socket whose process is gone.
    drop(listen(&state));
    let left = Hook::start(state.path(), &question("ls")).finish();
    left.assert_silent();
    assert!(left.after < Duration::from_millis(900), "{:?}", left.after);
}

#[test]
fn a_place_that_others_can_enter_is_not_trusted() {
    let state = State::new();
    let listener = listen(&state);
    listener.set_nonblocking(true).unwrap();
    let mode = |path: &Path, mode| {
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(state.path(), 0o755);
    Hook::start(state.path(), &question("ls"))
        .finish()
        .assert_silent();
    mode(state.path(), 0o700);
    mode(&state.socket(), 0o666);
    Hook::start(state.path(), &question("ls"))
        .finish()
        .assert_silent();
    assert!(listener.accept().is_err(), "nobody may have connected");
}

#[test]
fn a_full_queue_costs_at_most_the_connection_limit() {
    let state = State::new();
    let address = rustix::net::SocketAddrUnix::new(state.socket()).unwrap();
    let socket = rustix::net::socket(
        rustix::net::AddressFamily::UNIX,
        rustix::net::SocketType::STREAM,
        None,
    )
    .unwrap();
    rustix::net::bind(&socket, &address).unwrap();
    rustix::net::listen(&socket, 0).unwrap();
    std::fs::set_permissions(state.socket(), std::fs::Permissions::from_mode(0o600)).unwrap();
    // Fills the queue: nothing ever accepts. Linux would let one more client
    // wait; macOS takes a few and then refuses.
    let mut waiting = vec![UnixStream::connect(state.socket()).unwrap()];
    if cfg!(not(target_os = "linux")) {
        while let Ok(client) = UnixStream::connect(state.socket()) {
            waiting.push(client);
            assert!(waiting.len() < 1_000, "this system has no limit");
        }
    }
    let left = Hook::start(state.path(), &question("ls")).finish();
    left.assert_silent();
    assert!(left.after < Duration::from_millis(900), "{:?}", left.after);
}

/// The dialog is drawn beside the hook, so a listener may take its time.
#[test]
fn a_daemon_that_is_slow_to_answer() {
    let state = State::new();
    let listener = listen(&state);
    let mut command = Hook::command(state.path());
    command.env("CLAUDE_CODE_ENTRYPOINT", "cli");
    let mut hook = Hook::start_with(command, question("ls").to_string().as_bytes());
    let stream = accept(&listener);
    std::thread::sleep(Duration::from_secs(3));
    assert!(hook.is_running());
    drop(stream);
    hook.finish().assert_silent();
}

/// Longer than a socket holds, and nobody reads it for a while.
#[test]
fn a_long_question_waits_for_a_reader() {
    let state = State::new();
    let listener = listen(&state);
    let long = question(&"x".repeat(2_000_000));
    let mut command = Hook::command(state.path());
    command.env("CLAUDE_CODE_ENTRYPOINT", "cli");
    let hook = Hook::start_with(command, long.to_string().as_bytes());
    let mut stream = accept(&listener);
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(receive(&mut stream).unwrap()["payload"], long);
    drop(stream);
    hook.finish().assert_silent();
}

/// Without a word about the session, waiting could stop a script.
#[test]
fn a_session_of_an_unknown_kind_is_not_kept_waiting() {
    let state = State::new();
    let listener = listen(&state);
    // Its parent has ended, so the hook cannot see whose it is.
    let script = r#"exec 3<&0; (sleep 0.3; exec "$0" hook claude --state "$1" <&3) &"#;
    let mut parent = Command::new("sh")
        .env_clear()
        .args(["-c", script])
        .arg(hook_support::program())
        .arg(state.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = parent.stdin.take().unwrap();
    let input = question("ls").to_string();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    parent.wait().unwrap();
    let mut stream = accept(&listener);
    let asked = Instant::now();
    let hello = receive(&mut stream).unwrap();
    // Some systems hand such a process to another parent than the first one.
    if hello["parents"] == json!([]) {
        assert_eq!(receive(&mut stream), None);
        assert!(asked.elapsed() < Duration::from_secs(3));
    }
    drop(stream);
    let mut output = Vec::new();
    let stdout = parent.stdout.as_mut().unwrap();
    stdout.read_to_end(&mut output).unwrap();
    assert!(output.is_empty());
}

#[test]
fn garbage_is_never_printed() {
    let decision = DECISION.as_bytes();
    let whole = |message: Value| {
        let bytes = message.to_string().into_bytes();
        [
            &u32::try_from(bytes.len()).unwrap().to_be_bytes()[..],
            &bytes,
        ]
        .concat()
    };
    let partial = {
        let mut bytes = whole(json!({"do": "write", "line": DECISION}));
        bytes.truncate(bytes.len() - 1);
        bytes
    };
    let line = |line: Value| whole(json!({"do": "write", "line": line.to_string()}));
    let list = json!(["PermissionRequest", {"behavior": "allow"}]);
    let undecided = json!({"hookEventName": "PermissionRequest"});
    let vague = json!({"hookEventName": "PermissionRequest", "decision": ["allow"]});
    let cases: Vec<Vec<u8>> = vec![
        b"HTTP/1.1 200 OK\r\n\r\n{}".to_vec(),
        vec![0xff; 64],
        // The decision without a frame around it.
        decision.to_vec(),
        // A frame that announces 4 GiB.
        [&[0xff_u8; 4][..], decision].concat(),
        whole(json!({"do": "print", "line": DECISION})),
        whole(json!(["write", DECISION])),
        whole(json!({"do": "write", "line": "hello"})),
        whole(json!({"do": "write", "line": ""})),
        whole(json!({"do": "write", "line": "{}"})),
        line(json!([list])),
        line(json!({"hookSpecificOutput": list})),
        line(json!({"hookSpecificOutput": undecided})),
        line(json!({"hookSpecificOutput": vague})),
        whole(json!({"do": "write", "line": format!("{DECISION}\n{DECISION}")})),
        whole(json!({"do": "write", "line": DECISION.replace("PermissionRequest", "PreToolUse")})),
        whole(json!({"do": "release"})),
    ];
    let ends_there = [Vec::new(), b"\0\0".to_vec(), partial];
    let cases = cases.into_iter().map(|bytes| (bytes, false));
    for (bytes, cut) in cases.chain(ends_there.map(|bytes| (bytes, true))) {
        let state = State::new();
        let listener = listen(&state);
        let hook = Hook::start(state.path(), &question("ls"));
        let mut stream = accept(&listener);
        receive(&mut stream).unwrap();
        // The hook may be gone before the last byte.
        let _ = stream.write_all(&bytes);
        // Only what is incomplete may need the end of the connection: with it,
        // a hook that was about to print would leave silently as well.
        let open = (!cut).then_some(stream);
        hook.finish().assert_silent();
        drop(open);
    }
}

#[test]
fn a_decision_is_printed_exactly_and_confirmed() {
    let state = State::new();
    let (mut hook, mut stream) = held(&state);
    std::thread::sleep(Duration::from_millis(1_200));
    assert!(hook.is_running(), "it waits as long as it takes");
    send(&mut stream, &json!({"do": "write", "line": DECISION}));
    assert_eq!(receive(&mut stream), Some(json!({"did": "writing"})));
    assert_eq!(receive(&mut stream), Some(json!({"did": "written"})));
    assert_eq!(receive(&mut stream), None);
    let left = hook.finish();
    assert_eq!(left.code, Some(0));
    assert_eq!(left.stdout, format!("{DECISION}\n").into_bytes());
    assert!(left.stderr.is_empty());
}

#[test]
fn a_daemon_that_dies_leaves_no_answer() {
    // While waiting, and with the order sent but nobody there to hear about it.
    for order in [None, Some(json!({"do": "write", "line": DECISION}))] {
        let state = State::new();
        let (hook, mut stream) = held(&state);
        if let Some(order) = &order {
            hook.signal("STOP");
            send(&mut stream, order);
        }
        drop(stream);
        if order.is_some() {
            hook.signal("CONT");
        }
        hook.finish().assert_silent();
    }
}

#[test]
fn signals_end_it_silently() {
    for name in ["TERM", "INT", "HUP", "QUIT"] {
        let state = State::new();
        let (hook, mut stream) = held(&state);
        hook.signal(name);
        let left = json!({"did": "left", "why": "stopped"});
        assert_eq!(receive(&mut stream), Some(left), "{name}");
        // Too late: this decision may no longer be printed.
        let _ = stream.write_all(b"\0\0\0\0");
        hook.finish().assert_silent();
    }
}

#[test]
fn a_signal_beats_an_order_that_arrived_with_it() {
    let state = State::new();
    let (hook, mut stream) = held(&state);
    hook.signal("STOP");
    send(&mut stream, &json!({"do": "write", "line": DECISION}));
    hook.signal("TERM");
    hook.signal("CONT");
    let left = json!({"did": "left", "why": "stopped"});
    assert_eq!(receive(&mut stream), Some(left));
    hook.finish().assert_silent();
}

#[test]
fn it_leaves_when_nobody_reads_its_output() {
    let state = State::new();
    let (mut hook, mut stream) = held(&state);
    drop(hook.child.stdout.take());
    let left = json!({"did": "left", "why": "output_closed"});
    assert_eq!(receive(&mut stream), Some(left));
    hook.finish().assert_silent();
}

#[test]
fn it_leaves_when_the_agent_is_killed() {
    let state = State::new();
    let listener = listen(&state);
    // The shell plays the agent and is killed; its hook must notice.
    let script = r#"exec 3<&0; "$0" hook claude --state "$1" <&3 & exec 3<&-; wait"#;
    let mut agent = Command::new("sh")
        .env_clear()
        .args(["-c", script])
        .arg(hook_support::program())
        .arg(state.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = agent.stdin.take().unwrap();
    stdin
        .write_all(question("ls").to_string().as_bytes())
        .unwrap();
    drop(stdin);
    let mut stream = accept(&listener);
    let hello = receive(&mut stream).unwrap();
    assert_eq!(hello["parents"][0]["pid"], agent.id());
    if cfg!(target_os = "linux") {
        assert_eq!(hello["parents"][0]["name"], "sh");
    }
    send(&mut stream, &json!({"do": "hold"}));
    agent.kill().unwrap();
    agent.wait().unwrap();
    let killed = Instant::now();
    let left = json!({"did": "left", "why": "parent_gone"});
    assert_eq!(receive(&mut stream), Some(left));
    assert!(killed.elapsed() < Duration::from_secs(2));
    // Both pipes end, so the hook has ended too, without a word.
    let mut output = Vec::new();
    agent.stdout.unwrap().read_to_end(&mut output).unwrap();
    agent.stderr.unwrap().read_to_end(&mut output).unwrap();
    assert!(output.is_empty());
}

#[test]
fn a_question_travels_whole_and_with_its_origin() {
    let state = State::new();
    let listener = listen(&state);
    let mut command = Hook::command(state.path());
    command
        .env("HERDR_PANE_ID", "w1:p1")
        .env("HC_TERMINAL_ID", "t7")
        .env("CLAUDE_PID", "42")
        .env("CLAUDE_CODE_MESSAGING_TOKEN", "secret")
        .env("HERDR_ACCESS_TOKEN", "secret")
        .env("ANTHROPIC_API_KEY", "secret");
    let input = question("echo '質問'\n\u{1b}[31m");
    let hook = Hook::start_with(command, input.to_string().as_bytes());
    let hello = receive(&mut accept(&listener)).unwrap();
    assert_eq!(hello["v"], 1);
    assert_eq!(hello["event"], "PermissionRequest");
    assert_eq!(hello["payload"], input);
    assert_eq!(
        hello["env"],
        json!({"HERDR_PANE_ID": "w1:p1", "HC_TERMINAL_ID": "t7", "CLAUDE_PID": "42"})
    );
    assert_eq!(hello["pid"], hook.child.id());
    assert_eq!(hello["parents"][0]["pid"], std::process::id());
    if cfg!(target_os = "linux") {
        assert!(hello["started"].is_u64());
        assert_eq!(hello["parents"][0]["print"], false);
    }
    hook.finish().assert_silent();
}

#[test]
fn other_events_say_only_which_call_they_mean_and_do_not_wait() {
    let state = State::new();
    let listener = listen(&state);
    let mut input = event("PostToolUse", "ls");
    input["tool_response"] = json!({"stdout": "private output"});
    input["prompt_id"] = json!("p1");
    input["tool_use_id"] = json!("t1");
    input["prompt"] = json!("private prompt");
    input["last_assistant_message"] = json!("private words");
    let hook = Hook::start(state.path(), &input);
    let mut stream = accept(&listener);
    let hello = receive(&mut stream).unwrap();
    let expected = json!({
        "hook_event_name": "PostToolUse",
        "session_id": hook_support::SESSION,
        "prompt_id": "p1",
        "tool_use_id": "t1",
        "tool_name": "Bash",
        "tool_input": {"command": "ls", "description": "質問"},
    });
    assert_eq!(hello["payload"], expected);
    // It is gone although nothing was answered.
    assert_eq!(receive(&mut stream), None);
    hook.finish().assert_silent();
}

#[test]
fn it_does_not_wait_where_waiting_would_stop_the_agent() {
    // `claude -p`, seen from its arguments when the environment does not say.
    let printing = {
        let mut command = Command::new("sh");
        command
            .env_clear()
            .arg0("claude")
            .args(["-c", r#""$0" hook claude --state "$1"; :"#])
            .arg(hook_support::program());
        command
    };
    let state = State::new();
    let listener = listen(&state);
    let mut embedded = Hook::command(state.path());
    embedded.env("CLAUDE_CODE_ENTRYPOINT", "sdk-cli");
    let mut variants = vec![(embedded, question("ls"))];
    if cfg!(target_os = "linux") {
        let mut printing = printing;
        printing
            .arg(state.path())
            .args(["--print", "do it"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        variants.push((printing, question("ls")));
    }
    for (command, input) in variants {
        let hook = Hook::start_with(command, input.to_string().as_bytes());
        let mut stream = accept(&listener);
        assert!(receive(&mut stream).is_some());
        assert_eq!(receive(&mut stream), None);
        let left = hook.finish();
        left.assert_silent();
        assert!(left.after < Duration::from_millis(900), "{:?}", left.after);
    }
}

/// A subagent's dialog appears only after the hook has ended.
#[test]
fn a_hidden_dialog_never_waits_for_a_stuck_daemon() {
    let mut subagent = question("ls");
    subagent["agent_id"] = json!("a1b2");
    for held in [false, true] {
        let state = State::new();
        let listener = listen(&state);
        let hook = Hook::start(state.path(), &subagent);
        let mut stream = accept(&listener);
        receive(&mut stream).unwrap();
        let allowed = if held {
            for _ in 0..3 {
                send(&mut stream, &json!({"do": "hold"}));
                std::thread::sleep(Duration::from_millis(500));
            }
            Duration::from_secs(8)
        } else {
            Duration::from_millis(900)
        };
        let left = hook.finish();
        left.assert_silent();
        assert!(left.after < allowed, "{held}: {:?}", left.after);
        assert!(!held || left.after > Duration::from_secs(5));
    }
}

#[test]
fn unusable_input_is_dropped() {
    let state = State::new();
    let listener = listen(&state);
    listener.set_nonblocking(true).unwrap();
    let mut large = question("ls");
    large["tool_input"]["command"] = json!("x".repeat(8 * 1024 * 1024));
    let mut nameless = question("ls");
    nameless["hook_event_name"] = json!(7);
    for input in [
        String::new(),
        "not json".to_owned(),
        "[]".to_owned(),
        format!("{} trailing", question("ls")),
        nameless.to_string(),
        large.to_string(),
    ] {
        Hook::start_with(Hook::command(state.path()), input.as_bytes())
            .finish()
            .assert_silent();
    }
    assert!(listener.accept().is_err(), "nothing may have been reported");
}

#[test]
fn wrong_arguments_are_silent_too() {
    for arguments in [&["hook"][..], &["hook", "codex"], &["hook", "claude", "-x"]] {
        let mut command = Command::new(hook_support::program());
        command
            .args(arguments)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        Hook::start_with(command, b"{}").finish().assert_silent();
    }
}
