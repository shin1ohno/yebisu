//! What a path says about itself. Nothing here looks at the disk, so a
//! symbolic link with a harmless name is not seen through.

use super::Risk;

/// Files that hold keys, tokens or passwords, in lower case.
const SECRET_NAMES: [&str; 27] = [
    ".credentials.json",
    ".env",
    ".envrc.local",
    ".git-credentials",
    ".htpasswd",
    ".my.cnf",
    ".netrc",
    ".npmrc",
    ".pgpass",
    ".pypirc",
    ".vault-token",
    "_netrc",
    "application_default_credentials.json",
    "auth.json",
    "credentials",
    "credentials.json",
    "credentials.toml",
    "id_dsa",
    "id_ecdsa",
    "id_ed25519",
    "id_rsa",
    "secrets.json",
    "secrets.toml",
    "secrets.yaml",
    "secrets.yml",
    "service-account.json",
    "shadow",
];
const SECRET_EXTENSIONS: [&str; 11] = [
    "jks",
    "kdbx",
    "key",
    "keychain",
    "keychain-db",
    "keystore",
    "p12",
    "p8",
    "pem",
    "pfx",
    "tfstate",
];
/// Folders whose content is secret, wherever they are.
const SECRET_FOLDERS: [&str; 7] = [
    ".aws",
    ".azure",
    ".gnupg",
    ".kube",
    ".password-store",
    ".ssh",
    "keychains",
];
/// Public or harmless files of a secret folder.
const PUBLIC_NAMES: [&str; 3] = ["config", "known_hosts", "allowed_signers"];
/// The fixed beginning a pattern needs before it is compared with names: `a*`
/// would stand for almost anything.
const MIN_PATTERN: usize = 3;
const EXAMPLE_ENDINGS: [&str; 5] = [".dist", ".example", ".sample", ".template", ".tpl"];

/// Files that some program runs later without asking again.
const RUN_NAMES: [&str; 39] = [
    ".bash_aliases",
    ".bash_login",
    ".bash_logout",
    ".bash_profile",
    ".bashrc",
    ".claude.json",
    ".curlrc",
    ".cshrc",
    ".envrc",
    ".gitconfig",
    ".gitlab-ci.yml",
    ".inputrc",
    ".kshrc",
    ".lefthook.yml",
    ".mcp.json",
    ".pre-commit-config.yaml",
    ".profile",
    ".pythonrc",
    ".screenrc",
    ".tmux.conf",
    ".travis.yml",
    ".vimrc",
    ".wgetrc",
    ".xinitrc",
    ".xprofile",
    ".zlogin",
    ".zlogout",
    ".zprofile",
    ".zshenv",
    ".zshrc",
    "authorized_keys",
    "azure-pipelines.yml",
    "bitbucket-pipelines.yml",
    "config.fish",
    "crontab",
    "jenkinsfile",
    "lefthook.yml",
    "sitecustomize.py",
    "sudoers",
];
/// Folders of such files, and those that steer an agent or this program.
const RUN_FOLDERS: [&str; 23] = [
    ".aws",
    ".buildkite",
    ".circleci",
    ".claude",
    ".codex",
    ".cursor",
    ".devcontainer",
    ".forgejo",
    ".githooks",
    ".gnupg",
    ".husky",
    ".kube",
    ".ssh",
    ".vscode",
    ".woodpecker",
    "autostart",
    "cron.d",
    "cron.daily",
    "cron.hourly",
    "cron.weekly",
    "launchagents",
    "launchdaemons",
    "systemd",
];
/// Two folders that mean this only together.
const RUN_PAIRS: [(&str, &str); 3] = [
    (".github", "actions"),
    (".github", "workflows"),
    (".gitea", "workflows"),
];
/// First folders of an absolute path that belong to the system.
const SYSTEM_FOLDERS: [&str; 10] = [
    "bin", "boot", "etc", "lib", "library", "proc", "sbin", "sys", "system", "usr",
];
/// Devices that take a write without harm.
const HARMLESS_DEVICES: [&str; 9] = [
    "fd", "full", "null", "ptmx", "random", "shm", "stderr", "stdout", "tty",
];

/// A path without `.`, `..` and doubled slashes.
struct Parts {
    absolute: bool,
    names: Vec<String>,
}

impl Parts {
    fn new(path: &str) -> Self {
        let drive = path.as_bytes().get(1) == Some(&b':') || path.starts_with("\\\\");
        let path = if drive {
            path.replace('\\', "/")
        } else {
            path.to_owned()
        };
        // `~` and `$HOME` are absolute for everything that is asked here.
        let absolute = drive || path.starts_with(['/', '~', '$']);
        let mut names: Vec<String> = Vec::new();
        for name in path.split('/') {
            match name {
                "" | "." => {}
                ".." if absolute || names.last().is_some_and(|last| last != "..") => {
                    names.pop();
                }
                other => names.push(other.to_owned()),
            }
        }
        Self { absolute, names }
    }

    fn lower(mut self) -> Self {
        // macOS finds `.SSH` when asked for `.ssh`.
        for name in &mut self.names {
            *name = name.to_lowercase();
        }
        self
    }

    fn file(&self) -> &str {
        self.names.last().map_or("", String::as_str)
    }

