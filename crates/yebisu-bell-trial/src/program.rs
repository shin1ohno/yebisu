//! Starts and stops the program under test in a private directory. Its
//! environment is empty except for what is set here, so it can neither see the
//! owner's files nor a proxy, and its only way to "Apple" is the fake one.

use std::ffi::OsString;
use std::fs::{DirBuilder, File, Permissions};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde_json::json;
use tokio::process::{Child, Command};
use tokio::time::{Instant, sleep};

use crate::client::{Call, Client};
use crate::profile::Profile;
use crate::schedule::Stop;
use crate::wire::frame::hex;
use crate::wire::keys::random;
use crate::{Error, Result};

pub struct Sandbox {
    root: PathBuf,
    keep: bool,
}

impl Sandbox {
    /// The path stays short because Unix socket names end at about 100 bytes.
    pub fn new(parent: &Path, keep: bool) -> Result<Self> {
        let root = parent.join(format!("ybt-{}", hex(&random::<5>()?)));
        let sandbox = Self { root, keep };
        for path in [
            sandbox.root.clone(),
            sandbox.home(),
            sandbox.state(),
            sandbox.state().join("apns"),
            sandbox.work(),
        ] {
            DirBuilder::new()
                .mode(0o700)
                .create(&path)
                .map_err(|source| Error::File {
                    action: "create",
                    path,
                    source,
                })?;
        }
        Ok(sandbox)
    }

