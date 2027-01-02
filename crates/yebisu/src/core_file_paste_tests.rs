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
