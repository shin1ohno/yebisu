//! The harness of the interop tests (tests/interop.rs, tests/hijack.rs): a
//! real etserver 7.1.1 on 127.0.0.1, an etterminal started by the crate's own
//! bootstrap command, and a TCP relay that can cut or silence a link.
//!
//! The tests are `#[ignore]`d, so `cargo test --workspace` skips them on a
//! workstation. scripts/et-interop.sh runs them in CI's et-interop job, after
//! it installed etserver, with this environment:
//! - `YEBISU_ET_INTEROP_HOME`: the HOME etterminal runs under, so that the
//!   script can check its private `-l` directory afterwards;
//! - `YEBISU_ET_INTEROP_RECORDS`: a private directory where every bootstrap
//!   writes the throwaway client id and passkey it got to a file of its own,
//!   for the script's grep of the logs (T1, T2);
//! - `YEBISU_ET_INTEROP_PORT`: etserver's port, 2022 when unset.

#![allow(dead_code)]

use std::fs::OpenOptions;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use yebisu_et::bootstrap::{self, IdPasskeyReader};
use yebisu_et::proto::InitialPayload;
use yebisu_et::secret::{CLIENT_ID_LEN, ClientId, PASSKEY_LEN, Passkey};
use yebisu_et::session::{Session, Timing};
use yebisu_et::stream::{self, Dial, EtHandle, EtStream};

pub type Failure = Box<dyn std::error::Error + Send + Sync>;
pub type TestResult = Result<(), Failure>;

/// The longest a test waits for any one thing.
pub const LIMIT: Duration = Duration::from_secs(60);
/// D5's proposed disconnect timeout.
pub const DISCONNECT_TIMEOUT_SECONDS: i32 = 3600;
/// Why every interop test is ignored by default.
pub const NEEDS_ETSERVER: &str = "needs etserver 7.1.1: scripts/et-interop.sh runs it in CI";

const MARKER: &[u8] = b"IDPASSKEY:";

/// etserver's address.
pub fn etserver() -> Result<SocketAddr, Failure> {
    let port = match std::env::var("YEBISU_ET_INTEROP_PORT") {
        Ok(port) => port.parse()?,
        Err(_) => 2022,
    };
    Ok(SocketAddr::from(([127, 0, 0, 1], port)))
}

fn required(name: &str) -> Result<String, Failure> {
    std::env::var(name).map_err(|_| format!("{name} is unset: run scripts/et-interop.sh").into())
}

/// The id and passkey etterminal printed, as text: the attacker of
/// tests/hijack.rs needs the id, and the wrong-passkey test a near miss.
pub struct Credentials {
    pub id: String,
    pub passkey: String,
}

impl Credentials {
    pub fn client_id(&self) -> Result<ClientId, Failure> {
        Ok(ClientId::from_ascii(self.id.as_bytes())?)
    }

    pub fn passkey(&self) -> Result<Passkey, Failure> {
        Ok(Passkey::from_ascii(self.passkey.as_bytes())?)
    }
}

/// Starts an etterminal the way E2a will over SSH: `/bin/sh -c` runs
/// `bootstrap::COMMAND`, which gets `bootstrap::STDIN_LINE` on its standard
/// input, and the crate's `IdPasskeyReader` must accept the real output.
pub fn bootstrap() -> Result<Credentials, Failure> {
    let home = required("YEBISU_ET_INTEROP_HOME")?;
    let records = required("YEBISU_ET_INTEROP_RECORDS")?;
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(bootstrap::COMMAND)
        .env("HOME", &home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("etterminal has no stdin")?;
    stdin.write_all(bootstrap::STDIN_LINE)?;
    drop(stdin);
    let mut stdout = child.stdout.take().ok_or("etterminal has no stdout")?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut reader = IdPasskeyReader::default();
        let mut raw = Vec::new();
        let mut chunk = [0_u8; 4096];
        let verdict = loop {
            match stdout.read(&mut chunk) {
                Ok(0) => break Err("etterminal's output ended before IDPASSKEY".to_owned()),
                Ok(count) => {
                    let bytes = chunk.get(..count).unwrap_or_default();
                    raw.extend_from_slice(bytes);
                    match reader.push(bytes) {
                        Ok(Some(_)) => break Ok(()),
                        Ok(None) => {}
                        Err(error) => break Err(error.to_string()),
                    }
                }
                Err(error) => break Err(error.to_string()),
            }
        };
        let _ = sender.send((verdict, raw));
    });
    let (verdict, raw) = receiver.recv_timeout(Duration::from_secs(15))?;
    verdict?;
    // The parent exits once etterminal has registered with etserver's router
    // and daemonized (ET:src/terminal/TerminalMain.cpp:231-236,
    // ET:src/terminal/UserTerminalHandlerUnix.cpp:30).
    let deadline = Instant::now() + Duration::from_secs(15);
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err("the bootstrap command did not exit".into());
        }
        thread::sleep(Duration::from_millis(20));
    };
    if !status.success() {
        return Err(format!("the bootstrap command exited with {status}").into());
    }
    let credentials = parse_line(&raw)?;
    record(Path::new(&records), &credentials)?;
    // etserver takes the registration from its router at most 100 ms later
    // (ET:src/terminal/TerminalServer.cpp:145-157); until then the id is
    // unknown and the first connection would be refused.
    thread::sleep(Duration::from_secs(1));
    Ok(credentials)
}

