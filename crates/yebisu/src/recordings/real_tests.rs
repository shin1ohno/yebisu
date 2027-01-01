//! The real `yebisu-recorder serve` over a copy of a real recorder's folder:
//!
//! ```text
//! YEBISU_RECORDER_BIN=…/yebisu-recorder YEBISU_RECORDER_STATE=<folder of yebisu-recorder/> \
//!   cargo test -p yebisu real_recorder -- --nocapture
//! ```
//!
//! And a search as it is typed over index files, `*.idx` in one folder:
//!
//! ```text
//! YEBISU_INDEX_FILES=<folder> cargo test --release -p yebisu a_year_of_text -- --nocapture
//! ```
//!
//! Without the variables they do nothing.
use super::{
    Host, Recordings, Run,
    news::News,
    play::{Command, Stage},
    shared::{PATIENCE, Parts, lock},
    state::Sync,
    store::{LIMIT, Listed, Progress, Store, disk::System},
    sync::link::{Broken, Connector, Link, SLICE},
    test_support::{Folder, HOST, Line, Memory, Pad, TARGET, end, ok, some, until},
};
use std::{
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::PathBuf,
    process,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use yebisu_recall::{
    index::IndexFile,
    model::Moment,
    segment::digest,
    sync::{Change, FileInfo, FileName},
};

struct Serve {
    program: PathBuf,
    state: PathBuf,
    children: Mutex<Vec<process::Child>>,
}

impl Connector for Serve {
    fn revisions(&self) -> Option<(u64, u64)> {
        None
    }

    fn saved(&self) -> Option<Vec<String>> {
        Some(vec![TARGET.into()])
    }

    fn connect(&self, _: &str) -> Result<Box<dyn Link>, Broken> {
        let (ours, theirs) = ok(UnixStream::pair());
        ok(ours.set_read_timeout(Some(SLICE)));
        let input = OwnedFd::from(ok(theirs.try_clone()));
        let child = process::Command::new(&self.program)
            .arg("serve")
            .env("XDG_STATE_HOME", &self.state)
            .stdin(input)
            .stdout(OwnedFd::from(theirs))
            .spawn();
        lock(&self.children).push(ok(child));
        Ok(Box::new(Line {
            stream: ours,
            broken: Broken::Unreachable,
        }))
    }
}

fn memory() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let number = line.and_then(|line| line.trim().split(' ').next()?.parse().ok());
    number.unwrap_or(0) / 1024
}

