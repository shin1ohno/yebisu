//! The upload of files over SSH, and what a person reads when it stops.
use super::*;
use crate::clipboard_file::{Source, tests::Folder};
use std::sync::{Arc, atomic::AtomicUsize};

fn files(paths: Vec<std::path::PathBuf>) -> Files {
    Files::of(paths.into_iter().map(Source::Path).collect())
}

/// The name is a word of the script that stores the file, so nothing of the
/// file's own goes there but a plain extension.
#[test]
fn a_herdr_1_host_gets_names_that_yebisu_makes() {
    let long = format!("{}.pdf", "n".repeat(240));
    for (own, sent) in [
        ("report 1.pdf", "file-1.pdf"),
        ("報告書.PDF", "file-1.pdf"),
        ("-rf.txt", "file-1.txt"),
        ("ab[31m.log", "file-1.log"),
        ("$(reboot);'\".csv", "file-1.csv"),
        ("x.p f", "file-1"),
        ("x.$(id)", "file-1"),
        ("x.報告", "file-1"),
        ("x.abcdefghij", "file-1.abcdefghij"),
        ("x.abcdefghijk", "file-1"),
        ("\u{fffd}\u{fffd}.txt", "file-1.txt"),
        ("a.\u{fffd}", "file-1"),
        ("Makefile", "file-1"),
        (".env", "file-1"),
        ("con.txt", "file-1.txt"),
        (long.as_str(), "file-1.pdf"),
    ] {
        assert_eq!(plain_name(0, own), sent, "{own:?}");
    }
    assert_eq!(plain_name(9, "a.csv"), "file-10.csv");
}

#[test]
fn a_refused_upload_names_the_file_and_says_how_many_arrived() {
    let folder = Folder::new();
    let paths = || vec![folder.file("a b.txt", b"a"), folder.file("c.txt", b"c")];
    for (failure, text) in [
        (SendFailure::Cancelled, CANCELLED),
        (
            SendFailure::TimedOut,
            "c.txt: Paste failed: the upload took too long (1 of 2 files sent, none pasted)",
        ),
        (
            SendFailure::Upload,
            "c.txt: Paste failed: the host took no file over SSH (1 of 2 files sent, none pasted)",
        ),
    ] {
        let sent = Arc::new(AtomicUsize::new(0));
        let ssh = Ssh {
            put: Some(Arc::new(
                move |file: HostFile<'_>, _: &AtomicBool| match sent.fetch_add(1, Ordering::Relaxed)
                {
                    0 => Ok(format!("/tmp/{}", file.name)),
                    _ => Err(failure),
                },
            )),
            host: "host".into(),
        };
        match ssh.send(files(paths()), &AtomicBool::new(false)) {
            Err(error) => assert_eq!(paste_error(error), text),
            Ok(_) => panic!("accepted"),
        }
    }
    // One file alone needs no name.
    assert_eq!(part("why".into(), "a.txt", 0, 1), "why");
}