/// Writes `<id> <passkey>` to a new file named after the id. The tests run in
/// parallel, and lines appended to one shared file could interleave:
/// `writeln!` on a File issues one write(2) per piece, so two sessions could
/// leave one line with both ids, which the audit then cannot find.
fn record(records: &Path, credentials: &Credentials) -> TestResult {
    // The id becomes a file name: only 16 letters or digits pass.
    let id = credentials.client_id()?;
    let line = format!("{} {}\n", id.as_str(), credentials.passkey);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(records.join(id.as_str()))?;
    file.write_all(line.as_bytes())?;
    Ok(())
}

/// The id and passkey after the first marker, which the crate's reader has
/// already accepted.
fn parse_line(raw: &[u8]) -> Result<Credentials, Failure> {
    let start = raw
        .windows(MARKER.len())
        .position(|window| window == MARKER)
        .ok_or("no IDPASSKEY marker")?;
    let rest = raw.get(start + MARKER.len()..).unwrap_or_default();
    let id = rest.get(..CLIENT_ID_LEN).ok_or("short id")?;
    let passkey = rest
        .get(CLIENT_ID_LEN + 1..CLIENT_ID_LEN + 1 + PASSKEY_LEN)
        .ok_or("short passkey")?;
    Ok(Credentials {
        id: String::from_utf8(id.to_vec())?,
        passkey: String::from_utf8(passkey.to_vec())?,
    })
}

/// Production clocks: the interop tests prove the client as it ships.
pub fn timing() -> Timing {
    Timing::default()
}

/// A dial straight to `address`.
pub fn dial_to(address: SocketAddr) -> Dial {
    Box::new(move || TcpStream::connect(address))
}

/// Starts a pipe session that runs `command`, with the given credentials.
pub fn open(
    credentials: &Credentials,
    passkey: Passkey,
    command: &str,
    dial: Dial,
) -> Result<(EtStream, EtHandle), Failure> {
    let session = Session::new(
        credentials.client_id()?,
        passkey,
        InitialPayload::pipe(command.to_owned(), DISCONNECT_TIMEOUT_SECONDS),
        timing(),
    )?;
    Ok(stream::spawn(session, dial, timing())?)
}

/// Waits until `condition` holds, at most `limit`.
pub fn eventually(limit: Duration, condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    condition()
}

