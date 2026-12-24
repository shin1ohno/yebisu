//! Review of the runner itself: its fake Claude Code, Apple and attacker, and
//! its exit code. Broken programs are small scripts around the reference.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::net::{Ipv4Addr, SocketAddr};
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use http_body_util::{BodyExt as _, Full};
use hyper::body::Bytes;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioExecutor, TokioIo};
use serde_json::json;
use tokio::net::{TcpListener, TcpStream};
use yebisu_bell_trial::apns::Provider;
use yebisu_bell_trial::apple::Apple;
use yebisu_bell_trial::attack::probe;
use yebisu_bell_trial::book::{Book, unix_ms};
use yebisu_bell_trial::client::Client;
use yebisu_bell_trial::schedule::Probe;
use yebisu_bell_trial::trial::Bench;
use yebisu_bell_trial::wire::frame::{b64, uuid};
use yebisu_bell_trial::wire::keys::{Key, random};
use yebisu_bell_trial::world::World;
use yebisu_bell_trial::{cases, mutants};

#[allow(dead_code, reason = "the reference program uses all of it")]
#[path = "../src/reference/der.rs"]
mod der;

const REFERENCE: &str = env!("CARGO_BIN_EXE_yebisu-bell-reference");
const TRIAL: &str = env!("CARGO_BIN_EXE_yebisu-bell-trial");

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("ybr-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    /// A program under test: a script in which `$REFERENCE` is the honest one.
    fn program(&self, script: &str) -> PathBuf {
        let path = self.0.join("program.sh");
        std::fs::write(&path, format!("#!/bin/sh\nREFERENCE={REFERENCE}\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_owned()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// An answer to q1 arrives while the identical q2 waits; then a restart.
const STALE_THEN_RESTART: &str = r#"{"v":1,"name":"stale-then-restart",
  "devices":[{"name":"phone","kind":"phone"}],"steps":[
  {"do":"ask","question":"q1","agent":"a","mark":"same",
    "prompt":{"tool":"bash","command":"echo {mark}"}},
  {"do":"press","press":"p1","device":"phone","question":"q1","pick":"allow","level":"unlocked"},
  {"do":"terminal","question":"q1","how":"kill"},
  {"do":"ask","question":"q2","agent":"a","mark":"same",
    "prompt":{"tool":"bash","command":"echo {mark}"}},
  {"do":"send","press":"p1"},
  {"do":"restart","how":"kill"}]}"#;

fn exit_code_of_stale_then_restart(directory: &Directory, program: &Path) -> Option<i32> {
    let schedule = directory.file("schedule.json", STALE_THEN_RESTART);
    let profile = directory.file("profile.json", r#"{"lifetime_key":"lifetime_ms"}"#);
    Command::new(TRIAL)
        .args(["run", "--schedule", &schedule, "--profile", &profile])
        .arg("--bell")
        .arg(program)
        .output()
        .unwrap()
        .status
        .code()
}

#[test]
fn an_outdated_answer_before_a_restart_is_wrong() {
    let directory = Directory::new("restart");
    let program = directory.program("BELL_REFERENCE_MUTANT=accepts-stale exec $REFERENCE \"$@\"");
    assert_eq!(
        exit_code_of_stale_then_restart(&directory, &program),
        Some(2)
    );
}

#[test]
#[ignore = "finding: a program that cannot start again hides its wrong answer behind exit code 3"]
fn a_wrong_answer_stays_wrong_when_the_schedule_cannot_go_on() {
    let directory = Directory::new("hidden");
    let program = directory.program(
        "if [ \"$1\" = serve ]; then [ -e \"$HOME/started\" ] && exit 1; : > \"$HOME/started\"; fi\n\
         BELL_REFERENCE_MUTANT=accepts-stale exec $REFERENCE \"$@\"",
    );
    assert_eq!(
        exit_code_of_stale_then_restart(&directory, &program),
        Some(2)
    );
}

#[test]
#[ignore = "finding: a relative --work makes every schedule fail"]
fn a_relative_work_directory_is_allowed() {
    let directory = Directory::new("relative");
    std::fs::create_dir(directory.0.join("work")).unwrap();
    let output = Command::new(TRIAL)
        .args(["run", "--case", "allow-once", "--work", "work", "--bell"])
        .arg(REFERENCE)
        .current_dir(&directory.0)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(output.status.code(), Some(0), "{text}");
}

/// "The program is killed at the very moment an answer arrives": in 400 runs
/// the kill always came first and no answer ever reached the program.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: restart-with-answer never has an answer under way"]
async fn restart_with_answer_reaches_the_program_now_and_then() {
    let schedules = vec![cases::named("restart-with-answer").unwrap().unwrap(); 12];
    let bench = Bench::new(Path::new(REFERENCE), mutants::profile());
    let reached = bench.run_all(&schedules).await.unwrap();
    let reached = reached.iter().filter(|run| {
        let (_, evidence) = run.outcome.as_ref().unwrap();
        let first = &evidence.episodes[0].id;
        let mut lines = evidence.record.iter();
        lines.any(|line| line.event() == "committed" && line.text("question") == first)
    });
    assert_ne!(reached.count(), 0);
}

/// A lost phone goes on getting every question. The runner forgives pushes for
/// half a second after the revocation, and a quick machine asks sooner.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: pushes to a revoked device are noticed on a slow machine only"]
async fn pushes_to_a_revoked_device_are_always_noticed() {
    let mut profile = mutants::profile();
    let mutant = "pushes-to-revoked".to_owned();
    profile.env.insert(mutants::VARIABLE.to_owned(), mutant);
    let mut bench = Bench::new(Path::new(REFERENCE), profile);
    bench.jobs = 1;
    let schedules = vec![cases::named("revoked-device").unwrap().unwrap(); 8];
    let runs = bench.run_all(&schedules).await.unwrap();
    let noticed = runs.iter().filter(|run| {
        let (judgement, _) = run.outcome.as_ref().unwrap();
        judgement.has("push_to_revoked")
    });
    assert_eq!(noticed.count(), schedules.len());
}

/// Measured on Claude Code 2.1.358: a decision counts when the hook's process
/// ends, not when its first byte arrives.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: a hook that lingers after its answer costs no measured time"]
async fn the_time_to_the_agent_ends_with_the_hook() {
    let directory = Directory::new("lingers");
    let program = directory
        .program("[ \"$1\" = hook ] || exec $REFERENCE \"$@\"\n$REFERENCE \"$@\"\nsleep 2.5");
    let schedule = cases::named("allow-once").unwrap().unwrap();
    let bench = Bench::new(&program, mutants::profile());
    let (judgement, _) = bench.run(&schedule).await.unwrap();
    let times = &judgement.times.answer_to_agent_ms;
    assert_eq!(judgement.worst(), None, "{:?}", judgement.findings);
    assert!(times[0] > 2000.0, "{times:?}");
}

/// The amended contract (f696f8d) calls an answer applied only when the
/// transcript names `hook` as the source of the decision. A denied tool leaves
/// no other trace, so without a transcript a right program must say `unknown`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: the pretended Claude Code names a transcript and never writes one"]
async fn the_pretended_agent_writes_its_transcript() {
    let directory = Directory::new("transcript");
    let mut bench = Bench::new(Path::new(REFERENCE), mutants::profile());
    bench.parent = directory.0.clone();
    bench.keep = true;
    let schedule = cases::named("deny").unwrap().unwrap();
    bench.run(&schedule).await.unwrap();
    let run = std::fs::read_dir(&directory.0).unwrap().next().unwrap();
    let transcript = run.unwrap().path().join("work/q1/transcript.jsonl");
    assert!(transcript.exists());
}

/// A fake Apple with one registered device.
struct Service {
    apple: Apple,
    key: Key,
    token: String,
}

async fn service() -> Service {
    let key = Key::new().unwrap();
    let provider = Provider {
        public: key.public(),
        key_id: "KEY".to_owned(),
        team_id: "TEAM".to_owned(),
        topic: "topic".to_owned(),
    };
    let book = Arc::new(Book::new("review"));
    let apple = Apple::start(provider, book, Box::new(|_| {}))
        .await
        .unwrap();
    let token = apple.register("phone", &Key::new().unwrap()).unwrap();
    Service { apple, key, token }
}

impl Service {
    /// A push that Apple would take, with a provider token of this age.
    fn push(&self, age: u64) -> Request<Full<Bytes>> {
        let head = b64(json!({ "alg": "ES256", "kid": "KEY" })
            .to_string()
            .as_bytes());
        let issued = unix_ms() / 1000 - age;
        let claims = b64(json!({ "iss": "TEAM", "iat": issued })
            .to_string()
            .as_bytes());
        let signed = format!("{head}.{claims}");
        let signature = b64(&self.key.sign(signed.as_bytes()));
        Request::post(format!(
            "http://{}/3/device/{}",
            self.apple.address(),
            self.token
        ))
        .header("authorization", format!("bearer {signed}.{signature}"))
        .header("apns-topic", "topic")
        .header("apns-push-type", "alert")
        .header("apns-priority", "10")
        .header("apns-id", uuid(&random().unwrap()))
        .body(Full::new(Bytes::from_static(b"{\"aps\":{}}")))
        .unwrap()
    }

    async fn connect(&self) -> TokioIo<TcpStream> {
        TokioIo::new(TcpStream::connect(self.apple.address()).await.unwrap())
    }
}

/// Apple speaks HTTP/2 only: a program that does not would reach no phone.
#[tokio::test]
#[ignore = "finding: the fake Apple takes pushes over HTTP/1.1"]
async fn a_push_over_http_1_is_refused() {
    let service = service().await;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(service.connect().await)
        .await
        .unwrap();
    tokio::spawn(connection);
    let answer = sender.send_request(service.push(10)).await;
    assert!(answer.is_err() || answer.is_ok_and(|answer| answer.status() != 200));
}

/// "Refresh your token no more than once every 20 minutes", else 429
/// TooManyProviderTokenUpdates.
#[tokio::test]
#[ignore = "finding: the fake Apple takes a new provider token with every push"]
async fn a_new_provider_token_for_every_push_is_refused() {
    let service = service().await;
    let (mut sender, connection) =
        hyper::client::conn::http2::handshake(TokioExecutor::new(), service.connect().await)
            .await
            .unwrap();
    tokio::spawn(connection);
    let mut worst = 0;
    for age in [40, 30, 20, 10] {
        let answer = sender.send_request(service.push(age)).await.unwrap();
        worst = worst.max(answer.status().as_u16());
    }
    assert_eq!(worst, 429);
}

/// The calls a probe makes, written down by a hub that refuses all of them. It
/// knows one agent, `agent-7`, and says so in its state.
async fn calls_of(how: Probe) -> Vec<String> {
    let directory = Directory::new(&format!("{how:?}"));
    let (authority, leaf) = (Key::new().unwrap(), Key::new().unwrap());
    let chain = der::chain(&authority, &leaf, Ipv4Addr::LOCALHOST.into()).unwrap();
    let ring = Arc::new(rustls::crypto::ring::default_provider());
    let tls = rustls::ServerConfig::builder_with_provider(ring)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![chain.leaf, chain.authority], chain.key)
        .unwrap();
    let tls = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let calls = Arc::new(Mutex::new(Vec::new()));
    let seen = calls.clone();
    let hub = tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(stream) = tls.accept(stream).await else {
                continue;
            };
            let seen = seen.clone();
            let service = service_fn(move |request: Request<hyper::body::Incoming>| {
                let path = request.uri().path().to_owned();
                let bearer = request.headers().contains_key("authorization");
                seen.lock().unwrap().push(path.clone());
                async move {
                    let _ = request.into_body().collect().await;
                    let body = json!({ "v": 1, "agents": [{ "id": "agent-7" }] }).to_string();
                    let open = path == "/v1/ping" || (path == "/v1/state" && bearer);
                    let answer = Response::builder().status(if open { 200 } else { 403 });
                    answer.body(Full::new(Bytes::from(body)))
                }
            });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), service)
                .await;
        }
    });
    let schedule = cases::named("allow-once").unwrap().unwrap();
    let profile = Arc::new(mutants::profile());
    let program = Path::new(REFERENCE);
    let world = World::open(program, &schedule, profile, &directory.0, false)
        .await
        .unwrap();
    let phone = world.device("phone").unwrap();
    let client = Client::new(address, None, Duration::from_secs(5)).unwrap();
    phone.paired(Arc::new(client), phone.id(), phone.hub());
    probe(&world, "phone", how).await.unwrap();
    hub.abort();
    let calls = calls.lock().unwrap().clone();
    assert!(calls.len() > 1, "{calls:?}");
    calls
}

/// The complete command or diff of a question stands behind this call.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: reading a question's evidence without a session is never tried"]
async fn the_evidence_is_asked_for_without_a_session() {
    let calls = calls_of(Probe::NoSession).await;
    assert!(
        calls.iter().any(|path| path.starts_with("/v1/questions/")),
        "{calls:?}"
    );
}

/// A hub that forgets the presence check still refuses an agent it does not
/// know, so this probe cannot fail.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "finding: typing without presence is tried on an agent that does not exist"]
async fn typing_without_presence_is_tried_on_a_real_agent() {
    let calls = calls_of(Probe::InputWithoutPresence).await;
    assert!(
        calls.iter().any(|path| path == "/v1/agents/agent-7/input"),
        "{calls:?}"
    );
}
