//! herdr-app #2135: a saved file survives a power loss at any moment.
use super::*;

/// The real disk, with every step recorded and the file sync failing on
/// request.
struct Recorded {
    steps: Vec<String>,
    sync_fails: bool,
}

impl Recorded {
    fn step(&mut self, what: &str, path: &Path) {
        let name = path.file_name().and_then(|name| name.to_str());
        self.steps
            .push(format!("{what} {}", name.unwrap_or_default()));
    }
}

impl Files for Recorded {
    type File = fs::File;
    fn create(&mut self, path: &Path) -> io::Result<fs::File> {
        self.step("create", path);
        Disk.create(path)
    }
    fn write(&mut self, file: &mut fs::File, bytes: &[u8]) -> io::Result<()> {
        self.steps.push("write".into());
        Disk.write(file, bytes)
    }
    fn sync(&mut self, file: &fs::File) -> io::Result<()> {
        self.steps.push("sync".into());
        if self.sync_fails {
            return Err(io::Error::other("no space left"));
        }
        Disk.sync(file)
    }
    fn rename(&mut self, from: &Path, to: &Path) -> io::Result<()> {
        self.step("rename", from);
        self.step("to", to);
        Disk.rename(from, to)
    }
    fn sync_directory(&mut self, directory: &Path) -> io::Result<()> {
        self.step("sync directory", directory);
        Disk.sync_directory(directory)
    }
    fn remove(&mut self, path: &Path) -> io::Result<()> {
        self.step("remove", path);
        Disk.remove(path)
    }
}

fn root(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("yebisu-persist-{name}-{}", std::process::id()))
}

#[test]
fn issue_2135_the_bytes_reach_the_disk_before_the_rename() -> io::Result<()> {
    let root = root("order");
    let state = root.join("state");
    write_atomic(&state, "a.json", "a.pending", b"old")?;
    assert_eq!(fs::read(state.join("a.json"))?, b"old");
    let mut files = Recorded {
        steps: Vec::new(),
        sync_fails: true,
    };
    assert!(replace(&mut files, &state, ("a.json", "a.pending"), b"new").is_err());
    assert_eq!(
        files.steps,
        ["create a.pending", "write", "sync", "remove a.pending"],
        "nothing may be renamed over the old file"
    );
    assert_eq!(fs::read(state.join("a.json"))?, b"old");
    assert!(!state.join("a.pending").exists());
    files.steps.clear();
    files.sync_fails = false;
    replace(&mut files, &state, ("a.json", "a.pending"), b"new")?;
    assert_eq!(
        files.steps,
        [
            "create a.pending",
            "write",
            "sync",
            "rename a.pending",
            "to a.json",
            "sync directory state"
        ]
    );
    assert_eq!(fs::read(state.join("a.json"))?, b"new");
    assert!(!state.join("a.pending").exists());
    fs::remove_dir_all(root)
}

/// The order above holds for a store only while the store uses it: no other
/// production file renames one, but the diagnostics log, which rotates.
#[cfg(not(target_os = "ios"))]
#[test]
fn issue_2135_every_store_saves_through_write_atomic() -> io::Result<()> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let (mut renaming, mut saving) = (Vec::new(), 0);
    let mut directories = vec![source.clone()];
    while let Some(directory) = directories.pop() {
        for entry in fs::read_dir(directory)? {
            let path = entry?.path();
            let name = path.strip_prefix(&source).unwrap_or(&path);
            let name = name.to_string_lossy().into_owned();
            if path.is_dir() {
                directories.push(path);
            } else if name.ends_with(".rs") && !name.contains("test") {
                let text = fs::read_to_string(&path)?;
                if text.contains("fs::rename(") {
                    renaming.push(name.clone());
                }
                saving += usize::from(text.contains("persist::write_atomic("));
            }
        }
    }
    renaming.sort();
    assert_eq!(renaming, ["diagnostics.rs", "persist.rs"]);
    assert_eq!(saving, 13, "the thirteen stores of small state files");
    Ok(())
}
