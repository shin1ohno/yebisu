//! YT-5j: `ssh/known_hosts` has one writer. Every call that writes or reads
//! pins (C1.3) sits in `hosts/commit.rs`, `hosts.rs` or the Load in
//! `setup.rs`; test modules are not app code and are skipped.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// The calls and the files allowed to make them, relative to `src`.
const RULES: &[(&str, &[&str])] = &[
    ("trust_host_key(", &["hosts/commit.rs"]),
    ("forget_host_key(", &["hosts/commit.rs"]),
    ("changed_host_key(", &["hosts/commit.rs"]),
    ("forget_if_matches(", &["hosts/commit.rs"]),
    ("KnownHosts::", &["hosts.rs", "hosts/commit.rs"]),
    (
        ".fingerprints(",
        &["hosts.rs", "hosts/commit.rs", "setup.rs"],
    ),
    (".fingerprints_named(", &["hosts.rs", "setup.rs"]),
];

/// A file is test code when a test-only module declaration (`test_only`)
/// names it, or when it lies under such a module's directory.
fn test_roots(src: &Path, files: &[(PathBuf, String)]) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for (path, text) in files {
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (index, line) in lines.iter().enumerate() {
            let Some(name) = declared_module(line) else {
                continue;
            };
            let attributes: Vec<&str> = lines[..index]
                .iter()
                .rev()
                .take_while(|line| line.starts_with("#["))
                .copied()
                .collect();
            if !attributes.iter().any(|attribute| test_only(attribute)) {
                continue;
            }
            let base = module_dir(src, path);
            let explicit = attributes.iter().find_map(|attribute| {
                attribute
                    .strip_prefix("#[path = \"")
                    .and_then(|rest| rest.strip_suffix("\"]"))
            });
            match explicit {
                Some(relative) => {
                    let file = path.parent().unwrap_or(src).join(relative);
                    roots.push(file.with_extension(""));
                    roots.push(file);
                }
                None => {
                    roots.push(base.join(format!("{name}.rs")));
                    roots.push(base.join(name));
                }
            }
        }
    }
    roots
}

/// Whether a `#[cfg(...)]` attribute holds only in test builds: `test`
/// itself or an `all(...)` that requires it. `any(target_os = "ios", test)`
/// also holds in the app, so its module is app code.
fn test_only(attribute: &str) -> bool {
    let Some(predicate) = attribute
        .strip_prefix("#[cfg(")
        .and_then(|rest| rest.strip_suffix(")]"))
    else {
        return false;
    };
    predicate == "test"
        || predicate
            .strip_prefix("all(")
            .and_then(|rest| rest.strip_suffix(')'))
            .is_some_and(|terms| terms.split(',').any(|term| term.trim() == "test"))
}

fn declared_module(line: &str) -> Option<&str> {
    let rest = line
        .strip_prefix("pub(crate) ")
        .or_else(|| line.strip_prefix("pub(super) "))
        .or_else(|| line.strip_prefix("pub "))
        .unwrap_or(line);
    rest.strip_prefix("mod ")?.strip_suffix(';')
}

/// The directory a file's child modules live in.
fn module_dir(src: &Path, path: &Path) -> PathBuf {
    let parent = path.parent().unwrap_or(src);
    match path.file_name().and_then(|name| name.to_str()) {
        Some("main.rs" | "mod.rs") => parent.to_path_buf(),
        _ => path.with_extension(""),
    }
}

fn rust_files(dir: &Path, files: &mut Vec<(PathBuf, String)>) -> std::io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            rust_files(&path, files)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            let text = fs::read_to_string(&path)?;
            files.push((path, text));
        }
    }
    Ok(())
}

/// Every `(file, call)` outside its allowed files, in app code only.
fn offenders(src: &Path, files: &[(PathBuf, String)]) -> Vec<(String, &'static str)> {
    let roots = test_roots(src, files);
    let mut found = Vec::new();
    for (path, text) in files {
        if roots.iter().any(|root| path.starts_with(root)) {
            continue;
        }
        let relative = path
            .strip_prefix(src)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let code: String = text
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        for (call, allowed) in RULES {
            if code.contains(call) && !allowed.contains(&relative.as_str()) {
                found.push((relative.clone(), *call));
            }
        }
    }
    found
}

fn sources() -> std::io::Result<(PathBuf, Vec<(PathBuf, String)>)> {
    let src = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files)?;
    Ok((src, files))
}

#[test]
fn only_the_commit_writes_pins() -> std::io::Result<()> {
    let (src, files) = sources()?;
    assert!(files.len() > 100, "the walk found {} files", files.len());
    assert_eq!(offenders(&src, &files), Vec::<(String, &str)>::new());
    Ok(())
}

/// Positive controls: the scan sees the known calls, skips test modules,
/// and flags a call outside the allowed files.
#[test]
fn the_scan_finds_the_known_calls_and_an_offender() -> std::io::Result<()> {
    let (src, mut files) = sources()?;
    let commit = files
        .iter()
        .find(|(path, _)| path.ends_with("hosts/commit.rs"))
        .map(|(_, text)| text.clone())
        .unwrap_or_default();
    assert!(commit.contains("forget_if_matches("));
    assert!(commit.contains("key.trust_host_key()"));
    let roots = test_roots(&src, &files);
    for test_file in [
        "hosts/pin_support.rs",
        "hosts/commit_tests.rs",
        "hosts/scan_tests.rs",
    ] {
        assert!(
            roots
                .iter()
                .any(|root| src.join(test_file).starts_with(root)),
            "{test_file} is not seen as test code"
        );
    }
    // `mod hosts` and `mod setup` are `cfg(any(target_os = "ios", test))`:
    // app code, which the scan reads.
    for app_file in ["hosts/commit.rs", "setup.rs", "shell/hosts_sheet.rs"] {
        assert!(
            !roots
                .iter()
                .any(|root| src.join(app_file).starts_with(root)),
            "{app_file} is seen as test code"
        );
    }
    assert!(test_only("#[cfg(all(test, not(target_os = \"ios\")))]"));
    assert!(!test_only("#[cfg(any(target_os = \"ios\", test))]"));
    assert!(!test_only("#[cfg(feature = \"test-support\")]"));
    files.push((
        src.join("shell/offender.rs"),
        "fn f(key: &NewHostKey) { sheprd_client::ssh::trust_host_key(key); }".into(),
    ));
    assert_eq!(
        offenders(&src, &files),
        [("shell/offender.rs".to_owned(), "trust_host_key(")]
    );
    Ok(())
}
