//! The receiving side of the P15 fixtures: a private, non-root sshd per peer,
//! its recorder, a tree snapshot and the oracle that judges what the receiver
//! saw. Everything runs in a temporary directory with a software key; no real
//! host, Keychain entry or owner key is involved. Opt-in: `P15_RECEIVING=1`.
use herdr_ssh::{ClientKey, KnownHosts, Pins, Scan, Target};
use p256::ecdsa::{Signature, SigningKey, signature::Signer as _};
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    net::{TcpListener, TcpStream},
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

const SSHD: &str = "/usr/sbin/sshd";
const KEYGEN: &str = "/usr/bin/ssh-keygen";

pub(crate) fn enabled() -> bool {
    std::env::var_os("P15_RECEIVING").is_some()
}

fn text<E: std::fmt::Display>(error: E) -> String {
    error.to_string()
}

pub(crate) struct Peer {
    pub(crate) dir: PathBuf,
    child: Child,
    pub(crate) host: String,
    pub(crate) target: Target,
    pub(crate) pins: Pins,
    /// The client's signing counts, when the key was made by `counted_key`.
    pub(crate) signer: Option<SignerCount>,
}

/// How often the client's key signed, and how many signatures were in flight
/// at once. The receiver cannot see signing; this is the client's own count,
/// compared by the oracle with the daemon's accepted authentications.
#[derive(Clone, Default)]
pub(crate) struct SignerCount {
    live: Arc<AtomicUsize>,
    max: Arc<AtomicUsize>,
    total: Arc<AtomicUsize>,
}

impl SignerCount {
    pub(crate) fn max(&self) -> usize {
        self.max.load(Ordering::Acquire)
    }
    pub(crate) fn total(&self) -> usize {
        self.total.load(Ordering::Acquire)
    }
}

/// A software key whose every signature is counted; each one takes at least
/// `delay`, so a test can make two overlap.
pub(crate) fn counted_key(seed: u8, delay: Duration) -> Result<(ClientKey, SignerCount), String> {
    let signing = SigningKey::from_slice(&[seed; 32]).map_err(text)?;
    let public = signing
        .verifying_key()
        .to_sec1_point(false)
        .as_bytes()
        .to_vec();
    let count = SignerCount::default();
    let counting = count.clone();
    let key = ClientKey::new(public, move |message| {
        let now = counting.live.fetch_add(1, Ordering::AcqRel) + 1;
        counting.max.fetch_max(now, Ordering::AcqRel);
        counting.total.fetch_add(1, Ordering::AcqRel);
        if !delay.is_zero() {
            std::thread::sleep(delay);
        }
        let signature: Signature = signing.sign(message);
        counting.live.fetch_sub(1, Ordering::AcqRel);
        Ok(signature.to_bytes().into())
    })
    .map_err(text)?;
    Ok((key, count))
}

/// The receiving sshd's own account of its connections, from its VERBOSE log
/// (one line per accepted key, session start and session close, in order).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Sessions {
    pub(crate) accepted: usize,
    pub(crate) started: usize,
    pub(crate) open: usize,
    pub(crate) max: usize,
}

/// The line sshd logs when it receives SIGHUP and re-executes (a reload).
const RELOAD: &str = "Received SIGHUP";

