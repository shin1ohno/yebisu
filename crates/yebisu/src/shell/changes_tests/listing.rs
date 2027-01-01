//! `changes.py list`'s answer as groups of files.
use super::{
    super::{
        Error,
        listing::{MAX_FILES, Status, parse},
        view::{NO_REPOSITORY, Row, rows},
    },
    list_output,
};

const WORK: &str = "/home/u/work";

fn paths(repo: &super::super::listing::Repo) -> Vec<(String, Status)> {
    repo.files
        .iter()
        .map(|file| {
            (
                String::from_utf8_lossy(&file.path).into_owned(),
                file.status,
            )
        })
        .collect()
}

/// The folder is no repository itself; its two children are.
#[test]
fn issue_1600_changes_in_child_repositories_are_listed_by_repository() {
    let output = list_output(
        WORK,
        &[
            (
                "/home/u/work/api",
                "",
                b"## main...origin/main\0 M src/a.rs\0",
            ),
            (
                "/home/u/work/web",
                "",
                b"## No commits yet on dev\0?? b.ts\0",
            ),
        ],
        false,
    );
    let listing = parse(&output).unwrap_or_else(|error| panic!("{error}"));
    let [api, web] = &listing.repos[..] else {
        panic!("{listing:?}");
    };
    assert_eq!(
        (api.name.as_str(), api.branch.as_deref()),
        ("api", Some("main"))
    );
    assert_eq!(paths(api), [("src/a.rs".to_owned(), Status::Modified)]);
    assert_eq!(
        (web.name.as_str(), web.branch.as_deref()),
        ("web", Some("dev"))
    );
    assert_eq!(paths(web), [("b.ts".to_owned(), Status::Untracked)]);
    // The person sees two headed groups and no word about a missing repository.
    assert_eq!(
        rows(&listing),
        [Row::Repo(0), Row::File(0, 0), Row::Repo(1), Row::File(1, 0)]
    );
}

#[test]
fn the_folder_itself_and_the_checkout_around_it_are_named() {
    let name = |folder: &str, top: &str| {
        parse(&list_output(folder, &[(top, "", b"")], false))
            .map(|listing| listing.repos[0].name.clone())
    };
    assert_eq!(name(WORK, WORK), Ok("work".into()));
    assert_eq!(name("/home/u/work/src", WORK), Ok("work".into()));
    assert_eq!(name(WORK, "/home/u/work/a/b"), Ok("a/b".into()));
    // A sibling whose name only begins like the folder is not inside it.
    assert_eq!(name(WORK, "/home/u/workshop"), Ok("workshop".into()));
}

/// A copy's old name, here `A  x`, is no entry of its own.
#[test]
fn every_status_and_a_renamed_file_are_read() {
    let data = b"M  a\0 D b\0R  new\0old\0UU c\0AA d\0A  e\0 T f\0!! ignored\0C  g\0A  x\0?? h/\0";
    let listing = parse(&list_output(WORK, &[(WORK, "", data)], false))
        .unwrap_or_else(|error| panic!("{error}"));
    let repo = &listing.repos[0];
    let found: Vec<_> = paths(repo);
    let expected = [
        ("a", Status::Modified),
        ("b", Status::Deleted),
        ("new", Status::Renamed),
        ("c", Status::Conflicted),
        ("d", Status::Conflicted),
        ("e", Status::Added),
        ("f", Status::TypeChanged),
        ("g", Status::Copied),
        ("h/", Status::Untracked),
    ]
    .map(|(path, status)| (path.to_owned(), status));
    assert_eq!(found, expected);
    assert_eq!(repo.files[2].old.as_deref(), Some(&b"old"[..]));
}

/// Host text is data: no path leads out of the checkout, and no control or
/// direction character reaches the screen.
#[test]
fn hostile_names_stay_inside_and_are_drawn_safely() {
    let data = b" M ../../etc/passwd\0 M /etc/passwd\0 M a/../b\0R  new\0../old\0C  copy\0/etc/passwd\0 M ok\x1b[31m\n\xe2\x80\xaers\0";
    let listing = parse(&list_output(
        WORK,
        &[("/home/u/work/e\x1b]0;x\x07", "", data)],
        false,
    ))
    .unwrap_or_else(|error| panic!("{error}"));
    let repo = &listing.repos[0];
    assert_eq!(repo.files.len(), 1, "{:?}", repo.files);
    let drawn = super::super::text::name(&repo.files[0].path);
    for text in [&drawn, &repo.name] {
        assert!(
            !text.chars().any(|c| c.is_control() || c == '\u{202e}'),
            "{text:?}"
        );
    }
}

#[test]
fn a_checkout_inside_another_is_listed_once() {
    let listing = parse(&list_output(
        WORK,
        &[
            (WORK, "", b"?? api/\0?? notes/\0"),
            ("/home/u/work/api", "", b" M a\0"),
        ],
        false,
    ))
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        paths(&listing.repos[0]),
        [("notes/".to_owned(), Status::Untracked)]
    );
}

#[test]
fn what_is_left_out_is_said() {
    let many = (0..=MAX_FILES).fold(Vec::new(), |mut data, n| {
        data.extend(format!("?? f{n}\0").bytes());
        data
    });
    let listing = parse(&list_output(
        WORK,
        &[
            ("/home/u/work/a", "", &many),
            ("/home/u/work/b", "failed", b""),
            ("/home/u/work/c", "", b""),
            ("/home/u/work/d", "", b""),
        ],
        true,
    ))
    .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(listing.repos[0].files.len(), MAX_FILES);
    let notes: Vec<_> = rows(&listing)
        .into_iter()
        .filter_map(|row| match row {
            Row::Note(note) => Some(note),
            _ => None,
        })
        .collect();
    assert_eq!(
        notes,
        [
            "More files are not shown.",
            "git could not read this repository.",
            "2 repositories without changes",
            "More repositories are not shown.",
        ]
    );
    let none = parse(&list_output(WORK, &[], false)).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(rows(&none), [Row::Note(NO_REPOSITORY.into())]);
}

#[test]
fn a_broken_or_short_answer_is_refused() {
    let whole = list_output(WORK, &[(WORK, "", b" M a\0")], false);
    for end in 0..whole.len() {
        assert_eq!(parse(&whole[..end]), Err(Error::Answer), "cut at {end}");
    }
    assert_eq!(parse(b"yebisu-changes\0nogit\0"), Err(Error::NoGit));
    assert_eq!(parse(b"yebisu-changes\0missing\0"), Err(Error::NoFolder));
    assert_eq!(parse(b"yebisu-changes-no-python\n"), Err(Error::NoPython));
    let relative = list_output(WORK, &[("work", "", b"")], false);
    assert_eq!(parse(&relative), Err(Error::Answer));
}