/// Reads through the `TimedOut` reads until `done` holds for what was read,
/// or until EOF.
pub fn read_until(stream: &mut EtStream, done: impl Fn(&[u8]) -> bool) -> Result<Vec<u8>, Failure> {
    let deadline = Instant::now() + LIMIT;
    let mut read = Vec::new();
    let mut buf = [0_u8; 16 * 1024];
    while !done(&read) {
        if Instant::now() >= deadline {
            return Err(format!("timed out after {} bytes", read.len()).into());
        }
        match stream.read(&mut buf) {
            Ok(0) => break,
            Ok(count) => read.extend_from_slice(buf.get(..count).unwrap_or_default()),
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(read)
}

/// Reads until EOF: the command exited and its output is drained.
pub fn read_to_end(stream: &mut EtStream) -> Result<Vec<u8>, Failure> {
    let deadline = Instant::now() + LIMIT;
    let mut read = Vec::new();
    let mut buf = [0_u8; 16 * 1024];
    loop {
        if Instant::now() >= deadline {
            return Err(format!("no EOF after {} bytes", read.len()).into());
        }
        match stream.read(&mut buf) {
            Ok(0) => return Ok(read),
            Ok(count) => read.extend_from_slice(buf.get(..count).unwrap_or_default()),
            Err(error) if error.kind() == ErrorKind::TimedOut => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// A command that prints `<label> 1` to `<label> <count>`, one line per
/// `pause` seconds, and exits 0.
pub fn counter(label: &str, count: u32, pause: &str) -> String {
    format!(
        "i=0; while [ $i -lt {count} ]; do i=$((i+1)); echo \"{label} $i\"; sleep {pause}; done"
    )
}

/// Lines `<label> <n>` that `output` holds so far.
pub fn lines_of(output: &[u8]) -> usize {
    output.iter().filter(|byte| **byte == b'\n').count()
}

/// Checks that `output` is exactly `<label> 1` to `<label> <count>`, each once
/// and in order: nothing lost, repeated or reordered.
pub fn exact_count(output: &[u8], label: &str, count: u32) -> TestResult {
    let expected: String = (1..=count).map(|n| format!("{label} {n}\n")).collect();
    if output == expected.as_bytes() {
        return Ok(());
    }
    let text = String::from_utf8_lossy(output);
    let got: Vec<&str> = text.lines().collect();
    let missing: Vec<u32> = (1..=count)
        .filter(|n| !got.contains(&format!("{label} {n}").as_str()))
        .collect();
    Err(format!(
        "{} lines instead of {count}; missing {missing:?}; first lines {:?}",
        got.len(),
        got.iter().take(5).collect::<Vec<_>>()
    )
    .into())
}

/// Whether `needle` occurs in `haystack`.
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty()
        && haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

/// One relayed connection: the client's socket and etserver's.
struct Link {
    client: TcpStream,
    server: TcpStream,
    silent: Arc<AtomicBool>,
}

/// Counters of a relay.
#[derive(Default)]
struct Counts {
    accepted: AtomicU64,
    /// Bytes from the client that a silenced link dropped.
    dropped_up: AtomicU64,
    /// Bytes from etserver that a silenced link dropped.
    dropped_down: AtomicU64,
}

/// A TCP relay between the client and etserver. `cut` closes every open link
/// with a FIN both ways; `silence` makes every open link drop what it reads
/// both ways and never pass a close on, like a path that died without a FIN
/// (E0's half-open model). Links accepted later relay normally.
pub struct Relay {
    address: SocketAddr,
    links: Arc<Mutex<Vec<Link>>>,
    counts: Arc<Counts>,
    stop: Arc<AtomicBool>,
}

impl Relay {
    pub fn start(upstream: SocketAddr) -> Result<Self, Failure> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        listener.set_nonblocking(true)?;
        let relay = Self {
            address: listener.local_addr()?,
            links: Arc::new(Mutex::new(Vec::new())),
            counts: Arc::new(Counts::default()),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let links = Arc::clone(&relay.links);
        let counts = Arc::clone(&relay.counts);
        let stop = Arc::clone(&relay.stop);
        thread::spawn(move || accept(&listener, upstream, &links, &counts, &stop));
        Ok(relay)
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub fn dial(&self) -> Dial {
        dial_to(self.address)
    }

    pub fn accepted(&self) -> u64 {
        self.counts.accepted.load(Ordering::SeqCst)
    }

    pub fn dropped_up(&self) -> u64 {
        self.counts.dropped_up.load(Ordering::SeqCst)
    }

    pub fn dropped_down(&self) -> u64 {
        self.counts.dropped_down.load(Ordering::SeqCst)
    }

    /// Closes every open link both ways.
    pub fn cut(&self) {
        if let Ok(links) = self.links.lock() {
            for link in links.iter() {
                let _ = link.client.shutdown(Shutdown::Both);
                let _ = link.server.shutdown(Shutdown::Both);
            }
        }
    }

    /// Makes every open link a black hole both ways.
    pub fn silence(&self) {
        if let Ok(links) = self.links.lock() {
            for link in links.iter() {
                link.silent.store(true, Ordering::SeqCst);
            }
        }
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Ok(links) = self.links.lock() {
            for link in links.iter() {
                let _ = link.client.shutdown(Shutdown::Both);
                let _ = link.server.shutdown(Shutdown::Both);
            }
        }
    }
}

fn accept(
    listener: &TcpListener,
    upstream: SocketAddr,
    links: &Mutex<Vec<Link>>,
    counts: &Arc<Counts>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::SeqCst) {
        let client = match listener.accept() {
            Ok((client, _)) => client,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(_) => return,
        };
        let Ok(server) = TcpStream::connect(upstream) else {
            continue;
        };
        let silent = Arc::new(AtomicBool::new(false));
        let pair = (
            client.set_nonblocking(false),
            client.try_clone(),
            client.try_clone(),
            server.try_clone(),
            server.try_clone(),
        );
        let (Ok(()), Ok(up_from), Ok(down_to), Ok(up_to), Ok(down_from)) = pair else {
            continue;
        };
        counts.accepted.fetch_add(1, Ordering::SeqCst);
        let (silent_up, counts_up) = (Arc::clone(&silent), Arc::clone(counts));
        thread::spawn(move || pump(up_from, up_to, &silent_up, &counts_up.dropped_up));
        let (silent_down, counts_down) = (Arc::clone(&silent), Arc::clone(counts));
        thread::spawn(move || pump(down_from, down_to, &silent_down, &counts_down.dropped_down));
        if let Ok(mut links) = links.lock() {
            links.push(Link {
                client,
                server,
                silent,
            });
        }
    }
}

/// Moves bytes one way until the source closes. A silenced link drops what it
/// reads and does not pass the close on.
fn pump(mut from: TcpStream, mut to: TcpStream, silent: &AtomicBool, dropped: &AtomicU64) {
    let mut buf = vec![0_u8; 64 * 1024];
    loop {
        let count = match from.read(&mut buf) {
            Ok(0) | Err(_) => {
                if !silent.load(Ordering::SeqCst) {
                    let _ = to.shutdown(Shutdown::Both);
                }
                return;
            }
            Ok(count) => count,
        };
        if silent.load(Ordering::SeqCst) {
            dropped.fetch_add(u64::try_from(count).unwrap_or(u64::MAX), Ordering::SeqCst);
            continue;
        }
        if to.write_all(buf.get(..count).unwrap_or_default()).is_err() {
            let _ = from.shutdown(Shutdown::Both);
            return;
        }
    }
}
