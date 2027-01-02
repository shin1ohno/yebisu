//! Only in a test build of the real-input suite (scripts/ios/real-input/test_build.py puts it into the tree).
//! Writes beside what watch/Watch.m writes what the app answered, and hands out the typing record on request.
use crate::app::Smoke;
use gpui::Context;
use std::{
    cell::RefCell,
    fs::{File, OpenOptions},
    io::Write,
    path::PathBuf,
    time::Duration,
};

thread_local! {
    static LINES: RefCell<Option<File>> = RefCell::new(open());
}

fn documents() -> Option<PathBuf> {
    std::env::var_os("YEBISU_REAL_INPUT")?;
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Documents"))
}

fn open() -> Option<File> {
    let path = documents()?.join("real-input-watch.jsonl");
    OpenOptions::new().append(true).open(path).ok()
}

/// Somebody asked for the marked text. `routes`: the app took it for herdr-uikit's question about a press and
/// answered none. `marked`: whether there was any.
pub(crate) fn asked(routes: bool, marked: bool) {
    LINES.with_borrow_mut(|file| {
        if let Some(file) = file {
            let line = format!("{{\"event\":\"app\",\"routes\":{routes},\"marked\":{marked}}}\n");
            let _written = file.write_all(line.as_bytes());
        }
    });
}

/// Writes the typing record of Settings > About whenever bench.py puts a file there that asks for it.
pub(crate) fn hand_out_typing_record(cx: &mut Context<Smoke>) {
    let Some(folder) = documents() else {
        return;
    };
    let ask = folder.join("real-input-typing.ask");
    let record = folder.join("real-input-typing.txt");
    let _emptied = std::fs::write(&record, "");
    cx.spawn(async move |weak, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            if !ask.exists() {
                continue;
            }
            let Ok(text) = weak.update(cx, |this, _| {
                let report = this.typing_report();
                format!("{}\n\n{}\n", report.refused, report.record)
            }) else {
                return;
            };
            let _written = std::fs::write(&record, text);
            let _removed = std::fs::remove_file(&ask);
        }
    })
    .detach();
}