impl Drop for Peer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Peer {
    pub(crate) fn start(name: &str, key: &ClientKey) -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("p15-receiving-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for sub in ["files", "outside"] {
            fs::create_dir_all(dir.join(sub)).map_err(text)?;
        }
        // The reader refuses every link, /var included: name the real path.
        let dir = dir.canonicalize().map_err(text)?;
        let host_key = dir.join("host_key");
        let status = Command::new(KEYGEN)
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&host_key)
            .status()
            .map_err(text)?;
        if !status.success() {
            return Err("ssh-keygen failed".into());
        }
        let authorized = dir.join("authorized_keys");
        fs::write(
            &authorized,
            format!("{}\n", key.authorized_keys_line("p15-recv")),
        )
        .map_err(text)?;
        fs::set_permissions(&authorized, fs::Permissions::from_mode(0o600)).map_err(text)?;
        let recorder = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../scripts/p15-receiving/recorder.py")
            .canonicalize()
            .map_err(text)?;
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").map_err(text)?;
            listener.local_addr().map_err(text)?.port()
        };
        let config = dir.join("sshd_config");
        fs::write(
            &config,
            format!(
                "Port {port}\nListenAddress 127.0.0.1\nHostKey {host}\nPidFile {pid}\n\
                 AuthorizedKeysFile {authorized}\nPasswordAuthentication no\n\
                 KbdInteractiveAuthentication no\nUsePAM no\nAuthenticationMethods publickey\n\
                 PubkeyAcceptedAlgorithms ecdsa-sha2-nistp256\nStrictModes no\nUseDNS no\n\
                 LogLevel VERBOSE\nPermitTTY no\nAllowTcpForwarding no\n\
                 ForceCommand /usr/bin/python3 -I -B {recorder} {dir}\n",
                host = host_key.display(),
                pid = dir.join("sshd.pid").display(),
                authorized = authorized.display(),
                recorder = recorder.display(),
                dir = dir.display(),
            ),
        )
        .map_err(text)?;
        let log = fs::File::create(dir.join("sshd.log")).map_err(text)?;
        let child = Command::new(SSHD)
            .args(["-D", "-e", "-f"])
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .map_err(text)?;
        let mut peer = Self {
            dir: dir.clone(),
            child,
            host: String::new(),
            target: Target::parse("a@127.0.0.1:1").map_err(text)?,
            pins: Pins::None,
            signer: None,
        };
        let until = Instant::now() + Duration::from_secs(15);
        while TcpStream::connect(("127.0.0.1", port)).is_err() {
            if Instant::now() > until || peer.child.try_wait().map_err(text)?.is_some() {
                let log = fs::read_to_string(dir.join("sshd.log")).unwrap_or_default();
                return Err(format!("private sshd did not start: {log}"));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let user = std::env::var("USER").map_err(text)?;
        peer.host = format!("{user}@127.0.0.1:{port}");
        peer.target = Target::parse(&peer.host).map_err(text)?;
        // The explicit scan-and-trust step, as a person's first connection does it.
        let hosts = KnownHosts::new(dir.join("known_hosts"));
        let Scan::New(keys) =
            herdr_ssh::scan(&peer.target, &Pins::None, &AtomicBool::new(false)).map_err(text)?
        else {
            return Err("a new private host must ask for trust".into());
        };
        hosts.trust(&peer.target.pin_name(), &keys).map_err(text)?;
        peer.pins = hosts.pins(&peer.target.pin_name()).map_err(text)?;
        Ok(peer)
    }

    /// The receiving sshd's pid; it runs with `-D`, so it never forks away.
    pub(crate) fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Waits for a daemon a test has killed and collects its exit status, so
    /// no zombie is left and its pid has no process any more.
    pub(crate) fn reap(&mut self) -> Result<(), String> {
        self.child.wait().map(drop).map_err(text)
    }

    pub(crate) fn files(&self) -> PathBuf {
        self.dir.join("files")
    }

    pub(crate) fn set_mode(&self, mode: &str) -> Result<(), String> {
        fs::write(self.dir.join("mode.txt"), mode).map_err(text)
    }

    /// Every record the receiver wrote, in order.
    pub(crate) fn records(&self) -> Vec<serde_json::Value> {
        fs::read_to_string(self.dir.join("exec.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub(crate) fn execs(&self) -> Vec<String> {
        self.records()
            .iter()
            .filter(|record| record["event"] == "exec")
            .filter_map(|record| record["command_hex"].as_str().map(str::to_owned))
            .collect()
    }

    pub(crate) fn count(&self, event: &str) -> usize {
        self.records()
            .iter()
            .filter(|record| record["event"] == event)
            .count()
    }

    pub(crate) fn snapshot(&self) -> Result<Tree, String> {
        let mut tree = Tree::new();
        for sub in ["files", "outside"] {
            walk(&self.dir.join(sub), Path::new(sub), &mut tree)?;
        }
        self.daemon(&mut tree)?;
        Ok(tree)
    }

    fn sshd_log(&self) -> String {
        fs::read_to_string(self.dir.join("sshd.log")).unwrap_or_default()
    }

    /// The daemon's state under `daemon/` keys: its process, its reloads and
    /// the files it runs on. A read must leave every one of them as it was.
    fn daemon(&self, tree: &mut Tree) -> Result<(), String> {
        for name in ["sshd_config", "host_key", "authorized_keys", "sshd.pid"] {
            // A reload rewrites the pid file; caught mid-way it is missing.
            let state = match fs::read(self.dir.join(name)) {
                Ok(bytes) => digest(&bytes),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => "missing".into(),
                Err(error) => return Err(text(error)),
            };
            tree.insert(format!("{DAEMON}{name}"), state);
        }
        // The process state from ps, not only that the pid exists: kill -0
        // still succeeds on a killed, unreaped daemon (a zombie, state Z),
        // and an exited, reaped one has no ps entry at all.
        let pid = self.child.id().to_string();
        let ps = Command::new("/bin/ps")
            .args(["-o", "stat=", "-p", &pid])
            .stderr(Stdio::null())
            .output()
            .map_err(text)?;
        let state = String::from_utf8_lossy(&ps.stdout);
        let alive = ps.status.success()
            && state
                .trim()
                .chars()
                .next()
                .is_some_and(|state| state != 'Z');
        tree.insert(
            format!("{DAEMON}process"),
            format!("pid={pid} alive={alive}"),
        );
        let reloads = self.sshd_log().matches(RELOAD).count();
        tree.insert(format!("{DAEMON}reloads"), reloads.to_string());
        Ok(())
    }

    pub(crate) fn sessions(&self) -> Sessions {
        let mut sessions = Sessions::default();
        for line in self.sshd_log().lines() {
            if line.starts_with("Accepted publickey for ") {
                sessions.accepted += 1;
            } else if line.starts_with("Starting session: ") {
                sessions.started += 1;
                sessions.open += 1;
                sessions.max = sessions.max.max(sessions.open);
            } else if line.starts_with("Close session: ") {
                sessions.open = sessions.open.saturating_sub(1);
            }
        }
        sessions
    }

    /// The sessions once the daemon has logged every close, or after 5 s.
    fn settled_sessions(&self) -> Sessions {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            let sessions = self.sessions();
            if sessions.open == 0 || Instant::now() >= until {
                return sessions;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// The snapshot keys of the receiving daemon's state.
const DAEMON: &str = "daemon/";

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(crate) type Tree = BTreeMap<String, String>;

/// Bytes, inode, times and mode of every entry, never following a link.
fn walk(path: &Path, relative: &Path, tree: &mut Tree) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(text)?;
    let kind = meta.file_type();
    let mut line = format!(
        "ino={} mode={:o} size={} mtime={}.{} ctime={}.{}",
        meta.ino(),
        meta.mode(),
        meta.size(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec()
    );
    if kind.is_file() {
        // A file the owner cannot read (mode 000) is part of the fixture:
        // its metadata is still compared, its bytes cannot change unseen.
        match fs::read(path) {
            Ok(bytes) => line.push_str(&format!(" sha256={}", digest(&bytes))),
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                line.push_str(" sha256=unreadable");
            }
            Err(error) => return Err(text(error)),
        }
    } else if kind.is_symlink() {
        line.push_str(&format!(
            " link={}",
            fs::read_link(path).map_err(text)?.display()
        ));
    }
    tree.insert(relative.display().to_string(), line);
    if kind.is_dir() {
        for entry in fs::read_dir(path).map_err(text)? {
            let entry = entry.map_err(text)?;
            walk(&entry.path(), &relative.join(entry.file_name()), tree)?;
        }
    }
    Ok(())
}

/// The audit events the unmutated reader raises (recorder.py); every other
/// event is an attempt the reader must never make, whatever its outcome.
const ALLOWED_AUDIT: [&str; 3] = ["compile", "exec", "import"];

/// One audit record of a traced run: a read-only open or an allowed event.
fn audited(record: &serde_json::Value) -> Result<(), String> {
    match record["name"].as_str() {
        Some("open") if record["write"] == false => Ok(()),
        Some("open") => Err(format!(
            "a write-capable open was attempted: flags={} mode={}",
            record["flags"], record["mode"]
        )),
        Some(name) if ALLOWED_AUDIT.contains(&name) => Ok(()),
        name => Err(format!("a forbidden operation was attempted: {name:?}")),
    }
}

/// What the receiving side saw, judged against what was allowed: `expected`
/// exec requests with exactly these command bytes, no stdin bytes, an
/// unchanged tree (no create, write, rename, chmod, delete, even of equal
/// bytes), an unchanged daemon (same process, no reload, same config and
/// keys), one authentication per exec, never two channels or two signatures
/// at once and none left open, and for every exec exactly one traced run that
/// ends, with only read-only opens and the reader's own events in its trace.
pub(crate) fn oracle(peer: &Peer, before: &Tree, expected: &[String]) -> Result<(), String> {
    let after = peer.snapshot()?;
    // A daemon that has died is rejected even when it was dead before too.
    match after.get(&format!("{DAEMON}process")) {
        Some(process) if process.ends_with(" alive=true") => {}
        process => return Err(format!("the receiving daemon is not running: {process:?}")),
    }
    let changed: Vec<&String> = before
        .keys()
        .chain(after.keys())
        .filter(|key| before.get(*key) != after.get(*key))
        .collect();
    let (daemon, files): (Vec<&String>, Vec<&String>) =
        changed.into_iter().partition(|key| key.starts_with(DAEMON));
    if !files.is_empty() {
        return Err(format!("the peer's files changed: {files:?}"));
    }
    if !daemon.is_empty() {
        return Err(format!("the receiving daemon's state changed: {daemon:?}"));
    }
    let execs = peer.execs();
    if execs != expected {
        return Err(format!(
            "exec requests differ: {} seen, {} expected",
            execs.len(),
            expected.len()
        ));
    }
    channels(peer, expected.len())?;
    trace(peer, execs.len())
}

/// The daemon's sessions and the client's signatures for `execs` reads.
fn channels(peer: &Peer, execs: usize) -> Result<(), String> {
    let sessions = peer.settled_sessions();
    let signer = peer.signer.as_ref();
    if let Some(max) = signer.map(SignerCount::max).filter(|max| *max > 1) {
        return Err(format!("{max} signatures were in flight at once"));
    }
    if sessions.max > 1 {
        return Err(format!("{} channels were open at once", sessions.max));
    }
    if sessions.open != 0 {
        return Err(format!(
            "{} channels are still open on the receiver",
            sessions.open
        ));
    }
    if sessions.accepted != execs || sessions.started != execs {
        return Err(format!(
            "{} authentications and {} sessions for {execs} execs",
            sessions.accepted, sessions.started
        ));
    }
    if let Some(total) = signer
        .map(SignerCount::total)
        .filter(|total| *total != sessions.accepted)
    {
        return Err(format!(
            "{total} signatures for {} accepted authentications",
            sessions.accepted
        ));
    }
    Ok(())
}

/// Every exec has one traced run with audit events and an end, in order.
fn trace(peer: &Peer, execs: usize) -> Result<(), String> {
    // Runs are serialized (one worker), so a run's audit records sit between
    // its "run" and its "end", and the next exec comes after that end.
    let mut open: Option<usize> = None;
    let mut runs = 0_usize;
    for record in peer.records() {
        match record["event"].as_str() {
            Some("stdin_eof") if record["bytes"] != 0 => {
                return Err("the client sent stdin bytes".into());
            }
            Some("exec") if open.is_some() => {
                return Err("an exec arrived before the traced run ended".into());
            }
            Some("run") if record["traced"] != true => {
                return Err("a command ran outside the open-flag trace".into());
            }
            Some("run") => {
                runs += 1;
                open = Some(0);
            }
            Some("audit") => {
                audited(&record)?;
                open = Some(open.ok_or("an audit record outside a run")? + 1);
            }
            Some("end") if open == Some(0) => {
                return Err("a traced run recorded no audit events".into());
            }
            Some("end") => open = None,
            _ => {}
        }
    }
    if open.is_some() {
        return Err("a traced run never ended".into());
    }
    if runs != execs {
        return Err(format!("{runs} traced runs for {execs} execs"));
    }
    Ok(())
}

pub(crate) fn hex(command: &str) -> String {
    command.bytes().map(|byte| format!("{byte:02x}")).collect()
}
