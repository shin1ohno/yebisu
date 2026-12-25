//! A stand-in for Apple's push service: HTTP/2 on this machine, following a
//! script that says what each request gets. Around it a wire that can go dead,
//! and in `gate` Apple's limit for new connections.

pub mod gate;

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use http_body_util::{BodyExt as _, Full};
use hyper::{
    Request, Response, body::Bytes, body::Incoming, server::conn::http2, service::service_fn,
};
use hyper_util::rt::{TokioExecutor, TokioIo};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey, signature::Verifier as _};
use std::{
    collections::HashMap,
    future::pending,
    net::SocketAddr,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
    sync::{Notify, watch},
};
use yebisu_bell::apns::{Config, DeviceToken, Endpoint, Sender, Timing};

pub const TEAM: &str = "ABCDE12345";
pub const KEY: &str = "XYZ9876543";
pub const TOPIC: &str = "com.example.bell";
pub const PRODUCTION: &str = "api.push.apple.com";
pub const SANDBOX: &str = "api.sandbox.push.apple.com";

/// What Apple does with one request.
#[derive(Clone, Copy, Debug)]
pub enum Act {
    Say {
        status: u16,
        body: &'static str,
        after: Duration,
    },
    /// Refuses the stream without looking at the push.
    Refuse,
    /// Never answers this request.
    Silence,
    /// Closes the connection.
    HangUp,
}

pub fn ok() -> Act {
    say(200, "")
}

pub fn say(status: u16, body: &'static str) -> Act {
    Act::Say {
        status,
        body,
        after: Duration::ZERO,
    }
}

pub fn slow(ms: u64) -> Act {
    Act::Say {
        status: 200,
        body: "",
        after: Duration::from_millis(ms),
    }
}

/// One request as it arrived.
#[derive(Clone, Debug)]
pub struct Seen {
    pub at: Instant,
    pub connection: usize,
    pub host: String,
    pub token: String,
    pub headers: HashMap<String, String>,
    pub body: serde_json::Value,
}

impl Seen {
    pub fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", String::as_str)
    }

    pub fn text(&self, field: &str) -> &str {
        self.body[field].as_str().unwrap_or_default()
    }

    pub fn is(&self, kind: &str) -> bool {
        self.text("type") == kind
    }
}

type Script = Box<dyn FnMut(&Seen) -> Act + Send>;

pub struct Apple {
    pub address: SocketAddr,
    state: Arc<State>,
}

struct State {
    script: Mutex<Script>,
    seen: Mutex<Vec<Seen>>,
    connections: AtomicUsize,
    under_way: Mutex<HashMap<String, usize>>,
    most_under_way: AtomicUsize,
    close_all: Notify,
}

impl Apple {
    pub async fn start(script: impl FnMut(&Seen) -> Act + Send + 'static) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(State {
            script: Mutex::new(Box::new(script)),
            seen: Mutex::default(),
            connections: AtomicUsize::new(0),
            under_way: Mutex::default(),
            most_under_way: AtomicUsize::new(0),
            close_all: Notify::new(),
        });
        let serving = state.clone();
        tokio::spawn(async move {
            while let Ok((tcp, _)) = listener.accept().await {
                let number = serving.connections.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::spawn(serve(tcp, number, serving.clone()));
            }
        });
        Self { address, state }
    }

    pub fn script(&self, script: impl FnMut(&Seen) -> Act + Send + 'static) {
        *self.state.script.lock().unwrap() = Box::new(script);
    }

    pub fn seen(&self) -> Vec<Seen> {
        self.state.seen.lock().unwrap().clone()
    }

    pub fn connections(&self) -> usize {
        self.state.connections.load(Ordering::SeqCst)
    }

    /// The most requests one token had waiting for an answer at once.
    pub fn most_under_way(&self) -> usize {
        self.state.most_under_way.load(Ordering::SeqCst)
    }

    pub fn close_all(&self) {
        self.state.close_all.notify_waiters();
    }

    /// Waits until `enough` holds for what arrived.
    pub async fn until(&self, enough: impl Fn(&[Seen]) -> bool) -> Vec<Seen> {
        eventually(|| {
            // Copied only once, or a burst would mostly measure the copies.
            let seen = self.state.seen.lock().unwrap();
            enough(&seen).then(|| seen.clone())
        })
        .await
    }

    pub async fn count(&self, count: usize) -> Vec<Seen> {
        self.until(|seen| seen.len() >= count).await
    }
}

/// Polls for at most thirty seconds.
pub async fn eventually<T>(mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(Instant::now() < deadline, "it did not happen in time");
        rest(2).await;
    }
}