#[test]
fn real_recorder() {
    let variable = |name| std::env::var_os(name).map(PathBuf::from);
    let (Some(program), Some(state)) = (
        variable("YEBISU_RECORDER_BIN"),
        variable("YEBISU_RECORDER_STATE"),
    ) else {
        return;
    };
    let folder = Folder::new();
    let connector = Arc::new(Serve {
        program,
        state,
        children: Mutex::default(),
    });
    let start = || {
        Recordings::with(Parts {
            root: folder.path().to_owned(),
            vault: Arc::new(Memory::default()),
            disk: Arc::new(System),
            connector: Arc::clone(&connector) as Arc<dyn Connector>,
            limit: LIMIT,
            reserve: 0,
            patience: PATIENCE,
            relist: super::shared::RELIST,
        })
    };
    let mut recordings: Recordings = start();
    let host = Host {
        target: TARGET.into(),
        name: "real".into(),
    };
    let began = Instant::now();
    recordings.reconcile(&[host], Some(TARGET), Run::On);
    // The host makes its report first, and that can take a while.
    let mut listed = None;
    loop {
        let state = recordings.state();
        if let Some(one) = state.hosts.first() {
            if listed.is_none() && !one.terminals.is_empty() {
                listed = Some(began.elapsed());
            }
            if one.sync == Sync::UpToDate {
                break;
            }
        }
        assert!(began.elapsed() < Duration::from_secs(120), "{state:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
    let state = recordings.state();
    let shown = &state.hosts[0];
    println!(
        "listed after {listed:?}, fetched in {:?}: {} terminals, {} bytes, {:?}",
        began.elapsed(),
        shown.terminals.len(),
        shown.stored_bytes,
        shown.health
    );
    // Older ones come when they are opened.
    let mut slowest = Duration::ZERO;
    let mut pictures = 0;
    for one in shown.terminals.iter() {
        let player = recordings.player(one.uid);
        until("the player is ready", || player.stage() == Stage::Ready);
        for part in 0..=10 {
            let at = Moment(one.from.0 + one.to.since(one.from) * part / 10);
            let asked = Instant::now();
            let generation = player.send(Command::Seek(at));
            until("the moment is shown", || {
                let picture = player.picture();
                picture.is_some_and(|picture| {
                    picture.generation == generation && picture.hole.is_none()
                })
            });
            slowest = slowest.max(asked.elapsed());
            pictures += 1;
        }
        until("the time line is complete", || {
            player.timeline().is_some_and(|line| line.complete)
        });
    }
    println!(
        "{pictures} moments shown, the slowest after {slowest:?}, fetching included; {} MB",
        memory()
    );
    let state = recordings.state();
    // The rest are index files.
    let replay = state.hosts[0].terminals.iter();
    let replay = replay.map(|one| (one.stored_bytes, one.offered_bytes));
    assert!(replay.clone().all(|(stored, offered)| stored == offered));
    assert!(state.hosts[0].stored_bytes >= replay.map(|(stored, _)| stored).sum::<u64>());
    let news: Arc<News> = recordings.news();
    assert_eq!(Arc::strong_count(&news), 2);

    let store = some(recordings.shared.store());
    let (mut raw, mut indexes) = (0, 0);
    let (mut read, mut took) = (0, Duration::ZERO);
    for id in store.ids() {
        let names = store.with(id, |shelf| {
            shelf.catalog.items().map(|(name, _)| name).collect()
        });
        let names: Vec<FileName> = names.unwrap_or_default();
        for name in names {
            if matches!(name, FileName::Index { .. }) {
                indexes += 1;
                continue;
            }
            let segment = ok(recordings.shared.segment(&store, id, &name));
            raw += segment.head().raw_bytes;
            if took < Duration::from_secs(4) {
                let began = Instant::now();
                super::search::file::Lines::of(&segment, true);
                took += began.elapsed();
                read += segment.head().raw_bytes;
            }
        }
    }
    println!("text of {read} bytes of output read in {took:?}, one thread");
    let volumes = recordings
        .shared
        .hunt
        .library
        .volumes(&recordings.shared, &store);
    let night = recordings.report();
    println!(
        "{indexes} index files; {} files are searched; the report has {:?} rows",
        volumes.all.len(),
        night.map(|night| night.joined.rows.len())
    );
    for (generation, query) in (1..).zip(["cargo", "error", "the", "録画"]) {
        let asked = Instant::now();
        recordings.search(query, generation);
        let mut first = None;
        // Reading text out of segments is slow, and no index file covers these.
        until("there is an answer, or time enough", || {
            let found = recordings
                .found()
                .filter(|found| found.generation == generation);
            if first.is_none() && found.as_ref().is_some_and(|found| !found.hits.is_empty()) {
                first = Some(asked.elapsed());
            }
            found.as_ref().is_some_and(|found| found.complete)
                || found.is_some() && asked.elapsed() > Duration::from_secs(8)
        });
        let found = some(recordings.found());
        println!(
            "search {generation} ({} MB): {} hits, the first after {first:?}, the last answer after {:?}, \
             complete: {}",
            memory(),
            found.hits.len(),
            found.took,
            found.complete
        );
    }
    println!("{raw} bytes of output; at most {} MB of memory", memory());
    drop(store);
    end(recordings);
    for child in lock(&connector.children).iter_mut() {
        let closed = Instant::now();
        while ok(child.try_wait()).is_none() && closed.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
        }
        match ok(child.try_wait()) {
            Some(status) => assert!(status.success()),
            None => {
                println!("a host still works on a report whose line was closed");
                ok(child.kill());
                ok(child.wait());
            }
        }
    }
}

/// Bytes of memory now, in MB.
fn resident() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|line| line.strip_prefix("VmRSS:"));
    let number = line.and_then(|line| line.trim().split(' ').next()?.parse().ok());
    number.unwrap_or(0) / 1024
}

/// Time that all threads worked so far.
fn worked() -> Duration {
    let tasks = std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten();
    let times = tasks.filter_map(|task| {
        let text = std::fs::read_to_string(task.path().join("schedstat")).ok()?;
        text.split(' ').next()?.parse::<u64>().ok()
    });
    Duration::from_nanos(times.sum())
}

