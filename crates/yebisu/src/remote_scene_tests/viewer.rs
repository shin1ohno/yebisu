//! What a host shows of its files, and what it copies for the iPad's clipboard.
use super::{
    stage::{Stage, app},
    support::{self, Outcome},
};
use crate::question::CALM;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use gpui::{ClipboardEntry, Modifiers};
use std::time::{Duration, Instant};
use yebisu_scene_wire::{ClientControl, FolderEntry, FolderPage, HostControl, Notes};

/// A picture of one pixel.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

fn open(path: &str, reveal: bool) -> HostControl {
    HostControl::OpenFile {
        path: path.to_owned(),
        reveal,
    }
}

fn press(stage: &mut Stage, name: &'static str) -> Outcome {
    stage.cx.run_until_parked();
    let bounds = stage.cx.debug_bounds(name);
    let there = bounds.ok_or_else(|| format!("no {name}"))?.center();
    stage.cx.simulate_click(there, Modifiers::default());
    Ok(())
}

/// Asks, and the person says yes.
fn show(stage: &mut Stage, path: &str, reveal: bool) -> Outcome {
    stage.host.say(&open(path, reveal))?;
    stage.until("the question", |this| this.gate.is_open())?;
    stage.wait(CALM);
    stage.silence()?;
    press(stage, "remote-answer-yes")
}

