use super::*;
use crate::{recordings::test_support::some, shell::night::fake};
use yebisu_recall::report::{Outcome, plain};

const ZONE: Zone = Zone::Fixed(540);

fn rendered(full: &FullReport) -> String {
    plain::render(full, 540)
}

fn name(full: &FullReport) -> impl Fn(TerminalUid) -> String {
    |uid| {
        let lane = full.lanes.iter().find(|lane| lane.uid == uid);
        lane.map_or_else(|| uid.to_string(), |lane| lane.terminal.clone())
    }
}

#[track_caller]
fn has(plain: &str, line: &str) {
    assert!(
        plain.lines().any(|one| one == line),
        "{line:?} is not in\n{plain}"
    );
}

/// The app and the recorder's command line say the same in the same words.
#[test]
fn commits_and_waits_are_worded_as_in_the_plain_report() {
    let full = fake::full();
    let makers = Makers::of(&full);
    let plain = rendered(&full);
    let made = makers.made(&full.rows[fake::TALKER_ROW]);
    assert_eq!(made.len(), 2);
    assert!(made[0].place.ends_with("merged into main, pushed"));
    for one in &made {
        let commits: Vec<String> = one.commits.iter().map(|one| commit(one)).collect();
        let (first, rest) = some(commits.split_first());
        let mut line = super::super::committed(&one.place, first, false);
        rest.iter()
            .for_each(|one| line.push_str(&format!("; {one}")));
        has(&plain, &format!("    {line}"));
    }
    assert!(plain.contains("a1a1a1a (0a0a0a0 before it was amended) Round half to even"));

    for kind in [Some("permission"), Some("question"), Some("auth"), None] {
        for said in ["write a file", ""] {
            let mut full = full.clone();
            let wait = &mut full.beside.answered[0];
            (wait.kind, wait.said) = (kind.map(Into::into), said.into());
            let makers = Makers::of(&full);
            let waits = makers.answered(&full.rows[1]);
            assert_eq!(waits.len(), 1);
            let line = answered(waits[0], ZONE);
            has(&rendered(&full), &format!("    {line}"));
        }
    }
}

/// A commit belongs to the task that was at work when it was made.
#[test]
fn commits_are_told_by_the_task_that_made_them() {
    let mut full = fake::full();
    let mut later = full.rows[fake::TALKER_ROW].clone();
    later.from = fake::at(125);
    full.rows[fake::TALKER_ROW].until = fake::at(122);
    full.rows.push(later);
    let makers = Makers::of(&full);
    let ids = |row: usize| -> Vec<String> {
        let made = makers.made(&full.rows[row]);
        let commits = made.iter().flat_map(|one| &one.commits);
        commits.map(|one| one.id.clone()).collect()
    };
    assert_eq!(ids(fake::TALKER_ROW), ["a1a1a1a"]);
    assert_eq!(ids(full.rows.len() - 1), ["b2b2b2b", "c3c3c3c"]);
    assert!(ids(0).is_empty());
}

/// Every way in which a repository can be.
fn repositories() -> Vec<Repository> {
    let app = fake::full().beside.repositories.swap_remove(0);
    let mut all = vec![app.clone()];
    let mut with = |change: &dyn Fn(&mut Repository)| {
        let mut one = app.clone();
        change(&mut one);
        all.push(one);
    };
    with(&|one| one.main.clear());
    with(&|one| one.remote = false);
    with(&|one| one.count = 9);
    with(&|one| one.commits.retain(|commit| commit.by.is_none()));
    with(&|one| one.commits[0].branch.clear());
    with(&|one| one.terminals.clear());
    with(&|one| one.tags.push("v3".into()));
    with(&|one| (one.changes, one.new, one.gone) = (7, 2, 1));
    with(&|one| {
        (one.commits, one.count, one.tags) = (Vec::new(), 0, Vec::new());
        (one.changes, one.new) = (0, 1);
    });
    all
}

#[test]
fn a_repository_is_told_as_in_the_plain_report() {
    for one in repositories() {
        let mut full = fake::full();
        full.beside.repositories = vec![one.clone()];
        assert!(has_news(&one));
        let names: Vec<String> = one.terminals.iter().copied().map(name(&full)).collect();
        let line = format!("* {}: {}", folder(&one, &names), state(&one));
        has(&rendered(&full), &line);
    }
}

#[test]
fn what_git_was_not_asked_about_is_told() {
    let mut full = fake::full();
    full.beside.unread = [Why::Gone, Why::NoGit, Why::Unreadable]
        .map(|why| Unread {
            folder: "/srv/one".into(),
            why,
        })
        .into();
    let quiet_ones = vec![full.beside.repositories[1].clone(); 18];
    full.beside.repositories.extend(quiet_ones);
    full.beside.repositories.remove(1);
    let plain = rendered(&full);
    for one in &full.beside.unread {
        has(&plain, &format!("* {}", unread(one)));
    }
    let without = full.beside.repositories.iter().filter(|one| !has_news(one));
    let line = quiet(&without.collect::<Vec<_>>());
    assert!(line.ends_with(" and 2 more"), "{line}");
    has(&plain, &format!("* {line}"));
    for count in [1, 2] {
        full.beside.excluded = count;
        has(&rendered(&full), &format!("* {}", excluded(count)));
    }
    full.beside.omitted_beside = 3;
    has(&rendered(&full), &some(omitted(&full.beside)));
    full.beside.omitted_beside = 0;
    assert_eq!(omitted(&full.beside), None);
    // A name that went with a forgotten terminal.
    let nameless = Unread {
        folder: String::new(),
        why: Why::Gone,
    };
    assert_eq!(
        unread(&nameless),
        "not asked about a folder: the folder is gone"
    );
}

#[test]
fn records_are_told_as_in_the_plain_report() {
    let mut full = fake::full();
    for _ in 0..2 {
        let plain = rendered(&full);
        let lines = records(&full.beside.records, &name(&full), ZONE);
        assert!(!lines.is_empty());
        for line in lines {
            has(&plain, &format!("* {line}"));
        }
        // And without one that belongs to nobody.
        full.beside.records.truncate(2);
    }
}

#[test]
fn a_part_that_nobody_opens_says_what_matters() {
    let mut beside = fake::full().beside;
    assert_eq!(
        git(&beside).as_deref(),
        Some(
            "4 commits in 1 repository · 1 not pushed · 1 file changed and not committed · \
             not asked about 3 folders"
        )
    );
    assert_eq!(
        read(&beside.records).as_deref(),
        Some("2 records read as well · 1 that no recorded terminal showed")
    );
    // Where nothing can be pushed, nothing is missing there.
    beside.repositories[0].remote = false;
    let told = some(git(&beside));
    assert!(!told.contains("pushed"), "{told}");
    beside.repositories.remove(0);
    (beside.excluded, beside.unread) = (0, Vec::new());
    assert_eq!(git(&beside).as_deref(), Some("no commit"));
    beside.repositories.clear();
    assert_eq!((git(&beside), read(&[])), (None, None));
}

#[test]
fn what_nobody_saw_of_a_silence_is_told() {
    let mut full = fake::full();
    full.missing[0].uids.clear();
    let row = &full.rows[0];
    assert_eq!(row.outcome, Outcome::Unwatched);
    let told = unseen(&full, row, fake::at(102), fake::at(230));
    assert_eq!(told, ", 15 min of it not recorded");
    let plain = rendered(&full);
    assert!(plain.contains(&told), "{plain}");
    assert_eq!(unseen(&full, row, fake::at(300), fake::at(310)), "");
}