pub async fn rest(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

async fn serve(tcp: TcpStream, number: usize, state: Arc<State>) {
    let hang_up = Arc::new(Notify::new());
    let service = {
        let (state, hang_up) = (state.clone(), hang_up.clone());
        service_fn(move |request| answer(request, number, state.clone(), hang_up.clone()))
    };
    let connection =
        http2::Builder::new(TokioExecutor::new()).serve_connection(TokioIo::new(tcp), service);
    tokio::select! {
        _ = connection => {}
        () = hang_up.notified() => {}
        () = state.close_all.notified() => {}
    }
}

async fn answer(
    request: Request<Incoming>,
    connection: usize,
    state: Arc<State>,
    hang_up: Arc<Notify>,
) -> Result<Response<Full<Bytes>>, h2::Error> {
    let (head, body) = request.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let seen = Seen {
        at: Instant::now(),
        connection,
        host: head.uri.host().unwrap_or_default().to_owned(),
        token: head
            .uri
            .path()
            .strip_prefix("/3/device/")
            .unwrap_or_default()
            .to_owned(),
        headers: head
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect(),
        body: serde_json::from_slice(&body).unwrap(),
    };
    let act = (state.script.lock().unwrap())(&seen);
    let token = seen.token.clone();
    state.seen.lock().unwrap().push(seen);
    match act {
        Act::Say {
            status,
            body,
            after,
        } => {
            enter(&state, &token);
            tokio::time::sleep(after).await;
            leave(&state, &token);
            Ok(Response::builder()
                .status(status)
                .body(Full::new(Bytes::from_static(body.as_bytes())))
                .unwrap())
        }
        Act::Refuse => Err(h2::Reason::REFUSED_STREAM.into()),
        Act::Silence => pending().await,
        Act::HangUp => {
            hang_up.notify_one();
            pending().await
        }
    }
}

fn enter(state: &State, token: &str) {
    let mut under_way = state.under_way.lock().unwrap();
    let count = under_way.entry(token.to_owned()).or_default();
    *count += 1;
    state.most_under_way.fetch_max(*count, Ordering::SeqCst);
}

fn leave(state: &State, token: &str) {
    if let Some(count) = state.under_way.lock().unwrap().get_mut(token) {
        *count -= 1;
    }
}

/// Forwards bytes to Apple until it is cut. A cut connection stays open and
/// carries nothing any more, like one whose laptop changed networks; new ones
/// work.
pub struct Wire {
    pub address: SocketAddr,
    cuts: watch::Sender<usize>,
}

impl Wire {
    pub async fn to(target: SocketAddr) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let (cuts, seen) = watch::channel(0);
        tokio::spawn(async move {
            while let Ok((near, _)) = listener.accept().await {
                let far = TcpStream::connect(target).await.unwrap();
                let (near_in, near_out) = near.into_split();
                let (far_in, far_out) = far.into_split();
                tokio::spawn(carry(near_in, far_out, seen.clone()));
                tokio::spawn(carry(far_in, near_out, seen.clone()));
            }
        });
        Self { address, cuts }
    }

    pub fn cut(&self) {
        self.cuts.send_modify(|cuts| *cuts += 1);
    }
}

async fn carry(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    cuts: watch::Receiver<usize>,
) {
    let born = *cuts.borrow();
    let mut buffer = vec![0; 16 * 1_024];
    loop {
        let Ok(length @ 1..) = from.read(&mut buffer).await else {
            return;
        };
        if *cuts.borrow() != born {
            pending::<()>().await;
        }
        if to.write_all(&buffer[..length]).await.is_err() {
            return;
        }
    }
}

/// A key that exists only in this test run.
pub fn throwaway_key() -> SigningKey {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).unwrap();
    SigningKey::from_slice(&bytes).unwrap()
}

pub fn config(key: SigningKey) -> Config {
    Config::from_parts(TEAM, KEY, TOPIC, false, key).unwrap()
}

/// The real limits, but for the probes, which would only add noise. A test that
/// waits for a limit sets its own; no other may fail because a machine is busy.
pub fn quick() -> Timing {
    Timing {
        ping_every: Duration::from_secs(60),
        ping_wait: Duration::from_secs(60),
        ..Timing::default()
    }
}

pub fn sender_to(address: SocketAddr, timing: Timing) -> Sender {
    let endpoint = Endpoint::trial(&format!("http://{address}")).unwrap();
    Sender::new(config(throwaway_key()), endpoint, timing).unwrap()
}

pub fn token(number: u8) -> DeviceToken {
    DeviceToken::parse(&hex_token(number)).unwrap()
}

pub fn hex_token(number: u8) -> String {
    format!("{number:02x}").repeat(32)
}

/// Checks a provider token's signature and returns its header and claims.
pub fn open_jwt(authorization: &str, key: &VerifyingKey) -> (serde_json::Value, serde_json::Value) {
    let jwt = authorization.strip_prefix("bearer ").unwrap();
    let (signed, signature) = jwt.rsplit_once('.').unwrap();
    let signature = URL_SAFE_NO_PAD.decode(signature).unwrap();
    key.verify(
        signed.as_bytes(),
        &Signature::from_slice(&signature).unwrap(),
    )
    .unwrap();
    let (header, claims) = signed.split_once('.').unwrap();
    let read = |part: &str| serde_json::from_slice(&URL_SAFE_NO_PAD.decode(part).unwrap()).unwrap();
    (read(header), read(claims))
}
