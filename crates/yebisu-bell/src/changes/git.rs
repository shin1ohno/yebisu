//! Runs `git` against a repository whose configuration may be hostile.
//!
//! Git runs programs named in the repository's configuration even for a
//! comparison: `core.fsmonitor`, hooks, `diff.external`, `diff.*.command`,
//! `diff.*.textconv`, `filter.*.clean` and `.process`, and for a partial clone
//! `core.sshCommand` and remote helpers. Submodules bring their own. Naming
//! every one to switch it off would miss the next one, and drivers have names
//! chosen by the repository. Therefore the comparison runs with a Git
//! directory of our own, the [`Bench`]: it borrows the repository's objects and
//! a copy of its index, and none of its configuration, hooks or attributes.
//! A `.gitattributes` file can then still name a driver, but no driver exists.
//!
//! Only questions that run nothing are asked of the real Git directory:
//! `rev-parse` and `config --list`. The switches below are given there too.

use super::{Error, plain};
use std::{
    ffi::{OsStr, OsString},
    io::Read as _,
    os::unix::fs::{DirBuilderExt as _, PermissionsExt as _},
    path::{Path, PathBuf},
    process::Stdio,
    sync::atomic::{AtomicU32, Ordering},
};
use tokio::{io::AsyncReadExt as _, process::Command};

/// Output of one comparison. Beyond it the rest of the files have no lines.
const MAX_DIFF: usize = 8 * 1024 * 1024;
const MAX_LIST: usize = 1024 * 1024;
const MAX_FACTS: usize = 256 * 1024;
/// A larger index belongs to a repository no phone can show anyway.
const MAX_INDEX: u64 = 256 * 1024 * 1024;

/// Switches for every call, though the bench has nothing to switch off.
const SWITCHES: &[&str] = &[
    "core.askPass=",
    "core.bigFileThreshold=2m",
    "core.fsmonitor=false",
    "core.hooksPath=/dev/null",
    "core.pager=cat",
    "core.quotePath=false",
    "core.sshCommand=false",
    "core.untrackedCache=false",
    "credential.helper=",
    "diff.external=",
    "diff.submodule=short",
    "protocol.allow=never",
    "submodule.recurse=false",
];

/// Settings that say how files are stored on this disk. They are copied, so
/// that a file does not look changed only because the bench lacks them.
const STORAGE: &[&str] = &[
    "core.autocrlf",
    "core.checkstat",
    "core.eol",
    "core.filemode",
    "core.ignorecase",
    "core.precomposeunicode",
    "core.symlinks",
    "core.trustctime",
];

pub(super) struct Output {
    pub(super) bytes: Vec<u8>,
    /// There was more, or it failed on the way.
    pub(super) cut: bool,
}

/// `git`, found by an absolute path: a name would also be looked up in the
/// untrusted folder when `PATH` has a relative entry.
fn program() -> Result<PathBuf, Error> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let usual = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"];
    std::env::split_paths(&path)
        .chain(usual.iter().map(PathBuf::from))
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join("git"))
        .find(|file| {
            file.metadata()
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
        .ok_or(Error::NoGit)
}

struct Git {
    program: PathBuf,
    folder: PathBuf,
    variables: Vec<(&'static str, OsString)>,
}

impl Git {
    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(["--no-pager", "--literal-pathspecs"])
            .args(SWITCHES.iter().flat_map(|switch| ["-c", switch]))
            .current_dir(&self.folder)
            .env_clear()
            .envs([
                // Goes before `protocol.NAME.allow`, which goes before the
                // `protocol.allow` above and may be the repository's.
                ("GIT_ALLOW_PROTOCOL", "none"),
                ("GIT_ATTR_NOSYSTEM", "1"),
                ("GIT_CONFIG_NOSYSTEM", "1"),
                ("GIT_NO_LAZY_FETCH", "1"),
                ("GIT_NO_REPLACE_OBJECTS", "1"),
                ("GIT_OPTIONAL_LOCKS", "0"),
                ("GIT_TERMINAL_PROMPT", "0"),
                ("LC_ALL", "C"),
                ("PATH", "/usr/bin:/bin"),
            ])
            .envs(self.variables.iter().cloned())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }

    /// Runs one command and keeps up to `limit` bytes of what it prints.
    /// `None` when it failed before it printed anything; what a comparison
    /// printed before it failed (an old file is missing) is still true.
    async fn run<I, S>(&self, arguments: I, limit: usize) -> Result<Option<Output>, Error>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut child = self.command().args(arguments).spawn()?;
        let mut bytes = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            let limit = u64::try_from(limit).unwrap_or(u64::MAX);
            stdout.take(limit + 1).read_to_end(&mut bytes).await?;
        }
        if bytes.len() > limit {
            child.kill().await?;
            bytes.truncate(limit);
            return Ok(Some(Output { bytes, cut: true }));
        }
        let cut = !child.wait().await?.success();
        if cut && bytes.is_empty() {
            return Ok(None);
        }
        Ok(Some(Output { bytes, cut }))
    }
}

