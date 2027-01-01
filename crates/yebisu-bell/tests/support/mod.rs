//! Servers for tests, answering with what real ones sent. The recordings in
//! `tests/data` came from the released programs named in them.
#![allow(dead_code)]

pub mod core;
pub mod front;
pub mod herdr1;
pub mod live;

use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::Duration,
};
use tokio::sync::mpsc;
use yebisu_bell::{
    clock::SystemClock,
    herdr::discover::Places,
    source::{
        SourceEvent,
        herdr::{HerdrSource, Settings},
    },
};

/// An empty directory, removed at the end of the test.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let name = format!(
            "ybt{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        // A socket's path may have about a hundred bytes, and the temporary folder of
        // a Mac takes half of them.
        let path = std::path::Path::new("/tmp").join(name);
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }

    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One recorded answer line's content by the name it was recorded under.
pub fn recorded(file: &str, name: &str) -> Value {
    let all: Value = serde_json::from_str(match file {
        "herdr1" => include_str!("../data/herdr1.json"),
        _ => include_str!("../data/herdr_core.json"),
    })
    .unwrap();
    match name {
        "events" | "paint" => all[name].clone(),
        _ => {
            let answer = all["answers"][name]["answer"].clone();
            assert!(answer.is_object(), "{name} is not in the recording");
            answer
        }
    }
}

/// Fast settings that look only below `folder`.
pub fn settings(folder: &Path) -> Settings {
    Settings {
        places: Places {
            herdr: vec![folder.join("herdr")],
            core: vec![folder.join("herdr-core")],
            ..Places::default()
        },
        grace: Duration::from_millis(250),
        look: Duration::from_millis(100),
        ..Settings::default()
    }
}

pub fn start(settings: Settings) -> (HerdrSource, Events) {
    let (sender, receiver) = mpsc::channel(64);
    let source = HerdrSource::start(settings, SystemClock::shared(), sender);
    (source, Events(receiver))
}

/// What a source reported, read with a time limit.
pub struct Events(mpsc::Receiver<SourceEvent>);

impl Events {
    /// The next event of any kind.
    pub async fn next(&mut self) -> SourceEvent {
        tokio::time::timeout(Duration::from_secs(10), self.0.recv())
            .await
            .expect("no event in time")
            .expect("the source ended")
    }

    /// The next event that `pick` wants. The others are returned with it.
    pub async fn find<T>(
        &mut self,
        mut pick: impl FnMut(&SourceEvent) -> Option<T>,
    ) -> (T, Vec<SourceEvent>) {
        let mut others = Vec::new();
        loop {
            let event = self.next().await;
            match pick(&event) {
                Some(found) => return (found, others),
                None => others.push(event),
            }
        }
    }

    /// Everything reported within `time`.
    pub async fn during(&mut self, time: Duration) -> Vec<SourceEvent> {
        let mut events = Vec::new();
        let end = tokio::time::Instant::now() + time;
        while let Ok(Some(event)) = tokio::time::timeout_at(end, self.0.recv()).await {
            events.push(event);
        }
        events
    }
}