/// Names that another app made up, as they go to Herdr 2 and come back in a
/// path. Each pasted path is one word of a shell, and that word is the path.
#[cfg(unix)]
#[test]
fn a_hostile_name_comes_back_as_one_word_of_the_shell() {
    let folder = Folder::new();
    let long = "長".repeat(100) + ".txt";
    let names = [
        "a\nrm -rf x",
        "tab\tname",
        "esc\u{1b}[201~\u{7}",
        "-rf",
        "~root",
        ".hidden",
        "..",
        "../up",
        "/etc/passwd",
        "back\\slash",
        long.as_str(),
        "right\u{202e}fdp.sh",
        "zero\u{200b}width",
        "it's \"quoted\"",
        "$(id)",
        "`id`",
        "a;id&b|c>d<e",
        "* ? [a] {b,c}",
        "!! #x ^y =z %h",
        ".pdf",
        "nbsp\u{a0}wide\u{3000}space",
    ];
    let mut paths = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let own = folder.path(format!("own {index}"));
        std::fs::create_dir(&own).unwrap_or_else(|e| panic!("{e}"));
        let copied = own.join("copied");
        std::fs::write(&copied, b"x").unwrap_or_else(|e| panic!("{e}"));
        let clean = crate::clipboard_file::tests::cleaned(name);
        assert!(
            clean.len() <= 120 && !clean.contains(['/', '\\']),
            "{clean:?}"
        );
        assert!(!clean.contains(char::is_control), "{clean:?}");
        // As the host does: the file is there under the name that it got.
        let stored = own.join(&clean);
        std::fs::rename(&copied, &stored).unwrap_or_else(|e| panic!("{clean:?}: {e}"));
        paths.push(stored.to_string_lossy().into_owned());
    }
    let text = crate::core::paste_path::join(&paths).unwrap_or_else(|e| panic!("{e}"));
    assert!(!text.contains(char::is_control));
    for shell in ["sh", "bash", "zsh", "fish"] {
        let mut command = std::process::Command::new(shell);
        command.args(["-c", &format!("printf '%s\\n' {text}")]);
        match command.output() {
            Ok(output) => {
                let words = String::from_utf8_lossy(&output.stdout);
                let words: Vec<_> = words.lines().collect();
                assert_eq!(words, paths, "{shell}");
            }
            // `sh` is on every host of these tests.
            Err(error) => assert_ne!(shell, "sh", "{error}"),
        }
    }
}

/// What a host answers is not trusted either.
#[test]
fn a_hosts_answer_that_is_no_safe_path_is_not_pasted() {
    let join = |paths: &[&str]| {
        let paths: Vec<_> = paths.iter().map(|path| (*path).to_owned()).collect();
        crate::core::paste_path::join(&paths)
    };
    let long = format!("/{}", "x".repeat(4096));
    for bad in [
        "",
        "relative",
        "~/a",
        "-rf",
        "C:\\Temp\\a.txt",
        "/a\nid",
        "/a\rid",
        "/a\u{1b}[201~id",
        "/a\0",
        "/a\u{85}b",
        &long,
    ] {
        let refused = Err("Paste refused: unsafe path from host".to_owned());
        assert_eq!(join(&["/ok", bad]), refused, "{bad:?}");
    }
    assert_eq!(
        join(&["/a", "/b", "/a"]),
        Err("Paste refused: the host stored two files as one".into())
    );
    assert_eq!(join(&["/a b", "/$c"]), Ok("/a\\ b /\\$c".into()));
}

/// Ten files over SSH, one of which fails: the first, the third or the last.
#[test]
fn one_of_ten_files_that_fails_ends_the_upload_there() {
    for bad in [0, 2, 9] {
        let folder = Folder::new();
        let paths: Vec<_> = (0..10)
            .map(|n| folder.file(format!("{n}.txt"), b"a"))
            .collect();
        let sent = Arc::new(AtomicUsize::new(0));
        let count = sent.clone();
        let ssh = Ssh {
            put: Some(Arc::new(
                move |file: HostFile<'_>, _: &AtomicBool| match count
                    .fetch_add(1, Ordering::Relaxed)
                {
                    index if index == bad => Err(SendFailure::Upload),
                    _ => Ok(format!("/tmp/{}", file.name)),
                },
            )),
            host: "host".into(),
        };
        let go = |paths: &[std::path::PathBuf]| {
            sent.store(0, Ordering::Relaxed);
            let result = ssh.send(files(paths.to_vec()), &AtomicBool::new(false));
            let Err(error) = result else {
                panic!("accepted");
            };
            (paste_error(error), sent.load(Ordering::Relaxed))
        };
        assert_eq!(
            go(&paths),
            (
                format!(
                    "{bad}.txt: Paste failed: the host took no file over SSH \
                     ({bad} of 10 files sent, none pasted)"
                ),
                bad + 1
            )
        );
        assert!(std::fs::remove_file(&paths[bad]).is_ok());
        assert_eq!(
            go(&paths),
            (
                format!("Paste refused: {bad}.txt is not downloaded, or is no file"),
                0
            )
        );
    }
}