/// What the comparison needs to know about a repository.
pub(super) struct Repository {
    program: PathBuf,
    pub(super) root: PathBuf,
    /// The short name of the last commit; empty before the first.
    pub(super) base: String,
    commit: Option<String>,
    sha256: bool,
    directory: PathBuf,
    index: PathBuf,
    objects: PathBuf,
    exclude: PathBuf,
    /// The owner's own list of ignored files.
    global_exclude: Option<PathBuf>,
    settings: Vec<(String, String)>,
    /// The owner chose not to see new files.
    hide_untracked: bool,
}

impl Repository {
    pub(super) async fn open(folder: &Path) -> Result<Self, Error> {
        let program = tokio::task::spawn_blocking(program)
            .await
            .map_err(|_| Error::Interrupted)??;
        let folder = tokio::fs::canonicalize(folder)
            .await
            .map_err(|_| Error::NoRepository)?;
        // Not what Git says: `core.worktree` could name any other directory.
        let root = root(&folder).await.ok_or(Error::NoRepository)?;
        let home = std::env::var_os("HOME");
        let git = Git {
            program: program.clone(),
            folder: root.clone(),
            variables: home.iter().map(|home| ("HOME", home.clone())).collect(),
        };
        let places = [
            "rev-parse",
            "--absolute-git-dir",
            "--git-path",
            "index",
            "--git-path",
            "objects",
            "--git-path",
            "info/exclude",
            "--show-object-format",
        ];
        // Without `^{commit}`, which would read the object, and fetch it when
        // it is missing. The bench finds out whether it is there.
        let commit = ["rev-parse", "--quiet", "--verify", "HEAD"];
        let settings = ["config", "--list", "--null", "--show-scope"];
        let (places, commit, settings) = tokio::join!(
            git.run(places, MAX_FACTS),
            git.run(commit, MAX_FACTS),
            git.run(settings, MAX_FACTS),
        );
        let places = places?
            .filter(|output| !output.cut)
            .ok_or(Error::NoRepository)?
            .bytes;
        let mut places = places.split(|byte| *byte == b'\n').map(|line| {
            use std::os::unix::ffi::OsStrExt as _;
            root.join(OsStr::from_bytes(line))
        });
        let mut place = || places.next().ok_or(Error::NoRepository);
        let (directory, index, objects, exclude) = (place()?, place()?, place()?, place()?);
        let sha256 = place()?.ends_with("sha256");
        let commit = commit?
            .and_then(|output| String::from_utf8(output.bytes).ok())
            .map(|name| name.trim().to_owned())
            .filter(|name| name.len() >= 40 && name.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let mut repository = Self {
            program,
            root: root.clone(),
            base: commit
                .as_deref()
                .and_then(|name| name.get(..12))
                .unwrap_or_default()
                .to_owned(),
            commit,
            sha256,
            directory,
            index,
            objects,
            exclude,
            global_exclude: None,
            settings: Vec::new(),
            hide_untracked: false,
        };
        if let Some(settings) = settings? {
            repository.learn(&settings.bytes, home.as_deref());
        }
        Ok(repository)
    }

    /// Takes the harmless settings from `git config --list --null --show-scope`:
    /// a scope, then `name\nvalue`, each ended by a zero byte. The last wins.
    fn learn(&mut self, list: &[u8], home: Option<&OsStr>) {
        let mut fields = list.split(|byte| *byte == 0).map(String::from_utf8_lossy);
        while let (Some(scope), Some(setting)) = (fields.next(), fields.next()) {
            let (name, value) = setting.split_once('\n').unwrap_or((&setting, "true"));
            let plain = !value.is_empty()
                && value.len() <= 16
                && value.bytes().all(|byte| byte.is_ascii_alphanumeric());
            if plain && STORAGE.contains(&name) {
                self.settings.push((name.to_owned(), value.to_owned()));
            } else if name == "status.showuntrackedfiles" && scope == "global" {
                // An agent could write it into the repository.
                self.hide_untracked = matches!(value, "no" | "false");
            } else if name == "core.excludesfile" && scope == "global" {
                self.global_exclude = Some(match (value.strip_prefix("~/"), home) {
                    (Some(rest), Some(home)) => Path::new(home).join(rest),
                    _ => PathBuf::from(value),
                });
            }
        }
    }

    /// Sets up the comparison.
    pub(super) async fn bench(&self) -> Result<Bench<'_>, Error> {
        let directory = Scratch::make().await?;
        let at = |name: &str| directory.0.join(name);
        tokio::fs::create_dir(at("objects")).await?;
        tokio::fs::create_dir(at("refs")).await?;
        tokio::fs::write(at("HEAD"), "ref: refs/heads/none\n").await?;
        let config = if self.sha256 {
            "[core]\n\trepositoryformatversion = 1\n[extensions]\n\tobjectformat = sha256\n"
        } else {
            "[core]\n\trepositoryformatversion = 0\n"
        };
        tokio::fs::write(at("config"), config).await?;
        let (index, copy) = (self.index.clone(), at("index"));
        tokio::task::spawn_blocking(move || copy_index(&index, &copy))
            .await
            .map_err(|_| Error::Interrupted)??;
        self.link_shared_index(&directory.0).await?;
        let mut variables = vec![
            ("GIT_CONFIG_GLOBAL", OsString::from("/dev/null")),
            ("GIT_DIR", directory.0.clone().into()),
            ("GIT_OBJECT_DIRECTORY", self.objects.clone().into()),
            ("GIT_WORK_TREE", self.root.clone().into()),
        ];
        variables.extend(std::env::var_os("HOME").map(|home| ("HOME", home)));
        Ok(Bench {
            git: Git {
                program: self.program.clone(),
                folder: self.root.clone(),
                variables,
            },
            repository: self,
            _directory: directory,
        })
    }

