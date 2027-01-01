//! The real program: it starts, answers its commands, and ends in good order.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod codex_support;
mod http_support;
mod program_support;

use http_support::{Client, Phone, device::link};
use program_support::{Host, Running};
use serde_json::{Value, json};
use std::{
    fs,
    net::{TcpListener, TcpStream},
    os::unix::{fs::PermissionsExt as _, net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    time::Duration,
};
use yebisu_bell::source::codex;
use yebisu_bell_core::{card::Card, id::HostId, trust::Level};

const HERE: &str = "name = \"box\"\nlisten = \"127.0.0.1:0\"\n";

fn stderr(output: &std::process::Output) -> String {
    let text = String::from_utf8(output.stderr.clone()).unwrap();
    assert_eq!(text.lines().count(), 1, "one clear line: {text}");
    text
}

#[test]
fn it_runs_once_says_how_it_is_and_stops_when_told() {
    let host = Host::new(HERE);
    let (down, well) = host.json("status");
    assert_eq!((down, well), (json!({ "v": 1, "running": false }), false));
    assert!(stderr(&host.run("devices")).contains("not running"));

    let running = host.serve();
    let (status, well) = host.json("status");
    assert_eq!(status["running"], true);
    assert_eq!(
        (&status["name"], &status["trial"]),
        (&json!("box"), &json!(false))
    );
    // The installer compares the one, a week's report shows the other.
    assert_eq!(status["version"], yebisu_bell::VERSION);
    let version = format!("yebisu-bell {}\n", yebisu_bell::VERSION);
    assert_eq!(host.run("--version").stdout, version.as_bytes());
    assert_eq!(status["push_key"]["state"], "missing");
    assert!(!well, "a closed app hears nothing without a key");
    assert!(
        status["addresses"][0]
            .as_str()
            .unwrap()
            .starts_with("https://127.0.0.1:")
    );
    assert_eq!(host.json("devices"), (json!([]), true));

    let second = host.run("serve");
    assert!(!second.status.success());
    assert!(stderr(&second).contains("another yebisu-bell uses this state directory"));
    assert_eq!(host.json("status").0["started_ms"], status["started_ms"]);

    for name in ["bell.sock", "control.sock"] {
        let mode = fs::metadata(host.state().join(name))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{name}");
    }
    running.signal("TERM");
    let (took, well) = running.ended();
    assert!(well && took < Duration::from_secs(4), "{took:?}");
    assert_eq!(host.events(), ["start", "stop"]);
}

#[test]
fn a_killed_run_leaves_nothing_in_the_way_of_the_next() {
    let host = Host::new(HERE);
    let running = host.serve();
    running.signal("KILL");
    running.ended();
    assert_eq!(host.json("status").0["running"], false);
    let running = host.serve();
    assert_eq!(host.json("status").0["running"], true);
    running.signal("INT");
    assert!(running.ended().1);
    assert_eq!(host.events(), ["start", "start", "stop"]);
}

#[test]
fn what_is_wrong_with_the_state_directory_or_the_port_is_said_in_one_line() {
    let host = Host::new("name = \"box\"\nlissen = \"127.0.0.1:0\"\n");
    let complaint = stderr(&host.run("serve"));
    assert!(
        complaint.contains("config.toml") && complaint.contains("lissen"),
        "{complaint}"
    );

    let host = Host::new("role = \"satellite\"\n");
    fs::write(host.state().join("link.json"), "{}").unwrap();
    let complaint = stderr(&host.run("serve"));
    assert!(complaint.contains("link.json"), "{complaint}");

    let host = Host::new(HERE);
    fs::set_permissions(host.state(), fs::Permissions::from_mode(0o755)).unwrap();
    let complaint = stderr(&host.run("serve"));
    assert!(complaint.contains("chmod 700"), "{complaint}");
    fs::set_permissions(host.state(), fs::Permissions::from_mode(0o700)).unwrap();

    let taken = TcpListener::bind("127.0.0.1:0").unwrap();
    let host = Host::new(&format!("listen = \"{}\"\n", taken.local_addr().unwrap()));
    let complaint = stderr(&host.run("serve"));
    assert!(complaint.contains("listen on 127.0.0.1:"), "{complaint}");
    assert_eq!(
        host.events(),
        ["start", "stop"],
        "the record still ends well"
    );
}

/// Before it has joined a hub, a satellite runs, says so, and holds no agent up.
#[test]
fn a_satellite_without_a_hub_runs_and_says_so() {
    let host = Host::new("role = \"satellite\"\nname = \"mini\"\n");
    let running = host.serve();
    let (status, well) = host.json("status");
    assert_eq!(status["hub"], json!({ "state": "not_joined" }));
    assert_eq!(status["push_key"], json!({ "state": "at_hub" }));
    assert!(!well);
    let text = String::from_utf8(host.run("status").stdout).unwrap();
    assert!(
        text.contains("yebisu-bell join -") && !text.contains("push key"),
        "{text}"
    );
    assert_eq!(host.json("devices").0, json!([]));
    assert!(!host.run("ask-test").status.success());
    running.signal("TERM");
    let (took, well) = running.ended();
    assert!(well && took < Duration::from_secs(4), "{took:?}");
    assert_eq!(host.events(), ["start", "stop"]);
}

#[test]
fn a_push_key_that_cannot_be_used_does_not_stop_the_program() {
    let host = Host::new(HERE);
    fs::create_dir(host.state().join("apns")).unwrap();
    fs::write(host.state().join("apns/config.json"), "{}").unwrap();
    assert!(!host.run("apns check").status.success());
    let running = host.serve();
    let (status, well) = host.json("status");
    assert_eq!(status["push_key"]["state"], "unusable");
    assert!(!well);
    drop(running);
}

/// `yebisu-bell pair`, and a phone that uses the code.
/// Strangers take every connection there is while the program has as few file
/// descriptors as launchd gives, and may not have more.
#[test]
fn a_crowd_at_the_port_takes_nothing_from_the_hooks() {
    let host = Host::new(HERE);
    let plain = host.command(["serve"]);
    let mut limited = Command::new("/bin/sh");
    limited
        .args(["-c", "ulimit -n 256; exec \"$0\" serve"])
        .arg(plain.get_program())
        .env_clear()
        .envs(
            plain
                .get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut running = Running::of(limited.spawn().unwrap());
    assert!(running.line().contains("runs as"));
    let address = host.json("status").0["addresses"][0].clone();
    let address = address.as_str().unwrap().strip_prefix("https://").unwrap();
    let connect = |_| TcpStream::connect(address).unwrap();
    let crowd: Vec<TcpStream> = (0..600).map(connect).collect();
    std::thread::sleep(Duration::from_millis(500));
    // As many hooks as may connect at once, and the commands, still get in.
    let socket = host.state().join("bell.sock");
    let hook = |_| UnixStream::connect(&socket).unwrap();
    let hooks: Vec<UnixStream> = (0..128).map(hook).collect();
    for _ in 0..3 {
        assert_eq!(host.json("status").0["running"], true);
    }
    drop((crowd, hooks));
    running.signal("TERM");
    assert!(running.ended().1);
}

async fn claim(host: &Host, seed: u8) -> (Running, Phone, String) {
    let mut command = host.command(["pair", "--json"]);
    let mut pair = Running::of(command.stdin(Stdio::piped()).spawn().unwrap());
    let code = pair.next();
    assert_eq!(code["is"], "code");
    let (token, fingerprint) = link(code["link"].as_str().unwrap());
    let address = code["address"]
        .as_str()
        .unwrap()
        .strip_prefix("https://")
        .unwrap();
    let pin: Vec<u8> = (0..32)
        .map(|at| u8::from_str_radix(&fingerprint[at * 2..at * 2 + 2], 16).unwrap())
        .collect();
    let client = Client::new(address.parse().unwrap(), pin.try_into().unwrap());
    let mut phone = Phone::new(seed, client);
    let hub = host.json("status").0["host"].as_str().unwrap().to_owned();
    phone.hub = HostId::parse(&hub).unwrap();
    let claimed = phone
        .client
        .post("/v1/pair/claim", &phone.claim_body(&token))
        .await
        .ok();
    assert_eq!(
        pair.next(),
        json!({ "is": "claimed", "name": format!("iPhone {seed}"), "kind": "phone" })
    );
    (pair, phone, claimed["code"].as_str().unwrap().to_owned())
}

async fn paired(host: &Host, seed: u8) -> Phone {
    let (mut pair, mut phone, digits) = claim(host, seed).await;
    // As the phone shows them.
    pair.type_in(&format!("{} {}\n", &digits[..3], &digits[3..]));
    let done = pair.next();
    assert_eq!(done["is"], "paired");
    phone.device = serde_json::from_value(done["device"].clone()).unwrap();
    assert!(pair.ended().1);
    phone.sign_in().await;
    phone
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_is_paired_by_its_digits_and_revoked_by_its_name() {
    let host = Host::new(HERE);
    let _running = host.serve();
    let mut phone = paired(&host, 1).await;
    let (devices, _) = host.json("devices");
    assert_eq!(devices[0]["device"], json!(phone.device));
    assert_eq!(devices[0]["push"], "no_token");

    for typed in ["000000\n", "yes\n", "\n"] {
        let (mut pair, _, digits) = claim(&host, 2).await;
        assert_ne!(digits, "000000");
        pair.type_in(typed);
        assert!(!pair.ended().1, "{typed:?}");
    }
    // Interrupted: the code is void at once.
    let (pair, _, _) = claim(&host, 3).await;
    pair.signal("INT");
    pair.ended();
    assert_eq!(host.json("devices").0.as_array().unwrap().len(), 1);

    assert!(!host.run("revoke nobody").status.success());
    let (revoked, well) = {
        let output = host
            .command(["revoke", "iPhone 1", "--json"])
            .output()
            .unwrap();
        (
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            output.status.success(),
        )
    };
    assert_eq!(
        (revoked, well),
        (json!({ "is": "revoked", "devices": [phone.device] }), true)
    );
    assert_eq!(host.json("devices").0, json!([]));
    assert_eq!(
        phone.client.get("/v1/state", &phone.token).await.status,
        401
    );
    phone.token.clear();
    let events = host.events();
    assert_eq!(events, ["start", "device_paired", "device_revoked"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_test_question_takes_the_whole_way_and_stays_out_of_the_report() {
    let host = Host::new(HERE);
    let running = host.serve();
    let phone = paired(&host, 1).await;
    let ask = || Running::of(host.command(["ask-test", "--json"]).spawn().unwrap());
    let mut test = ask();
    let question = test.next()["question"].clone();
    assert!(!host.run("ask-test").status.success(), "one at a time");
    let state = phone.state().await;
    let card: Card = serde_json::from_value(state["cards"][0].clone()).unwrap();
    assert_eq!(json!(card.question), question);
    let answer = phone.press(&card, "allow", Level::Unlocked, 1);
    assert_eq!(phone.answer(&answer).await["result"], "applied");
    let over = test.next();
    assert_eq!(
        (&over["is"], &over["question"]),
        (&json!("test_over"), &question)
    );
    assert_eq!(over["answered"]["choice"], "allow");
    assert_eq!(over["devices"][0]["device"], "iPhone 1");
    assert_eq!(over["devices"][0]["reason"], "no_token");
    assert!(test.ended().1);

    // Taken back with Ctrl-C.
    let mut test = ask();
    test.next();
    test.signal("INT");
    test.ended();

    let (report, _) = host.json("report");
    assert_eq!(
        (&report["questions"], &report["excluded"]["test"]),
        (&json!(0), &json!(2))
    );
    running.signal("TERM");
    assert!(running.ended().1);
    let events = host.events();
    for event in [
        "committed",
        "handed_over",
        "answer_decided",
        "resumed",
        "stop",
    ] {
        assert_eq!(
            events.iter().filter(|known| *known == event).count(),
            1,
            "{event}"
        );
    }
    let sources: Vec<_> = host
        .record()
        .iter()
        .filter_map(|line| line["source"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(sources, ["ask_test", "ask_test"]);
}

/// Something that `ps` calls `codex`, in front of a terminal in `folder`.
async fn terminal_with_codex(folder: &Path) -> Child {
    let line = format!(
        "cd '{}'; exec -a codex bash -c 'sleep 600; :'",
        folder.display()
    );
    let line = format!("bash -c \"{line}\"");
    let mut command = Command::new("script");
    if cfg!(target_os = "linux") {
        command.args(["-qfc", &line, "/dev/null"]);
    } else {
        command.args(["-q", "/dev/null", "/bin/sh", "-c", &line]);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null());
    let script = command.spawn().unwrap();
    let sits = |seat: &codex::Seat| seat.folder.as_deref() == Some(folder);
    while !codex::of_this_host()().await.unwrap().iter().any(sits) {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    script
}

/// From Codex to the phone and back, through the whole program.
#[tokio::test(flavor = "multi_thread")]
async fn a_phone_answers_codex_only_while_a_terminal_shows_the_question() {
    let host = Host::new(HERE);
    let home = host.state().join(".codex");
    let listener = codex_support::listen(&home);
    let work = host.state().canonicalize().unwrap();
    let mut terminal = terminal_with_codex(&work).await;
    let running = host.serve();
    let phone = paired(&host, 1).await;
    let mut server = codex_support::meet(&listener).await;
    let list = server.call("thread/loaded/list").await;
    server.reply(&list, json!({ "data": [] })).await;
    server.started(None).await;
    server.waits(true).await;
    let resume = server.call("thread/resume").await;
    server.reply(&resume, json!({ "cwd": work })).await;

    let shown = async |name: &str| loop {
        let state = phone.state().await;
        if let Some(card) = state["cards"].get(0) {
            let card: Card = serde_json::from_value(card.clone()).unwrap();
            assert_eq!(card.agent, "codex", "{name}");
            return card;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    server.command(json!(4), "a").await;
    let card = shown("a").await;
    let allow = phone.press(&card, "c1", Level::Unlocked, 1);
    let asks = async {
        let answer = json!({ "id": 4, "result": { "decision": "accept" } });
        assert_eq!(server.next().await, answer);
        server.resolved(json!(4)).await;
        server.item("a", "completed").await;
    };
    let (answered, ()) = tokio::join!(phone.answer(&allow), asks);
    assert_eq!(answered["result"], "applied");

    server.command(json!(5), "b").await;
    let card = shown("b").await;
    terminal.kill().unwrap();
    terminal.wait().unwrap();
    let allow = phone.press(&card, "c1", Level::Unlocked, 2);
    // The program may notice before the answer comes, or because of it.
    assert_ne!(phone.answer(&allow).await["result"], "applied");
    server.silent().await;

    running.signal("TERM");
    assert!(running.ended().1);
    let waits: Vec<_> = host.record();
    let waits = waits.iter().filter(|line| line["event"] == "wait");
    let sources: Vec<_> = waits.map(|line| line["source"].as_str().unwrap()).collect();
    assert_eq!(sources, ["codex", "codex"]);
}
