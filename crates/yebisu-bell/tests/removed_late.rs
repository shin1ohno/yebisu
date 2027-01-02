//! What was under way for a device when it was removed, with real programs:
//! once `revoke` has said that all is well, nothing of it reaches an agent.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;
mod http_support;
mod link_support;
mod program_support;
mod support;

use http_support::{Phone, eventually};
use link_support::{
    Asking, Fleet, Site, finishing, free_port, hub_config, join, paired, press, satellite_config,
    way::Way,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use support::{core::Core, herdr1::Herdr1};
use tokio::{task::JoinSet, time::sleep};

/// What `yebisu-bell revoke` says, and whether all is well.
fn revoke(hub: &Site) -> (String, bool) {
    let done = hub.host.command(["revoke", "iPhone 1"]).output().unwrap();
    let text = [done.stdout, done.stderr].concat();
    (String::from_utf8(text).unwrap(), done.status.success())
}

/// A file that keeps everybody waiting who opens it, like one on a disk that
/// does not answer. Linux has leases for that.
#[cfg(target_os = "linux")]
mod stuck {
    use std::{
        io::{BufRead as _, BufReader},
        path::Path,
        process::{Child, Command, Stdio},
    };

    /// Also writes a line, because a file without news is not opened.
    const LEASE: &str = r#"
import fcntl, signal, sys, time
signal.signal(signal.SIGIO, signal.SIG_IGN)
file = open(sys.argv[1], "a")
for _ in range(500):
    try:
        fcntl.fcntl(file, fcntl.F_SETLEASE, fcntl.F_WRLCK)
        break
    except BlockingIOError:
        time.sleep(0.01)
else:
    sys.exit("no lease")
file.write('{"type":"mode","mode":"normal"}\n')
file.flush()
print("held", flush=True)
sys.stdin.read()
"#;

    pub struct Stuck(Child);

    impl Stuck {
        pub fn on(file: &Path) -> Self {
            let mut holder = Command::new("python3")
                .args(["-c", LEASE])
                .arg(file)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut said = String::new();
            let mut out = BufReader::new(holder.stdout.take().unwrap());
            out.read_line(&mut said).unwrap();
            assert_eq!(said, "held\n");
            Self(holder)
        }

        /// Everybody who waits goes on.
        pub fn free(mut self) {
            drop(self.0.stdin.take());
            self.0.wait().unwrap();
        }
    }
}

/// The disk holds up the last look at the transcript, and meanwhile the device
/// is removed.
#[cfg(target_os = "linux")]
async fn an_answer_waits_for_the_disk(far: bool) {
    let fleet = Fleet::new(if far { &["mini"] } else { &[] }).await;
    let site = if far {
        &fleet.satellites[0]
    } else {
        &fleet.hub
    };
    let asking = Asking::new(&site.host.state(), "echo late");
    let card = fleet.card("echo late").await;
    let stuck = stuck::Stuck::on(asking.agent.transcript());
    let answer = json!(press(&fleet.phone, &card, "allow", 1));
    let agent = tokio::spawn(finishing(asking));
    let client = fleet.phone.client.clone();
    let pressing = tokio::spawn(async move { client.post("/v1/answer", &answer).await });
    eventually("the answer is accepted", || {
        !site.lines("committed", card.question).is_empty()
    })
    .await;
    sleep(Duration::from_millis(300)).await;
    let (said, well) = revoke(&fleet.hub);
    assert!(well, "{said}");
    stuck.free();
    assert_eq!(agent.await.unwrap().is(), None);
    pressing.await.unwrap();
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn no_answer_of_a_removed_device_follows_a_slow_look() {
    an_answer_waits_for_the_disk(false).await;
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn no_answer_of_a_removed_device_follows_a_slow_look_at_a_linked_host() {
    an_answer_waits_for_the_disk(true).await;
}

/// The hook has printed the answer, and the agent stands still, as with Ctrl-Z: it
/// takes the answer when it goes on, whatever happened meanwhile.
async fn an_agent_takes_the_printed_answer_late(far: bool) {
    let fleet = Fleet::new(if far { &["mini"] } else { &[] }).await;
    let site = if far {
        &fleet.satellites[0]
    } else {
        &fleet.hub
    };
    let asking = Asking::new(&site.host.state(), "echo late");
    let card = fleet.card("echo late").await;
    let answer = json!(press(&fleet.phone, &card, "allow", 1));
    let told = fleet.phone.client.post("/v1/answer", &answer).await.json();
    assert_eq!(told["result"], "unknown");
    let (said, well) = revoke(&fleet.hub);
    let words = if far {
        "NOT CONFIRMED by mini"
    } else {
        "NOT OVER on this host"
    };
    assert!(!well && said.contains(words), "{said}");
    assert_eq!(finishing(asking).await.is(), Some("allow"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_says_that_an_agent_may_still_take_an_answer() {
    an_agent_takes_the_printed_answer_late(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_says_that_an_agent_of_a_linked_host_may_still_take_an_answer() {
    an_agent_takes_the_printed_answer_late(true).await;
}

/// Nobody knows after a restart what the run before had given to whom.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_soon_after_a_restart_does_not_promise_too_much() {
    let (mut hub, herdr, phone) = hub_with_herdr().await;
    herdr.state().slow = ("pane.send_input", Duration::from_secs(8));
    let _sending = send(&phone, 1).await;
    let asked = |method: &str| herdr.state().asked.iter().any(|asked| asked.0 == method);
    eventually("the text is on its way", || asked("pane.send_input")).await;
    hub.stop("KILL");
    hub.start();
    let (said, well) = revoke(&hub);
    assert!(!well && said.contains("was started less than"), "{said}");
    eventually("the text is typed all the same", || {
        !herdr.state().typed.is_empty()
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_confirms_nothing_soon_after_its_restart() {
    let mut fleet = Fleet::new(&["mini"]).await;
    fleet.satellites[0].stop("TERM");
    fleet.satellites[0].start();
    fleet.connected().await;
    let (said, well) = revoke(&fleet.hub);
    assert!(!well && said.contains("NOT CONFIRMED by mini"), "{said}");
    assert!(said.contains("Look at the agents there"), "{said}");
    // It has the removal on disk all the same, whatever happens to it now.
    let link = fleet.satellites[0].host.state().join("link.json");
    let link: Value = serde_json::from_slice(&std::fs::read(link).unwrap()).unwrap();
    assert!(
        link["barred"]
            .to_string()
            .contains(&fleet.phone.device.to_string()),
        "{link}"
    );
}

/// An answer can be on its way to a host that has just lost its connection.
#[tokio::test(flavor = "multi_thread")]
async fn a_host_that_was_connected_a_moment_ago_has_not_confirmed() {
    let mut fleet = Fleet::new(&["mini"]).await;
    fleet.satellites[0].stop("TERM");
    let (said, well) = revoke(&fleet.hub);
    assert!(!well && said.contains("NOT CONFIRMED by mini"), "{said}");
}

/// The input of the one agent whose terminal can be opened.
async fn input_of(phone: &Phone) -> String {
    let began = Instant::now();
    loop {
        let state = phone.state().await;
        let hosts = state["hosts"].as_array().unwrap();
        let mut agents = hosts
            .iter()
            .flat_map(|host| host["agents"].as_array().unwrap());
        if let Some(agent) = agents.find(|agent| agent["terminal"] == true) {
            assert_eq!(phone.elevate().await.status, 200);
            return format!("/v1/agents/{}/input", agent["id"].as_str().unwrap());
        }
        assert!(began.elapsed() < Duration::from_secs(20), "{state}");
        sleep(Duration::from_millis(50)).await;
    }
}

/// Sends the texts one after another and waits for none of them.
async fn send(phone: &Phone, texts: usize) -> JoinSet<u16> {
    let path = input_of(phone).await;
    let mut sending = JoinSet::new();
    for number in 0..texts {
        let (client, token, path) = (phone.client.clone(), phone.token.clone(), path.clone());
        let body = json!({ "text": format!("yes-{number}") });
        sending.spawn(async move { client.post_as(&path, &token, &body).await.status });
        sleep(Duration::from_millis(40)).await;
    }
    sending
}

/// What had been typed when `revoke` was done, and what was typed after that.
async fn typed(herdr: &Herdr1, revoked: Instant) -> (Vec<Value>, Vec<Value>) {
    sleep(Duration::from_secs(6)).await;
    let all = herdr.state().typed.clone();
    let (before, after): (Vec<_>, Vec<_>) = all.into_iter().partition(|(at, _)| *at < revoked);
    let what = |typed: Vec<(Instant, Value)>| typed.into_iter().map(|(_, what)| what).collect();
    (what(before), what(after))
}

/// A hub with an old Herdr on it.
async fn hub_with_herdr() -> (Site, Herdr1, Phone) {
    let mut hub = Site::new(&hub_config(free_port()));
    let herdr = Herdr1::start(&hub.host.state().join(".config/herdr"));
    hub.start();
    let phone = paired(&hub, 1).await;
    (hub, herdr, phone)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_terminal_gets_no_text_of_a_removed_device() {
    let (hub, herdr, phone) = hub_with_herdr().await;
    herdr.state().slow = ("pane.", Duration::from_millis(700));
    let mut sending = send(&phone, 2).await;
    // While it is asked for its pane. The text would come two questions later.
    sleep(Duration::from_millis(200)).await;
    let (said, well) = revoke(&hub);
    let revoked = Instant::now();
    assert!(well, "{said}");
    assert_eq!(typed(&herdr, revoked).await, (vec![], vec![]));
    while let Some(told) = sending.join_next().await {
        assert_eq!(told.unwrap(), 401);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removal_waits_for_the_text_that_a_terminal_already_has() {
    let (hub, herdr, phone) = hub_with_herdr().await;
    herdr.state().slow = ("pane.", Duration::from_millis(1_000));
    let _sending = send(&phone, 2).await;
    let asked = |method: &str| herdr.state().asked.iter().any(|asked| asked.0 == method);
    eventually("the text is on its way", || asked("pane.send_input")).await;
    let (said, well) = revoke(&hub);
    let revoked = Instant::now();
    assert!(well, "{said}");
    let first = vec![json!("yes-0")];
    assert_eq!(typed(&herdr, revoked).await, (first, vec![]));
}

/// The command does not wait for ever, and then it says what may still happen.
#[tokio::test(flavor = "multi_thread")]
async fn a_removal_says_that_a_terminal_still_has_a_text() {
    let (hub, herdr, phone) = hub_with_herdr().await;
    herdr.state().slow = ("pane.send_input", Duration::from_secs(60));
    let _sending = send(&phone, 1).await;
    let asked = |method: &str| herdr.state().asked.iter().any(|asked| asked.0 == method);
    eventually("the text is on its way", || asked("pane.send_input")).await;
    let (said, well) = revoke(&hub);
    assert!(!well && said.contains("NOT OVER on this host"), "{said}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linked_host_types_nothing_that_waits_for_a_removed_device() {
    let address = free_port();
    let hub = Site::started(&hub_config(address));
    let phone = paired(&hub, 1).await;
    let way = Way::to(address).await;
    let config = satellite_config("mini", way.address) + "[link]\ntyping = true\n";
    let mut site = Site::new(&config);
    let herdr = Herdr1::start(&site.host.state().join(".config/herdr"));
    join(&hub, &site);
    site.start();
    let fleet = Fleet {
        hub,
        address,
        satellites: vec![site],
        ways: vec![way],
        phone,
    };
    fleet.connected().await;
    herdr.state().slow = ("pane.", Duration::from_millis(700));
    let _sending = send(&fleet.phone, 3).await;
    sleep(Duration::from_millis(200)).await;
    let (said, well) = revoke(&fleet.hub);
    let revoked = Instant::now();
    // It confirms only when the first one has stopped.
    assert!(well && !said.contains("mini"), "{said}");
    assert_eq!(typed(&herdr, revoked).await, (vec![], vec![]));
}

/// The new Herdr gets each key by itself, with a look at its agent before it.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_list_of_keys_stops_with_the_removal() {
    let mut hub = Site::new(&hub_config(free_port()));
    let core = Core::start(&hub.host.state().join("core"));
    let config = hub.host.state().join(".config/herdr-core");
    std::fs::create_dir_all(&config).unwrap();
    let socket = format!("socket = {:?}\n", core.socket);
    std::fs::write(config.join("config.toml"), socket).unwrap();
    hub.start();
    let phone = paired(&hub, 1).await;
    let path = input_of(&phone).await;
    let (client, token) = (phone.client.clone(), phone.token.clone());
    let body = json!({ "keys": vec!["y"; 64] });
    tokio::spawn(async move { client.post_as(&path, &token, &body).await.status });
    let typed = || core.state().typed.len();
    eventually("the first keys are typed", || typed() >= 3).await;
    let (said, well) = revoke(&hub);
    let then = typed();
    assert!(well, "{said}");
    assert!((3..64).contains(&then), "{then}");
    sleep(Duration::from_secs(3)).await;
    assert_eq!(typed(), then);
}