    /// The other half of a split index lies beside it and is only read.
    async fn link_shared_index(&self, bench: &Path) -> Result<(), Error> {
        let Ok(mut entries) = tokio::fs::read_dir(&self.directory).await else {
            return Ok(());
        };
        let mut linked = 0;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name();
            let shared = name.to_string_lossy().starts_with("sharedindex.");
            // Reading a pipe would only end with the time limit.
            let plain = entry.file_type().await.is_ok_and(|kind| kind.is_file());
            if shared && plain && linked < 8 {
                linked += 1;
                tokio::fs::symlink(entry.path(), bench.join(name)).await?;
            }
        }
        Ok(())
    }
}

/// Copies the index, because refreshing one writes it. The copy keeps its time:
/// Git reads a file again when the file is not older than the index, since such
/// a change may leave size and time as they were.
fn copy_index(index: &Path, copy: &Path) -> Result<(), Error> {
    let mut index = match plain::open(index) {
        Ok(index) => index,
        // Nothing was ever added.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(Error::Failed("reading the index")),
    };
    let about = index.metadata()?;
    if about.len() > MAX_INDEX {
        return Err(Error::TooLarge);
    }
    let mut copy = std::fs::File::create_new(copy)?;
    std::io::copy(&mut (&mut index).take(MAX_INDEX), &mut copy)?;
    copy.set_modified(about.modified()?)?;
    Ok(())
}