/// Stores index files as a sync does.
fn store_files(pad: &Pad, folder: &std::path::Path) -> u64 {
    let root = pad.folder.path().join("recordings");
    let store = Store::open(&root, &*pad.vault, Arc::new(System), LIMIT);
    let store = store.unwrap_or_else(|shut| panic!("{shut:?}"));
    ok(store.bind(TARGET, HOST));
    let files = ok(std::fs::read_dir(folder)).map(|entry| ok(entry).path());
    let mut files: Vec<PathBuf> = files
        .filter(|path| path.extension().is_some_and(|of| of == "idx"))
        .collect();
    files.sort();
    let mut text = 0;
    for (id, path) in (1..).zip(files) {
        let bytes = ok(std::fs::read(path));
        let (from, to) = {
            let file = ok(IndexFile::open(bytes.as_slice()));
            text += file.text_bytes();
            some(file.span())
        };
        let name = FileName::Index { id };
        let info = FileInfo {
            name: name.clone(),
            len: bytes.len() as u64,
            sha256: digest(&bytes),
            from,
            to,
        };
        let page = Listed {
            changes: vec![Change::Added(info)],
            next: id,
            ..Listed::default()
        };
        ok(store.apply(HOST, page, to));
        let mut download = some(ok(store.fetch(HOST, &name)));
        loop {
            let (offset, len) = download.wanted();
            let offset = offset as usize;
            match ok(download.push(&bytes[offset..offset + len as usize])) {
                Progress::More => {}
                Progress::Whole(_) => break,
                other => panic!("{other:?}"),
            }
        }
    }
    text
}

#[test]
fn a_year_of_text() {
    let Some(folder) = std::env::var_os("YEBISU_INDEX_FILES") else {
        return;
    };
    let pad = Pad::new(&[]);
    // The host is saved, and cannot be reached.
    *lock(&pad.net.saved) = Some(vec![TARGET.into()]);
    let text = store_files(&pad, folder.as_ref());
    println!("{} MB of text; {} MB of memory", text >> 20, resident());
    let mut recordings = pad.start();
    let host = Host {
        target: TARGET.into(),
        name: "real".into(),
    };
    recordings.reconcile(&[host], Some(TARGET), Run::On);
    let began = Instant::now();
    recordings.search("", 1);
    until("the store is open", || recordings.shared.store().is_some());
    println!("the store is open after {:?}", began.elapsed());
    let mut generation = 1;
    let mut all = Vec::new();
    let mut firsts = Vec::new();
    let mut works = Vec::new();
    for typed in [
        "証明書の更新",
        "ではありません",
        "テストが失敗",
        "test result: ok",
        "error[E0308]",
        "docker compose up",
        "git push origin main",
        "容量不足",
        "| 8 |",
        "/home/user/src",
        "qzxjkvwq",
    ] {
        let mut slowest = Duration::ZERO;
        for (end, letter) in typed.char_indices() {
            generation += 1;
            let (asked, before) = (Instant::now(), worked());
            recordings.search(&typed[..end + letter.len_utf8()], generation);
            let mut first = None;
            until("the search is over", || {
                let found = recordings.found();
                let found = found.filter(|found| found.generation == generation);
                if first.is_none() && found.is_some() {
                    first = Some(asked.elapsed());
                }
                found.is_some_and(|found| found.complete)
            });
            let took = asked.elapsed();
            all.push(took);
            works.push(worked().saturating_sub(before));
            firsts.push(first.unwrap_or(took));
            slowest = slowest.max(took);
        }
        let found = some(recordings.found());
        println!(
            "{typed}: {} hits, more: {}, slowest letter {slowest:?}",
            found.hits.len(),
            found.more
        );
    }
    for (what, times) in [
        ("first answers", &mut firsts),
        ("whole answers", &mut all),
        ("work of all threads", &mut works),
    ] {
        times.sort_unstable();
        let at = |part: usize| times[(times.len() - 1) * part / 100];
        println!(
            "{what}: half within {:?}, 95% {:?}, all {:?}",
            at(50),
            at(95),
            at(100)
        );
    }
    println!("{} MB of memory, at most {} MB", resident(), memory());
    end(recordings);
}
