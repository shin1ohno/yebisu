//! Which folders the host is asked about and when: each distinct one once,
//! and never again on one connection.
use super::*;
use crate::core::herdr_doc::SpaceView;
use std::{cell::RefCell, sync::mpsc};

fn view<'a>(spaces: impl IntoIterator<Item = (&'a str, String)>) -> View {
    View {
        spaces: spaces
            .into_iter()
            .map(|(name, folder)| SpaceView {
                name: name.into(),
                folder,
                ..SpaceView::default()
            })
            .collect(),
    }
}

/// What `names` asks a host about now, which answers for every folder.
fn asks(names: &mut Names, view: &View, now: Instant) -> Option<Vec<String>> {
    let asked = RefCell::new(None);
    names.step(&folders_of(view), now, |folders| {
        asked.replace(Some(folders.to_vec()));
        let named = folders.iter().map(|f| (f.clone(), "n".to_owned()));
        Some(named.collect::<BTreeMap<_, _>>())
    });
    asked.into_inner()
}

/// The measured panel: 39 spaces over 5 folders ran git once per space.
#[test]
fn issue_549_spaces_in_one_folder_ask_git_once() {
    let spaces = |order: &mut dyn Iterator<Item = usize>| {
        let mut spaces = order
            .map(|n| ("", format!("/src/{}", ["e", "b", "d", "a", "c"][n % 5])))
            .collect::<Vec<_>>();
        // Its repository is asked for, once with the others.
        spaces.push(("Named", "/src/named".into()));
        // A space without a folder has nothing to ask about.
        spaces.push(("", String::new()));
        view(spaces)
    };
    let mut names = Names::default();
    let start = Instant::now();
    let folders = ["a", "b", "c", "d", "e", "named"].map(|name| format!("/src/{name}"));
    assert_eq!(
        asks(&mut names, &spaces(&mut (0..39)), start),
        Some(folders.to_vec())
    );
    let later = start + Duration::from_secs(5);
    assert_eq!(
        asks(&mut names, &spaces(&mut (0..39).rev()), later),
        None,
        "another order is the same set"
    );
}

#[test]
fn issue_1561_a_folder_outside_git_is_not_asked_every_minute() {
    let mut names = Names::default();
    let start = Instant::now();
    let plain = || view([("", "/tmp/plain".to_owned())]);
    assert_eq!(
        asks(&mut names, &plain(), start),
        Some(vec!["/tmp/plain".to_owned()])
    );
    for later in [60, 3_600] {
        let now = start + Duration::from_secs(later);
        assert_eq!(asks(&mut names, &plain(), now), None, "after {later} s");
    }
    let more = view([("", "/tmp/plain".to_owned()), ("", "/tmp/other".to_owned())]);
    assert_eq!(
        asks(&mut names, &more, start + Duration::from_secs(3_601)),
        Some(vec!["/tmp/other".to_owned()])
    );
    // A host without python3 answers with nothing: that is its answer.
    let mut names = Names::default();
    let empty = |names: &mut Names, now| {
        let asked = RefCell::new(0);
        names.step(&folders_of(&plain()), now, |_| {
            asked.replace(1);
            Some(BTreeMap::new())
        });
        asked.into_inner()
    };
    assert_eq!(empty(&mut names, start), 1);
    assert_eq!(empty(&mut names, start + Duration::from_secs(3_600)), 0);
}

fn folders(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A host that never answers holds nobody: not the reader that says what it
/// wants, and not the end of the session.
#[test]
fn issue_857_a_host_that_hangs_holds_nobody() -> std::io::Result<()> {
    let (entered, asked) = mpsc::channel();
    let (gone, ended) = mpsc::channel();
    let namer: Namer = Box::new(move |_, _, stopped| {
        let _ = entered.send(());
        while !stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = gone.send(());
        None
    });
    let watch = FolderWatch::start("pro-dev", namer)?;
    watch.want(folders(&["/w/a"]));
    let bound = Duration::from_secs(10);
    assert!(asked.recv_timeout(bound).is_ok());
    // The call is in flight and stays there.
    watch.want(folders(&["/w/a", "/w/b"]));
    assert_eq!(watch.known(), Known::default());
    assert!(!watch.news());
    drop(watch);
    assert!(ended.recv_timeout(bound).is_ok(), "the call is cancelled");
    Ok(())
}

#[test]
fn issue_857_an_answer_is_news_once() -> std::io::Result<()> {
    let namer: Namer = Box::new(|_, folders, _| {
        let named = folders.iter().map(|f| (f.clone(), "n".to_owned()));
        Some(named.collect::<BTreeMap<_, _>>().into())
    });
    let watch = FolderWatch::start("pro-dev", namer)?;
    watch.want(folders(&["/w/a", "/w/b"]));
    until("the names", || watch.known().0.len() == 2);
    until("the news", || watch.news());
    // The thread's next looks find nothing new.
    std::thread::sleep(REST + Duration::from_millis(500));
    assert!(!watch.news());
    watch.want(folders(&["/w/b"]));
    until("the folder that went", || watch.known().0.len() == 1);
    Ok(())
}

/// Each question is an ssh command: a document whose folders change all the
/// time gets one a rest, not one a change (issues 549 and 1561).
#[test]
fn issue_549_folders_that_keep_changing_are_asked_for_once_a_rest() -> std::io::Result<()> {
    let (entered, asked) = mpsc::channel();
    let namer: Namer = Box::new(move |_, folders, _| {
        let _ = entered.send(Instant::now());
        let named = folders.iter().map(|f| (f.clone(), "n".to_owned()));
        Some(named.collect::<BTreeMap<_, _>>().into())
    });
    let watch = FolderWatch::start("pro-dev", namer)?;
    for at in 0..20 {
        watch.want(folders(&[&format!("/w/{at}")]));
        std::thread::sleep(Duration::from_millis(20));
    }
    until("the last folder", || watch.known().0.contains_key("/w/19"));
    let asked = asked.try_iter().collect::<Vec<_>>();
    // Two, or more on a slow machine, but never one a change.
    assert!(asked.len() >= 2);
    for pair in asked.windows(2) {
        assert!(pair[1].duration_since(pair[0]) >= REST, "{asked:?}");
    }
    Ok(())
}