/// The nearest directory above `folder` that has a `.git`.
async fn root(folder: &Path) -> Option<PathBuf> {
    for directory in folder.ancestors() {
        if tokio::fs::symlink_metadata(directory.join(".git"))
            .await
            .is_ok()
        {
            return Some(directory.to_owned());
        }
    }
    None
}

/// A Git directory of our own that borrows a repository's objects.
pub(super) struct Bench<'a> {
    git: Git,
    repository: &'a Repository,
    _directory: Scratch,
}

impl Bench<'_> {
    fn settings(&self) -> impl Iterator<Item = OsString> {
        self.repository
            .settings
            .iter()
            .flat_map(|(name, value)| ["-c".into(), format!("{name}={value}").into()])
    }

    /// The list of changed files, their counts and their patches, in this order
    /// and from one comparison.
    pub(super) async fn diff(&self) -> Result<Output, Error> {
        // Git knows the empty tree of both kinds without storing it.
        let empty = if self.repository.sha256 {
            "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
        } else {
            "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
        };
        let options = [
            "diff",
            "--raw",
            "--numstat",
            "--patch",
            "--unified=3",
            "-z",
            "--find-renames",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--ignore-submodules=all",
            "--src-prefix=a/",
            "--dst-prefix=b/",
            self.repository.commit.as_deref().unwrap_or(empty),
            "--",
        ];
        let arguments = self.settings().chain(options.iter().map(OsString::from));
        self.git
            .run(arguments, MAX_DIFF)
            .await?
            .ok_or(Error::Failed("comparing"))
    }

    /// New files that nothing ignores.
    pub(super) async fn untracked(&self) -> Result<Output, Error> {
        if self.repository.hide_untracked {
            return Ok(Output {
                bytes: Vec::new(),
                cut: false,
            });
        }
        let mut arguments: Vec<OsString> = self.settings().collect();
        if let Some(file) = &self.repository.global_exclude {
            let mut setting = OsString::from("core.excludesFile=");
            setting.push(file);
            arguments.extend(["-c".into(), setting]);
        }
        arguments.extend(["ls-files", "--others", "--exclude-standard", "-z"].map(OsString::from));
        if tokio::fs::metadata(&self.repository.exclude).await.is_ok() {
            let mut option = OsString::from("--exclude-from=");
            option.push(&self.repository.exclude);
            arguments.push(option);
        }
        self.git
            .run(arguments, MAX_LIST)
            .await?
            .ok_or(Error::Failed("listing new files"))
    }
}

/// A private temporary directory, removed with its content.
struct Scratch(PathBuf);

impl Scratch {
    async fn make() -> Result<Self, Error> {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let made = tokio::task::spawn_blocking(|| {
            let parent = std::env::temp_dir();
            for _ in 0..64 {
                let number = NEXT.fetch_add(1, Ordering::Relaxed);
                let name = format!("yebisu-bell-{}-{number}", std::process::id());
                let path = parent.join(name);
                // Creating fails when anything is there already, so nobody can
                // prepare the directory in advance.
                match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => return Ok(Self(path)),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                    Err(error) => return Err(Error::Io(error)),
                }
            }
            Err(Error::Io(std::io::ErrorKind::AlreadyExists.into()))
        });
        made.await.map_err(|_| Error::Interrupted)?
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A few small files. A failure leaves them to the system's cleaning.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
