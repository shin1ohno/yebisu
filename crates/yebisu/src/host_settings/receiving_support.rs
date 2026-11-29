//! The receiving side of the P15 fixtures: a private, non-root sshd per peer,
//! its recorder, a tree snapshot and the oracle that judges what the receiver
//! saw. Everything runs in a temporary directory with a software key; no real
//! host, Keychain entry or owner key is involved. Opt-in: `P15_RECEIVING=1`.
use herdr_ssh::{ClientKey, KnownHosts, Pins, Scan, Target};
use sha2::{Digest as _, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    net::{TcpListener, TcpStream},
    os::unix::fs::{MetadataExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::AtomicBool,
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
}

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
        hosts.trust(&peer.target, &keys).map_err(text)?;
        peer.pins = hosts.pins(&peer.target).map_err(text)?;
        Ok(peer)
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
        Ok(tree)
    }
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
            Ok(bytes) => {
                let digest: String = Sha256::digest(&bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect();
                line.push_str(&format!(" sha256={digest}"));
            }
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
/// bytes), every run traced, and in the trace only read-only opens and the
/// reader's own events: open flags and attempts that changed nothing count.
pub(crate) fn oracle(peer: &Peer, before: &Tree, expected: &[String]) -> Result<(), String> {
    let after = peer.snapshot()?;
    if &after != before {
        let changed: Vec<&String> = before
            .keys()
            .chain(after.keys())
            .filter(|key| before.get(*key) != after.get(*key))
            .collect();
        return Err(format!("the peer's files changed: {changed:?}"));
    }
    let execs = peer.execs();
    if execs != expected {
        return Err(format!(
            "exec requests differ: {} seen, {} expected",
            execs.len(),
            expected.len()
        ));
    }
    // Runs are serialized (one worker), so a run's audit records sit between
    // its "run" and its "end".
    let mut traced: Option<usize> = None;
    for record in peer.records() {
        match record["event"].as_str() {
            Some("stdin_eof") if record["bytes"] != 0 => {
                return Err("the client sent stdin bytes".into());
            }
            Some("run") if record["traced"] != true => {
                return Err("a command ran outside the open-flag trace".into());
            }
            Some("run") => traced = Some(0),
            Some("audit") => {
                audited(&record)?;
                traced = traced.map(|count| count + 1);
            }
            Some("end") if traced == Some(0) => {
                return Err("a traced run recorded no audit events".into());
            }
            Some("end") => traced = None,
            _ => {}
        }
    }
    Ok(())
}

pub(crate) fn hex(command: &str) -> String {
    command.bytes().map(|byte| format!("{byte:02x}")).collect()
}
