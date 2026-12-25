//! A host that is this machine: scripts run in its /bin/sh, sent as the app
//! sends them.
use super::{
    Error,
    reader::{Output, Run},
};
use std::{
    io::Read as _,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) struct Host(pub(crate) PathBuf);

impl Host {
    pub(crate) fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("yf{:x}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap_or_else(|e| panic!("host: {e}"));
        let dir = dir.canonicalize().unwrap_or_else(|e| panic!("host: {e}"));
        Self(dir)
    }

    pub(crate) fn write(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        std::fs::write(&path, bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        path
    }

    /// git in `folder`, as the person who owns the repository runs it.
    pub(crate) fn git(&self, folder: &str, words: &[&str]) {
        let status = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(words)
            .current_dir(self.0.join(folder))
            .env("HOME", &self.0)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(Stdio::null())
            .status()
            .unwrap_or_else(|e| panic!("git: {e}"));
        assert!(status.success(), "git {words:?}");
    }

    pub(crate) fn path(&self, name: &str) -> super::HostPath {
        let folder = self.0.to_str().unwrap_or_else(|| panic!("host path"));
        super::HostPath::resolve(if name.is_empty() { "." } else { name }, Some(folder))
            .unwrap_or_else(|e| panic!("{name}: {e:?}"))
    }

    pub(crate) fn sh(&self, script: &str) -> Output {
        sh(&self.0, script, Duration::from_secs(20)).unwrap_or_else(|e| panic!("{e}"))
    }

    pub(crate) fn runner(&self) -> Run {
        let home = self.0.clone();
        Arc::new(move |_, script, bounds, _| {
            let output = sh(&home, script, bounds.timeout)?;
            if output.bytes.len() > bounds.output {
                return Err(Error::TooLarge);
            }
            Ok(output)
        })
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn sh(home: &Path, script: &str, timeout: Duration) -> Result<Output, Error> {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg(crate::remote_sh::command(script))
        .env_clear()
        .env("HOME", home)
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("sh: {e}"));
    let mut stdout = child.stdout.take().unwrap_or_else(|| panic!("stdout"));
    let output = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.read_to_end(&mut bytes);
        bytes
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap_or_else(|e| panic!("sh: {e}")) {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            return Err(Error::Timeout);
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    Ok(Output {
        code: status.code(),
        bytes: output.join().unwrap_or_else(|_| panic!("stdout")),
    })
}
