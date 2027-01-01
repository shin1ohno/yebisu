use super::*;
use crate::model::{Moment, Place, TerminalUid};

fn fold(ran: u32, failed: u32) -> Fold {
    Fold {
        ran,
        failed,
        ..Fold::default()
    }
}

/// As Claude Code 2.1.358 wrote them after real commands.
#[test]
fn recorded_lines() {
    let commits = |ids: &[&str], amends: bool| {
        let ids = ids.iter().map(|id| ((*id).to_owned(), amends));
        ids.collect::<Vec<_>>()
    };
    for (text, wanted) in [
        ("Ran 2 shell commands", fold(2, 0)),
        ("  Ran 1 shell command · 1 failed", fold(1, 1)),
        (
            "Committed f345bcf",
            Fold {
                commits: commits(&["f345bcf"], false),
                ..fold(0, 0)
            },
        ),
        (
            "Committed 599e53e, b85eec5, ran 1 shell command · 1 failed",
            Fold {
                commits: commits(&["599e53e", "b85eec5"], false),
                ..fold(1, 1)
            },
        ),
        (
            "Amended commit 352cf66",
            Fold {
                commits: commits(&["352cf66"], true),
                ..fold(0, 0)
            },
        ),
        (
            "Created PR #89, ran 1 shell command",
            Fold {
                requests: vec![(89, false)],
                ..fold(1, 0)
            },
        ),
        (
            "Merged PR #89",
            Fold {
                requests: vec![(89, true)],
                ..fold(0, 0)
            },
        ),
        (
            "Read 1 file, listed 1 directory, ran 1 shell command",
            Fold {
                shows: true,
                ..fold(1, 0)
            },
        ),
    ] {
        assert_eq!(read(text), Some(wanted), "{text}");
    }
}

#[test]
fn what_somebody_says_is_no_such_line() {
    for text in [
        "",
        "Ran 12 tests",
        "Ran 2 shell commands, and one of them failed.",
        "Ran 2 shell commands ·",
        "Running 2 shell commands…",
        "Committed 5179a47 on main.",
        "Committed as 5179a47",
        "Committed 5179a47, then went home",
        "Read the file, listed 1 directory",
        "Merged PR #89 yesterday",
        "日本語, 5179a47",
    ] {
        assert_eq!(read(text), None, "{text}");
    }
}

/// A version that says more than is known here must not hide a failure.
#[test]
fn parts_that_nobody_knows() {
    for text in [
        "Ran 2 shell commands · 2 failed (ctrl+o to expand)",
        "Thought for 3s, ran 2 shell commands · 2 failed",
        "Read the plan, ran 2 shell commands · 2 failed",
        "Read 3 files (ctrl+o to expand)",
    ] {
        let fold = read(text).unwrap_or_else(|| panic!("{text}"));
        assert!(fold.shows || (fold.ran, fold.failed) == (2, 2), "{text}");
    }
}

/// In a narrow window the end of the line is what matters.
#[test]
fn a_line_that_was_broken() {
    let line = |text: &str, joins_next: bool| Line {
        place: Place {
            uid: TerminalUid([1; 16]),
            at: Moment(1),
            seq: 1,
        },
        until: Moment(1),
        text: text.to_owned(),
        joins_next,
    };
    let rows = [
        line("  Committed 5179a47, ran 3 shell", true),
        line("  commands", true),
        line("  · 3 failed", false),
        line("● It works.", false),
    ];
    let (found, text) = at(&rows).unwrap_or_else(|| panic!("no fold"));
    assert_eq!((found.ran, found.failed, found.commits.len()), (3, 3, 1));
    assert_eq!(text, "Committed 5179a47, ran 3 shell commands · 3 failed");
    let unknown = [line("  Thought for 3s, ran 2 shell commands", false)];
    assert_eq!(at(&unknown).map(|(fold, _)| fold.ran), Some(2));
    let single = [line("  Ran 2 shell commands", true), line("● Good.", false)];
    assert_eq!(at(&single).map(|(fold, _)| fold), Some(fold(2, 0)));
}