/// Lets the app run until this is so of the part that it waits for.
fn until_asked(stage: &mut Stage, done: impl Fn(Option<u32>) -> bool) -> Outcome {
    let end = Instant::now() + support::PATIENCE;
    while !done(stage.act(|this, _, cx| this.asked_part(cx))) {
        if Instant::now() > end {
            return Err("nothing is asked, or for ever".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Answers the next `fetch`, which has to be for this.
fn send(stage: &mut Stage, path: &str, at: u64, bytes: &[u8], total: usize) -> Outcome {
    until_asked(stage, |asked| asked.is_some())?;
    let said = stage.said()?;
    let ClientControl::Fetch {
        id,
        path: asked,
        offset,
    } = said
    else {
        return Err(format!("it said {said:?}").into());
    };
    assert_eq!((asked.as_str(), offset), (path, at));
    stage.host.say(&HostControl::Content {
        id,
        offset,
        total: total as u64,
        data: STANDARD.encode(bytes),
        error: String::new(),
    })?;
    until_asked(stage, |asked| asked != Some(id))
}

/// Until the sheet says this, or has these lines.
fn wait_for(stage: &mut Stage, what: &str) -> Outcome {
    let end = Instant::now() + support::PATIENCE;
    loop {
        let seen = stage.act(|this, _, cx| {
            let viewer = this.viewed()?.read(cx);
            Some(format!("{}\n{}", viewer.said(), viewer.lines().join("\n")))
        });
        if seen.as_ref().is_some_and(|seen| seen.contains(what)) {
            return Ok(());
        }
        if Instant::now() > end {
            return Err(format!("never {what:?}, but {seen:?}").into());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_text_is_shown_once_the_person_wants_it() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    show(&mut stage, "/home/a.txt", false)?;
    send(&mut stage, "/home/a.txt", 0, b"one\ntw", 12)?;
    send(&mut stage, "/home/a.txt", 6, "o\u{202e}\n3".as_bytes(), 12)?;
    wait_for(&mut stage, "one\ntwo\u{fffd}\n3")?;
    assert!(stage.cx.debug_bounds("remote-viewer-text").is_some());
    // The host hears nothing of what is done there.
    stage.cx.simulate_keystrokes("x");
    press(&mut stage, "remote-viewer-header")?;
    stage.silence()?;
    press(&mut stage, "remote-viewer-close")?;
    assert!(stage.cx.debug_bounds("remote-viewer").is_none());
    stage.tap(10.0, 10.0);
    assert!(matches!(stage.said()?, ClientControl::Press { .. }));
    Ok(())
}

#[test]
fn nothing_is_fetched_for_a_person_who_says_no() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    for path in ["relative", "/home/../etc/passwd"] {
        stage.host.say(&open(path, false))?;
    }
    stage.host.say(&open("/home/a.txt", false))?;
    stage.until("the question", |this| this.gate.is_open())?;
    assert_eq!(stage.read(|this| this.notice.waiting()), 1);
    stage.wait(CALM);
    press(&mut stage, "remote-answer-no")?;
    assert!(stage.cx.debug_bounds("remote-viewer").is_none());
    stage.silence()
}

#[test]
fn a_picture_is_unpacked_and_a_pdf_only_handed_on() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let png = STANDARD.decode(PNG)?;
    show(&mut stage, "/home/a.txt", false)?;
    // Its bytes count, not its name.
    send(&mut stage, "/home/a.txt", 0, &png, png.len())?;
    let end = Instant::now() + support::PATIENCE;
    while stage.cx.debug_bounds("remote-viewer-picture").is_none() {
        assert!(Instant::now() < end, "no picture");
        stage.cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(1));
    }
    press(&mut stage, "remote-viewer-close")?;

    show(&mut stage, "/home/b.pdf", false)?;
    send(&mut stage, "/home/b.pdf", 0, b"%PDF-1.7", 12)?;
    wait_for(&mut stage, "This is a PDF")?;
    stage.silence()?;
    press(&mut stage, "remote-viewer-share")?;
    send(&mut stage, "/home/b.pdf", 8, b"rest", 12)?;
    let end = Instant::now() + support::PATIENCE;
    let handed = loop {
        stage.cx.run_until_parked();
        let folder = crate::remote_scene::share::folder();
        if let Ok(bytes) = std::fs::read(folder.join("b.pdf")) {
            break bytes;
        }
        if Instant::now() > end {
            return Err("nothing was handed on".into());
        }
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(handed, b"%PDF-1.7rest");
    press(&mut stage, "remote-viewer-close")?;
    assert!(!crate::remote_scene::share::folder().exists());
    Ok(())
}

#[test]
fn a_folder_is_looked_at_and_questions_wait_meanwhile() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    show(&mut stage, "/home/b", true)?;
    let browse = ClientControl::Browse {
        id: 0,
        path: "/home".to_owned(),
        offset: 0,
    };
    assert_eq!(stage.said()?, browse);
    let entries = ["a", "b"].map(|name| FolderEntry {
        name: name.to_owned(),
        ..FolderEntry::default()
    });
    let page = FolderPage {
        path: "/home".to_owned(),
        total: 2,
        entries: entries.to_vec(),
        ..FolderPage::default()
    };
    stage.host.say(&HostControl::Folder { id: 0, page })?;
    let end = Instant::now() + support::PATIENCE;
    while stage.act(|this, _, cx| this.files_path(cx)).as_deref() != Some("/home") {
        assert!(Instant::now() < end, "no folder");
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(stage.cx.debug_bounds("remote-files-choose").is_none());
    press(&mut stage, "remote-files-name-1")?;
    send(&mut stage, "/home/b", 0, b"text", 4)?;
    wait_for(&mut stage, "text")?;
    // The person is not taken away from it.
    stage.host.say(&HostControl::ClipboardRead { id: 7 })?;
    stage.until("the question", |this| this.notice.asks())?;
    assert!(stage.cx.debug_bounds("remote-question").is_none());
    press(&mut stage, "remote-viewer-close")?;
    assert!(stage.cx.debug_bounds("remote-question").is_none());
    press(&mut stage, "remote-files-cancel")?;
    assert!(stage.cx.debug_bounds("remote-question").is_some());
    stage.silence()
}

/// The question that waited goes with its link, the folder on the screen does not.
#[test]
fn a_folder_outlives_a_question_that_nobody_asks_any_more() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    show(&mut stage, "/home/", false)?;
    stage.host.say(&HostControl::ClipboardRead { id: 7 })?;
    stage.until("the question", |this| this.notice.asks())?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.notice.asks())?;
    assert!(stage.cx.debug_bounds("remote-files").is_some());
    press(&mut stage, "remote-files-cancel")?;
    assert!(stage.cx.debug_bounds("remote-files").is_none());
    Ok(())
}

#[test]
fn a_file_goes_on_over_the_next_link() -> Outcome {
    let mut app = app();
    let around = crate::remote_scene::Around {
        hardware_keyboard: true,
        ..Default::default()
    };
    let mut stage = Stage::with(&mut app, around, support::quick())?;
    show(&mut stage, "/home/a.txt", false)?;
    send(&mut stage, "/home/a.txt", 0, b"one ", 7)?;
    wait_for(&mut stage, "4 bytes of 7 bytes")?;
    stage.host.stream.shutdown(std::net::Shutdown::Both)?;
    stage.until("the loss", |this| !this.screen.is_live())?;
    stage.host = support::arrival(&stage.hosts)?;
    stage.host.greet()?;
    stage.show(1, 7, Notes::default())?;
    send(&mut stage, "/home/a.txt", 4, b"two", 7)?;
    wait_for(&mut stage, "one two")
}

#[test]
fn a_copied_picture_reaches_the_clipboard_unless_something_newer_is_there() -> Outcome {
    let mut app = app();
    let mut stage = Stage::new(&mut app)?;
    let png = STANDARD.decode(PNG)?;
    let copied = HostControl::ClipboardFile {
        path: "/tmp/copy.png".to_owned(),
        mime: "image/png".to_owned(),
    };
    stage.host.say(&copied)?;
    send(&mut stage, "/tmp/copy.png", 0, &png, png.len())?;
    let end = Instant::now() + support::PATIENCE;
    let image = loop {
        stage.cx.run_until_parked();
        let item = stage.cx.read_from_clipboard();
        let entry = item.and_then(|item| item.entries().first().cloned());
        if let Some(ClipboardEntry::Image(image)) = entry {
            break image;
        }
        assert!(Instant::now() < end, "no picture");
        std::thread::sleep(Duration::from_millis(1));
    };
    assert_eq!(image.bytes(), png);

    stage.host.say(&copied)?;
    until_asked(&mut stage, |asked| asked.is_some())?;
    assert!(matches!(stage.said()?, ClientControl::Fetch { .. }));
    let text = "newer".to_owned();
    stage.host.say(&HostControl::ClipboardWrite { text })?;
    stage.show(1, 2, Notes::default())?;
    stage.host.say(&HostControl::Content {
        id: (1 << 31) | (2 << 16) | 1,
        offset: 0,
        total: png.len() as u64,
        data: PNG.to_owned(),
        error: String::new(),
    })?;
    stage.show(1, 3, Notes::default())?;
    let item = stage.cx.read_from_clipboard();
    assert_eq!(item.and_then(|item| item.text()).as_deref(), Some("newer"));
    Ok(())
}
