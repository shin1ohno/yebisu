use std::fs::Permissions;
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use yebisu_bell_trial::wire::keys::Key;
use yebisu_bell_trial::{Error, Result};

pub struct Config {
    pub state: PathBuf,
    pub name: String,
    pub listen: SocketAddr,
    pub lifetime: Duration,
    pub handover: Duration,
    pub high_risk: Vec<String>,
    pub apns: SocketAddr,
    pub key_id: String,
    pub team_id: String,
    pub topic: String,
    pub push_key: Key,
}

pub fn state() -> Result<PathBuf> {
    std::env::var_os("YEBISU_BELL_STATE")
        .map(PathBuf::from)
        .ok_or_else(|| Error::Usage("YEBISU_BELL_STATE is not set".to_owned()))
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    std::fs::read(path).map_err(|source| Error::File {
        action: "read",
        path: path.to_owned(),
        source,
    })
}

impl Config {
    pub fn load() -> Result<Self> {
        let state = state()?;
        let text = String::from_utf8_lossy(&read(&state.join("config.toml"))?).into_owned();
        // Names are unique across the tables this program uses, so the tables
        // themselves can be ignored.
        let value = |name: &str| {
            text.lines().find_map(|line| {
                let (key, value) = line.split_once('=')?;
                (key.trim() == name).then(|| value.trim().trim_matches('"').to_owned())
            })
        };
        let need = |name: &'static str| value(name).ok_or(Error::Shape(name));
        let minutes: u64 = need("lifetime_minutes")?
            .parse()
            .map_err(|_| Error::Shape("lifetime_minutes"))?;
        let lifetime = value("lifetime_ms")
            .and_then(|text| text.parse().ok())
            .map_or(Duration::from_secs(minutes * 60), Duration::from_millis);
        let endpoint = need("apns_endpoint")?;
        let apns: Value = serde_json::from_slice(&read(&state.join("apns/config.json"))?)?;
        let field = |name: &'static str| {
            apns[name]
                .as_str()
                .map(str::to_owned)
                .ok_or(Error::Shape("apns/config.json"))
        };
        let pem = String::from_utf8_lossy(&read(&state.join("apns/AuthKey.p8"))?).into_owned();
        let secret = {
            use p256::pkcs8::DecodePrivateKey as _;
            p256::SecretKey::from_pkcs8_pem(&pem).map_err(|_| Error::Crypto("AuthKey.p8"))?
        };
        Ok(Self {
            name: need("name")?,
            listen: need("listen")?
                .parse()
                .map_err(|_| Error::Shape("listen"))?,
            lifetime,
            handover: handover()?,
            high_risk: serde_json::from_str(&need("high_risk")?)?,
            apns: endpoint
                .trim_start_matches("http://")
                .parse()
                .map_err(|_| Error::Shape("apns_endpoint"))?,
            key_id: field("key_id")?,
            team_id: field("team_id")?,
            topic: field("topic")?,
            push_key: Key::from_bytes(&secret.to_bytes())?,
            state,
        })
    }
}

/// How long to look for the agent's proof: 5 s, or less for quick trials.
fn handover() -> Result<Duration> {
    let Ok(text) = std::env::var("BELL_REFERENCE_HANDOVER_MS") else {
        return Ok(Duration::from_secs(5));
    };
    text.parse()
        .map(Duration::from_millis)
        .map_err(|_| Error::Usage("BELL_REFERENCE_HANDOVER_MS is no number".to_owned()))
}

/// Reads a private key file, or makes one on the first start.
pub fn key_file(path: &Path) -> Result<Key> {
    if let Ok(bytes) = std::fs::read(path) {
        return Key::from_bytes(&bytes);
    }
    let key = Key::new()?;
    write(path, &key.to_bytes())?;
    Ok(key)
}

pub fn write(path: &Path, bytes: &[u8]) -> Result<()> {
    let error = |source| Error::File {
        action: "write",
        path: path.to_owned(),
        source,
    };
    if let Some(parent) = path.parent() {
        private_directory(parent).map_err(error)?;
    }
    std::fs::write(path, bytes)
        .and_then(|()| std::fs::set_permissions(path, Permissions::from_mode(0o600)))
        .map_err(error)
}

pub fn private_directory(path: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(path)?;
    std::fs::set_permissions(path, Permissions::from_mode(0o700))
}