    /// Where another one like this belongs.
    pub fn like(&self) -> (PathBuf, bool) {
        let parent = self.root.parent().unwrap_or(&self.root);
        (parent.to_owned(), self.keep)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub fn state(&self) -> PathBuf {
        self.root.join("state")
    }

    /// Working directories of the fake agents.
    pub fn work(&self) -> PathBuf {
        self.root.join("work")
    }

    pub fn log(&self) -> PathBuf {
        self.root.join("serve.log")
    }

    pub fn write(&self, name: &str, content: &[u8]) -> Result<()> {
        let path = self.state().join(name);
        std::fs::write(&path, content)
            .and_then(|()| std::fs::set_permissions(&path, Permissions::from_mode(0o600)))
            .map_err(|source| Error::File {
                action: "write",
                path,
                source,
            })
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if !self.keep {
            // Best effort: the directory holds invented questions only.
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

/// How to start any process of the program under test.
#[derive(Clone)]
pub struct Launcher {
    program: PathBuf,
    environment: Vec<(OsString, OsString)>,
}

impl Launcher {
    pub fn new(program: &Path, sandbox: &Sandbox, profile: &Profile) -> Self {
        let home = sandbox.home();
        let mut environment: Vec<(OsString, OsString)> = vec![
            ("HOME".into(), home.clone().into()),
            ("XDG_CONFIG_HOME".into(), home.join(".config").into()),
            ("XDG_STATE_HOME".into(), home.join(".state").into()),
            ("XDG_RUNTIME_DIR".into(), home.join(".run").into()),
            ("YEBISU_BELL_STATE".into(), sandbox.state().into()),
            ("LANG".into(), "C.UTF-8".into()),
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
        ];
        environment.extend(
            profile
                .env
                .iter()
                .map(|(name, value)| (name.into(), value.into())),
        );
        Self {
            program: program.to_owned(),
            environment,
        }
    }

    pub fn command(&self, arguments: &[String]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(arguments)
            .env_clear()
            .envs(self.environment.iter().cloned())
            .kill_on_drop(true);
        command
    }
}

pub struct Setup {
    pub name: &'static str,
    pub lifetime_ms: u64,
    pub apple: SocketAddr,
    /// The provider key that the fake Apple knows, PKCS#8 PEM.
    pub key_pem: String,
    pub key_id: String,
    pub team_id: String,
}

pub struct Program {
    /// `config.toml` with `{address}` where the address belongs.
    config: String,
    sandbox: Arc<Sandbox>,
    launcher: Launcher,
    arguments: Vec<String>,
    /// The program's own output, kept to look for texts that leak.
    log: File,
    address: SocketAddr,
    ready: Duration,
    child: Option<Child>,
    /// It has not run yet, so its log holds no text of a question.
    is_new: bool,
    /// It listens nowhere, so only its own command says that it is ready.
    is_linked: bool,
}

impl Program {
    /// Writes the configuration; `start` runs it.
    pub fn new(
        launcher: Launcher,
        sandbox: &Arc<Sandbox>,
        profile: &Profile,
        setup: Setup,
    ) -> Result<Self> {
        let Setup { name, apple, .. } = setup;
        let minutes = setup.lifetime_ms.div_ceil(60_000).clamp(1, 10_080);
        let risks = serde_json::to_string(&profile.high_risk)?;
        let mut config = format!(
            "role = \"hub\"\nname = \"{name}\"\nlisten = \"{{address}}\"\n\n\
             [policy]\nallow = \"unlocked\"\nlifetime_minutes = {minutes}\n\
             present_delay_seconds = 0\nhigh_risk = {risks}\n\n\
             [trial]\napns_endpoint = \"http://{apple}\"\n"
        );
        if let Some(key) = &profile.lifetime_key {
            config.push_str(&format!("{key} = {}\n", setup.lifetime_ms));
        }
        sandbox.write("apns/AuthKey.p8", setup.key_pem.as_bytes())?;
        let apns = json!({
            "key_id": setup.key_id, "team_id": setup.team_id, "topic": profile.topic,
        });
        sandbox.write("apns/config.json", &serde_json::to_vec_pretty(&apns)?)?;
        let mut program = Self::with(config, launcher, sandbox, profile)?;
        program.move_port()?;
        Ok(program)
    }

    fn with(
        config: String,
        launcher: Launcher,
        sandbox: &Arc<Sandbox>,
        profile: &Profile,
    ) -> Result<Self> {
        let path = sandbox.log();
        let log = File::options()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|source| Error::File {
                action: "open",
                path,
                source,
            })?;
        Ok(Self {
            config,
            sandbox: sandbox.clone(),
            launcher,
            arguments: profile.serve.clone(),
            log,
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
            ready: Duration::from_millis(profile.ready_ms),
            child: None,
            is_new: true,
            is_linked: false,
        })
    }

    /// A host that joins a hub, which it reaches at `dial` only.
    pub fn linked(
        launcher: Launcher,
        sandbox: &Arc<Sandbox>,
        profile: &Profile,
        name: &str,
        lifetime_ms: u64,
        dial: SocketAddr,
    ) -> Result<Self> {
        let minutes = lifetime_ms.div_ceil(60_000).clamp(1, 10_080);
        let risks = serde_json::to_string(&profile.high_risk)?;
        // It sends no push; nothing listens at this address.
        let mut config = format!(
            "role = \"satellite\"\nname = \"{name}\"\n\n\
             [policy]\nallow = \"unlocked\"\nlifetime_minutes = {minutes}\n\
             present_delay_seconds = 0\nhigh_risk = {risks}\n\n\
             [trial]\napns_endpoint = \"http://127.0.0.1:9\"\ndial = \"{dial}\"\n"
        );
        if let Some(key) = &profile.lifetime_key {
            config.push_str(&format!("{key} = {lifetime_ms}\n"));
        }
        sandbox.write("config.toml", config.as_bytes())?;
        Ok(Self {
            is_linked: true,
            ..Self::with(config, launcher, sandbox, profile)?
        })
    }

    /// Writes the configuration with another free port.
    pub fn move_port(&mut self) -> Result<()> {
        self.address = free_port()?;
        let config = self.config.replace("{address}", &self.address.to_string());
        self.sandbox.write("config.toml", config.as_bytes())
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    pub async fn start(&mut self) -> Result<()> {
        let output = || {
            self.log.try_clone().map_err(|source| Error::Io {
                action: "write the program's log",
                source,
            })
        };
        let child = self
            .launcher
            .command(&self.arguments)
            .stdin(Stdio::null())
            .stdout(output()?)
            .stderr(output()?)
            .spawn()
            .map_err(|source| Error::Start {
                what: "the program",
                source,
            })?;
        self.child = Some(child);
        self.wait_ready().await?;
        self.is_new = false;
        Ok(())
    }

    fn not_ready(&self, why: &'static str) -> Error {
        let log = crate::record::read_text(&self.sandbox.log()).unwrap_or_default();
        let last = log.lines().rfind(|line| !line.trim().is_empty());
        let last = last.filter(|_| self.is_new).unwrap_or("not shown");
        Error::NotReady {
            why,
            log: crate::text::one_line(last).chars().take(300).collect(),
        }
    }

    async fn wait_ready(&mut self) -> Result<()> {
        let limit = Duration::from_secs(1);
        let client = Client::new(self.address, None, limit)?;
        let deadline = Instant::now() + self.ready;
        while Instant::now() < deadline {
            if !self.is_running() {
                return Err(self.not_ready("it ended at once"));
            }
            let is_ready = if self.is_linked {
                let status = ["status", "--json"].map(str::to_owned);
                let output = self.launcher.command(&status).output().await;
                output.is_ok_and(|output| {
                    let text = String::from_utf8_lossy(&output.stdout);
                    crate::linked::is_running(&text)
                })
            } else {
                let reply = client.call(Call::get("/v1/ping")).await;
                reply.is_ok_and(|reply| reply.is_success())
            };
            if is_ready && self.is_running() {
                return Ok(());
            }
            sleep(Duration::from_millis(10)).await;
        }
        Err(self.not_ready("no answer to GET /v1/ping"))
    }

    pub fn is_running(&mut self) -> bool {
        self.child
            .as_mut()
            .is_some_and(|child| matches!(child.try_wait(), Ok(None)))
    }

    /// Returns false when the program had already ended by itself or had to be
    /// killed because it ignored the request to end.
    pub async fn stop(&mut self, how: Stop) -> Result<bool> {
        let Some(mut child) = self.child.take() else {
            return Ok(false);
        };
        if !matches!(child.try_wait(), Ok(None)) {
            return Ok(false);
        }
        let ended = |source| Error::Io {
            action: "end the program",
            source,
        };
        if how == Stop::Terminate
            && let Some(id) = child.id()
        {
            terminate(id).await?;
            if tokio::time::timeout(Duration::from_secs(5), child.wait())
                .await
                .is_ok()
            {
                return Ok(true);
            }
            child.kill().await.map_err(ended)?;
            return Ok(false);
        }
        child.kill().await.map_err(ended)?;
        Ok(true)
    }
}

/// `kill` instead of a system call: this workspace forbids unsafe code.
pub async fn terminate(id: u32) -> Result<()> {
    Command::new("kill")
        .args(["-TERM", &id.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .await
        .map(|_| ())
        .map_err(|source| Error::Start {
            what: "kill",
            source,
        })
}

/// The ports outside the range from which the system serves outgoing connections,
/// so that a schedule running beside this one cannot take one by accident.
const PORTS: std::ops::Range<u32> = 20_000..32_000;

/// A port that nobody has now. The program cannot say which one it chose by
/// itself, so a gap remains until it listens. Within one runner no port comes a
/// second time before all have had their turn: two schedules once met by chance,
/// and the one that came late found the other's program in place of its own. Other
/// runners beside this one begin elsewhere.
fn free_port() -> Result<SocketAddr> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let count = PORTS.end - PORTS.start;
    let first = std::process::id().wrapping_mul(97);
    let mut last = std::io::ErrorKind::AddrInUse.into();
    for _ in 0..64 {
        let turn = first.wrapping_add(NEXT.fetch_add(1, Ordering::Relaxed));
        let port =
            u16::try_from(PORTS.start + turn % count).map_err(|_| Error::Shape("a port number"))?;
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => {
                return listener.local_addr().map_err(|source| Error::Io {
                    action: "find a free port",
                    source,
                });
            }
            Err(error) => last = error,
        }
    }
    Err(Error::Io {
        action: "find a free port",
        source: last,
    })
}
