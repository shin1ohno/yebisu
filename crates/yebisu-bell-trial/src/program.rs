//! Starts and stops the program under test in a private directory. Its
//! environment is empty except for what is set here, so it can neither see the
//! owner's files nor a proxy, and its only way to "Apple" is the fake one.

use std::ffi::OsString;
use std::fs::{DirBuilder, File, Permissions};
use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::process::{Child, Command};
use tokio::time::{Instant, sleep};

use crate::client::{Call, Client};
use crate::profile::{Profile, fill};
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
    launcher: Launcher,
    arguments: Vec<String>,
    /// The program's own output, kept to look for texts that leak.
    log: File,
    address: SocketAddr,
    ready: Duration,
    child: Option<Child>,
}

impl Program {
    /// Writes the configuration; `start` runs it.
    pub fn new(
        launcher: Launcher,
        sandbox: &Sandbox,
        profile: &Profile,
        setup: &Setup,
    ) -> Result<Self> {
        let address = free_port()?;
        let Setup { name, apple, .. } = setup;
        let minutes = profile.lifetime_ms(setup.lifetime_ms).div_ceil(60_000);
        let mut config = format!(
            "role = \"hub\"\nname = \"{name}\"\nlisten = \"{address}\"\n\n\
             [policy]\nallow = \"unlocked\"\nlifetime_minutes = {minutes}\n\
             screen_channel = false\nhigh_risk = []\n\n\
             [trial]\napns_endpoint = \"http://{apple}\"\n"
        );
        if let Some(key) = &profile.lifetime_key {
            config.push_str(&format!("{key} = {}\n", setup.lifetime_ms));
        }
        sandbox.write("config.toml", config.as_bytes())?;
        sandbox.write("apns/AuthKey.p8", setup.key_pem.as_bytes())?;
        let names = [
            ("key_id", setup.key_id.as_str()),
            ("team_id", setup.team_id.as_str()),
            ("topic", profile.topic.as_str()),
        ];
        let apns = serde_json::to_vec_pretty(&fill(&profile.apns_config, &names))?;
        sandbox.write("apns/config.json", &apns)?;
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
            launcher,
            arguments: profile.serve.clone(),
            log,
            address,
            ready: Duration::from_millis(profile.ready_ms),
            child: None,
        })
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
        self.wait_ready().await
    }

    async fn wait_ready(&mut self) -> Result<()> {
        let limit = Duration::from_secs(1);
        let client = Client::new(self.address, None, limit)?;
        let deadline = Instant::now() + self.ready;
        while Instant::now() < deadline {
            if !self.is_running() {
                return Err(Error::NotReady("it ended at once; see serve.log"));
            }
            if client
                .call(Call::get("/v1/ping"))
                .await
                .is_ok_and(|reply| reply.is_success())
            {
                return Ok(());
            }
            sleep(Duration::from_millis(10)).await;
        }
        Err(Error::NotReady("no answer to GET /v1/ping"))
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
async fn terminate(id: u32) -> Result<()> {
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

/// The port is free now and is taken a moment later; the short gap is accepted
/// because the program cannot tell which port it chose by itself.
fn free_port() -> Result<SocketAddr> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|listener| listener.local_addr())
        .map_err(|source| Error::Io {
            action: "find a free port",
            source,
        })
}