    /// The settings and hooks of a repository, also of a submodule in it.
    fn steers_git(&self) -> bool {
        let Some(at) = self.names.iter().position(|name| name == ".git") else {
            return false;
        };
        let inside = &self.names[at + 1..];
        inside.iter().any(|name| name == "hooks")
            || inside.last().is_some_and(|name| name == "config")
    }

    fn within(&self, folders: &[&str]) -> bool {
        self.names
            .iter()
            .any(|name| folders.contains(&name.as_str()))
    }
}

/// The settings of this program, which hold no secret and steer what it asks.
const OWN_SETTINGS: &str = "config.toml";

/// The folder where this program keeps the keys of the push service, of its
/// certificate authority and of this host. Whoever has a copy can pose as this
/// host to every device.
#[derive(Clone, Debug, Default)]
pub(super) struct Own(Option<Vec<String>>);

impl Own {
    /// `folder` is where it really is; the usual place counts anyway.
    pub fn new(folder: Option<&str>) -> Self {
        let names = folder.map(|folder| Parts::new(folder).lower().names);
        Self(names.filter(|names| !names.is_empty()))
    }

    /// Whether `path` is that folder or in it.
    fn has(&self, path: &Parts) -> bool {
        let usual = path.names.windows(2).any(|pair| {
            let [first, second] = pair else { return false };
            second == "yebisu-bell" && (first == "state" || first.contains("xdg_state_home"))
        });
        let first = path.names.first().map_or("", String::as_str);
        if usual || (first.starts_with('$') && first.contains("yebisu_bell_state")) {
            return true;
        }
        let Some(own) = &self.0 else { return false };
        // `~` is some beginning of the real path; which one is not known here.
        let from_home = path.absolute && first.starts_with(['~', '$']);
        if from_home {
            let rest = &path.names[1..];
            (1..=rest.len()).any(|most| own.ends_with(&rest[..most]))
        } else {
            path.absolute && path.names.starts_with(own)
        }
    }

    /// Why a call that names `path` is risky, whatever it does there. The two
    /// sockets take commands, and everything else but the settings is secret or
    /// says who asked what.
    pub fn risk(&self, path: &str) -> Option<Risk> {
        let path = Parts::new(path).lower();
        if !self.has(&path) {
            return None;
        }
        match path.file() {
            OWN_SETTINGS => None,
            file if file.ends_with(".sock") => Some(Risk::Unguarded),
            _ => Some(Risk::Secret),
        }
    }

    /// The same for writing, which can change what this program asks.
    pub fn write_risk(&self, path: &str) -> Option<Risk> {
        let settings = || {
            self.has(&Parts::new(path).lower())
                .then_some(Risk::RunsLater)
        };
        self.risk(path).or_else(settings)
    }
}

/// Holds a key, a token or a password.
pub(super) fn is_secret(path: &str) -> bool {
    let path = Parts::new(path).lower();
    let file = path.file();
    if EXAMPLE_ENDINGS.iter().any(|ending| file.ends_with(ending)) || file.ends_with(".pub") {
        return false;
    }
    if path.within(&SECRET_FOLDERS) {
        return !PUBLIC_NAMES.contains(&file);
    }
    // `.env*` stands for every name that begins like this.
    let start = file.split(['*', '?', '[', '{']).next().unwrap_or_default();
    let stands_for_secret = start.len() < file.len()
        && start.len() >= MIN_PATTERN
        && SECRET_NAMES.iter().any(|name| name.starts_with(start));
    let extension = file.rsplit_once('.').map(|(_, extension)| extension);
    stands_for_secret
        || SECRET_NAMES.contains(&file)
        || file.starts_with(".env.")
        || extension
            .is_some_and(|extension| extension == "env" || SECRET_EXTENSIONS.contains(&extension))
}

/// What writing to `path` could cause, wherever the agent works.
pub(super) fn write_risk(path: &str) -> Option<Risk> {
    if is_secret(path) {
        return Some(Risk::Secret);
    }
    let path = Parts::new(path).lower();
    let file = path.file();
    let pair = path.names.windows(2).any(|pair| {
        let [first, second] = pair else { return false };
        RUN_PAIRS.contains(&(first.as_str(), second.as_str()))
    });
    if pair || path.steers_git() || path.within(&RUN_FOLDERS) || RUN_NAMES.contains(&file) {
        return Some(Risk::RunsLater);
    }
    let mut folders = path.names.iter().map(String::as_str);
    if !path.absolute {
        return None;
    }
    let mut first = folders.next()?;
    if first == "private" {
        first = folders.next()?;
    }
    if first == "dev" {
        let device = folders.next().unwrap_or_default();
        return (!HARMLESS_DEVICES.contains(&device)).then_some(Risk::Disk);
    }
    SYSTEM_FOLDERS.contains(&first).then_some(Risk::System)
}

/// Whether `path` leaves `folder`, or cannot be compared with it.
pub(super) fn is_outside(path: &str, folder: &str) -> bool {
    let folder = Parts::new(folder);
    let path = Parts::new(path);
    if !folder.absolute || path.names.is_empty() {
        return true;
    }
    if !path.absolute {
        return path.names.first().is_some_and(|name| name == "..");
    }
    !path.names.starts_with(&folder.names)
}
